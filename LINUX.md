# LazyPoe2 on Linux

LazyPoe2 runs on Linux under **Hyprland 0.55 or later** (the versions with the Lua
config), with the game on Steam (Proton) or under Wine. Other desktops (GNOME, KDE,
Sway, X11) aren't supported yet: Wayland gives an app no standard way to see other
windows, the cursor or the keyboard, so this port asks Hyprland itself.

## Install what it needs

```sh
sudo pacman -S --needed webkit2gtk-4.1 gtk-layer-shell libayatana-appindicator xorg-xwayland grim tesseract tesseract-data-eng
```

`gtk-layer-shell` makes the overlay a layer-shell surface: above the fullscreen game, and
clicked without taking the keyboard from it. Without it the overlay is a normal window, and
clicking it takes the focus from the game (which closes the overlay). `grim` and `tesseract`
are only for the screen read (Alt + B, experimental). Add
`tesseract-data-fra` for French.

## Build and run

You need Rust (`rustup`, or `mise use -g rust@stable`) and Node.js.

```sh
npm ci
npx tauri build --no-bundle          # the app: src-tauri/target/release/lazy-poe2
./src-tauri/target/release/lazy-poe2
```

For development: `npx tauri dev`.

The app starts in the tray. Start the game, hover an item and press **Alt + V**.

## How it works

Everything Windows gives the app through Win32, Hyprland gives through its IPC socket
(`$XDG_RUNTIME_DIR/hypr/$HYPRLAND_INSTANCE_SIGNATURE/.socket.sock`, Lua in the
compositor, well under a millisecond per query):

| Windows | Linux (Hyprland) |
|---|---|
| `FindWindow("Path of Exile 2")` | the window of class `steam_app_2694490` (Proton), or an XWayland window titled `Path of Exile 2` (Wine) |
| `GetForegroundWindow`, `GetCursorPos`, `GetAsyncKeyState` | `hl.get_active_window()`, `hl.get_cursor_pos()`, `hl.is_key_down()` (physical keys); mouse buttons through non-consuming bindings |
| `RegisterHotKey` (only while the game is in front) | `hl.bind()` / `hl.unbind()` while the game is in front; each binding sends a custom event back on the event socket |
| `SendInput` Ctrl + C | `hl.dsp.send_key_state` to the game window |
| `GetClipboardSequenceNumber` | X11 XFixes clipboard owner changes (the game runs under XWayland): the clipboard isn't read until it changed, then read once |
| `WS_EX_NOACTIVATE`, `HWND_TOPMOST`, `SetWindowPos` | layer-shell surfaces (gtk-layer-shell, overlay layer, no keyboard unless a box to type in has it), placed with margins; the price labels let every click through. Without gtk-layer-shell: window rules and `hl.dsp.window.move` / `resize` |
| dragging the overlay (the page moves its window) | the app moves it with the cursor until the button is released (a Wayland page can't move its window) |
| Windows OCR | `grim` + `tesseract` |
| DPAPI (trade-site login) | a file only your user can read (mode 600), not encrypted |

The app's key bindings are written without spaces (`ALT+code:55`), so removing them
never removes a binding of your own (`ALT + V`). They're removed when the app quits,
and made again after a Hyprland config reload.

GGG's rules still hold: one key press = one action in the game (the item copy), the
clipboard read once per key press, no game memory, no network traffic.

## Known gaps

- **Not yet tried with the real game in all setups.** The whole chain (shortcut,
  Ctrl + C, clipboard, overlay) was tested against a stand-in window; please report
  what happens in the game: the overlay over a fullscreen game, the copy from Proton.
- Mouse-button shortcuts go through Hyprland bindings: untested.
- The overlay can't be resized from its edges (layer-shell surfaces have no window frame).
- The screen read (tesseract) is less tested than Windows' OCR.
- Some texts in the app still say "Windows" (Start with Windows, Windows OCR…).
- Updates: there are no Linux builds in the releases, so the update check finds none.
- NVIDIA: the app turns off WebKitGTK's DMA-BUF renderer itself (it ends the app with
  "Error 71 (Protocol error) dispatching to Wayland display").

## Open bug: the overlay stops being drawn (work in progress)

In play (fullscreen game, NVIDIA, Hyprland), the overlay works for a while, then turns
invisible: only a button under the cursor shows now and then, it still takes clicks, and
Alt + V doesn't bring it back. Dragging it brings this on sooner.

Tried so far, none enough in play:

- WebKitGTK's DMA-BUF renderer off (needed anyway on NVIDIA: protocol error 71) and its
  accelerated compositing off (`WEBKIT_DISABLE_COMPOSITING_MODE`), set in `main.rs`.
- The overlay as a layer surface mapped once: hidden off screen instead of unmapped.
- Now (commit 2e6d007): one layer over the game's monitor, never moved or remapped; the page
  moves inside it (GTK margins), input region = the page, full redraw on each change.

Scripted tests (below) pass, but the user still sees it in play, so the scripts miss what
triggers it. Next to look at: GTK/WebKit frame scheduling for a layer over a fullscreen game
(frame callbacks), the web process' page visibility, and whether real mouse input (not the
scripted cursor moves) is the trigger. A recording of the screen while it happens helped.

Test hooks (only with `LAZYPOE2_TEST=<file>` set): Hyprland custom events
`lazypoe2>>test>>drag|pin|resize|nudge|where` (`where` writes the page's rectangle to the file).

## Troubleshooting

- *Options → About → Record a problem* writes every key, focus change and copy to its
  report, as on Windows.
- The log: `~/.local/share/com.lazypoe2.app/logs/lazypoe2.log`.
- `hyprctl binds` lists the app's bindings (dispatcher `__lua`) while the game is in front.
