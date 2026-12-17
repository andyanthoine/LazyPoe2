//! Configurable shortcuts: keyboard keys (RegisterHotKey, via the global-shortcut
//! plugin) and mouse buttons (low-level mouse hook). The crafting shortcuts are only
//! active while the game (or the overlay) is in front, and keep their key from other apps
//! then: one press makes one action in the game (the item copy), never two.
//! "Open the LazyPoe2 window" acts nowhere in the game, so its key is only watched, never
//! reserved: it still reaches the game and other apps (Exiled Exchange's F5, a browser…).

use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

use tauri::{AppHandle, Manager};
use tauri_plugin_global_shortcut::{GlobalShortcutExt, Shortcut};
use windows::Win32::Foundation::{LPARAM, LRESULT, WPARAM};
use windows::Win32::UI::Input::KeyboardAndMouse::{VK_CONTROL, VK_MENU, VK_SHIFT};
use windows::Win32::UI::WindowsAndMessaging::{
    CallNextHookEx, GetMessageW, KBDLLHOOKSTRUCT, LLKHF_INJECTED, LLMHF_INJECTED, MSG, MSLLHOOKSTRUCT, SetWindowsHookExW,
    WH_KEYBOARD_LL, WH_MOUSE_LL, WM_KEYUP, WM_SYSKEYUP, WM_LBUTTONDOWN,
    WM_LBUTTONUP, WM_MBUTTONDOWN, WM_MBUTTONUP, WM_RBUTTONDOWN, WM_RBUTTONUP, WM_XBUTTONDOWN, WM_XBUTTONUP,
};

use crate::{debug, overlay};
use crate::settings::{self, Binding};
use crate::win::{is_game_focused, is_key_down};

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Action {
    ModCheck,
    /// Mod check whose overlay stays open when the mouse moves away.
    ModCheckSticky,
    CloseOverlay,
    ShowWindow,
    /// Mod check that shows the price check in the overlay.
    TradeSearch,
    /// Mod check that opens the item's search on the trade site, in the browser.
    TradeSite,
    /// Chat command /hideout (opt-in, against GGG's one-action rule: see chat_command.rs).
    Hideout,
    /// Reads the modifiers on screen (OCR); sends nothing to the game.
    ScreenRead,
    /// Mod check that opens the comparison with the user's saved gear.
    Compare,
}

/// Keyboard shortcuts currently registered, with their action.
#[derive(Default)]
pub struct Registered(Mutex<Vec<(Shortcut, Action)>>);

fn to_shortcut(binding: &Binding) -> Option<Shortcut> {
    if binding.is_mouse() || !binding.is_set() {
        return None;
    }
    let mut text = String::new();
    for modifier in ["Ctrl", "Alt", "Shift"] {
        if binding.has(modifier) {
            text.push_str(&modifier.to_uppercase());
            text.push('+');
        }
    }
    text.push_str(&binding.code.to_uppercase());
    text.parse().ok()
}

/// Bindings that should be active right now, with their action.
fn active_bindings(app: &AppHandle) -> Vec<(Binding, Action)> {
    let current = settings::current(app);
    let in_game = is_game_focused() || overlay::is_focused(app);
    let mut active = Vec::new();
    // The main keys, then the alternate ones: both do the same.
    for shortcuts in [current.shortcuts, current.alt_shortcuts] {
        if in_game {
            active.push((shortcuts.mod_check, Action::ModCheck));
            active.push((shortcuts.mod_check_sticky, Action::ModCheckSticky));
            active.push((shortcuts.trade_search, Action::TradeSearch));
            active.push((shortcuts.trade_site, Action::TradeSite));
            active.push((shortcuts.compare, Action::Compare));
            if current.screen_read {
                active.push((shortcuts.screen_read, Action::ScreenRead));
            }
        }
        // Chat commands: only when turned on, and only to the game itself (the chat is there).
        if current.chat_commands && is_game_focused() {
            active.push((shortcuts.hideout, Action::Hideout));
        }
        if in_game && overlay::is_visible(app) {
            active.push((shortcuts.close_overlay, Action::CloseOverlay));
        }
        // Works anywhere, not only in the game. A key is watched by `watch_show_window_key`
        // (never reserved); a mouse button goes through the mouse hook.
        if shortcuts.show_window.is_set() && shortcuts.show_window.is_mouse() {
            active.push((shortcuts.show_window, Action::ShowWindow));
        }
    }
    active.retain(|(binding, _)| binding.is_set());
    active
}

