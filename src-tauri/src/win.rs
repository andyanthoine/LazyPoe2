//! Small Win32 helpers: game window lookup, cursor, keys and window rectangles.
//! Read-only queries about windows and input state; nothing touches the game process.

use std::sync::{LazyLock, Mutex};
use std::time::{Duration, Instant};

use windows::Win32::Foundation::{HWND, LPARAM, POINT, RECT};
use windows::Win32::Graphics::Gdi::{
    ClientToScreen, GetMonitorInfoW, MONITOR_DEFAULTTONEAREST, MONITORINFO, MonitorFromPoint,
};
use windows::Win32::UI::Input::KeyboardAndMouse::{GetAsyncKeyState, VIRTUAL_KEY};
use windows::Win32::UI::WindowsAndMessaging::{
    EnumWindows, FindWindowW, GetClientRect, GetCursorPos, GetForegroundWindow, GetWindowRect,
    GetWindowTextW, IsIconic, IsWindow, IsWindowVisible,
};
use windows::core::{BOOL, w};

const GAME_TITLE: &str = "Path of Exile 2";
const GAME_CACHE_TTL: Duration = Duration::from_secs(2);
const NON_GAME_CACHE_TTL: Duration = Duration::from_millis(500);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct CachedHandle {
    hwnd: isize,
    pid: u32,
    checked_at: Instant,
}

#[derive(Default)]
struct GameWindowCache {
    verified: Option<CachedHandle>,
    non_game: Option<CachedHandle>,
}

impl GameWindowCache {
    fn verified(&self) -> Option<CachedHandle> {
        self.verified
    }

    fn is_verified_fresh(&self, hwnd: isize, pid: u32, now: Instant) -> bool {
        self.verified.is_some_and(|c| {
            c.hwnd == hwnd && c.pid == pid && now.saturating_duration_since(c.checked_at) < GAME_CACHE_TTL
        })
    }

    fn is_known_non_game(&self, hwnd: isize, pid: u32, now: Instant) -> bool {
        self.non_game.is_some_and(|c| {
            c.hwnd == hwnd && c.pid == pid && now.saturating_duration_since(c.checked_at) < NON_GAME_CACHE_TTL
        })
    }

    fn set_verified(&mut self, hwnd: isize, pid: u32, now: Instant) {
        self.verified = Some(CachedHandle { hwnd, pid, checked_at: now });
        self.non_game = None;
    }

    fn clear_verified(&mut self) {
        self.verified = None;
    }

    fn set_non_game(&mut self, hwnd: isize, pid: u32, now: Instant) {
        self.non_game = Some(CachedHandle { hwnd, pid, checked_at: now });
    }

    fn clear_non_game(&mut self) {
        self.non_game = None;
    }
}

static GAME_CACHE: LazyLock<Mutex<GameWindowCache>> = LazyLock::new(Default::default);

/// A screen rectangle in physical pixels.
#[derive(Clone, Copy)]
pub struct Rect {
    pub left: i32,
    pub top: i32,
    pub width: i32,
    pub height: i32,
}

fn is_game_title(units: &[u16]) -> bool {
    units.len() == GAME_TITLE.len()
        && units
            .iter()
            .zip(GAME_TITLE.bytes())
            .all(|(&u, b)| u <= 0x7F && (u as u8).eq_ignore_ascii_case(&b))
}

fn has_game_title(hwnd: HWND) -> bool {
    let mut buf = [0u16; 32];
    // SAFETY: called only on windows owned by other processes, so GetWindowTextW reads the
    // caption buffer without sending WM_GETTEXT; `buf` is a valid writable stack slice.
    let len = unsafe { GetWindowTextW(hwnd, &mut buf) };
    len > 0 && buf.get(..len as usize).is_some_and(is_game_title)
}

fn window_pid(hwnd: HWND) -> u32 {
    use windows::Win32::UI::WindowsAndMessaging::GetWindowThreadProcessId;
    let mut pid = 0;
    // SAFETY: valid out-pointer.
    unsafe { GetWindowThreadProcessId(hwnd, Some(&mut pid)) };
    pid
}

fn is_live_game_title(hwnd: HWND, expected_pid: u32) -> bool {
    // SAFETY: plain Win32 call checking whether a cached window handle still exists.
    if !unsafe { IsWindow(Some(hwnd)) }.as_bool() {
        return false;
    }
    let pid = window_pid(hwnd);
    pid != 0 && pid == expected_pid && pid != std::process::id() && has_game_title(hwnd)
}

