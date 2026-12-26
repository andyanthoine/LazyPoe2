//! Copies the hovered item's text from Path of Exile 2.
//!
//! GGG compliance: one user key press triggers exactly one in-game action,
//! the game's own item copy (Ctrl+C, advanced text included), and the clipboard is read once:
//! "Reading from the screen or clipboard may only be performed once per manual key press."
//! We never read game memory or network traffic; the only data source is the clipboard.
//!
//! The copy is detected with Windows' clipboard sequence number, which goes up whenever
//! anything is copied: checking it doesn't read the clipboard. Only once it changed is the
//! text read, a single time. Nothing is saved, cleared or put back: after a check the item's
//! text stays on the clipboard, as after the game's own Ctrl + C.

use std::thread::sleep;
use std::time::{Duration, Instant};

use windows::Win32::System::DataExchange::GetClipboardSequenceNumber;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    INPUT, INPUT_0, INPUT_KEYBOARD, KEYBD_EVENT_FLAGS, KEYBDINPUT, KEYEVENTF_EXTENDEDKEY, KEYEVENTF_KEYUP, SendInput,
    VIRTUAL_KEY, VK_C, VK_CONTROL, VK_LMENU, VK_LSHIFT, VK_MENU, VK_RCONTROL, VK_RMENU, VK_RSHIFT, VK_SHIFT,
};

use crate::win::is_key_down;

const COPY_TIMEOUT: Duration = Duration::from_millis(1000);
/// How often the sequence number (not the clipboard) is checked.
const SEQUENCE_POLL: Duration = Duration::from_millis(10);
/// Once the number moved, how long it must hold still (the game done writing) before the one read.
const SETTLE: Duration = Duration::from_millis(60);

/// Sends Ctrl+C to the game and returns the copied item text (one clipboard read).
pub fn copy_hovered_item(shortcut_keys: &[u16]) -> Result<String, String> {
    // SAFETY: plain Windows call, no arguments.
    let before = unsafe { GetClipboardSequenceNumber() };

    crate::hotkeys::forget_released_keys();
    release_held(shortcut_keys);
    if !send_copy() {
        return Err("The game isn't in front".to_string());
    }

    let started = Instant::now();
    // SAFETY: as above.
    let mut seen = unsafe { GetClipboardSequenceNumber() };
    while seen == before {
        if started.elapsed() > COPY_TIMEOUT {
            crate::log::line(format!("Mod check: the game copied nothing in {} ms.", COPY_TIMEOUT.as_millis()));
            return Err("No item text on the clipboard (is the cursor over an item?)".to_string());
        }
        sleep(SEQUENCE_POLL);
        // SAFETY: as above.
        seen = unsafe { GetClipboardSequenceNumber() };
    }
    // The game may write in several steps (a long unique): wait until the number holds still.
    let mut still = Instant::now();
    while still.elapsed() < SETTLE && started.elapsed() < COPY_TIMEOUT * 2 {
        sleep(SEQUENCE_POLL);
        // SAFETY: as above.
        let now = unsafe { GetClipboardSequenceNumber() };
        if now != seen {
            seen = now;
            still = Instant::now();
        }
    }

    // The one read of this key press.
    let text = arboard::Clipboard::new().and_then(|mut c| c.get_text()).map_err(|e| format!("The clipboard couldn't be read ({e})"))?;
    if is_item_text(&text) {
        crate::log::line(format!("Mod check: copied in {} ms ({} lines).", started.elapsed().as_millis(), text.lines().count()));
        Ok(text)
    } else {
        // Only its size in the log: it may be anything the user had copied.
        Err(format!("The game copied something that isn't an item's text ({} characters)", text.chars().count()))
    }
}

/// Time between the injected key events. Sent all at once, the game (which reads the keyboard
/// once per frame) can miss the Alt release: it then believes Alt is still held and leaves the
/// item's detailed tooltip open and stuck. Same keys, same single copy, just spaced out.
pub(crate) const KEY_GAP: Duration = Duration::from_millis(25);