pub fn run_action(app: &AppHandle, action: Action) {
    match action {
        Action::ModCheck => crate::on_mod_check(app, false, crate::Trade::No),
        Action::ModCheckSticky => crate::on_mod_check(app, true, crate::Trade::No),
        Action::TradeSearch => crate::on_mod_check(app, true, crate::Trade::Panel),
        Action::TradeSite => crate::on_mod_check(app, false, crate::Trade::Site),
        Action::Compare => crate::on_mod_check(app, true, crate::Trade::Compare),
        Action::ScreenRead => crate::on_screen_read(app),
        Action::Hideout => {
            debug::line("[chat] /hideout pressed");
            std::thread::spawn(|| {
                if let Err(e) = crate::chat_command::send("/hideout") {
                    debug::line(format!("[chat] /hideout failed: {e}"));
                }
            });
        }
        Action::CloseOverlay => overlay::hide(app),
        Action::ShowWindow => crate::tray::show_main_window(app),
    }
}

/// Called by the global-shortcut plugin when a registered key is pressed.
pub fn on_shortcut(app: &AppHandle, shortcut: &Shortcut) {
    let action = app
        .state::<Registered>()
        .0
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .iter()
        .find(|(s, _)| s == shortcut)
        .map(|(_, a)| *a);
    debug::line(format!("[keys] shortcut received: {shortcut} -> {action:?}"));
    if let Some(action) = action {
        run_action(app, action);
    }
}

/// Minimum delay before retrying a shortcut registration that failed (e.g. held by another app).
const RETRY_INTERVAL: Duration = Duration::from_secs(2);

struct SyncDiff<K, A> {
    changed: bool,
    freed: Vec<(K, A)>,
    reserved: Vec<(K, A)>,
    /// First-time failures for a (key, action) pair; retries stay silent to avoid log spam.
    new_failures: Vec<(K, A, String)>,
}

/// Tracks actually-registered shortcuts and failed attempts so failed registrations are never
/// recorded as active, valid keys are not churned, and retries happen at a bounded rate.
struct ShortcutSync<K, A> {
    active: Vec<(K, A)>,
    failed: Vec<(K, A, Instant)>,
}

impl<K: Copy + PartialEq, A: Copy + PartialEq> ShortcutSync<K, A> {
    fn new() -> Self {
        Self { active: Vec::new(), failed: Vec::new() }
    }

    fn sync<R, U>(&mut self, desired: &[(K, A)], now: Instant, mut register: R, mut unregister: U) -> SyncDiff<K, A>
    where
        R: FnMut(K) -> Result<(), String>,
        U: FnMut(K),
    {
        let mut diff = SyncDiff { changed: false, freed: Vec::new(), reserved: Vec::new(), new_failures: Vec::new() };

        // 1. Unregister shortcuts no longer desired; keep already-valid registrations untouched.
        let mut kept = Vec::with_capacity(self.active.len());
        for &(key, action) in &self.active {
            if let Some(&(_, next_action)) = desired.iter().find(|(dk, _)| *dk == key) {
                if next_action != action {
                    diff.changed = true;
                }
                kept.push((key, next_action));
            } else {
                unregister(key);
                diff.freed.push((key, action));
                diff.changed = true;
            }
        }
        self.active = kept;

        // 2. Forget failure records for shortcuts no longer desired with the same action.
        self.failed.retain(|(fk, fa, _)| desired.iter().any(|(dk, da)| dk == fk && da == fa));

        // 3. Register missing desired shortcuts, respecting the retry interval for prior failures.
        for &(key, action) in desired {
            if self.active.iter().any(|(ak, _)| *ak == key) {
                continue;
            }
            let prev_failure = self.failed.iter().position(|(fk, fa, _)| *fk == key && *fa == action);
            if let Some(idx) = prev_failure
                && now.saturating_duration_since(self.failed[idx].2) < RETRY_INTERVAL
            {
                continue;
            }
            match register(key) {
                Ok(()) => {
                    self.active.push((key, action));
                    if let Some(idx) = prev_failure {
                        self.failed.swap_remove(idx);
                    }
                    diff.reserved.push((key, action));
                    diff.changed = true;
                }
                Err(e) => {
                    if let Some(idx) = prev_failure {
                        self.failed[idx].2 = now;
                    } else {
                        self.failed.push((key, action, now));
                        diff.new_failures.push((key, action, e));
                    }
                }
            }
        }

        diff
    }
}