struct EnumState {
    skip_hwnd: HWND,
    skip_pid: u32,
    own_pid: u32,
    found: Option<(HWND, u32)>,
    fallback: Option<(HWND, u32)>,
}

fn enum_game_window(skip_hwnd: HWND, skip_pid: u32) -> Option<(HWND, u32)> {
    let mut state = EnumState {
        skip_hwnd,
        skip_pid,
        own_pid: std::process::id(),
        found: None,
        fallback: None,
    };
    // SAFETY: `state` lives on this stack frame for the entire synchronous EnumWindows call.
    let _ = unsafe { EnumWindows(Some(enum_game_window_proc), LPARAM(std::ptr::from_mut(&mut state) as isize)) };
    state.found.or(state.fallback)
}

unsafe extern "system" fn enum_game_window_proc(hwnd: HWND, lparam: LPARAM) -> BOOL {
    // SAFETY: lparam was constructed from `&mut EnumState` in `enum_game_window` and outlives this callback.
    let state = unsafe { &mut *(lparam.0 as *mut EnumState) };
    if hwnd == state.skip_hwnd {
        return BOOL(1);
    }
    let pid = window_pid(hwnd);
    if pid == 0 || pid == state.own_pid || (state.skip_pid != 0 && pid == state.skip_pid) {
        return BOOL(1);
    }
    if !has_game_title(hwnd) || !is_game_pid(pid) {
        return BOOL(1);
    }
    // SAFETY: plain Win32 call on a top-level window handle passed by EnumWindows.
    if unsafe { IsWindowVisible(hwnd) }.as_bool() {
        state.found = Some((hwnd, pid));
        return BOOL(0);
    }
    state.fallback.get_or_insert((hwnd, pid));
    BOOL(1)
}

/// The game's main window, found by its title and verified to belong to a Path of Exile process.
pub fn find_game_window() -> Option<HWND> {
    let now = Instant::now();
    let cached = GAME_CACHE.lock().unwrap_or_else(|e| e.into_inner()).verified();
    if let Some(entry) = cached {
        let hwnd = HWND(entry.hwnd as _);
        if is_live_game_title(hwnd, entry.pid) {
            if now.saturating_duration_since(entry.checked_at) < GAME_CACHE_TTL {
                return Some(hwnd);
            }
            if is_game_pid(entry.pid) {
                GAME_CACHE.lock().unwrap_or_else(|e| e.into_inner()).set_verified(entry.hwnd, entry.pid, now);
                return Some(hwnd);
            }
        }
        GAME_CACHE.lock().unwrap_or_else(|e| e.into_inner()).clear_verified();
    }

    // Fast path: FindWindowW hits the top-most window titled "Path of Exile 2".
    // SAFETY: plain Win32 call with a static wide string.
    let first = unsafe { FindWindowW(None, w!("Path of Exile 2")) };
    let Ok(first) = first else {
        GAME_CACHE.lock().unwrap_or_else(|e| e.into_inner()).clear_non_game();
        return None;
    };
    let first_raw = first.0 as isize;
    let first_pid = window_pid(first);
    if GAME_CACHE.lock().unwrap_or_else(|e| e.into_inner()).is_known_non_game(first_raw, first_pid, now) {
        return None;
    }
    if first_pid != 0 && is_game_pid(first_pid) {
        GAME_CACHE.lock().unwrap_or_else(|e| e.into_inner()).set_verified(first_raw, first_pid, now);
        return Some(first);
    }

    // Fallback: a non-game window (such as File Explorer titled "Path of Exile 2") sits above the game.
    if let Some((hwnd, pid)) = enum_game_window(first, first_pid) {
        GAME_CACHE.lock().unwrap_or_else(|e| e.into_inner()).set_verified(hwnd.0 as isize, pid, now);
        return Some(hwnd);
    }
    GAME_CACHE.lock().unwrap_or_else(|e| e.into_inner()).set_non_game(first_raw, first_pid, now);
    None
}

/// Handle of the window in front, as an integer (comparable, and Send).
pub fn foreground() -> isize {
    // SAFETY: plain Win32 call.
    unsafe { GetForegroundWindow() }.0 as isize
}

/// True when the game window is in front.
pub fn is_game_focused() -> bool {
    find_game_window().is_some_and(|game| game.0 as isize == foreground())
}

