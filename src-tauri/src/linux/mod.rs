//! Linux counterpart of win.rs, in one of two modes chosen at startup:
//!
//! - **X11** (x11.rs): the game is an X11 client (Proton's default; an XWayland window on a
//!   Wayland desktop). LazyPoe2's windows go to the same X server, and everything goes through
//!   X11: window lookup, focus, key state, XTest for the item copy, XFixes for clipboard changes.
//! - **KDE** (kde.rs): KDE Plasma on Wayland, for a game run as a native Wayland client (Proton
//!   with PROTON_ENABLE_WAYLAND=1, needed for HDR and the real resolution) or an XWayland one.
//!   A KWin script tells where the game is and what's in front, KWin holds the shortcuts while
//!   the game is in front, a virtual keyboard (uinput) presses the item copy, Klipper tells when
//!   the clipboard changed, and the overlays are layer-shell surfaces (above a fullscreen game,
//!   never taking its focus).
//!
//! The KDE mode is chosen on a Plasma Wayland session when gtk-layer-shell is installed;
//! LAZYPOE2_BACKEND=x11 or LAZYPOE2_BACKEND=kde forces one.

mod evdev;
mod kde;
pub mod layer;
mod screenshot;
mod uinput;
mod x11;

use std::sync::OnceLock;
use std::time::Duration;

use tauri::AppHandle;

pub use kde::set_shortcuts as set_kwin_shortcuts;
pub use x11::{modifier_mask, mouse_button, run_button_grabs};

/// A screen rectangle (physical pixels in X11 mode, KWin's logical pixels in KDE mode).
#[derive(Clone, Copy)]
pub struct Rect {
    pub left: i32,
    pub top: i32,
    pub width: i32,
    pub height: i32,
}

/// A screen rectangle by its edges (right and bottom excluded).
#[derive(Clone, Copy, Default, PartialEq)]
pub struct Bounds {
    pub left: i32,
    pub top: i32,
    pub right: i32,
    pub bottom: i32,
}

#[derive(Clone, Copy, PartialEq, Debug)]
enum Mode {
    X11,
    Kde,
}

static MODE: OnceLock<Mode> = OnceLock::new();

fn mode() -> Mode {
    *MODE.get().unwrap_or(&Mode::X11)
}

/// The KDE (native Wayland) mode is on.
pub fn native_wayland() -> bool {
    mode() == Mode::Kde
}

/// Chooses the mode and sets GTK up for it. At the very start of `run`, before GTK starts.
pub fn prepare() {
    let forced = std::env::var("LAZYPOE2_BACKEND").unwrap_or_default().to_lowercase();
    let plasma_wayland = std::env::var_os("WAYLAND_DISPLAY").is_some()
        && std::env::var("XDG_CURRENT_DESKTOP").is_ok_and(|d| d.to_uppercase().contains("KDE"));
    let mode = match forced.as_str() {
        "x11" => Mode::X11,
        "kde" | "wayland" => Mode::Kde,
        _ if plasma_wayland && layer::available() => Mode::Kde,
        _ => Mode::X11,
    };
    let _ = MODE.set(mode);
    if mode == Mode::Kde {
        block_quit_signals();
    }
    let set = |key: &str, value: &str| {
        // SAFETY: at the very start of the program, before other threads run.
        unsafe { std::env::set_var(key, value) };
    };
    match mode {
        // On the game's X server, the overlay can be placed, kept above and shown without the focus.
        Mode::X11 => set("GDK_BACKEND", "x11"),
        // Layer-shell surfaces are a Wayland thing.
        Mode::Kde => set("GDK_BACKEND", "wayland"),
    }
    // WebKitGTK's DMA-BUF renderer with GPU buffers shows nothing on NVIDIA, and its old renderer
    // (WEBKIT_DISABLE_DMABUF_RENDERER) loses parts of a page once the mouse is over it: the
    // DMA-BUF renderer with shared-memory buffers draws right on both.
    if std::env::var_os("WEBKIT_DISABLE_DMABUF_RENDERER").is_none()
        && std::env::var_os("WEBKIT_DMABUF_RENDERER_FORCE_SHM").is_none()
    {
        set("WEBKIT_DMABUF_RENDERER_FORCE_SHM", "1");
    }
}

/// Starts what the mode needs once the app runs.
pub fn start(app: &AppHandle) {
    match mode() {
        Mode::X11 => x11::start_clipboard_watch(),
        Mode::Kde => {
            if !layer::available() {
                crate::log::line(
                    "[linux] KDE mode forced without gtk-layer-shell: the overlay can't be placed over the game",
                );
            }
            kde::start(app);
            uinput::init();
            evdev::init();
            wait_for_quit_signal(app.clone());
        }
    }
    crate::log::line(format!("[linux] {:?} mode", mode()));
}

/// SIGTERM (logout, `kill`) and SIGINT.
fn quit_signals() -> libc::sigset_t {
    // SAFETY: a zeroed signal set, initialised by sigemptyset before use.
    unsafe {
        let mut set: libc::sigset_t = std::mem::zeroed();
        libc::sigemptyset(&mut set);
        libc::sigaddset(&mut set, libc::SIGTERM);
        libc::sigaddset(&mut set, libc::SIGINT);
        set
    }
}