/// Keeps the registered keyboard shortcuts in sync with focus and settings.
pub fn sync_keyboard_shortcuts(app: AppHandle) {
    let mut last_front = String::new();
    let mut sync = ShortcutSync::<Shortcut, Action>::new();
    loop {
        if debug::on() {
            let front = front_window(&app);
            if front != last_front {
                debug::line(format!("[focus] in front: {front}"));
                last_front = front;
            }
        } else {
            last_front.clear();
        }
        let mut desired: Vec<(Shortcut, Action)> = Vec::new();
        for (binding, action) in active_bindings(&app) {
            if let Some(s) = to_shortcut(&binding)
                && !desired.iter().any(|(d, _)| *d == s)
            {
                desired.push((s, action));
            }
        }
        let shortcuts = app.global_shortcut();
        // Run plugin register/unregister calls outside the Registered lock so on_shortcut cannot contend or deadlock.
        let diff = sync.sync(
            &desired,
            Instant::now(),
            |s| shortcuts.register(s).map_err(|e| e.to_string()),
            |s| {
                let _ = shortcuts.unregister(s);
            },
        );
        if diff.changed {
            *app.state::<Registered>().0.lock().unwrap_or_else(|e| e.into_inner()) = sync.active.clone();
        }
        for (shortcut, action) in diff.freed {
            debug::line(format!("[keys] freed {shortcut} ({action:?}): other apps get this key again"));
        }
        for (shortcut, action) in diff.reserved {
            debug::line(format!(
                "[keys] reserved {shortcut} ({action:?}): other apps don't get this key while it is reserved ({})",
                reserve_reason(&app, action)
            ));
        }
        for (shortcut, action, err) in diff.new_failures {
            crate::log::line(format!("[hotkeys] cannot register {action:?}: {err}"));
            debug::line(format!("[keys] CANNOT reserve {shortcut} ({action:?}): {err} (another app may hold this key)"));
        }
        std::thread::sleep(Duration::from_millis(100));
    }
}

// ---- Mouse buttons -------------------------------------------------------

static HOOK_APP: OnceLock<AppHandle> = OnceLock::new();
/// Button-up message to swallow after a swallowed button-down (0 = none).
static SWALLOW_UP: AtomicU32 = AtomicU32::new(0);

/// True while a mouse button bound to a shortcut is held. Windows doesn't see a swallowed
/// button as down, so the hook keeps track of it.
pub fn action_button_held() -> bool {
    SWALLOW_UP.load(Ordering::SeqCst) != 0
}

fn modifiers_match(binding: &Binding) -> bool {
    binding.has("Ctrl") == is_key_down(VK_CONTROL)
        && binding.has("Alt") == is_key_down(VK_MENU)
        && binding.has("Shift") == is_key_down(VK_SHIFT)
}