/// True when the window belongs to the game's program (PathOfExile….exe), not to a folder or a page
/// with the same title. From Windows' list of programs: the game's process isn't opened.
pub fn is_game_process(hwnd: HWND) -> bool {
    let pid = window_pid(hwnd);
    if pid == 0 {
        return false;
    }
    if GAME_CACHE.lock().unwrap_or_else(|e| e.into_inner()).is_verified_fresh(hwnd.0 as isize, pid, Instant::now()) {
        return true;
    }
    is_game_pid(pid)
}

fn is_game_pid(pid: u32) -> bool {
    use windows::Win32::Foundation::CloseHandle;
    use windows::Win32::System::Diagnostics::ToolHelp::{CreateToolhelp32Snapshot, PROCESSENTRY32W, Process32FirstW, Process32NextW, TH32CS_SNAPPROCESS};
    let mut entry = PROCESSENTRY32W { dwSize: size_of::<PROCESSENTRY32W>() as u32, ..Default::default() };
    let mut is_game = false;
    // SAFETY: valid out-pointers, the struct size set as required, and the snapshot closed after use.
    unsafe {
        let Ok(list) = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) else { return false };
        let mut more = Process32FirstW(list, &mut entry).is_ok();
        while more {
            if entry.th32ProcessID == pid {
                is_game = is_game_program(&String::from_utf16_lossy(&entry.szExeFile));
                break;
            }
            more = Process32NextW(list, &mut entry).is_ok();
        }
        let _ = CloseHandle(list);
    }
    is_game
}

fn is_game_program(name: &str) -> bool {
    name.to_ascii_lowercase().starts_with("pathofexile")
}

/// True when the game window is minimized; None when the game isn't running.
pub fn is_game_minimized() -> Option<bool> {
    // SAFETY: plain Win32 call on a window handle.
    find_game_window().map(|game| unsafe { IsIconic(game) }.as_bool())
}

/// The game window's client area, on screen.
pub fn game_client_rect() -> Option<Rect> {
    let hwnd = find_game_window()?;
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
pub fn window_rect(hwnd: isize) -> RECT {
    let mut rect = RECT::default();
    // SAFETY: window handle and out-pointer; an invalid handle just leaves the rect empty.
    let _ = unsafe { GetWindowRect(HWND(hwnd as _), &mut rect) };
    rect
}

/// The window on screen at this point (0: none).
pub fn window_at((x, y): (i32, i32)) -> isize {
    // SAFETY: plain Win32 call.
    unsafe { windows::Win32::UI::WindowsAndMessaging::WindowFromPoint(POINT { x, y }) }.0 as isize
}

/// The window a child or an owned window (a list, a dialog) belongs to.
pub fn root_owner(hwnd: isize) -> isize {
    use windows::Win32::UI::WindowsAndMessaging::{GA_ROOTOWNER, GetAncestor};
    // SAFETY: plain Win32 call; an invalid handle gives none.
    unsafe { GetAncestor(HWND(hwnd as _), GA_ROOTOWNER) }.0 as isize
}

/// True for a window of LazyPoe2, or of the WebView2 it started (its drop-down lists).
pub fn is_of_this_app(hwnd: isize) -> bool {
    use std::collections::HashMap;
    use windows::Win32::UI::WindowsAndMessaging::GetWindowThreadProcessId;
    /// Asked at each pass while the overlay is shown: the list of programs is read once for each.
    static CHILDREN: LazyLock<Mutex<HashMap<u32, bool>>> = LazyLock::new(Default::default);
    let mut pid = 0;
    // SAFETY: valid out-pointer.
    unsafe { GetWindowThreadProcessId(HWND(hwnd as _), Some(&mut pid)) };
    let own = std::process::id();
    pid == own || (pid != 0 && *CHILDREN.lock().unwrap_or_else(|e| e.into_inner()).entry(pid).or_insert_with(|| parent_of(pid) == Some(own)))
}

/// The program that started this one, from Windows' list of programs.
fn parent_of(pid: u32) -> Option<u32> {
    use windows::Win32::Foundation::CloseHandle;
    use windows::Win32::System::Diagnostics::ToolHelp::{CreateToolhelp32Snapshot, PROCESSENTRY32W, Process32FirstW, Process32NextW, TH32CS_SNAPPROCESS};
    let mut entry = PROCESSENTRY32W { dwSize: size_of::<PROCESSENTRY32W>() as u32, ..Default::default() };
    let mut parent = None;
    // SAFETY: the struct size set as required, and the snapshot closed after use.
    unsafe {
        let list = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0).ok()?;
        let mut more = Process32FirstW(list, &mut entry).is_ok();
        while more {
            if entry.th32ProcessID == pid {
                parent = Some(entry.th32ParentProcessID);
                break;
            }
            more = Process32NextW(list, &mut entry).is_ok();
        }
        let _ = CloseHandle(list);
    }
    parent
}

