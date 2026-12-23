//! Configurable shortcuts: keyboard keys (RegisterHotKey, via the global-shortcut
//! plugin) and mouse buttons (low-level mouse hook). The crafting shortcuts are only
//! active while the game (or the overlay) is in front, and keep their key from other apps
//! then: one press makes one action in the game (the item copy), never two.
//! "Open the LazyPoe2 window" acts nowhere in the game, so its key is only watched, never
//! reserved: it still reaches the game and other apps (Exiled Exchange's F5, a browser…).

use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

use tauri::{AppHandle, Emitter, Listener, Manager};
use tauri_plugin_global_shortcut::{GlobalShortcutExt, Shortcut};
use windows::Win32::Foundation::{LPARAM, LRESULT, WPARAM};
use windows::Win32::UI::Input::KeyboardAndMouse::{VK_CONTROL, VK_MENU, VK_SHIFT};
use windows::Win32::UI::WindowsAndMessaging::{
    CallNextHookEx, GetMessageW, KBDLLHOOKSTRUCT, LLKHF_INJECTED, LLMHF_INJECTED, MSG, MSLLHOOKSTRUCT, SetWindowsHookExW,
    UnhookWindowsHookEx, WH_KEYBOARD_LL, WH_MOUSE_LL, WM_KEYDOWN, WM_KEYUP, WM_SYSKEYDOWN, WM_SYSKEYUP, WM_LBUTTONDOWN,
    WM_LBUTTONUP, WM_MBUTTONDOWN, WM_MBUTTONUP, WM_RBUTTONDOWN, WM_RBUTTONUP, WM_XBUTTONDOWN, WM_XBUTTONUP,
    WM_MOUSEHWHEEL, WM_MOUSEWHEEL,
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
    Notepad,
    /// Mod check that opens Advanced Crafting in the overlay (a simulation: nothing is crafted).
    AdvancedCrafting,
    /// Mod check that opens Advanced Trading in the overlay, with or without an item.
    AdvancedTrading,
    /// Mod check that shows the price check in the overlay.
    TradeSearch,
    /// Mod check that opens the item's search on the trade site, in the browser.
    TradeSite,
    /// Chat command /hideout (opt-in: see chat_command.rs).
    Hideout,
    /// Reads the modifiers on screen (OCR); sends nothing to the game.
    ScreenRead,
    /// Mod check that opens the comparison with the user's saved gear.
    Compare,
}

/// Keyboard shortcuts currently registered, with their action.
#[derive(Default)]
pub struct Registered(Mutex<Vec<(Shortcut, Action)>>);

/// None: a mouse button, or a key the plugin doesn't know (the ! of an AZERTY keyboard, the < of
/// European ones…), handled by the keyboard hook.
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

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Scope {
    InGame,
    GameOnly,
    InGameOverlayVisible,
    Anywhere,
}

#[derive(Clone, Copy, Debug)]
struct Modifiers {
    ctrl: bool,
    alt: bool,
    shift: bool,
}

#[derive(Clone, Copy, Debug)]
struct Focus {
    game: bool,
    overlay: bool,
    overlay_visible: bool,
}