/// The quit signals are kept for one thread (every thread made later inherits this mask), so the
/// app can quit cleanly: KWin then gives LazyPoe2's keys back.
fn block_quit_signals() {
    let set = quit_signals();
    // SAFETY: an initialised signal set; the old mask isn't asked for.
    unsafe { libc::pthread_sigmask(libc::SIG_BLOCK, &set, std::ptr::null_mut()) };
}

fn wait_for_quit_signal(app: AppHandle) {
    std::thread::spawn(move || {
        let set = quit_signals();
        let mut signal = 0;
        // SAFETY: sigwait reads an initialised set and writes the signal number.
        unsafe { libc::sigwait(&set, &mut signal) };
        crate::log::line(format!("[linux] signal {signal}: quitting"));
        kde::stop();
        app.exit(0);
    });
}

/// Undoes what the mode set up outside the app (KWin scripts and shortcuts), at exit.
pub fn stop() {
    if native_wayland() {
        kde::stop();
    }
}

/// One line for the diagnostic info.
pub fn describe() -> String {
    match mode() {
        Mode::X11 => "X11 mode (game through X11/XWayland)".into(),
        Mode::Kde => format!(
            "KDE Wayland mode (KWin script {}, virtual keyboard {}, key state {}, Klipper {})",
            if kde::connected() { "running" } else { "NOT running" },
            if uinput::ready() { "ready" } else { "MISSING (no access to /dev/uinput?)" },
            if evdev::available() { "readable" } else { "not readable (not in the input group)" },
            if kde::clipboard_watched() { "found" } else { "not found" },
        ),
    }
}

pub fn find_game_window() -> Option<isize> {
    match mode() {
        Mode::X11 => x11::find_game_window(),
        Mode::Kde => kde::find_game_window(),
    }
}

pub fn foreground() -> isize {
    match mode() {
        Mode::X11 => x11::foreground(),
        Mode::Kde => kde::foreground(),
    }
}

pub fn is_game_focused() -> bool {
    match mode() {
        Mode::X11 => x11::is_game_focused(),
        Mode::Kde => kde::is_game_focused(),
    }
}

pub fn game_client_rect() -> Option<Rect> {
    match mode() {
        Mode::X11 => x11::game_client_rect(),
        Mode::Kde => kde::game_client_rect(),
    }
}

/// Puts this window (the game) in front.
pub fn focus_window(window: isize) {
    match mode() {
        Mode::X11 => x11::focus_window(window),
        Mode::Kde => kde::focus_game(),
    }
}

pub fn cursor_pos() -> (i32, i32) {
    match mode() {
        Mode::X11 => x11::cursor_pos(),
        Mode::Kde => kde::cursor_pos(),
    }
}

pub fn monitor_rect(x: i32, y: i32) -> Bounds {
    match mode() {
        Mode::X11 => x11::monitor_rect(x, y),
        Mode::Kde => kde::monitor_rect(x, y),
    }
}

/// True while a key or mouse button (Windows virtual-key code) is held down. KDE mode: only when
/// the input devices are readable (the user in the `input` group), else always false.
pub fn is_key_down(vk: u16) -> bool {
    match mode() {
        Mode::X11 => x11::is_key_down(vk),
        Mode::Kde => evdev::is_down(vk),
    }
}

/// Presses or releases keys (virtual-key codes) in the window in front. Returns how many were sent.
pub fn send_keys(events: &[(u16, bool)], gap: Duration) -> usize {
    match mode() {
        Mode::X11 => x11::send_keys(events, gap),
        Mode::Kde => uinput::send(events, gap),
    }
}

/// A number that goes up whenever anything is copied (without reading the clipboard); None when
/// it can't be known.
pub fn clipboard_sequence() -> Option<u64> {
    match mode() {
        Mode::X11 => x11::clipboard_sequence(),
        Mode::Kde => kde::clipboard_sequence(),
    }
}

/// Whether every copy moves `clipboard_sequence`. Klipper leaves out a copy of the same text as
/// before: then, when it didn't move, the clipboard is still read (once).
pub fn sequence_reliable() -> bool {
    mode() == Mode::X11
}

/// Unit of the overlay's sizes: in KDE mode, every position and size is in KWin's logical
/// pixels, like the overlay's CSS pixels.
pub fn unit_scale() -> Option<f64> {
    native_wayland().then_some(1.0)
}

/// The game window's pixels in this screen area, as BGRA (top row first), `area`'s size.
pub fn capture_game(area: Rect) -> Result<Vec<u8>, String> {
    match mode() {
        Mode::X11 => x11::capture_game(area),
        Mode::Kde => screenshot::capture(area, kde::screen_at(area.left + area.width / 2, area.top + area.height / 2)),
    }
}

/// The next screen capture is taken anew (KDE mode reuses one for a moment).
pub fn forget_capture() {
    if native_wayland() {
        screenshot::forget();
    }
}
