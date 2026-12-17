// No console window, in release and development builds alike. Run from `tauri dev`, the app
// still writes its logs to that terminal (it inherits its output).
#![windows_subsystem = "windows"]

fn main() {
    // Linux with NVIDIA's driver: WebKitGTK's DMA-BUF renderer ends the app with a Wayland
    // protocol error (71) as soon as a window is shown. Its other renderer works.
    #[cfg(target_os = "linux")]
    if std::path::Path::new("/proc/driver/nvidia").exists() && std::env::var_os("WEBKIT_DISABLE_DMABUF_RENDERER").is_none() {
        // SAFETY: first thing in main, before any other thread exists.
        unsafe { std::env::set_var("WEBKIT_DISABLE_DMABUF_RENDERER", "1") };
    }
    // Not WEBKIT_DISABLE_COMPOSITING_MODE: without compositing, a page that changes size (each
    // item checked) is only repainted where it changes, and the overlay turns invisible but for a
    // few icons or a hovered button.
    lazy_poe2_lib::run()
}