/// Releases the shortcut's own key if the user still holds it (key-up only, nothing pressed):
/// otherwise its key repeats reach the game once Alt joins the held keys (D moves the character).
fn release_held(keys: &[u16]) {
    for &vk in keys {
        let vk = VIRTUAL_KEY(vk);
        if is_key_down(vk) {
            crate::hotkeys::released_by_copy(vk.0);
            // SAFETY: a fully initialised keyboard event.
            unsafe {
                SendInput(&[key(vk, true)], std::mem::size_of::<INPUT>() as i32);
            }
        }
    }
}

/// Side-specific Shift/Alt keys to release before Ctrl+C, paired with the generic VK that
/// `hotkeys::released_by_copy` tracks (matching `hotkeys::either_side`).
const RELEASE_MODIFIERS: [(VIRTUAL_KEY, VIRTUAL_KEY); 4] = [
    (VK_LSHIFT, VK_SHIFT),
    (VK_RSHIFT, VK_SHIFT),
    (VK_LMENU, VK_MENU),
    (VK_RMENU, VK_MENU),
];

fn modifier_releases(down: impl Fn(VIRTUAL_KEY) -> bool) -> Vec<(INPUT, VIRTUAL_KEY)> {
    RELEASE_MODIFIERS
        .into_iter()
        .filter(|(vk, _)| down(*vk))
        .map(|(vk, generic)| (key(vk, true), generic))
        .collect()
}

fn copy_inputs(ctrl_held: bool) -> Vec<INPUT> {
    let mut inputs = Vec::new();
    if !ctrl_held {
        inputs.push(key(VK_CONTROL, false));
    }
    inputs.push(key(VK_C, false));
    inputs.push(key(VK_C, true));
    if !ctrl_held {
        inputs.push(key(VK_CONTROL, true));
    }
    inputs
}

fn send_key(input: &INPUT) {
    // SAFETY: a fully initialised keyboard event.
    unsafe {
        SendInput(std::slice::from_ref(input), std::mem::size_of::<INPUT>() as i32);
    }
}

/// Presses Ctrl+C once, as Exiled Exchange 2 does: the game now puts the advanced text (modifier
/// headers, tiers, ranges) in its plain copy, and it answers Ctrl+C on items where it ignores
/// Ctrl+Alt+C (a Vaal unique such as Zerphi's Genesis). Alt and Shift still held from the user's
/// shortcut (Alt + V) are released first, else the game would get Ctrl+Alt+C again; a held Ctrl is
/// reused and left down. Returns false if the game lost focus before Ctrl+C was sent.
fn send_copy() -> bool {
    let releases = modifier_releases(is_key_down);
    for (i, (input, generic)) in releases.iter().enumerate() {
        if i > 0 {
            sleep(KEY_GAP);
        }
        crate::hotkeys::released_by_copy(generic.0);
        send_key(input);
    }
    if !releases.is_empty() {
        sleep(KEY_GAP);
    }
    if !crate::win::is_game_focused() {
        return false;
    }

    // Sampled right before sending C so releasing Ctrl during the modifier gap never sends bare C.
    let inputs = copy_inputs(is_key_down(VK_CONTROL));
    for (i, input) in inputs.iter().enumerate() {
        if i > 0 {
            sleep(KEY_GAP);
        }
        send_key(input);
    }
    true
}

pub(crate) fn key(vk: VIRTUAL_KEY, up: bool) -> INPUT {
    let up_flag = if up { KEYEVENTF_KEYUP } else { KEYBD_EVENT_FLAGS(0) };
    let dw_flags = if vk == VK_RCONTROL || vk == VK_RMENU {
        up_flag | KEYEVENTF_EXTENDEDKEY
    } else {
        up_flag
    };
    INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 {
            ki: KEYBDINPUT {
                wVk: vk,
                wScan: 0,
                dwFlags: dw_flags,
                time: 0,
                dwExtraInfo: 0,
            },
        },
    }
}

/// Matches only the item-class headers supported by the clipboard parser.
fn is_item_text(text: &str) -> bool {
    ["Item Class: ", "Classe d'objet : ", "Classe d’objet : ",
     "Classe d'objet: ", "Classe d’objet: ", "Clase de objeto: ", "Класс предмета: ", "아이템 종류: ", "物品種類: ", "物品種類："]
        .iter().any(|header| text.starts_with(header))
}

#[cfg(test)]
mod tests {
    use super::*;
    use windows::Win32::UI::Input::KeyboardAndMouse::VK_LCONTROL;

