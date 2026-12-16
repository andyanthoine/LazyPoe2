//! The overlay as a layer-shell surface (the Wayland protocol bars and on-screen displays use):
//! drawn above every window, the fullscreen game included, and clicked without ever taking the
//! keyboard: the game keeps the focus, as WS_EX_NOACTIVATE does on Windows. A normal window
//! can't do that on Hyprland: a click gives it the focus, and the fullscreen game loses it.
//!
//! gtk-layer-shell is loaded when the app starts (dlopen): without it, the overlay stays a normal
//! window (see mod.rs).

use std::collections::HashMap;
use std::ffi::{CString, c_char, c_int, c_void};
use std::sync::{Mutex, OnceLock, mpsc};

use gtk::glib::translate::ToGlibPtr;
use gtk::prelude::*;
use tauri::WebviewWindow;

use super::Rect;

const LAYER_OVERLAY: c_int = 3;
const EDGE_LEFT: c_int = 0;
const EDGE_TOP: c_int = 2;
const KEYBOARD_NONE: c_int = 0;
const KEYBOARD_ON_DEMAND: c_int = 2;

type Win = *mut gtk::ffi::GtkWindow;

struct Api {
    init_for_window: unsafe extern "C" fn(Win),
    set_layer: unsafe extern "C" fn(Win, c_int),
    set_anchor: unsafe extern "C" fn(Win, c_int, c_int),
    set_margin: unsafe extern "C" fn(Win, c_int, c_int),
    set_keyboard_mode: unsafe extern "C" fn(Win, c_int),
    set_namespace: unsafe extern "C" fn(Win, *const c_char),
    set_monitor: unsafe extern "C" fn(Win, *mut gtk::gdk::ffi::GdkMonitor),
}

static API: OnceLock<Option<Api>> = OnceLock::new();

fn api() -> Option<&'static Api> {
    API.get_or_init(|| {
        // SAFETY: dlopen/dlsym with NUL-terminated names; each symbol is cast to the signature
        // gtk-layer-shell documents for it. The library stays loaded for the app's lifetime.
        unsafe {
            let lib = ["libgtk-layer-shell.so.0", "libgtk-layer-shell.so"]
                .iter()
                .map(|name| CString::new(*name).unwrap())
                .map(|name| libc::dlopen(name.as_ptr(), libc::RTLD_NOW | libc::RTLD_GLOBAL))
                .find(|h| !h.is_null())?;
            let sym = |name: &str| -> Option<*mut c_void> {
                let name = CString::new(name).unwrap();
                let p = libc::dlsym(lib, name.as_ptr());
                (!p.is_null()).then_some(p)
            };
            let is_supported: unsafe extern "C" fn() -> c_int = std::mem::transmute(sym("gtk_layer_is_supported")?);
            if is_supported() == 0 {
                return None;
            }
            Some(Api {
                init_for_window: std::mem::transmute(sym("gtk_layer_init_for_window")?),
                set_layer: std::mem::transmute(sym("gtk_layer_set_layer")?),
                set_anchor: std::mem::transmute(sym("gtk_layer_set_anchor")?),
                set_margin: std::mem::transmute(sym("gtk_layer_set_margin")?),
                set_keyboard_mode: std::mem::transmute(sym("gtk_layer_set_keyboard_mode")?),
                set_namespace: std::mem::transmute(sym("gtk_layer_set_namespace")?),
                set_monitor: std::mem::transmute(sym("gtk_layer_set_monitor")?),
            })
        }
    })
    .as_ref()
}

pub fn available() -> bool {
    api().is_some()
}

/// Our layer windows (by label), with where each is on screen.
static PLACES: Mutex<Option<HashMap<String, Rect>>> = Mutex::new(None);

fn with_places<T>(f: impl FnOnce(&mut HashMap<String, Rect>) -> T) -> T {
    f(PLACES.lock().unwrap_or_else(|e| e.into_inner()).get_or_insert_with(HashMap::new))
}

/// A layer window has no Hyprland window address: a stand-in handle of its own (negative, so
/// never a real address), stable for its label.
pub fn handle(label: &str) -> isize {
    let hash = label.bytes().fold(1469598103934665603u64, |h, b| (h ^ b as u64).wrapping_mul(1099511628211));
    -((hash >> 2) as isize) - 1
}