unsafe extern "system" fn mouse_proc(code: i32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    if code >= 0
        && let Some(app) = HOOK_APP.get()
    {
        // SAFETY: for WH_MOUSE_LL, lparam points to an MSLLHOOKSTRUCT.
        let info = unsafe { &*(lparam.0 as *const MSLLHOOKSTRUCT) };
        let msg = wparam.0 as u32;
        let x_button = || if (info.mouseData >> 16) & 0xFFFF == 1 { "MouseBack" } else { "MouseForward" };
        let (button, up_msg) = match msg {
            WM_LBUTTONDOWN => (Some("MouseLeft"), WM_LBUTTONUP),
            WM_RBUTTONDOWN => (Some("MouseRight"), WM_RBUTTONUP),
            WM_MBUTTONDOWN => (Some("MouseMiddle"), WM_MBUTTONUP),
            WM_XBUTTONDOWN => (Some(x_button()), WM_XBUTTONUP),
            _ => (None, 0),
        };
        let injected = info.flags & LLMHF_INJECTED != 0;
        if !injected {
            if let Some(button) = button {
                let action = active_bindings(app)
                    .into_iter()
                    .find(|(b, _)| b.code == button && modifiers_match(b))
                    .map(|(_, a)| a);
                if let Some(action) = action {
                    debug::line(format!("[keys] mouse button {button} -> {action:?} (the click is kept from other apps)"));
                    SWALLOW_UP.store(up_msg, Ordering::SeqCst);
                    let app = app.clone();
                    std::thread::spawn(move || run_action(&app, action));
                    return LRESULT(1);
                }
            } else if msg != 0 && SWALLOW_UP.load(Ordering::SeqCst) == msg {
                SWALLOW_UP.store(0, Ordering::SeqCst);
                return LRESULT(1);
            }
        }
    }
    // SAFETY: forwarding the hook call unchanged.
    unsafe { CallNextHookEx(None, code, wparam, lparam) }
}

/// "Open the LazyPoe2 window" on a keyboard key: the key state is read every few milliseconds,
/// like any app checking whether a key is held, so the key keeps working everywhere else.
/// One press opens the window once (holding the key doesn't repeat it).
pub fn watch_show_window_key(app: AppHandle) {
    let mut bindings: Vec<Binding> = Vec::new();
    let mut refreshed = std::time::Instant::now() - Duration::from_secs(1);
    let mut was_down = false;
    loop {
        std::thread::sleep(Duration::from_millis(20));
        // The settings are read twice a second, not at each poll.
        if refreshed.elapsed() >= Duration::from_millis(500) {
            let current = settings::current(&app);
            bindings = [current.shortcuts.show_window, current.alt_shortcuts.show_window]
                .into_iter()
                .filter(|b| b.is_set() && !b.is_mouse())
                .collect();
            refreshed = std::time::Instant::now();
        }
        // Down: one of the keys (main or alternate) with its modifiers.
        let pressed = bindings.iter().find(|b| {
            is_key_down(windows::Win32::UI::Input::KeyboardAndMouse::VIRTUAL_KEY(b.vk as u16)) && modifiers_match(b)
        });
        let down = pressed.is_some();
        if let Some(b) = pressed.filter(|_| !was_down) {
            debug::line(format!("[keys] {} seen: opening the LazyPoe2 window (the key still reaches other apps)", b.label));
            let app = app.clone();
            std::thread::spawn(move || run_action(&app, Action::ShowWindow));
        }
        was_down = down;
    }
}

/// Why a shortcut is reserved now (for the problem recording).
fn reserve_reason(app: &AppHandle, action: Action) -> &'static str {
    match action {
        Action::ShowWindow => "a mouse button, always",
        Action::CloseOverlay => "the overlay is shown and the game is in front",
        Action::Hideout => "chat commands are turned on and the game is in front",
        _ if overlay::is_focused(app) => "the overlay is in front",
        _ => "the game is in front",
    }
}

/// Which kind of window is in front: never its title (it could be anything personal).
fn front_window(app: &AppHandle) -> String {
    let fg = crate::win::foreground();
    if crate::win::find_game_window().is_some_and(|g| g.0 as isize == fg) {
        let size = crate::win::game_client_rect().map(|r| format!(", client area {}x{}", r.width, r.height)).unwrap_or_default();
        return format!("the game{size}");
    }
    if overlay::is_focused(app) {
        return "the LazyPoe2 overlay".into();
    }
    if let Some(main) = app.get_webview_window("main")
        && main.hwnd().is_ok_and(|h| h.0 as isize == fg)
    {
        return "the LazyPoe2 window".into();
    }
    let game = if crate::win::find_game_window().is_some() { "running" } else { "not found" };
    format!("another window (game window {game})")
}

