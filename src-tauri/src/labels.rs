//! Price labels drawn over the game, beside the lines a screen read found (the Runeshape
//! tome's runes…): a transparent window the mouse goes through, kept until those lines leave
//! the screen. Nothing is sent to the game.

use serde::{Deserialize, Serialize};
use std::sync::atomic::{AtomicU64, Ordering};
static SESSION: AtomicU64 = AtomicU64::new(0);
pub fn begin_session() -> u64 { SESSION.fetch_add(1, Ordering::SeqCst) + 1 }
pub fn session_current(session: u64) -> bool { SESSION.load(Ordering::SeqCst) == session }
use tauri::{AppHandle, Emitter, Manager};

use crate::{ocr, win};

pub const LABELS: &str = "labels";

/// One label: its text at the right of a line read, in screen pixels.
#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct Label {
    pub x: i32,
    pub y: i32,
    pub height: i32,
    pub text: String,
    /// Greyed: a reward without a price ("no price").
    #[serde(default)]
    pub muted: bool,
    /// The note of a list read again by itself: a green "OCR ON" dot shows it's running.
    #[serde(default)]
    pub live: bool,
    /// The most expensive line of the list: drawn in the chosen colour.
    #[serde(default)]
    pub best: bool,
}

/// The screen area to read again, in screen pixels.
#[derive(Clone, Copy, Debug, Deserialize, Serialize)]
pub struct Area {
    pub x: i32,
    pub y: i32,
    pub width: i32,
    pub height: i32,
}

#[derive(Clone, Serialize)]
struct LabelsEvent {
    /// Positions relative to the labels window (the game's client area).
    labels: Vec<Label>,
    /// The lines' area, for the window to check they're still there; screen pixels.
    watch: Option<Area>,
    /// The names read, to find them again.
    names: Vec<String>,
}

/// Shows the labels over the game window, the mouse going through them.
#[tauri::command]
pub fn show_labels(app: AppHandle, labels: Vec<Label>, watch: Area, names: Vec<String>, session: u64) -> Result<(), String> {
    if !session_current(session) || !win::is_game_focused() { return Err("expired screen read".into()); }
    let reference = signature(&ocr::capture(win::Rect { left: watch.x, top: watch.y, width: watch.width, height: watch.height })?);
    let window = app.get_webview_window(LABELS).ok_or("labels window missing")?;
    let game = win::game_client_rect().ok_or("no game window")?;
    let relative = labels.into_iter().map(|l| Label { x: l.x - game.left, y: l.y - game.top, ..l }).collect();
    let _ = app.emit_to(LABELS, "labels", LabelsEvent { labels: relative, watch: Some(watch), names });
    // Over the game's area, click-through (transparent to the mouse) and never activated: the
    // game keeps the focus and every click.
    win::show_click_through(&window, game)?;
    let watcher = app.clone();
    std::thread::spawn(move || {
        // Linux: a screen capture has our labels in it. Once they're drawn, the area with them is
        // what it's compared to.
        #[cfg(target_os = "linux")]
        let reference = {
            std::thread::sleep(std::time::Duration::from_millis(400));
            if !session_current(session) { return; }
            let drawn = ocr::capture(win::Rect { left: watch.x, top: watch.y, width: watch.width, height: watch.height })
                .map(|image| signature(&image)).unwrap_or_default();
            if !same_under_labels(&reference, &drawn) { hide_labels(watcher); return; }
            drawn
        };
        let mut changed = 0;
        while session_current(session) {
            std::thread::sleep(std::time::Duration::from_millis(250));
            if !session_current(session) { return; }
            let unchanged = win::is_game_focused() && ocr::capture(win::Rect { left: watch.x, top: watch.y, width: watch.width, height: watch.height })
                .map(|image| signature_difference(&reference, &signature(&image)) < 8.0).unwrap_or(false);
            changed = if unchanged { 0 } else { changed + 1 };
            if changed >= 2 && session_current(session) { hide_labels(watcher); return; }
        }
    });
    crate::debug::line("[labels] shown");
    Ok(())
}

#[tauri::command]
pub fn hide_labels(app: AppHandle) {
    begin_session();
    let _ = app.emit("ocr-cancelled", ());
    if let Some(window) = app.get_webview_window(LABELS) {
        win::hide_window(&window);
        let _ = app.emit_to(LABELS, "labels", LabelsEvent { labels: Vec::new(), watch: None, names: Vec::new() });
        crate::debug::line("[labels] hidden");
    }
}

#[derive(Serialize)]
pub struct RegionRead {
    /// The game is in front: when it isn't, nothing is read.
    focused: bool,
    lines: Vec<ocr::Line>,
}

/// Legacy tracking commands cannot capture the screen without a manual key press.
#[tauri::command]
pub async fn region_signature(area: Area) -> Result<Vec<u8>, String> {
    let _ = area;
    Ok(Vec::new())
}

#[tauri::command]
pub async fn read_region(area: Area) -> Result<RegionRead, String> {
    let _ = area;
    Ok(RegionRead { focused: false, lines: Vec::new() })
}

fn signature(image: &ocr::Image) -> Vec<u8> {
    let mut sums = vec![0u64; 24 * 24];
    let mut counts = vec![0u64; 24 * 24];
    let (w, h) = (image.width.max(1), image.height.max(1));
    for y in (0..h).step_by(2) {
        for x in (0..w).step_by(2) {
            let cell = (y * 24 / h * 24 + x * 24 / w) as usize;
            let i = ((y * w + x) * 4) as usize;
            sums[cell] += (image.pixels[i] as u64 * 29 + image.pixels[i+1] as u64 * 150 + image.pixels[i+2] as u64 * 77) >> 8;
            counts[cell] += 1;
        }
    }
    sums.iter().zip(counts).map(|(sum, count)| sum.checked_div(count).unwrap_or(0) as u8).collect()
}
fn signature_difference(a: &[u8], b: &[u8]) -> f64 {
    if a.is_empty() || a.len() != b.len() { return f64::INFINITY; }
    a.iter().zip(b).map(|(a,b)| (*a as f64 - *b as f64).abs()).sum::<f64>() / a.len() as f64
}
/// Linux: whether the area is the same one with our labels now drawn on it. They cover some of its
/// cells; a page closed meanwhile changes nearly all of them.
#[cfg(target_os = "linux")]
fn same_under_labels(before: &[u8], after: &[u8]) -> bool {
    let same = before.iter().zip(after).filter(|(a, b)| a.abs_diff(**b) < 8).count();
    !before.is_empty() && before.len() == after.len() && same * 3 >= before.len()
}
#[cfg(test)]
mod lifecycle_tests {
    use super::*;
    #[cfg(target_os = "linux")]
    #[test]
    fn labels_drawn_on_the_area_are_not_a_change_of_page() {
        let before = vec![20u8; 576];
        let mut labelled = before.clone();
        labelled[..280].fill(90);
        assert!(same_under_labels(&before, &labelled));
        assert!(!same_under_labels(&before, &[90; 576]));
        assert!(!same_under_labels(&before, &[]));
    }
    #[test]
    fn visual_change_and_invalid_samples_are_conservative() {
        assert_eq!(signature_difference(&[10,20], &[10,20]), 0.0);
        assert!(signature_difference(&[10,20], &[30,40]) >= 8.0);
        assert!(signature_difference(&[], &[]).is_infinite());
    }
    #[test]
    fn a_closed_session_cannot_publish_late_results() {
        let old = begin_session();
        begin_session();
        assert!(!session_current(old));
    }
}