pub fn is_layer(window: &WebviewWindow) -> bool {
    with_places(|p| p.contains_key(window.label()))
}

pub fn rect_of_handle(handle_: isize) -> Option<Rect> {
    with_places(|p| p.iter().find(|(label, _)| handle(label) == handle_).map(|(_, r)| *r))
}

pub fn rect(window: &WebviewWindow) -> Option<Rect> {
    with_places(|p| p.get(window.label()).copied())
}

/// Layer windows on screen (shown), and the ones Wayland has a surface for (mapped once).
/// A layer window is never unmapped: hidden, it moves off screen. Mapping and unmapping it at
/// each check left it, after a few, no longer drawn (only a hovered button showed now and then).
static SHOWN: Mutex<Vec<String>> = Mutex::new(Vec::new());
static MAPPED: Mutex<Vec<String>> = Mutex::new(Vec::new());
/// Where a hidden layer window waits, out of every screen.
const AWAY: i32 = -30_000;

pub fn is_shown(window: &WebviewWindow) -> bool {
    SHOWN.lock().unwrap_or_else(|e| e.into_inner()).iter().any(|l| l == window.label())
}

fn set_shown(window: &WebviewWindow, shown: bool) {
    let mut list = SHOWN.lock().unwrap_or_else(|e| e.into_inner());
    list.retain(|l| l != window.label());
    if shown {
        list.push(window.label().to_string());
    }
}

/// Shows a layer window, at `at` if given (else where it last was).
pub fn show(window: &WebviewWindow, at: Option<Rect>) -> Result<(), String> {
    match at {
        Some(at) => place(window, at),
        None => {
            if let Some(r) = rect(window) {
                move_to(window, r.left, r.top);
            }
        }
    }
    set_shown(window, true);
    let first = {
        let mut mapped = MAPPED.lock().unwrap_or_else(|e| e.into_inner());
        let first = !mapped.iter().any(|l| l == window.label());
        if first {
            mapped.push(window.label().to_string());
        }
        first
    };
    if first {
        window.show().map_err(|e| e.to_string())?;
    }
    Ok(())
}

/// Hides a layer window: off screen, still mapped.
pub fn hide(window: &WebviewWindow) {
    set_shown(window, false);
    let Some(api) = api() else { return };
    let target = window.clone();
    on_main(window, move || {
        let Ok(gtk_window) = target.gtk_window() else { return };
        let w = gtk_ptr(&gtk_window);
        // SAFETY: as in make_layer.
        unsafe {
            (api.set_margin)(w, EDGE_LEFT, AWAY);
            (api.set_margin)(w, EDGE_TOP, AWAY);
        }
    });
}

/// Runs `f` on GTK's thread (now, if this is it) and returns its result.
fn on_main<T: Send + 'static>(window: &WebviewWindow, f: impl FnOnce() -> T + Send + 'static) -> Option<T> {
    if gtk::is_initialized_main_thread() {
        return Some(f());
    }
    let (send, receive) = mpsc::channel();
    window.run_on_main_thread(move || {
        let _ = send.send(f());
    }).ok()?;
    receive.recv().ok()
}

fn gtk_ptr(window: &gtk::ApplicationWindow) -> Win {
    let w: &gtk::Window = window.upcast_ref();
    w.to_glib_none().0
}

