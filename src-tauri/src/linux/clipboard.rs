//! Clipboard change counter, the Linux stand-in for Windows' clipboard sequence number: X11's
//! XFixes extension says when the clipboard gets a new owner (the game copying an item: it runs
//! under XWayland), without reading what's on it. The text is then read once, by `item_copy`.

use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Once, mpsc};
use std::time::Duration;

use x11rb::connection::Connection;
use x11rb::protocol::Event;
use x11rb::protocol::xfixes::{ConnectionExt as _, SelectionEventMask};
use x11rb::protocol::xproto::ConnectionExt as _;

static COUNTER: AtomicU32 = AtomicU32::new(0);
static START: Once = Once::new();

/// Starts watching the clipboard (once). Returns when the watch is in place, or failed.
pub fn start() {
    START.call_once(|| {
        let (ready, wait) = mpsc::channel::<Result<(), String>>();
        std::thread::spawn(move || {
            if let Err(e) = watch(&ready) {
                let _ = ready.send(Err(e));
            }
        });
        match wait.recv_timeout(Duration::from_secs(2)) {
            Ok(Ok(())) => {}
            Ok(Err(e)) => crate::log::line(format!("[clipboard] can't watch the clipboard: {e}")),
            Err(_) => crate::log::line("[clipboard] the clipboard watch didn't start in time"),
        }
    });
}

/// Goes up each time something is copied (the clipboard itself isn't read).
pub fn sequence() -> u32 {
    start();
    COUNTER.load(Ordering::SeqCst)
}

fn watch(ready: &mpsc::Sender<Result<(), String>>) -> Result<(), String> {
    let (conn, screen) = x11rb::connect(None).map_err(|e| format!("no X server (XWayland): {e}"))?;
    let root = conn.setup().roots[screen].root;
    conn.xfixes_query_version(5, 0).map_err(|e| e.to_string())?.reply().map_err(|e| format!("no XFixes: {e}"))?;
    let clipboard =
        conn.intern_atom(false, b"CLIPBOARD").map_err(|e| e.to_string())?.reply().map_err(|e| e.to_string())?.atom;
    let mask = SelectionEventMask::SET_SELECTION_OWNER
        | SelectionEventMask::SELECTION_WINDOW_DESTROY
        | SelectionEventMask::SELECTION_CLIENT_CLOSE;
    conn.xfixes_select_selection_input(root, clipboard, mask).map_err(|e| e.to_string())?;
    conn.flush().map_err(|e| e.to_string())?;
    let _ = ready.send(Ok(()));
    loop {
        match conn.wait_for_event() {
            Ok(Event::XfixesSelectionNotify(e)) if e.selection == clipboard => {
                COUNTER.fetch_add(1, Ordering::SeqCst);
            }
            Ok(_) => {}
            Err(e) => {
                crate::log::line(format!("[clipboard] X connection lost: {e}"));
                return Ok(());
            }
        }
    }
}

/// The clipboard lent to a chat command: the user's own text comes back afterwards.
pub struct ClipboardLoan {
    clipboard: arboard::Clipboard,
    previous: Option<String>,
}

impl ClipboardLoan {
    /// Puts `command` in the clipboard, keeping the text it held.
    pub fn put(command: &str) -> Result<Self, String> {
        let mut clipboard = arboard::Clipboard::new().map_err(|e| e.to_string())?;
        let previous = clipboard.get_text().ok();
        clipboard.set_text(command.to_string()).map_err(|e| e.to_string())?;
        Ok(Self { clipboard, previous })
    }

    /// Gives the user's text back, unless something else was copied meanwhile.
    pub fn restore(mut self, command: &str) {
        if let Some(previous) = self.previous.take()
            && self.clipboard.get_text().is_ok_and(|current| current == command)
        {
            let _ = self.clipboard.set_text(previous);
        }
    }
}
