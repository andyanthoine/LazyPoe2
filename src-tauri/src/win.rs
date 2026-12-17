//! Small Win32 helpers: game window lookup, cursor, keys and window rectangles.
//! Read-only queries about windows and input state; nothing touches the game process.

use windows::Win32::Foundation::{HWND, POINT, RECT};
use windows::Win32::Graphics::Gdi::{
    ClientToScreen, GetMonitorInfoW, MONITOR_DEFAULTTONEAREST, MONITORINFO, MonitorFromPoint,
};
use windows::Win32::System::DataExchange::GetClipboardSequenceNumber;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetAsyncKeyState, INPUT, INPUT_0, INPUT_KEYBOARD, KEYBD_EVENT_FLAGS, KEYBDINPUT, KEYEVENTF_KEYUP, SendInput,
    VIRTUAL_KEY,
};
use windows::Win32::UI::WindowsAndMessaging::{
    FindWindowW, GetClientRect, GetCursorPos, GetForegroundWindow, GetWindowRect, SetForegroundWindow,
};
use windows::core::w;

/// A screen rectangle in physical pixels.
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

impl From<RECT> for Bounds {
    fn from(r: RECT) -> Self {
        Self { left: r.left, top: r.top, right: r.right, bottom: r.bottom }
    }
}

fn game_hwnd() -> Option<HWND> {
    // SAFETY: plain Win32 call with a static wide string.
    unsafe { FindWindowW(None, w!("Path of Exile 2")) }.ok()
}

/// The game's main window, found by its title, as an integer.
pub fn find_game_window() -> Option<isize> {
    game_hwnd().map(|h| h.0 as isize)
}

/// Puts this window in front.
pub fn focus_window(window: isize) {
    // SAFETY: a window handle; an invalid one is just refused.
    let _ = unsafe { SetForegroundWindow(HWND(window as _)) };
}

/// Handle of the window in front, as an integer (comparable, and Send).
pub fn foreground() -> isize {
    // SAFETY: plain Win32 call.
    unsafe { GetForegroundWindow() }.0 as isize
}

/// True when the game window is in front.
pub fn is_game_focused() -> bool {
    find_game_window().is_some_and(|game| game == foreground())
}

/// The game window's client area, on screen.
pub fn game_client_rect() -> Option<Rect> {
    let hwnd = game_hwnd()?;
    let mut rect = RECT::default();
    let mut origin = POINT::default();
    // SAFETY: valid window handle and out-pointers.
    unsafe {
        GetClientRect(hwnd, &mut rect).ok()?;
        ClientToScreen(hwnd, &mut origin).ok().ok()?;
    }
    Some(Rect { left: origin.x, top: origin.y, width: rect.right - rect.left, height: rect.bottom - rect.top })
}

/// Outer rectangle of a window, on screen.
pub fn window_rect(hwnd: isize) -> Bounds {
    let mut rect = RECT::default();
    // SAFETY: window handle and out-pointer; an invalid handle just leaves the rect empty.
    let _ = unsafe { GetWindowRect(HWND(hwnd as _), &mut rect) };
    rect.into()
}

pub fn cursor_pos() -> (i32, i32) {
    let mut p = POINT::default();
    // SAFETY: valid out-pointer.
    let _ = unsafe { GetCursorPos(&mut p) };
    (p.x, p.y)
}

/// Bounds of the screen the point is on.
pub fn monitor_rect(x: i32, y: i32) -> Bounds {
    let mut info = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
    // SAFETY: plain Win32 calls; the struct size is set as required.
    unsafe {
        let monitor = MonitorFromPoint(POINT { x, y }, MONITOR_DEFAULTTONEAREST);
        let _ = GetMonitorInfoW(monitor, &mut info);
    }
    info.rcMonitor.into()
}

/// True while a key or mouse button is held down.
pub fn is_key_down(vk: u16) -> bool {
    // SAFETY: plain Win32 call.
    (unsafe { GetAsyncKeyState(vk as i32) } as u16 & 0x8000) != 0
}

fn key(vk: u16, up: bool) -> INPUT {
    INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 {
            ki: KEYBDINPUT {
                wVk: VIRTUAL_KEY(vk),
                wScan: 0,
                dwFlags: if up { KEYEVENTF_KEYUP } else { KEYBD_EVENT_FLAGS(0) },
                time: 0,
                dwExtraInfo: 0,
            },
        },
    }
}

/// Presses (`up` false) or releases keys, given as virtual-key codes. `gap`: time between two
/// events; zero sends them all in one SendInput call (in order, nothing else in between).
/// Returns how many were sent.
pub fn send_keys(events: &[(u16, bool)], gap: std::time::Duration) -> usize {
    let inputs: Vec<INPUT> = events.iter().map(|&(vk, up)| key(vk, up)).collect();
    if gap.is_zero() {
        // SAFETY: fully initialised keyboard events.
        return unsafe { SendInput(&inputs, size_of::<INPUT>() as i32) } as usize;
    }
    let mut sent = 0;
    for (i, input) in inputs.iter().enumerate() {
        if i > 0 {
            std::thread::sleep(gap);
        }
        // SAFETY: a fully initialised keyboard event.
        sent += unsafe { SendInput(std::slice::from_ref(input), size_of::<INPUT>() as i32) } as usize;
    }
    sent
}

/// Every copy moves the sequence number.
pub fn sequence_reliable() -> bool {
    true
}

/// Windows' clipboard sequence number: goes up whenever anything is copied (checking it doesn't
/// read the clipboard).
pub fn clipboard_sequence() -> Option<u64> {
    // SAFETY: plain Windows call, no arguments.
    Some(unsafe { GetClipboardSequenceNumber() } as u64)
}