pub fn cursor_pos() -> (i32, i32) {
    let mut p = POINT::default();
    // SAFETY: valid out-pointer.
    let _ = unsafe { GetCursorPos(&mut p) };
    (p.x, p.y)
}

/// Bounds of the screen the point is on.
pub fn monitor_rect(x: i32, y: i32) -> RECT {
    let mut info = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
    // SAFETY: plain Win32 calls; the struct size is set as required.
    unsafe {
        let monitor = MonitorFromPoint(POINT { x, y }, MONITOR_DEFAULTTONEAREST);
        let _ = GetMonitorInfoW(monitor, &mut info);
    }
    info.rcMonitor
}

/// True while a key or mouse button is held down.
pub fn is_key_down(vk: VIRTUAL_KEY) -> bool {
    // SAFETY: plain Win32 call.
    (unsafe { GetAsyncKeyState(vk.0 as i32) } as u16 & 0x8000) != 0
}

// Owned dialogs and child windows count as interaction inside this application.
pub fn foreground_is_ours() -> bool {
    use windows::Win32::UI::WindowsAndMessaging::{GetAncestor, GetWindowThreadProcessId, GA_ROOTOWNER};
    let mut pid = 0;
    unsafe {
        let root = GetAncestor(GetForegroundWindow(), GA_ROOTOWNER);
        GetWindowThreadProcessId(root, Some(&mut pid));
    }
    pid == std::process::id()
}

#[cfg(test)]
mod tests {
    #[test]
    fn a_program_knows_its_parent() {
        let mut child = std::process::Command::new("cmd").args(["/c", "pause"]).stdin(std::process::Stdio::piped()).stdout(std::process::Stdio::null()).spawn().unwrap();
        assert_eq!(super::parent_of(child.id()), Some(std::process::id()));
        let _ = child.kill();
        let _ = child.wait();
    }

    #[test]
    fn only_the_games_own_programs() {
        for name in ["PathOfExile.exe", "PathOfExileSteam.exe", "PathOfExile_x64Steam.exe"] {
            assert!(super::is_game_program(name));
        }
        for name in ["explorer.exe", "chrome.exe", "lazy-poe2.exe", ""] {
            assert!(!super::is_game_program(name));
        }
    }

    #[test]
    fn game_title_matches_only_exact_title_case_insensitively() {
        let utf16 = |s: &str| s.encode_utf16().collect::<Vec<u16>>();
        for title in ["Path of Exile 2", "path of exile 2", "PATH OF EXILE 2"] {
            assert!(super::is_game_title(&utf16(title)), "{title}");
        }
        for title in ["Path of Exile 2 - Explorer", "Path of Exile", "Path of Exile 2 ", "", "Path of Exil\u{00E9} 2"] {
            assert!(!super::is_game_title(&utf16(title)), "{title}");
        }
    }

    #[test]
    fn game_window_cache_honors_ttls_and_clears_stale_entries() {
        use std::time::{Duration, Instant};
        let mut cache = super::GameWindowCache::default();
        let t = Instant::now();

        cache.set_non_game(0x100, 42, t);
        assert!(cache.is_known_non_game(0x100, 42, t + Duration::from_millis(100)));
        assert!(!cache.is_known_non_game(0x101, 42, t + Duration::from_millis(100)));
        assert!(!cache.is_known_non_game(0x100, 43, t + Duration::from_millis(100)));
        assert!(!cache.is_known_non_game(0x100, 42, t + super::NON_GAME_CACHE_TTL));

        cache.set_verified(0x200, 99, t);
        assert!(!cache.is_known_non_game(0x100, 42, t));
        assert!(cache.is_verified_fresh(0x200, 99, t + Duration::from_secs(1)));
        assert!(!cache.is_verified_fresh(0x200, 99, t + super::GAME_CACHE_TTL));
        assert!(!cache.is_verified_fresh(0x201, 99, t));

        cache.clear_verified();
        assert!(cache.verified().is_none());
        cache.set_non_game(0x100, 42, t);
        cache.clear_non_game();
        assert!(!cache.is_known_non_game(0x100, 42, t));
    }
}
