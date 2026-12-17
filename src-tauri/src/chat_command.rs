//! Chat commands (Options → Chat commands): one key types a chat command (/hideout) in the game
//! and sends it, like Exiled Exchange does.
//!
//! NOT compliant with GGG's rule "one key press = one action in the game": it presses Enter,
//! pastes the command and presses Enter again. Off by default; the user turns it on, after a
//! warning, at their own risk. The rest of LazyPoe2 keeps to the rule.

use std::thread::sleep;
use std::time::Duration;

use windows::Win32::System::DataExchange::GetClipboardSequenceNumber;
use windows::Win32::UI::Input::KeyboardAndMouse::{INPUT, SendInput, VK_CONTROL, VK_MENU, VK_RETURN, VK_SHIFT, VK_V};

use crate::FlagGuard;
use crate::item_copy::key;
use crate::win::is_key_down;

/// Time for the game to read the pasted text before the clipboard gets the user's text back.
const PASTE_DELAY: Duration = Duration::from_millis(150);

trait ClipboardOps {
    fn get_text(&mut self) -> Option<String>;
    fn set_text(&mut self, text: String) -> Result<(), String>;
    fn seq(&self) -> u32;
}

struct SystemClipboard(arboard::Clipboard);

impl ClipboardOps for SystemClipboard {
    fn get_text(&mut self) -> Option<String> {
        self.0.get_text().ok()
    }

    fn set_text(&mut self, text: String) -> Result<(), String> {
        self.0.set_text(text).map_err(|e| e.to_string())
    }

    fn seq(&self) -> u32 {
        // SAFETY: plain Windows call, no arguments.
        unsafe { GetClipboardSequenceNumber() }
    }
}

fn should_restore_clipboard(seq_after_set: u32, seq_now: u32, current_text: Option<&str>, command: &str) -> bool {
    if seq_after_set != 0 && seq_now != 0 && seq_now != seq_after_set {
        return false;
    }
    current_text == Some(command)
}

fn restore_if_unchanged(clipboard: &mut impl ClipboardOps, previous: Option<String>, seq_after_set: u32, command: &str) {
    let Some(previous) = previous else { return };
    let seq_now = clipboard.seq();
    if seq_after_set != 0 && seq_now != 0 && seq_now != seq_after_set {
        return;
    }
    let current = clipboard.get_text();
    if should_restore_clipboard(seq_after_set, seq_now, current.as_deref(), command) {
        let _ = clipboard.set_text(previous);
    }
}

fn send_with<C: ClipboardOps>(
    clipboard: &mut C,
    command: &str,
    dispatch: impl FnOnce() -> Result<(), String>,
    wait: impl FnOnce(&mut C),
) -> Result<(), String> {
    let previous = clipboard.get_text();
    clipboard.set_text(command.to_string())?;
    let seq_after_set = clipboard.seq();

    if let Err(err) = dispatch() {
        restore_if_unchanged(clipboard, previous, seq_after_set, command);
        return Err(err);
    }

    wait(clipboard);
    restore_if_unchanged(clipboard, previous, seq_after_set, command);
    Ok(())
}

fn send_paste_inputs() -> Result<(), String> {
    let mut inputs = Vec::new();
    // Modifiers still held from the user's shortcut would change the keys (Alt + Enter: full screen).
    for vk in [VK_CONTROL, VK_MENU, VK_SHIFT] {
        if is_key_down(vk) {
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
    // All at once, like Exiled Exchange: the game reads them in the same frame or so, and the
    // chat opens and closes before it is drawn. One SendInput call keeps them in order, with no
    // other input in between.
    // SAFETY: fully initialised keyboard events.
    let sent = unsafe { SendInput(&inputs, std::mem::size_of::<INPUT>() as i32) };
    if sent as usize != inputs.len() {
        return Err(format!("{sent} of {} key events sent", inputs.len()));
    }
    Ok(())
}

/// Types `command` in the game's chat and sends it. The user's clipboard text is restored afterwards
/// unless something else changed the clipboard in the meantime.
pub fn send(command: &str) -> Result<(), String> {
    let Some(_guard) = FlagGuard::acquire(&crate::COPYING) else {
        return Err("another clipboard action is in progress".into());
    };
    let mut clipboard = SystemClipboard(arboard::Clipboard::new().map_err(|e| e.to_string())?);
    send_with(&mut clipboard, command, send_paste_inputs, |_| sleep(PASTE_DELAY))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::AtomicBool;

    struct FakeClipboard {
        text: Option<String>,
        seq: u32,
    }

    impl FakeClipboard {
        fn new(text: Option<&str>, seq: u32) -> Self {
            Self { text: text.map(String::from), seq }
        }

        fn external_copy(&mut self, text: &str) {
            self.text = Some(text.into());
            self.seq = self.seq.saturating_add(1);
        }
    }

    impl ClipboardOps for FakeClipboard {
        fn get_text(&mut self) -> Option<String> {
            self.text.clone()
        }

        fn set_text(&mut self, text: String) -> Result<(), String> {
            self.text = Some(text);
            if self.seq != 0 {
                self.seq = self.seq.saturating_add(1);
            }
            Ok(())
        }

        fn seq(&self) -> u32 {
            self.seq
        }
    }

    #[test]
    fn restores_previous_clipboard_on_success_and_send_error() {
        let mut cb = FakeClipboard::new(Some("user text"), 10);
        send_with(&mut cb, "/hideout", || Ok(()), |_| {}).unwrap();
        assert_eq!(cb.text.as_deref(), Some("user text"));

        let mut cb_err = FakeClipboard::new(Some("user text"), 10);
        let err = send_with(&mut cb_err, "/hideout", || Err("0 of 8 key events sent".into()), |_| {}).unwrap_err();
        assert!(err.contains("key events sent"));
        assert_eq!(cb_err.text.as_deref(), Some("user text"));
    }

    #[test]
    fn never_overwrites_text_copied_during_delay() {
        let mut cb = FakeClipboard::new(Some("old text"), 10);
        send_with(
            &mut cb,
            "/hideout",
            || Ok(()),
            |c| c.external_copy("newly copied text"),
        )
        .unwrap();
        assert_eq!(cb.text.as_deref(), Some("newly copied text"));

        // Even when clipboard sequence numbers are unavailable (0), changed content is not overwritten.
        let mut cb_no_seq = FakeClipboard::new(Some("old text"), 0);
        send_with(
            &mut cb_no_seq,
            "/hideout",
            || Ok(()),
            |c| c.text = Some("newly copied text".into()),
        )
        .unwrap();
        assert_eq!(cb_no_seq.text.as_deref(), Some("newly copied text"));
    }

    #[test]
    fn concurrent_clipboard_guard_blocks_overlapping_send() {
        static TEST_BUSY: AtomicBool = AtomicBool::new(false);
        let held = FlagGuard::acquire(&TEST_BUSY).expect("first acquires guard");
        assert!(FlagGuard::acquire(&TEST_BUSY).is_none());
        drop(held);
        assert!(FlagGuard::acquire(&TEST_BUSY).is_some());
    }
}