    #[test]
    fn accepts_supported_clipboard_headers() {
        assert!(is_item_text(include_str!("../../src/item/fixtures/rare-dagger-es.txt")));
        assert!(is_item_text(include_str!("../../src/item/fixtures/ru/pairs/rare-crossbow.ru.txt")));
        assert!(is_item_text(include_str!("../../src/item/fixtures/ko/pairs/rare-crossbow.ko.txt")));
        assert!(is_item_text(include_str!("../../src/item/fixtures/zh-Hant/pairs/rare-crossbow.zh-Hant.txt")));
        for text in ["Item Class: Daggers", "Classe d'objet : Dagues", "Classe d’objet: Dagues"] {
            assert!(is_item_text(text));
        }
        for text in ["", "Clase de objeto", "Clase de objeto inventado", "Classe de texte", "Класс предмета", "Класс предметов: Кинжалы", "아이템 종류", "아이템 희귀도: 희귀", "物品種類", "物品类别: 弩", "物品等級: 80", "稀有度: 稀有", "hello", "Rareza: Raro"] {
            assert!(!is_item_text(text));
        }
    }

    #[test]
    fn extended_flag_is_set_only_for_right_control_and_alt() {
        for vk in [VK_RCONTROL, VK_RMENU] {
            // SAFETY: `key` always constructs keyboard INPUT events.
            let down = unsafe { key(vk, false).Anonymous.ki };
            let up = unsafe { key(vk, true).Anonymous.ki };
            assert_eq!((down.wVk, down.dwFlags), (vk, KEYEVENTF_EXTENDEDKEY));
            assert_eq!((up.wVk, up.dwFlags), (vk, KEYEVENTF_KEYUP | KEYEVENTF_EXTENDEDKEY));
        }
        for vk in [VK_LCONTROL, VK_LMENU, VK_LSHIFT, VK_RSHIFT, VK_C] {
            // SAFETY: `key` always constructs keyboard INPUT events.
            let down = unsafe { key(vk, false).Anonymous.ki };
            let up = unsafe { key(vk, true).Anonymous.ki };
            assert_eq!((down.wVk, down.dwFlags), (vk, KEYBD_EVENT_FLAGS(0)));
            assert_eq!((up.wVk, up.dwFlags), (vk, KEYEVENTF_KEYUP));
        }
    }

    #[test]
    fn modifier_releases_use_side_specific_vks_and_generic_hotkey_slots() {
        assert!(modifier_releases(|_| false).is_empty());
        let releases = modifier_releases(|vk| vk == VK_RSHIFT || vk == VK_RMENU);
        assert_eq!(releases.len(), 2);
        // SAFETY: `modifier_releases` constructs keyboard INPUT events.
        let shift = unsafe { releases[0].0.Anonymous.ki };
        let alt = unsafe { releases[1].0.Anonymous.ki };
        assert_eq!((shift.wVk, shift.dwFlags, releases[0].1), (VK_RSHIFT, KEYEVENTF_KEYUP, VK_SHIFT));
        assert_eq!((alt.wVk, alt.dwFlags, releases[1].1), (VK_RMENU, KEYEVENTF_KEYUP | KEYEVENTF_EXTENDEDKEY, VK_MENU));
    }

    #[test]
    fn copy_inputs_reuses_held_ctrl_or_wraps_c_in_ctrl() {
        let keys = |inputs: Vec<INPUT>| -> Vec<(VIRTUAL_KEY, KEYBD_EVENT_FLAGS)> {
            inputs
                .into_iter()
                .map(|i| {
                    // SAFETY: `copy_inputs` constructs keyboard INPUT events.
                    let ki = unsafe { i.Anonymous.ki };
                    (ki.wVk, ki.dwFlags)
                })
                .collect()
        };
        assert_eq!(keys(copy_inputs(true)), [(VK_C, KEYBD_EVENT_FLAGS(0)), (VK_C, KEYEVENTF_KEYUP)]);
        assert_eq!(
            keys(copy_inputs(false)),
            [
                (VK_CONTROL, KEYBD_EVENT_FLAGS(0)),
                (VK_C, KEYBD_EVENT_FLAGS(0)),
                (VK_C, KEYEVENTF_KEYUP),
                (VK_CONTROL, KEYEVENTF_KEYUP),
            ]
        );
    }
}
