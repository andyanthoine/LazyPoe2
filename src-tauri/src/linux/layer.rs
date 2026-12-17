//! KDE mode: LazyPoe2's overlay windows as layer-shell surfaces (gtk-layer-shell, loaded at run
//! time). A Wayland app can't place its windows or keep them above a fullscreen game; a layer
//! surface on the "overlay" layer is drawn above everything, where the app puts it, and never
//! takes the keyboard unless asked (the game keeps the focus, as with WS_EX_NOACTIVATE).
//! Positions are KWin's logical pixels, on the whole desktop.

use std::collections::{HashMap, HashSet};
use std::ffi::{c_char, c_int, c_void};
use std::sync::{Mutex, OnceLock, mpsc};
use std::time::Duration;

use gtk::glib::translate::ToGlibPtr;
use gtk::prelude::*;
use tauri::WebviewWindow;

type Win = *mut c_void;

struct Lib {
    _lib: libloading::Library,
    is_supported: unsafe extern "C" fn() -> c_int,
    init: unsafe extern "C" fn(Win),
    set_layer: unsafe extern "C" fn(Win, c_int),
    set_anchor: unsafe extern "C" fn(Win, c_int, c_int),
    set_margin: unsafe extern "C" fn(Win, c_int, c_int),
    set_keyboard_mode: unsafe extern "C" fn(Win, c_int),
    set_monitor: unsafe extern "C" fn(Win, *mut c_void),
    set_namespace: unsafe extern "C" fn(Win, *const c_char),
}

const LAYER_OVERLAY: c_int = 3;
const EDGE_LEFT: c_int = 0;
const EDGE_TOP: c_int = 2;
const KEYBOARD_NONE: c_int = 0;
const KEYBOARD_ON_DEMAND: c_int = 2;

fn lib() -> Option<&'static Lib> {
    static LIB: OnceLock<Option<Lib>> = OnceLock::new();
    LIB.get_or_init(|| {
        // SAFETY: loading gtk-layer-shell, a plain C library for the GTK 3 the app already uses;
        // the symbols are its documented functions with these signatures.
        unsafe {
            let lib = libloading::Library::new("libgtk-layer-shell.so.0").ok()?;
            macro_rules! f {
                ($name:literal) => {
                    *lib.get(concat!($name, "\0").as_bytes()).ok()?
                };
            }
            Some(Lib {
                is_supported: f!("gtk_layer_is_supported"),
                init: f!("gtk_layer_init_for_window"),
                set_layer: f!("gtk_layer_set_layer"),
                set_anchor: f!("gtk_layer_set_anchor"),
                set_margin: f!("gtk_layer_set_margin"),
                set_keyboard_mode: f!("gtk_layer_set_keyboard_mode"),
                set_monitor: f!("gtk_layer_set_monitor"),
                set_namespace: f!("gtk_layer_set_namespace"),
                _lib: lib,
            })
        }
    })
    .as_ref()
}

/// gtk-layer-shell is installed.
pub fn available() -> bool {
    lib().is_some()
}

/// Windows already made layer surfaces, and where each was put.
static LAYERED: Mutex<Option<HashSet<String>>> = Mutex::new(None);
static POSITIONS: Mutex<Option<HashMap<String, (i32, i32)>>> = Mutex::new(None);
/// The size each was given: Tauri doesn't learn a layer surface's size (it reads 0x0).
static SIZES: Mutex<Option<HashMap<String, (u32, u32)>>> = Mutex::new(None);

/// Runs `f` with the window's GTK window, on GTK's thread (where the call may already be: Tauri
/// runs synchronous commands there), and waits for it.
fn on_main<R: Send + 'static>(
    window: &WebviewWindow,
    f: impl FnOnce(&gtk::ApplicationWindow) -> R + Send + 'static,
) -> Result<R, String> {
    if gtk::is_initialized_main_thread() {
        let gtk_window = window.gtk_window().map_err(|e| e.to_string())?;
        return Ok(f(&gtk_window));
    }
    let (tx, rx) = mpsc::channel();
    let target = window.clone();
    window
        .run_on_main_thread(move || {
            let _ = tx.send(target.gtk_window().map(|w| f(&w)).map_err(|e| e.to_string()));
        })
        .map_err(|e| e.to_string())?;
    rx.recv_timeout(Duration::from_secs(2)).map_err(|_| "the window didn't answer".to_string())?
}

fn raw(window: &gtk::ApplicationWindow) -> Win {
    let gtk_window: &gtk::Window = window.upcast_ref();
    let ptr: *mut gtk::ffi::GtkWindow = gtk_window.to_glib_none().0;
    ptr.cast()
}

