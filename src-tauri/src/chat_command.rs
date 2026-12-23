//! Chat commands (Options → Chat commands): one key press (/hideout) or one click (/played, the
//! Wealth panel's button) types a chat command in the game and sends it, like Exiled Exchange does.
//! The commands are constants of the callers: no window can have other text typed.
//!
//! It presses Enter, pastes the command and presses Enter again, once: one press or click, one
//! command. GGG's developer docs: "sending a single chat message or command counts as one action"
//! (https://www.pathofexile.com/developer/docs). Off by default, each with its own switch.

use std::thread::sleep;
use std::time::Duration;

use windows::Win32::UI::Input::KeyboardAndMouse::{
    INPUT, SendInput, VIRTUAL_KEY, VK_CONTROL, VK_LCONTROL, VK_LMENU, VK_LSHIFT, VK_RCONTROL, VK_RETURN, VK_RMENU,
    VK_RSHIFT, VK_V,
};

use crate::item_copy::key;
use crate::win::{is_game_focused, is_key_down};

/// Time for the game to read the pasted text before the clipboard gets the user's text back.
const PASTE_DELAY: Duration = Duration::from_millis(150);
const BUSY: &str = "Another clipboard action is in progress";
const NOT_IN_GAME: &str = "the game isn't in front, nothing was typed";
/// Side-specific modifiers to release before opening chat so a held shortcut key cannot alter Enter.
const MODIFIERS: [VIRTUAL_KEY; 6] = [VK_LCONTROL, VK_RCONTROL, VK_LMENU, VK_RMENU, VK_LSHIFT, VK_RSHIFT];

/// Restores the user's clipboard text on drop (while still holding `COPYING`), unless another copy overwrote it.
struct RestoreClipboard<'a> {
    sequence: u32,
    command: &'a str,
    previous: Option<String>,
}

impl Drop for RestoreClipboard<'_> {
    fn drop(&mut self) {
        if let Some(previous) = &self.previous {
            restore_if_owned(self.sequence, self.command, previous);
        }
    }
}

/// Builds the key events to release any held modifiers, open chat, paste and send.
fn build_inputs(down: impl Fn(VIRTUAL_KEY) -> bool) -> Vec<INPUT> {
    let mut inputs = Vec::new();
    // Modifiers still held from the user's shortcut would change the keys (Alt + Enter: full screen).
    for vk in MODIFIERS {
        if down(vk) {
            inputs.push(key(vk, true));
        }
    }
    inputs.extend([
        key(VK_RETURN, false),
        key(VK_RETURN, true),
        key(VK_CONTROL, false),
        key(VK_V, false),
        key(VK_V, true),
        key(VK_CONTROL, true),
        key(VK_RETURN, false),
        key(VK_RETURN, true),
    ]);
    inputs
}

/// Types `command` in the game's chat and sends it. The user's clipboard text is restored afterwards.
pub fn send(command: &str) -> Result<(), String> {
    // Held until the user's text is back: a second command or an item copy in between would
    // save the command as the user's text.
    let _busy = crate::Busy::start(&crate::COPYING).ok_or(BUSY)?;
    if !is_game_focused() {
        return Err(NOT_IN_GAME.into());
    }
    let _restore = {
        let _guard = clipboard_win::Clipboard::new_attempts(10).map_err(|_| "Clipboard is busy".to_string())?;
        let mut bytes = Vec::new();
        let previous = clipboard_win::raw::get_string(&mut bytes).ok().and_then(|_| String::from_utf8(bytes).ok());
        clipboard_win::raw::set_string(command).map_err(|_| "Could not write the chat command to the clipboard".to_string())?;
        // SAFETY: metadata only; lock keeps the command and its sequence together.
        let sequence = unsafe { windows::Win32::System::DataExchange::GetClipboardSequenceNumber() };
        RestoreClipboard { sequence, command, previous }
    };
    let inputs = build_inputs(is_key_down);
    // The last check before typing: never into another application.
    if !is_game_focused() {
        return Err(NOT_IN_GAME.into());
    }
    // All at once, like Exiled Exchange: the game reads them in the same frame or so, and the
    // chat opens and closes before it is drawn. One SendInput call keeps them in order, with no
    // other input in between.
    // SAFETY: fully initialised keyboard events.
    let sent = unsafe { SendInput(&inputs, std::mem::size_of::<INPUT>() as i32) };
    // Restore after partial SendInput too, once the game has had time to consume any paste.
    sleep(PASTE_DELAY);
    if sent as usize != inputs.len() {
        return Err(format!("{sent} of {} key events sent", inputs.len()));
    }
    Ok(())
}

fn restore_if_owned(sequence: u32, command: &str, previous: &str) {
    // Keep the clipboard locked across comparison and replacement: no concurrent copy can
    // slip between them. Failure to acquire it leaves the user's clipboard untouched.
    let Ok(_guard) = clipboard_win::Clipboard::new_attempts(10) else { return };
    // SAFETY: metadata only, with the clipboard locked.
    if unsafe { windows::Win32::System::DataExchange::GetClipboardSequenceNumber() } != sequence { return; }
    let mut current = Vec::new();
    if clipboard_win::raw::get_string(&mut current).is_ok() && current == command.as_bytes() {
        let _ = clipboard_win::raw::set_string(previous);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use windows::Win32::UI::Input::KeyboardAndMouse::{KEYBD_EVENT_FLAGS, KEYEVENTF_EXTENDEDKEY, KEYEVENTF_KEYUP};

    /// Tests run with the game not in front: nothing may reach the clipboard or the keyboard.
    #[test]
    fn sends_nothing_during_a_copy_or_outside_the_game() {
        let copy = crate::Busy::start(&crate::COPYING).unwrap();
        assert_eq!(send("/hideout").unwrap_err(), BUSY);
        drop(copy);
        // With the game open (a local run), the next send could reach it: stop here.
        if crate::win::find_game_window().is_some() {
            return;
        }
        assert_eq!(send("/hideout").unwrap_err(), NOT_IN_GAME);
        // The refused command freed the flag: the next copy may start.
        assert!(crate::Busy::start(&crate::COPYING).is_some());
    }

    #[test]
    fn releases_side_specific_modifiers_with_extended_flag_on_right_ctrl_and_alt() {
        let plain = build_inputs(|_| false);
        assert_eq!(plain.len(), 8);
        // SAFETY: `build_inputs` always constructs keyboard INPUT events.
        let first = unsafe { plain[0].Anonymous.ki };
        assert_eq!((first.wVk, first.dwFlags), (VK_RETURN, KEYBD_EVENT_FLAGS(0)));

        let all = build_inputs(|_| true);
        assert_eq!(all.len(), 14);
        let expected = [
            (VK_LCONTROL, KEYEVENTF_KEYUP),
            (VK_RCONTROL, KEYEVENTF_KEYUP | KEYEVENTF_EXTENDEDKEY),
            (VK_LMENU, KEYEVENTF_KEYUP),
            (VK_RMENU, KEYEVENTF_KEYUP | KEYEVENTF_EXTENDEDKEY),
            (VK_LSHIFT, KEYEVENTF_KEYUP),
            (VK_RSHIFT, KEYEVENTF_KEYUP),
        ];
        for (input, (vk, flags)) in all.iter().zip(expected) {
            // SAFETY: `build_inputs` always constructs keyboard INPUT events.
            let ki = unsafe { input.Anonymous.ki };
            assert_eq!((ki.wVk, ki.dwFlags), (vk, flags));
        }
    }
}