/// Turns one of our windows into an overlay layer surface (before it's ever shown). The price
/// labels (`click_through`) also let every click through to the game.
pub fn make_layer(window: &WebviewWindow, click_through: bool) -> bool {
    let Some(api) = api() else { return false };
    let label = window.label().to_string();
    let target = window.clone();
    let done = on_main(window, move || {
        let Ok(gtk_window) = target.gtk_window() else { return false };
        // Layer shell has to be set up on a window not yet realized.
        gtk_window.hide();
        if gtk_window.is_realized() {
            gtk_window.unrealize();
        }
        let w = gtk_ptr(&gtk_window);
        let namespace = CString::new("lazypoe2").unwrap();
        // SAFETY: a live GtkWindow of this app, on GTK's thread; gtk-layer-shell's documented calls.
        unsafe {
            (api.init_for_window)(w);
            (api.set_layer)(w, LAYER_OVERLAY);
            (api.set_namespace)(w, namespace.as_ptr());
            (api.set_keyboard_mode)(w, KEYBOARD_NONE);
            (api.set_anchor)(w, EDGE_LEFT, 1);
            (api.set_anchor)(w, EDGE_TOP, 1);
        }
        if click_through {
            let empty = gtk::cairo::Region::create();
            gtk_window.input_shape_combine_region(Some(&empty));
        }
        true
    })
    .unwrap_or(false);
    if done {
        with_places(|p| p.insert(label, Rect { left: 0, top: 0, width: 0, height: 0 }));
    }
    done
}

/// Places a layer window: its monitor (the one with the point), its corner and its size.
pub fn place(window: &WebviewWindow, at: Rect) {
    let Some(api) = api() else { return };
    let (min_w, min_h) = (280, 120);
    let at = Rect { width: at.width.max(min_w), height: at.height.max(min_h), ..at };
    let before = with_places(|p| p.insert(window.label().to_string(), at));
    // The size is only set when it changes (setting it again and again stops WebKit painting).
    let resize = before.is_none_or(|b| (b.width, b.height) != (at.width, at.height));
    let target = window.clone();
    on_main(window, move || {
        let Ok(gtk_window) = target.gtk_window() else { return };
        let w = gtk_ptr(&gtk_window);
        let display = gtk::gdk::Display::default();
        let monitor = display.as_ref().and_then(|d| d.monitor_at_point(at.left, at.top));
        let origin = monitor.as_ref().map(|m| m.geometry()).map_or((0, 0), |g| (g.x(), g.y()));
        // SAFETY: as in make_layer; the monitor pointer is borrowed for the call.
        unsafe {
            if let Some(m) = &monitor {
                (api.set_monitor)(w, m.to_glib_none().0);
            }
            (api.set_margin)(w, EDGE_LEFT, at.left - origin.0);
            (api.set_margin)(w, EDGE_TOP, at.top - origin.1);
        }
        // A size request, not only a resize: on a layer surface already on screen, GTK takes a
        // resize as a hint and doesn't grow the window.
        if resize {
            gtk_window.set_size_request(at.width, at.height);
            gtk_window.resize(at.width, at.height);
        }
        gtk_window.queue_draw();
    });
}

/// Moves a layer window (dragged): only its margins change. Setting its size again at each step
/// left WebKit no longer painting the page (only what the cursor then hovered showed again).
pub fn move_to(window: &WebviewWindow, x: i32, y: i32) {
    let Some(api) = api() else { return };
    let Some(r) = rect(window) else { return };
    let at = Rect { left: x, top: y, ..r };
    with_places(|p| p.insert(window.label().to_string(), at));
    let target = window.clone();
    on_main(window, move || {
        let Ok(gtk_window) = target.gtk_window() else { return };
        let w = gtk_ptr(&gtk_window);
        let display = gtk::gdk::Display::default();
        let monitor = display.as_ref().and_then(|d| d.monitor_at_point(at.left, at.top));
        let origin = monitor.as_ref().map(|m| m.geometry()).map_or((0, 0), |g| (g.x(), g.y()));
        // SAFETY: as in make_layer.
        unsafe {
            (api.set_margin)(w, EDGE_LEFT, at.left - origin.0);
            (api.set_margin)(w, EDGE_TOP, at.top - origin.1);
        }
        gtk_window.queue_draw();
    });
}

/// The overlay takes the keyboard (a box to type in) or never does.
pub fn set_keyboard(window: &WebviewWindow, on: bool) {
    let Some(api) = api() else { return };
    let target = window.clone();
    on_main(window, move || {
        let Ok(gtk_window) = target.gtk_window() else { return };
        // SAFETY: as in make_layer.
        unsafe { (api.set_keyboard_mode)(gtk_ptr(&gtk_window), if on { KEYBOARD_ON_DEMAND } else { KEYBOARD_NONE }) };
        if on {
            gtk_window.present();
        }
    });
}
