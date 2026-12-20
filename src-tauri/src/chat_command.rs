//! Chat commands (Options → Chat commands): one key types a chat command (/hideout) in the game
//! and sends it, like Exiled Exchange does.
//!
//! NOT compliant with GGG's rule "one key press = one action in the game": it presses Enter,
//! pastes the command and presses Enter again. Off by default; the user turns it on, after a
//! warning, at their own risk. The rest of LazyPoe2 keeps to the rule.

use std::thread::sleep;
use std::time::Duration;

use crate::win::{ClipboardLoan, is_key_down, send_keys, vk};

/// Time for the game to read the pasted text before the clipboard gets the user's text back.
const PASTE_DELAY: Duration = Duration::from_millis(150);

/// Types `command` in the game's chat and sends it. The user's clipboard text is restored afterwards.
pub fn send(command: &str) -> Result<(), String> {
    let clipboard = ClipboardLoan::put(command)?;
    let mut inputs = Vec::new();
    // Modifiers still held from the user's shortcut would change the keys (Alt + Enter: full screen).
    for key in [vk::CONTROL, vk::MENU, vk::SHIFT] {
        if is_key_down(key) {
            inputs.push((key, true));
        }
    }
    inputs.extend([
        (vk::RETURN, false),
        (vk::RETURN, true),
        (vk::CONTROL, false),
        (vk::V, false),
        (vk::V, true),
        (vk::CONTROL, true),
        (vk::RETURN, false),
        (vk::RETURN, true),
    ]);
    // All at once, like Exiled Exchange: the game reads them in the same frame or so, and the
    // chat opens and closes before it is drawn. One SendInput call keeps them in order, with no
    // other input in between.
    let sent = send_keys(&inputs);
    // Restore after a partial send too, once the game has had time to consume any paste.
    sleep(PASTE_DELAY);
    clipboard.restore(command);
    if sent != inputs.len() {
        return Err(format!("{sent} of {} key events sent", inputs.len()));
    }
    Ok(())
}