/// Writes the shortcuts reserved right now, and the mouse bindings, to the problem recording.
pub fn log_registered(app: &AppHandle) {
    let registered = app.state::<Registered>().0.lock().unwrap_or_else(|e| e.into_inner()).clone();
    let list = registered.iter().map(|(s, a)| format!("{s} ({a:?})")).collect::<Vec<_>>().join(", ");
    debug::line(format!("[keys] reserved now: {}", if list.is_empty() { "none".into() } else { list }));
}

/// Keys LazyPoe2 released for the item copy (Alt, the shortcut's key) while the user still held
/// them: Windows then thinks them up, so they count as held until the keyboard really releases
/// them. Only kept while the keyboard hook runs (it sees that release).
static RELEASED_BY_COPY: [AtomicBool; 256] = [const { AtomicBool::new(false) }; 256];
static KEYBOARD_HOOK: AtomicBool = AtomicBool::new(false);

/// Ctrl, Alt, Shift: the keyboard says which side (0xA0–0xA5), the bindings say neither.
fn either_side(vk: u32) -> u32 {
    match vk {
        0xA0 | 0xA1 => 0x10,
        0xA2 | 0xA3 => 0x11,
        0xA4 | 0xA5 => 0x12,
        _ => vk,
    }
}

unsafe extern "system" fn keyboard_proc(code: i32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    if code >= 0 && matches!(wparam.0 as u32, WM_KEYUP | WM_SYSKEYUP) {
        // SAFETY: for WH_KEYBOARD_LL, lparam points to a KBDLLHOOKSTRUCT.
        let info = unsafe { &*(lparam.0 as *const KBDLLHOOKSTRUCT) };
        if info.flags.0 & LLKHF_INJECTED.0 == 0 {
            RELEASED_BY_COPY[(either_side(info.vkCode) & 0xFF) as usize].store(false, Ordering::SeqCst);
        }
    }
    // SAFETY: passes the event on unchanged (only watched, never kept from other apps).
    unsafe { CallNextHookEx(None, code, wparam, lparam) }
}

/// A new copy: forget the keys released by the last one.
pub fn forget_released_keys() {
    RELEASED_BY_COPY.iter().for_each(|k| k.store(false, Ordering::SeqCst));
}

/// The item copy released this key while the user held it.
pub fn released_by_copy(vk: u16) {
    if KEYBOARD_HOOK.load(Ordering::SeqCst) {
        RELEASED_BY_COPY[(vk & 0xFF) as usize].store(true, Ordering::SeqCst);
    }
}

/// Whether the user holds this key down (Ctrl, Alt, Shift: either side), released by the copy or not.
pub fn key_held(vk: u16) -> bool {
    is_key_down(windows::Win32::UI::Input::KeyboardAndMouse::VIRTUAL_KEY(vk))
        || RELEASED_BY_COPY[(vk & 0xFF) as usize].load(Ordering::SeqCst)
}