/// Makes the window a layer surface, once (it must not be on screen yet: done before its first show).
fn ensure_layer(lib: &Lib, label: &str, window: &gtk::ApplicationWindow) -> Result<(), String> {
    let mut layered = LAYERED.lock().unwrap_or_else(|e| e.into_inner());
    let layered = layered.get_or_insert_with(HashSet::new);
    if layered.contains(label) {
        return Ok(());
    }
    // SAFETY: plain gtk-layer-shell calls on a live GTK window, on GTK's thread.
    unsafe {
        if (lib.is_supported)() == 0 {
            return Err("the desktop doesn't offer layer-shell".into());
        }
        if window.is_realized() {
            window.unrealize();
        }
        let w = raw(window);
        (lib.init)(w);
        (lib.set_layer)(w, LAYER_OVERLAY);
        (lib.set_namespace)(w, c"lazypoe2".as_ptr());
        (lib.set_anchor)(w, EDGE_LEFT, 1);
        (lib.set_anchor)(w, EDGE_TOP, 1);
        (lib.set_keyboard_mode)(w, KEYBOARD_NONE);
    }
    layered.insert(label.to_string());
    Ok(())
}

/// On the screen under (x, y), at that place: margins from that screen's top-left corner.
fn put(lib: &Lib, window: &gtk::ApplicationWindow, x: i32, y: i32) {
    let Some(display) = gtk::gdk::Display::default() else { return };
    let Some(monitor) = display.monitor_at_point(x, y) else { return };
    let area = monitor.geometry();
    let w = raw(window);
    let monitor_ptr: *mut gtk::gdk::ffi::GdkMonitor = monitor.to_glib_none().0;
    // SAFETY: gtk-layer-shell calls on a live layer surface and monitor, on GTK's thread.
    unsafe {
        (lib.set_monitor)(w, monitor_ptr.cast());
        (lib.set_margin)(w, EDGE_LEFT, x - area.x());
        (lib.set_margin)(w, EDGE_TOP, y - area.y());
    }
}

fn remember(window: &WebviewWindow, x: i32, y: i32) {
    POSITIONS
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .get_or_insert_with(HashMap::new)
        .insert(window.label().to_string(), (x, y));
}

/// Shows the window over everything, where `place` put it (else the desktop's top-left corner),
/// without taking the keyboard.
pub fn show(window: &WebviewWindow) -> Result<(), String> {
    let lib = lib().ok_or("gtk-layer-shell isn't installed")?;
    let label = window.label().to_string();
    let (x, y) = position(window).unwrap_or((0, 0));
    on_main(window, move |w| {
        ensure_layer(lib, &label, w)?;
        put(lib, w, x, y);
        w.show_all();
        Ok::<(), String>(())
    })?
}

/// Moves a layer surface already shown, or sets where it will be shown (logical pixels).
pub fn place(window: &WebviewWindow, x: i32, y: i32) -> Result<(), String> {
    let lib = lib().ok_or("gtk-layer-shell isn't installed")?;
    remember(window, x, y);
    let label = window.label().to_string();
    on_main(window, move |w| {
        if LAYERED.lock().unwrap_or_else(|e| e.into_inner()).as_ref().is_some_and(|l| l.contains(&label)) {
            put(lib, w, x, y);
        }
    })
}

/// Sizes a layer surface (logical pixels).
pub fn resize(window: &WebviewWindow, width: u32, height: u32) -> Result<(), String> {
    SIZES
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .get_or_insert_with(HashMap::new)
        .insert(window.label().to_string(), (width, height));
    // A layer surface takes the GTK window's own size: Tauri's resize doesn't reach it.
    on_main(window, move |w| {
        w.set_size_request(width as i32, height as i32);
        w.resize(width as i32, height as i32);
    })
}

/// The size the window was given (logical pixels).
pub fn size(window: &WebviewWindow) -> Option<(u32, u32)> {
    SIZES.lock().unwrap_or_else(|e| e.into_inner()).as_ref()?.get(window.label()).copied()
}

/// Where the window was put (logical pixels).
pub fn position(window: &WebviewWindow) -> Option<(i32, i32)> {
    POSITIONS.lock().unwrap_or_else(|e| e.into_inner()).as_ref()?.get(window.label()).copied()
}

/// Takes the keyboard (a box to type in got the focus) or leaves it.
pub fn keyboard(window: &WebviewWindow, on: bool) -> Result<(), String> {
    let lib = lib().ok_or("gtk-layer-shell isn't installed")?;
    on_main(window, move |w| {
        // SAFETY: a gtk-layer-shell call on a live window, on GTK's thread.
        unsafe { (lib.set_keyboard_mode)(raw(w), if on { KEYBOARD_ON_DEMAND } else { KEYBOARD_NONE }) };
        if on {
            w.present();
        }
    })
}