impl Scope {
    fn is_active(self, focus: Focus) -> bool {
        match self {
            Self::InGame => focus.game || focus.overlay,
            Self::GameOnly => focus.game,
            Self::InGameOverlayVisible => (focus.game || focus.overlay) && focus.overlay_visible,
            Self::Anywhere => true,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
struct ConfiguredBinding {
    binding: Binding,
    action: Action,
    scope: Scope,
    shortcut: Option<Shortcut>,
}

/// Cached shortcut bindings read by low-level input hooks without cloning `Settings` or taking
/// `SettingsState`'s lock on every keystroke/click.
static CACHED_BINDINGS: Mutex<Option<Arc<Vec<ConfiguredBinding>>>> = Mutex::new(None);

fn configured_bindings(current: &settings::Settings) -> Vec<ConfiguredBinding> {
    let mut entries = Vec::new();
    let mut push = |binding: &Binding, action: Action, scope: Scope| {
        if binding.is_set() {
            entries.push(ConfiguredBinding {
                shortcut: to_shortcut(binding),
                binding: binding.clone(),
                action,
                scope,
            });
        }
    };
    // The main keys, then the alternate ones: both do the same.
    for shortcuts in [&current.shortcuts, &current.alt_shortcuts] {
        push(&shortcuts.mod_check, Action::ModCheck, Scope::InGame);
        push(&shortcuts.mod_check_sticky, Action::ModCheckSticky, Scope::InGame);
        push(&shortcuts.trade_search, Action::TradeSearch, Scope::InGame);
        push(&shortcuts.trade_site, Action::TradeSite, Scope::InGame);
        push(&shortcuts.compare, Action::Compare, Scope::InGame);
        push(&shortcuts.advanced_crafting, Action::AdvancedCrafting, Scope::InGame);
        push(&shortcuts.advanced_trading, Action::AdvancedTrading, Scope::InGame);
        if current.screen_read {
            push(&shortcuts.screen_read, Action::ScreenRead, Scope::InGame);
        }
        // Chat commands: only when turned on, and only to the game itself (the chat is there).
        if current.chat_commands {
            push(&shortcuts.hideout, Action::Hideout, Scope::GameOnly);
        }
        push(&shortcuts.close_overlay, Action::CloseOverlay, Scope::InGameOverlayVisible);
        // Works anywhere, not only in the game. A key is watched by `watch_show_window_key`
        // (never reserved); a mouse button goes through the mouse hook.
        push(&shortcuts.notepad, Action::Notepad, Scope::Anywhere);
        if shortcuts.show_window.is_mouse() {
            push(&shortcuts.show_window, Action::ShowWindow, Scope::Anywhere);
        }
    }
    entries
}

fn update_cached_bindings(current: &settings::Settings) -> Arc<Vec<ConfiguredBinding>> {
    let next = configured_bindings(current);
    let mut cache = CACHED_BINDINGS.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(existing) = cache.as_ref()
        && **existing == next
    {
        return Arc::clone(existing);
    }
    let arc = Arc::new(next);
    *cache = Some(Arc::clone(&arc));
    arc
}

fn refresh_cached_bindings(app: &AppHandle) -> Arc<Vec<ConfiguredBinding>> {
    let current = settings::current(app);
    update_cached_bindings(&current)
}

fn cached_bindings() -> Option<Arc<Vec<ConfiguredBinding>>> {
    CACHED_BINDINGS.lock().unwrap_or_else(|e| e.into_inner()).clone()
}

fn modifiers_state() -> Modifiers {
    Modifiers {
        ctrl: is_key_down(VK_CONTROL),
        alt: is_key_down(VK_MENU),
        shift: is_key_down(VK_SHIFT),
    }
}

fn focus_state(app: &AppHandle) -> Focus {
    Focus {
        game: is_game_focused(),
        overlay: overlay::is_focused(app),
        overlay_visible: overlay::is_visible(app),
    }
}

struct LazyFocus<F> {
    load: Option<F>,
    value: Option<Focus>,
}

impl<F: FnOnce() -> Focus> LazyFocus<F> {
    fn new(load: F) -> Self {
        Self { load: Some(load), value: None }
    }

    fn get(&mut self) -> Focus {
        if let Some(value) = self.value {
            return value;
        }
        let load = self.load.take().expect("focus loaded at most once");
        let value = load();
        self.value = Some(value);
        value
    }
}

fn match_mouse_binding(
    bindings: &[ConfiguredBinding],
    button: &str,
    mods: Modifiers,
    focus: impl FnOnce() -> Focus,
) -> Option<Action> {
    let mut lazy = LazyFocus::new(focus);
    for entry in bindings {
        if entry.binding.code == button
            && matches_modifiers(&entry.binding, mods.ctrl, mods.alt, mods.shift)
            && (entry.scope == Scope::Anywhere || entry.scope.is_active(lazy.get()))
        {
            return Some(entry.action);
        }
    }
    None
}

fn match_key_bindings(
    bindings: &[ConfiguredBinding],
    vk: u32,
    mods: Modifiers,
    focus: impl FnOnce() -> Focus,
) -> Vec<(Option<Shortcut>, Action)> {
    let mut lazy = LazyFocus::new(focus);
    let mut pressed = Vec::new();
    for entry in bindings {
        if entry.binding.vk == vk
            && !entry.binding.is_mouse()
            && matches_modifiers(&entry.binding, mods.ctrl, mods.alt, mods.shift)
            && (entry.scope == Scope::Anywhere || entry.scope.is_active(lazy.get()))
        {
            pressed.push((entry.shortcut, entry.action));
        }
    }
    pressed
}

fn desired_shortcuts(bindings: &[ConfiguredBinding], focus: Focus) -> Vec<(Shortcut, Action)> {
    let mut desired: Vec<(Shortcut, Action)> = Vec::new();
    for entry in bindings {
        if entry.scope.is_active(focus)
            && let Some(s) = entry.shortcut
            && !desired.iter().any(|(d, _)| *d == s)
        {
            desired.push((s, entry.action));
        }
    }
    desired
}

pub fn run_action(app: &AppHandle, action: Action) {
    match action {
        Action::ModCheck => crate::on_mod_check(app, false, crate::Trade::No),
        Action::ModCheckSticky => crate::on_mod_check(app, true, crate::Trade::No),
        Action::TradeSearch => crate::on_mod_check(app, true, crate::Trade::Panel),
        Action::TradeSite => crate::on_mod_check(app, false, crate::Trade::Site),
        Action::Compare => crate::on_mod_check(app, true, crate::Trade::Compare),
        Action::AdvancedCrafting => crate::on_mod_check(app, true, crate::Trade::Craft),
        Action::AdvancedTrading => crate::on_mod_check(app, true, crate::Trade::Advanced),
        Action::ScreenRead => crate::on_screen_read(app),
        Action::Hideout => {
            debug::line("[chat] /hideout pressed");
            std::thread::spawn(|| {
                if let Err(e) = crate::chat_command::send("/hideout") {
                    debug::line(format!("[chat] /hideout failed: {e}"));
                }
            });
        }
        Action::CloseOverlay => overlay::hide(app, "its close shortcut"),
        Action::Notepad => {
            crate::tray::show_main_window(app);
            let _ = app.emit_to("main", "open-notepad", ());
        }
        Action::ShowWindow => crate::tray::show_main_window(app),
    }
}

/// Called by the global-shortcut plugin when a registered key is pressed.
pub fn on_shortcut(app: &AppHandle, shortcut: &Shortcut) {
    let action = app.state::<Registered>().0.lock().unwrap().iter().find(|(s, _)| s == shortcut).map(|(_, a)| *a);
    debug::line(format!("[keys] shortcut received: {shortcut} -> {action:?}"));
    if let Some(action) = action {
        run_action(app, action);
    }
}

/// Keeps the registered keyboard shortcuts in sync with focus and settings.
pub fn sync_keyboard_shortcuts(app: AppHandle) {
    let mut last_front = String::new();
    let mut attempts = Attempts::default();
    let mut outside_was_focused = false;
    loop {
        overlay::dismiss_without_game(&app);
        crate::game_exit::tick(&app, crate::win::find_game_window().is_some());
        let outside_focused = !crate::win::foreground_is_ours();
        if outside_focused && !outside_was_focused {
            let _ = app.emit_to("main", "outside-focused", ());
        }
        outside_was_focused = outside_focused;
        if debug::on() {
            let front = front_window(&app);
            if front != last_front {
                debug::line(format!("[focus] in front: {front}"));
                last_front = front;
            }
        } else {
            last_front.clear();
        }
        let bindings = refresh_cached_bindings(&app);
        let desired = desired_shortcuts(&bindings, focus_state(&app));
        let state = app.state::<Registered>();
        if attempts.due(&desired, &state.0, Instant::now()) {
            let shortcuts = app.global_shortcut();
            reconcile(
                &state.0,
                &desired,
                |shortcut, action| {
                    let freed = shortcuts.unregister(shortcut).is_ok();
                    if freed {
                        debug::line(format!("[keys] freed {shortcut} ({action:?}): other apps get this key again"));
                    }
                    freed
                },
                |shortcut, action| match shortcuts.register(shortcut) {
                    Ok(()) => {
                        attempts.succeeded(shortcut);
                        debug::line(format!(
                            "[keys] reserved {shortcut} ({action:?}): other apps don't get this key while it is reserved ({})",
                            reserve_reason(&app, action)
                        ));
                        true
                    }
                    Err(e) => {
                        if attempts.first_failure(shortcut, e.to_string()) {
                            crate::log::line(format!("[hotkeys] cannot register {action:?}: {e}"));
                            debug::line(format!("[keys] CANNOT reserve {shortcut} ({action:?}): {e} (another app may hold this key)"));
                        }
                        false
                    }
                },
            );
        }
        std::thread::sleep(Duration::from_millis(100));
    }
}

// ---- Mouse buttons -------------------------------------------------------

static HOOK_APP: OnceLock<AppHandle> = OnceLock::new();
/// One pending physical release bit per captured mouse button.
static SWALLOW_UP: AtomicU32 = AtomicU32::new(0);

/// True while a mouse button bound to a shortcut is held. Windows doesn't see a swallowed
/// button as down, so the hook keeps track of it.
pub fn action_button_held() -> bool {
    SWALLOW_UP.load(Ordering::SeqCst) != 0
}

fn modifiers_match(binding: &Binding) -> bool {
    matches_modifiers(binding, is_key_down(VK_CONTROL), is_key_down(VK_MENU), is_key_down(VK_SHIFT))
}

unsafe extern "system" fn mouse_proc(code: i32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    if code >= 0
        && let Some(app) = HOOK_APP.get()
    {
        // SAFETY: for WH_MOUSE_LL, lparam points to an MSLLHOOKSTRUCT.
        let info = unsafe { &*(lparam.0 as *const MSLLHOOKSTRUCT) };
        let msg = wparam.0 as u32;
        let x_button = || if (info.mouseData >> 16) & 0xFFFF == 1 { "MouseBack" } else { "MouseForward" };
        let button = match msg {
            WM_LBUTTONDOWN => Some("MouseLeft"),
            WM_RBUTTONDOWN => Some("MouseRight"),
            WM_MBUTTONDOWN => Some("MouseMiddle"),
            WM_XBUTTONDOWN => Some(x_button()),
            _ => None,
        };
        let injected = info.flags & LLMHF_INJECTED != 0;
        if !injected && matches!(msg, WM_MOUSEWHEEL | WM_MOUSEHWHEEL) {
            crate::labels::note_input();
        }
        if !injected {
            if let Some(button) = button {
                let action = cached_bindings().and_then(|bindings| {
                    match_mouse_binding(&bindings, button, modifiers_state(), || focus_state(app))
                });
                if action != Some(Action::ScreenRead) {
                    crate::labels::note_input();
                }
                if let Some(action) = action {
                    debug::line(format!("[keys] mouse button {button} -> {action:?} (the click is kept from other apps)"));
                    SWALLOW_UP.fetch_or(mouse_bit(button), Ordering::SeqCst);
                    let app = app.clone();
                    std::thread::spawn(move || run_action(&app, action));
                    return LRESULT(1);
                }
            } else {
                let button = match msg {
                    WM_LBUTTONUP => "MouseLeft", WM_RBUTTONUP => "MouseRight",
                    WM_MBUTTONUP => "MouseMiddle", WM_XBUTTONUP => x_button(), _ => "",
                };
                let bit = mouse_bit(button);
                if SWALLOW_UP.fetch_and(!bit, Ordering::SeqCst) & bit != 0 {
                    return LRESULT(1);
                }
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
    let mut refreshed = Instant::now() - Duration::from_secs(1);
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
            refreshed = Instant::now();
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
        Action::Notepad => "the notepad shortcut is configured",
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
    let registered = app.state::<Registered>().0.lock().unwrap().clone();
    let list = registered.iter().map(|(s, a)| format!("{s} ({a:?})")).collect::<Vec<_>>().join(", ");
    debug::line(format!("[keys] reserved now: {}", if list.is_empty() { "none".into() } else { list }));
}

/// Keys LazyPoe2 released for the item copy (Alt, the shortcut's key) while the user still held
/// them: Windows then thinks them up, so they count as held until the keyboard really releases
/// them. Only kept while the keyboard hook runs (it sees that release).
static RELEASED_BY_COPY: [AtomicBool; 256] = [const { AtomicBool::new(false) }; 256];
static KEYBOARD_HOOK: AtomicBool = AtomicBool::new(false);
/// Shortcut keys still held after their action: their key repeats are kept from the game until
/// they're released (Ctrl let go first, the repeats of D would move the character).
static SWALLOW_REPEATS: [AtomicBool; 256] = [const { AtomicBool::new(false) }; 256];

/// Ctrl, Alt, Shift: the keyboard says which side (0xA0–0xA5), the bindings say neither.
fn either_side(vk: u32) -> u32 {
    match vk {
        0xA0 | 0xA1 => 0x10,
        0xA2 | 0xA3 => 0x11,
        0xA4 | 0xA5 => 0x12,
        _ => vk,
    }
}

/// A key the player pressed that may close or change the page under the price labels: any but Ctrl,
/// Alt, Shift and Windows, the repeats of a shortcut key still held, and the screen read's own key.
fn touches_page(vk: u32, held_shortcut: bool, screen_read: bool) -> bool {
    !matches!(either_side(vk), 0x10..=0x12 | 0x5B | 0x5C) && !held_shortcut && !screen_read
}

unsafe extern "system" fn keyboard_proc(code: i32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    if code >= 0 && matches!(wparam.0 as u32, WM_KEYDOWN | WM_SYSKEYDOWN) {
        // SAFETY: for WH_KEYBOARD_LL, lparam points to a KBDLLHOOKSTRUCT.
        let info = unsafe { &*(lparam.0 as *const KBDLLHOOKSTRUCT) };
        if info.flags.0 & LLKHF_INJECTED.0 == 0 {
            let slot = &SWALLOW_REPEATS[(info.vkCode & 0xFF) as usize];
            if let Some(app) = HOOK_APP.get() {
                let pressed = cached_bindings()
                    .map(|bindings| match_key_bindings(&bindings, info.vkCode, modifiers_state(), || focus_state(app)))
                    .unwrap_or_default();
                if touches_page(info.vkCode, slot.load(Ordering::SeqCst), pressed.iter().any(|(_, action)| *action == Action::ScreenRead)) {
                    crate::labels::note_input();
                }
                let matched = !pressed.is_empty() && {
                    let state = app.state::<Registered>();
                    let registered = state.0.lock().unwrap_or_else(|e| e.into_inner());
                    pressed.iter().any(|(shortcut, _)| {
                        shortcut.is_some_and(|shortcut| registered.iter().any(|(s, _)| *s == shortcut))
                    })
                };
                // A key the plugin can't register: acts from here and is kept from the game, as a mouse button.
                let hooked = pressed.iter().find(|(shortcut, _)| shortcut.is_none()).map(|(_, action)| *action);
                if let Some(action) = hooked.filter(|_| !matched && arm_press(slot, true)) {
                    debug::line(format!("[keys] key {:#x} -> {action:?} (kept from other apps)", info.vkCode));
                    let app = app.clone();
                    std::thread::spawn(move || run_action(&app, action));
                    return LRESULT(1);
                }
                // The first down still reaches RegisterHotKey. Only subsequent physical
                // downs are swallowed, independently of modifier release and copy timing.
                if arm_press(slot, matched) {
                    return unsafe { CallNextHookEx(None, code, wparam, lparam) };
                }
            }
        }
        if info.flags.0 & LLKHF_INJECTED.0 == 0 && SWALLOW_REPEATS[(info.vkCode & 0xFF) as usize].load(Ordering::SeqCst) {
            // A repeat of a shortcut key still held: kept from the game (nothing is sent).
            return LRESULT(1);
        }
    }
    if code >= 0 && matches!(wparam.0 as u32, WM_KEYUP | WM_SYSKEYUP) {
        // SAFETY: for WH_KEYBOARD_LL, lparam points to a KBDLLHOOKSTRUCT.
        let info = unsafe { &*(lparam.0 as *const KBDLLHOOKSTRUCT) };
        if info.flags.0 & LLKHF_INJECTED.0 == 0 {
            RELEASED_BY_COPY[(either_side(info.vkCode) & 0xFF) as usize].store(false, Ordering::SeqCst);
            SWALLOW_REPEATS[(info.vkCode & 0xFF) as usize].store(false, Ordering::SeqCst);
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
    refresh_cached_bindings(&app);
    let _ = app.listen("settings-changed", |event| {
        if let Ok(settings) = serde_json::from_str::<settings::Settings>(event.payload()) {
            update_cached_bindings(&settings);
        }
    });
    let _ = HOOK_APP.set(app);
    std::thread::spawn(|| {
        // SAFETY: installs global low-level hooks; the message loop below keeps them alive.
        unsafe {
            let kb_hook = match SetWindowsHookExW(WH_KEYBOARD_LL, Some(keyboard_proc), None, 0) {
                Ok(hook) => {
                    KEYBOARD_HOOK.store(true, Ordering::SeqCst);
                    Some(hook)
                }
                Err(e) => {
                    crate::log::line(format!("[hotkeys] keyboard hook failed: {e}"));
                    None
                }
            };
            let mouse_hook = match SetWindowsHookExW(WH_MOUSE_LL, Some(mouse_proc), None, 0) {
                Ok(hook) => hook,
                Err(e) => {
                    crate::log::line(format!("[hotkeys] mouse hook failed: {e}"));
                    if let Some(hook) = kb_hook {
                        let _ = UnhookWindowsHookEx(hook);
                    }
                    KEYBOARD_HOOK.store(false, Ordering::SeqCst);
                    forget_released_keys();
                    return;
                }
            };
            let mut msg = MSG::default();
            while GetMessageW(&mut msg, None, 0, 0).0 > 0 {}
            let _ = UnhookWindowsHookEx(mouse_hook);
            if let Some(hook) = kb_hook {
                let _ = UnhookWindowsHookEx(hook);
            }
            KEYBOARD_HOOK.store(false, Ordering::SeqCst);
            forget_released_keys();
        }
    });
}

fn mouse_bit(button: &str) -> u32 {
    match button {
        "MouseLeft" => 1, "MouseRight" => 2, "MouseMiddle" => 4,
        "MouseBack" => 8, "MouseForward" => 16, _ => 0,
    }
}

/// Arming happens only in the physical down hook, never in a delayed action worker.
fn arm_press(slot: &AtomicBool, matched: bool) -> bool {
    matched && !slot.swap(true, Ordering::SeqCst)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn physical_press_owns_repeats_until_release() {
        for vk in [0x44, 0x56, 0x70] {
            let keys: [AtomicBool; 256] = [const { AtomicBool::new(false) }; 256];
            let key = &keys[vk];
            assert!(arm_press(key, true)); // Ctrl/Alt/Shift + configured key
            assert!(!arm_press(key, false)); // modifier released first
            assert!(key.load(Ordering::SeqCst)); // repeat remains swallowed
            key.store(false, Ordering::SeqCst); // physical up, even after focus changes
            assert!(!arm_press(key, false)); // ordinary next press must pass
            assert!(!key.load(Ordering::SeqCst));
            assert!(arm_press(key, true)); // rapid second shortcut press
            assert!(!arm_press(key, true)); // held repeat never starts another action
        }
    }

    #[test]
    fn independent_primary_and_alternate_keys() {
        let primary = AtomicBool::new(false);
        let alternate = AtomicBool::new(false);
        assert!(arm_press(&primary, true));
        assert!(arm_press(&alternate, true));
        primary.store(false, Ordering::SeqCst);
        assert!(alternate.load(Ordering::SeqCst));
        assert!(!arm_press(&primary, false));
    }

    #[test]
    fn mouse_releases_are_independent_including_x_buttons() {
        let pending = AtomicU32::new(0);
        for button in ["MouseLeft", "MouseRight", "MouseMiddle", "MouseBack", "MouseForward"] {
            pending.fetch_or(mouse_bit(button), Ordering::SeqCst);
        }
        for button in ["MouseForward", "MouseLeft", "MouseBack", "MouseMiddle", "MouseRight"] {
            let bit = mouse_bit(button);
            assert_ne!(pending.fetch_and(!bit, Ordering::SeqCst) & bit, 0);
            assert_eq!(pending.fetch_and(!bit, Ordering::SeqCst) & bit, 0);
        }
        assert_eq!(pending.load(Ordering::SeqCst), 0);
        assert_eq!(mouse_bit("ordinary"), 0);
    }

    #[test]
    fn cached_bindings_match_scopes_without_querying_focus_on_miss() {
        let mut s = settings::Settings {
            chat_commands: true,
            screen_read: true,
            ..Default::default()
        };
        s.shortcuts.notepad = Binding { code: "F8".into(), vk: 0x77, modifiers: vec![], label: "F8".into() };
        s.shortcuts.show_window = Binding { code: "MouseBack".into(), vk: 0x05, modifiers: vec![], label: "Mouse 4".into() };
        s.alt_shortcuts.mod_check = Binding { code: "Oem8".into(), vk: 0xDF, modifiers: vec!["Alt".into()], label: "Alt + !".into() };
        let bindings = configured_bindings(&s);

        let no_mods = Modifiers { ctrl: false, alt: false, shift: false };
        let alt_only = Modifiers { ctrl: false, alt: true, shift: false };
        let outside = Focus { game: false, overlay: false, overlay_visible: false };
        let game_only = Focus { game: true, overlay: false, overlay_visible: false };
        let overlay_only = Focus { game: false, overlay: true, overlay_visible: true };

        // Unrelated key / mouse button never evaluates focus.
        assert!(match_key_bindings(&bindings, 0x5A, no_mods, || panic!("focus queried on miss")).is_empty());
        assert_eq!(match_mouse_binding(&bindings, "MouseLeft", no_mods, || panic!("focus queried on miss")), None);

        // Anywhere bindings match without needing focus.
        assert_eq!(match_mouse_binding(&bindings, "MouseBack", no_mods, || panic!("focus queried for anywhere")), Some(Action::ShowWindow));
        let notepad = match_key_bindings(&bindings, 0x77, no_mods, || panic!("focus queried for anywhere"));
        assert_eq!(notepad.len(), 1);
        assert_eq!(notepad[0].1, Action::Notepad);

        // GameOnly (hideout = F5 / 0x74) matches in game, not when only overlay is focused.
        assert_eq!(match_key_bindings(&bindings, 0x74, no_mods, || game_only).len(), 1);
        assert!(match_key_bindings(&bindings, 0x74, no_mods, || overlay_only).is_empty());

        // InGame (mod_check = Alt+V / 0x56, alt = Alt+Oem8 / 0xDF) matches in game or overlay, not outside.
        assert_eq!(match_key_bindings(&bindings, 0x56, alt_only, || game_only).len(), 1);
        assert_eq!(match_key_bindings(&bindings, 0x56, alt_only, || overlay_only).len(), 1);
        assert!(match_key_bindings(&bindings, 0x56, alt_only, || outside).is_empty());
        let oem8 = match_key_bindings(&bindings, 0xDF, alt_only, || game_only);
        assert_eq!(oem8, vec![(None, Action::ModCheck)]);

        // CloseOverlay (Escape / 0x1B) requires overlay_visible too.
        assert!(match_key_bindings(&bindings, 0x1B, no_mods, || game_only).is_empty());
        assert_eq!(match_key_bindings(&bindings, 0x1B, no_mods, || overlay_only).len(), 1);

        // Turning off chat_commands and screen_read omits both from configured bindings.
        s.chat_commands = false;
        s.screen_read = false;
        let disabled = configured_bindings(&s);
        assert!(match_key_bindings(&disabled, 0x74, no_mods, || game_only).is_empty());
        assert!(match_key_bindings(&disabled, 0x42, alt_only, || game_only).is_empty());

        // desired_shortcuts skips mouse & unknown keys and respects scope.
        let desired_out = desired_shortcuts(&bindings, outside);
        assert_eq!(desired_out.len(), 1);
        assert_eq!(desired_out[0].1, Action::Notepad);
        let desired_game = desired_shortcuts(&bindings, game_only);
        assert!(desired_game.iter().any(|(_, a)| *a == Action::ModCheck));
        assert!(desired_game.iter().any(|(_, a)| *a == Action::Hideout));
        assert!(!desired_game.iter().any(|(_, a)| *a == Action::CloseOverlay));
        assert!(!desired_game.iter().any(|(_, a)| *a == Action::ShowWindow));
    }
}

/// How long before Windows is asked again for a key it refused (another app holds it).
const RETRY: Duration = Duration::from_secs(5);

/// When the reservations were last tried, and the refusals already written to the log.
struct Attempts<K, A> {
    last: Option<(Instant, Vec<(K, A)>)>,
    failures: Vec<(K, String)>,
}

impl<K, A> Default for Attempts<K, A> {
    fn default() -> Self {
        Self { last: None, failures: Vec::new() }
    }
}

impl<K: Copy + PartialEq, A: Copy + PartialEq> Attempts<K, A> {
    /// True when the wanted shortcuts changed, or when some are still refused and it's time to try again.
    fn due(&mut self, desired: &[(K, A)], registered: &Mutex<Vec<(K, A)>>, now: Instant) -> bool {
        let due = match &self.last {
            Some((_, wanted)) if wanted != desired => true,
            Some((at, _)) if now.duration_since(*at) < RETRY => false,
            _ => {
                let registered = registered.lock().unwrap();
                registered.len() != desired.len() || desired.iter().any(|d| !registered.contains(d))
            }
        };
        if due {
            self.last = Some((now, desired.to_vec()));
        }
        due
    }

    /// True the first time this key is refused for this reason (until it works again).
    fn first_failure(&mut self, key: K, error: String) -> bool {
        if self.failures.iter().any(|(k, e)| *k == key && *e == error) {
            return false;
        }
        self.failures.retain(|(k, _)| *k != key);
        self.failures.push((key, error));
        true
    }

    fn succeeded(&mut self, key: K) {
        self.failures.retain(|(k, _)| *k != key);
    }
}

/// Keep unchanged reservations and retain only successful registrations. The lock is never held
/// during a registration (it waits for the main thread, and the keyboard hook needs the lock).
/// Only the sync thread changes the list. A key is listed before it is asked for, so the hook
/// catches its repeats from the very first press; it is taken off the list if refused.
fn reconcile<K: Copy + PartialEq, A: Copy>(
    registered: &Mutex<Vec<(K, A)>>, desired: &[(K, A)],
    mut unregister: impl FnMut(K, A) -> bool, mut register: impl FnMut(K, A) -> bool,
) {
    let before = registered.lock().unwrap().clone();
    for (key, action) in before {
        if !desired.iter().any(|(k, _)| *k == key) && unregister(key, action) {
            registered.lock().unwrap().retain(|(k, _)| *k != key);
        }
    }
    for &(key, action) in desired {
        {
            let mut list = registered.lock().unwrap();
            if let Some((_, old_action)) = list.iter_mut().find(|(k, _)| *k == key) {
                *old_action = action;
                continue;
            }
            list.push((key, action));
        }
        if !register(key, action) {
            registered.lock().unwrap().retain(|(k, _)| *k != key);
        }
    }
}

#[cfg(test)]
mod registration_tests {
    use super::*;

    #[test]
    fn changing_alternative_keeps_primary_reserved_and_retries_failures() {
        let registered = Mutex::new(vec![(1, 10), (2, 20)]);
        let mut freed = Vec::new();
        let mut added = Vec::new();
        reconcile(&registered, &[(1, 11), (3, 30)],
            |key, _| { freed.push(key); true },
            |key, _| {
                // Not locked meanwhile, and already known to the keyboard hook.
                assert!(registered.try_lock().unwrap().contains(&(3, 30)));
                added.push(key);
                false
            });
        assert_eq!(freed, vec![2]); // primary must never have a capture gap
        assert_eq!(added, vec![3]);
        assert_eq!(*registered.lock().unwrap(), vec![(1, 11)]); // failed registration is not active
        reconcile(&registered, &[(1, 11), (3, 30)], |_, _| panic!("unchanged key freed"), |_, _| true);
        assert_eq!(*registered.lock().unwrap(), vec![(1, 11), (3, 30)]);
        reconcile(&registered, &[], |_, _| true, |_, _| panic!("registered outside focus"));
        assert!(registered.lock().unwrap().is_empty());
    }

    #[test]
    fn a_refused_key_is_retried_slowly_and_logged_once() {
        let registered = Mutex::new(Vec::new());
        let mut attempts = Attempts::default();
        let start = Instant::now();
        let (mut tries, mut logged) = (0, 0);
        // One minute of the sync loop (every 100 ms) with a key another app holds.
        for tick in 0..600 {
            if attempts.due(&[(1, 10)], &registered, start + Duration::from_millis(100 * tick)) {
                reconcile(&registered, &[(1, 10)], |_, _| true, |key, _| {
                    tries += 1;
                    logged += usize::from(attempts.first_failure(key, "held".into()));
                    false
                });
            }
        }
        assert_eq!((tries, logged), (12, 1));
        // Another reason is logged; after a success, the same one is too.
        assert!(attempts.first_failure(1, "other".into()));
        attempts.succeeded(1);
        assert!(attempts.first_failure(1, "other".into()));
        // A change in the wanted shortcuts doesn't wait, nor does it repeat once all are reserved.
        let now = start + Duration::from_secs(60);
        assert!(attempts.due(&[(2, 20)], &registered, now));
        registered.lock().unwrap().push((2, 20));
        assert!(!attempts.due(&[(2, 20)], &registered, now + RETRY * 2));
    }
}

fn matches_modifiers(binding: &Binding, ctrl: bool, alt: bool, shift: bool) -> bool {
    binding.has("Ctrl") == ctrl && binding.has("Alt") == alt && binding.has("Shift") == shift
}

#[cfg(test)]
mod sequence_tests {
    use super::*;
    #[test]
    fn configured_combinations_and_ordinary_input() {
        for (code, vk) in [("KeyD", 0x44), ("KeyV", 0x56), ("F7", 0x76)] {
            for modifiers in [vec!["Ctrl"], vec!["Alt"], vec!["Ctrl", "Shift"], vec!["Alt", "Shift"], vec![]] {
                let binding = Binding { code: code.into(), vk, modifiers: modifiers.iter().map(|m| (*m).into()).collect(), label: String::new() };
                assert!(to_shortcut(&binding).is_some());
                let (ctrl, alt, shift) = (binding.has("Ctrl"), binding.has("Alt"), binding.has("Shift"));
                let key = AtomicBool::new(false);
                assert!(arm_press(&key, matches_modifiers(&binding, ctrl, alt, shift)));
                assert!(!arm_press(&key, matches_modifiers(&binding, false, false, false)));
                assert!(key.load(Ordering::SeqCst));
                key.store(false, Ordering::SeqCst);
                // Outside active focus / for an unrelated key, no match may arm capture.
                assert!(!arm_press(&key, false));
                assert!(!key.load(Ordering::SeqCst));
                assert!(!matches_modifiers(&binding, !ctrl, alt, shift));
                assert!(!matches_modifiers(&binding, ctrl, !alt, shift));
            }
        }
    }
    #[test]
    fn only_the_players_other_keys_touch_the_page() {
        // Escape, Tab, I, F5, a digit, Caps Lock.
        for vk in [0x1B, 0x09, 0x49, 0x74, 0x31, 0x14] {
            assert!(touches_page(vk, false, false));
        }
        // Ctrl, Alt and Shift (either side), Windows.
        for vk in (0x10..=0x12).chain(0xA0..=0xA5).chain([0x5B, 0x5C]) {
            assert!(!touches_page(vk, false, false));
        }
        assert!(!touches_page(0x42, false, true)); // the screen read's own press…
        assert!(!touches_page(0x42, true, false)); // …and its repeats, Alt released first
    }
    /// The key reserved is the key typed (`vk`), which the hook and the held-key checks compare.
    #[test]
    fn the_reserved_key_is_the_one_typed() {
        use tauri_plugin_global_shortcut::Code;
        let binding = |code: &str, vk| Binding { code: code.into(), vk, modifiers: vec!["Alt".into()], label: String::new() };
        assert_eq!(to_shortcut(&binding("KeyA", 0x41)).unwrap().key, Code::KeyA);
        assert_eq!(to_shortcut(&binding("Semicolon", 0xBA)).unwrap().key, Code::Semicolon);
        // Unknown to the plugin: left to the keyboard hook.
        assert!(to_shortcut(&binding("Oem8", 0xDF)).is_none());
        assert!(to_shortcut(&binding("IntlBackslash", 0xE2)).is_none());
    }
    #[test]
    fn delayed_worker_cannot_rearm_a_released_key() {
        let key = AtomicBool::new(false);
        assert!(arm_press(&key, true));
        key.store(false, Ordering::SeqCst); // very fast release before worker starts
        // Copy no longer writes the capture flag. Its late execution cannot swallow
        // the next ordinary press, unlike the former unconditional worker store.
        assert!(!arm_press(&key, false));
        assert!(!key.load(Ordering::SeqCst));
        assert!(arm_press(&key, true)); // next physical shortcut, without a time debounce
    }
}
