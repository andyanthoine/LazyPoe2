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

- **Tried in the game on one setup so far:** Arch (Omarchy), Hyprland 0.56.2, NVIDIA
  RTX 4080, WebKitGTK 2.54, the game under Proton, fullscreen. The mod check, the overlay
  over the game, dragging and pinning it work there. Other setups: please report.
- Holding Alt (the keep-open key) to keep the overlay open while moving away: untested;
  the "Mod check (stays open)" shortcut doesn't need it.
- Mouse-button shortcuts go through Hyprland bindings: untested.
- The overlay can't be resized from its edges (layer-shell surfaces have no window frame).
- The screen read (tesseract) is less tested than Windows' OCR.
- The options window doesn't close by itself when another window takes the focus, as it does on
  Windows: in Hyprland the focus follows the mouse by default, and file dialogs belong to
  another process, so it would close while in use.
- Some texts in the app still say "Windows" (Start with Windows, Windows OCR…).
- Updates: there are no Linux builds in the releases, so the update check finds none.
- NVIDIA: the app keeps WebKitGTK's DMA-BUF renderer off the GPU buffers itself (they end the
  app with "Error 71 (Protocol error) dispatching to Wayland display"): see Overlay drawing.

## Overlay drawing

Each overlay window is one transparent layer surface over the game's monitor, mapped once and
never moved, resized or unmapped: the page moves inside it (GTK margins), and only the page
takes the mouse (input region). Moving or remapping the surface itself left WebKit not drawing
the page after a while.

WebKit's accelerated compositing stays on. Without it (`WEBKIT_DISABLE_COMPOSITING_MODE=1`), a
page that changes size, as it does for nearly every item checked, is only repainted where its
content changes: the overlay shows a few icons or a hovered button and is otherwise invisible.

On NVIDIA, WebKitGTK's DMA-BUF renderer ends the app (Wayland protocol error 71). From
WebKitGTK 2.54, the usual way round it (`WEBKIT_DISABLE_DMABUF_RENDERER=1`) sends each frame
with only what changed in it, and a transparent window then shows only a hovered line: the
overlay vanished as soon as the mouse went over it. `main.rs` sets
`WEBKIT_DMABUF_RENDERER_FORCE_SHM=1` instead (WebKitGTK 2.44 and later; whole frames, through
shared memory), and the old variable on older WebKitGTK. Either variable set by the user wins.

Test hooks (only with `LAZYPOE2_TEST=<file>` set): Hyprland custom events
`lazypoe2>>test>>drag|pin|resize|nudge|poke|where` (`where` writes the page's rectangle to the
file; `poke` outlines a button from inside the page, a small repaint as a hover makes).
Check items of different sizes: one item over and over never shows the bug above.

## Troubleshooting

- *Options → About → Record a problem* writes every key, focus change and copy to its
  report, as on Windows.
- The log: `~/.local/share/com.lazypoe2.app/logs/lazypoe2.log`.
- `hyprctl binds` lists the app's bindings (dispatcher `__lua`) while the game is in front.