/// Installs the low-level mouse and keyboard hooks on their own thread (they need a message loop).
pub fn start_mouse_hook(app: AppHandle) {
    let _ = HOOK_APP.set(app);
    std::thread::spawn(|| {
        // SAFETY: installs global low-level hooks; the message loop below keeps them alive.
        unsafe {
            match SetWindowsHookExW(WH_KEYBOARD_LL, Some(keyboard_proc), None, 0) {
                Ok(_) => KEYBOARD_HOOK.store(true, Ordering::SeqCst),
                Err(e) => crate::log::line(format!("[hotkeys] keyboard hook failed: {e}")),
            }
            if let Err(e) = SetWindowsHookExW(WH_MOUSE_LL, Some(mouse_proc), None, 0) {
                crate::log::line(format!("[hotkeys] mouse hook failed: {e}"));
                return;
            }
            let mut msg = MSG::default();
            while GetMessageW(&mut msg, None, 0, 0).as_bool() {}
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn failed_registration_is_not_recorded_and_retries_at_bounded_rate_without_log_spam() {
        let mut sync = ShortcutSync::<u32, Action>::new();
        let t0 = Instant::now();
        let desired = [(1, Action::ModCheck), (2, Action::TradeSearch)];

        // Key 2 fails initially; only key 1 becomes active.
        let mut attempts = Vec::new();
        let diff = sync.sync(
            &desired,
            t0,
            |k| {
                attempts.push(k);
                if k == 2 { Err("in use".into()) } else { Ok(()) }
            },
            |_| panic!("nothing to unregister"),
        );
        assert_eq!(sync.active, [(1, Action::ModCheck)]);
        assert_eq!(attempts, [1, 2]);
        assert_eq!(diff.new_failures.len(), 1);
        assert_eq!(diff.new_failures[0].0, 2);

        // Before RETRY_INTERVAL: key 1 is not re-registered, key 2 is not retried.
        attempts.clear();
        let diff = sync.sync(
            &desired,
            t0 + Duration::from_millis(500),
            |k| {
                attempts.push(k);
                Ok(())
            },
            |_| panic!("nothing to unregister"),
        );
        assert!(attempts.is_empty());
        assert!(!diff.changed);
        assert!(diff.new_failures.is_empty());

        // After RETRY_INTERVAL: key 2 is retried, still fails -> silent (no new_failures spam).
        attempts.clear();
        let diff = sync.sync(
            &desired,
            t0 + RETRY_INTERVAL,
            |k| {
                attempts.push(k);
                Err("still in use".into())
            },
            |_| panic!("nothing to unregister"),
        );
        assert_eq!(attempts, [2]);
        assert!(diff.new_failures.is_empty());
        assert_eq!(sync.active, [(1, Action::ModCheck)]);

        // After another RETRY_INTERVAL: key 2 now succeeds and joins active; key 1 was never re-registered.
        attempts.clear();
        let diff = sync.sync(
            &desired,
            t0 + RETRY_INTERVAL * 2,
            |k| {
                attempts.push(k);
                Ok(())
            },
            |_| panic!("nothing to unregister"),
        );
        assert_eq!(attempts, [2]);
        assert!(diff.changed);
        assert_eq!(sync.active, [(1, Action::ModCheck), (2, Action::TradeSearch)]);
    }

    #[test]
    fn adding_or_removing_one_shortcut_does_not_churn_valid_keys() {
        let mut sync = ShortcutSync::<u32, Action>::new();
        let t0 = Instant::now();
        let mut registered_calls = Vec::new();
        let mut unregistered_calls = Vec::new();

        sync.sync(
            &[(1, Action::ModCheck)],
            t0,
            |k| {
                registered_calls.push(k);
                Ok(())
            },
            |k| unregistered_calls.push(k),
        );
        assert_eq!(registered_calls, [1]);
        assert!(unregistered_calls.is_empty());

        // Adding CloseOverlay keeps ModCheck registered without touching it.
        registered_calls.clear();
        sync.sync(
            &[(1, Action::ModCheck), (2, Action::CloseOverlay)],
            t0 + Duration::from_millis(100),
            |k| {
                registered_calls.push(k);
                Ok(())
            },
            |k| unregistered_calls.push(k),
        );
        assert_eq!(registered_calls, [2]);
        assert!(unregistered_calls.is_empty());

        // Removing CloseOverlay unregisters only key 2.
        registered_calls.clear();
        sync.sync(
            &[(1, Action::ModCheck)],
            t0 + Duration::from_millis(200),
            |k| {
                registered_calls.push(k);
                Ok(())
            },
            |k| unregistered_calls.push(k),
        );
        assert!(registered_calls.is_empty());
        assert_eq!(unregistered_calls, [2]);
        assert_eq!(sync.active, [(1, Action::ModCheck)]);
    }
}
