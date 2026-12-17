//! Screen reading: one capture of the game window, read with the OCR engine built into
//! Windows (Windows.Media.Ocr: offline, nothing to install) or, on Linux, with Tesseract (the
//! `tesseract` command and its English data, from the distribution's packages). Only on the
//! user's key press; nothing is sent to the game.

use serde::Serialize;
#[cfg(windows)]
use windows::Globalization::Language;
#[cfg(windows)]
use windows::Graphics::Imaging::{BitmapAlphaMode, BitmapDecoder, BitmapPixelFormat, SoftwareBitmap};
#[cfg(windows)]
use windows::Media::Ocr::OcrEngine;
#[cfg(windows)]
use windows::Storage::Streams::{DataWriter, InMemoryRandomAccessStream};
#[cfg(windows)]
use windows::Win32::Graphics::Gdi::{
    BI_RGB, BITMAPINFO, BITMAPINFOHEADER, BitBlt, CAPTUREBLT, CreateCompatibleBitmap, CreateCompatibleDC,
    DIB_RGB_COLORS, DeleteDC, DeleteObject, GetDC, GetDIBits, ReleaseDC, SRCCOPY, SelectObject,
};
#[cfg(windows)]
use windows::core::{HSTRING, Interface};
#[cfg(windows)]
use windows_future::IAsyncOperation;

use crate::win::Rect;

/// One line of text read, its box in screen pixels.
#[derive(Clone, Debug, Serialize)]
pub struct Line {
    pub text: String,
    pub x: i32,
    pub y: i32,
    pub width: i32,
    pub height: i32,
}

/// An image: BGRA pixels, top row first.
pub struct Image {
    pub width: i32,
    pub height: i32,
    pub pixels: Vec<u8>,
}

/// Copies this part of the screen (what the user sees: the game, under any overlay).
#[cfg(windows)]
pub fn capture(area: Rect) -> Result<Image, String> {
    let (w, h) = (area.width, area.height);
    if w <= 0 || h <= 0 {
        return Err("Nothing to capture.".into());
    }
    let mut pixels = vec![0u8; (w * h * 4) as usize];
    // SAFETY: plain GDI calls; every handle made here is released before returning, and the
    // pixel buffer is exactly w × h × 4 bytes, as the 32-bit top-down DIB asks.
    unsafe {
        let screen = GetDC(None);
        let memory = CreateCompatibleDC(Some(screen));
        let bitmap = CreateCompatibleBitmap(screen, w, h);
        let old = SelectObject(memory, bitmap.into());
        let copied = BitBlt(memory, 0, 0, w, h, Some(screen), area.left, area.top, SRCCOPY | CAPTUREBLT);
        let mut info = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: w,
                biHeight: -h,
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB.0,
                ..Default::default()
            },
            ..Default::default()
        };
        SelectObject(memory, old);
        let rows = GetDIBits(memory, bitmap, 0, h as u32, Some(pixels.as_mut_ptr().cast()), &mut info, DIB_RGB_COLORS);
        let _ = DeleteObject(bitmap.into());
        let _ = DeleteDC(memory);
        ReleaseDC(None, screen);
        copied.map_err(|e| format!("Screen capture failed: {e}"))?;
        if rows != h {
            return Err("Screen capture failed.".into());
        }
    }
    for alpha in pixels.iter_mut().skip(3).step_by(4) {
        *alpha = 255;
    }
    Ok(Image { width: w, height: h, pixels })
}

/// Copies this part of the game window (on Linux, its own pixels: the overlays aren't in it).
#[cfg(target_os = "linux")]
pub fn capture(area: Rect) -> Result<Image, String> {
    if area.width <= 0 || area.height <= 0 {
        return Err("Nothing to capture.".into());
    }
    let pixels = crate::win::capture_game(area)?;
    Ok(Image { width: area.width, height: area.height, pixels })
}

/// A capture for a key press: never a reused screenshot (Linux KDE mode reuses one for a moment).
pub fn capture_fresh(area: Rect) -> Result<Image, String> {
    #[cfg(target_os = "linux")]
    crate::win::forget_capture();
    capture(area)
}

/// The OCR engine for the game's language ("en", "fr"), else for the user's languages.
#[cfg(windows)]
fn engine(language: &str) -> Result<OcrEngine, String> {
    let tags: &[&str] = if language == "fr" { &["fr-FR", "fr"] } else { &["en-US", "en-GB", "en"] };
    for tag in tags {
        if let Ok(lang) = Language::CreateLanguage(&HSTRING::from(*tag))
            && OcrEngine::IsLanguageSupported(&lang).unwrap_or(false)
            && let Ok(engine) = OcrEngine::TryCreateFromLanguage(&lang)
        {
            return Ok(engine);
        }
    }
    OcrEngine::TryCreateFromUserProfileLanguages().map_err(|_| {
        "Windows has no text recognition for your language: add English in Windows' language settings.".to_string()
    })
}

/// Reads the text in the image. `scale`: the image is enlarged this many times first (small
/// game text reads better bigger); the boxes are in the original image's pixels, plus `origin`.
#[cfg(windows)]
pub fn read(image: &Image, language: &str, scale: u32, origin: (i32, i32)) -> Result<Vec<Line>, String> {
    let max = OcrEngine::MaxImageDimension().unwrap_or(4096) as i32;
    let scale = (scale.max(1) as i32).min((max / image.width.max(image.height)).max(1));
    let big = if scale > 1 {
        enlarge(image, scale)
    } else {
        Image { width: image.width, height: image.height, pixels: image.pixels.clone() }
    };
    let bitmap = to_bitmap(&big).map_err(|e| format!("Text recognition failed: {e}"))?;
    let result = engine(language)?
        .RecognizeAsync(&bitmap)
        .and_then(|op| op.join())
        .map_err(|e| format!("Text recognition failed: {e}"))?;
    let mut lines = Vec::new();
    for line in result.Lines().map_err(|e| e.to_string())? {
        let text = line.Text().map(|t| t.to_string_lossy()).unwrap_or_default();
        let (mut x0, mut y0, mut x1, mut y1) = (f32::MAX, f32::MAX, f32::MIN, f32::MIN);
        for word in line.Words().map_err(|e| e.to_string())? {
            if let Ok(r) = word.BoundingRect() {
                x0 = x0.min(r.X);
                y0 = y0.min(r.Y);
                x1 = x1.max(r.X + r.Width);
                y1 = y1.max(r.Y + r.Height);
            }
        }
        if text.trim().is_empty() || x0 > x1 {
            continue;
        }
        let s = scale as f32;
        lines.push(Line {
            text,
            x: origin.0 + (x0 / s) as i32,
            y: origin.1 + (y0 / s) as i32,
            width: ((x1 - x0) / s) as i32,
            height: ((y1 - y0) / s) as i32,
        });
    }
    Ok(lines)
}

/// Reads the image enlarged, then as it is, and keeps both reads' lines: Windows OCR sometimes
/// leaves out a whole line at one scale that it reads at the other (a rune of the Runeshape
/// tome). A line of the second read that overlaps one of the first is left out.
pub fn read_both(image: &Image, language: &str, scale: u32, origin: (i32, i32)) -> Result<Vec<Line>, String> {
    let mut lines = read(image, language, scale, origin)?;
    if scale > 1 {
        let more = read(image, language, 1, origin).unwrap_or_default();
        let extra: Vec<Line> = more.into_iter().filter(|m| !lines.iter().any(|l| overlap(l, m))).collect();
        lines.extend(extra);
        lines.sort_by_key(|l| (l.y, l.x));
    }
    Ok(lines)
}

/// The two lines share a good part of their height and some of their width.
fn overlap(a: &Line, b: &Line) -> bool {
    let shared_h = (a.y + a.height).min(b.y + b.height) - a.y.max(b.y);
    let shared_w = (a.x + a.width).min(b.x + b.width) - a.x.max(b.x);
    shared_h * 2 > a.height.min(b.height) && shared_w > 0
}

/// Each pixel becomes a `scale` × `scale` square.
fn enlarge(image: &Image, scale: i32) -> Image {
    let (w, h) = (image.width * scale, image.height * scale);
    let mut pixels = vec![0u8; (w * h * 4) as usize];
    for y in 0..h {
        let src_row = ((y / scale) * image.width * 4) as usize;
        let dst_row = (y * w * 4) as usize;
        for x in 0..w {
            let s = src_row + ((x / scale) * 4) as usize;
            let d = dst_row + (x * 4) as usize;
            pixels[d..d + 4].copy_from_slice(&image.pixels[s..s + 4]);
        }
    }
    Image { width: w, height: h, pixels }
}

/// Tesseract's language for the game's: French data when installed, else English.
#[cfg(target_os = "linux")]
fn tesseract_language(language: &str) -> Result<&'static str, String> {
    use std::sync::OnceLock;
    static INSTALLED: OnceLock<Result<Vec<String>, String>> = OnceLock::new();
    let installed = INSTALLED
        .get_or_init(|| {
            let out = std::process::Command::new("tesseract").arg("--list-langs").output().map_err(|_| {
                "Screen reading needs Tesseract: install the tesseract package (and its English data: tesseract-data-eng on Arch, tesseract-ocr-eng on Debian/Ubuntu).".to_string()
            })?;
            let text = String::from_utf8_lossy(&out.stdout).into_owned() + &String::from_utf8_lossy(&out.stderr);
            Ok(text.lines().skip(1).map(|l| l.trim().to_string()).collect())
        })
        .clone()?;
    let has = |l: &str| installed.iter().any(|i| i == l);
    if language == "fr" && has("fra") {
        Ok("fra")
    } else if has("eng") {
        Ok("eng")
    } else {
        Err("Tesseract has no English data: install tesseract-data-eng (Arch) or tesseract-ocr-eng (Debian/Ubuntu)."
            .into())
    }
}

/// Reads the text in the image with Tesseract. `scale` and `origin` as on Windows.
#[cfg(target_os = "linux")]
pub fn read(image: &Image, language: &str, scale: u32, origin: (i32, i32)) -> Result<Vec<Line>, String> {
    use std::collections::BTreeMap;
    use std::sync::atomic::{AtomicU64, Ordering};
    static NEXT: AtomicU64 = AtomicU64::new(0);

    let lang = tesseract_language(language)?;
    let scale = scale.clamp(1, 4) as i32;
    let big = if scale > 1 {
        enlarge(image, scale)
    } else {
        Image { width: image.width, height: image.height, pixels: image.pixels.clone() }
    };
    // Grey, and dark text on light: game text is light on dark, Tesseract prefers the other way.
    let mut grey: Vec<u8> = big
        .pixels
        .as_chunks::<4>()
        .0
        .iter()
        .map(|&[b, g, r, _]| ((b as u32 * 29 + g as u32 * 150 + r as u32 * 77) >> 8) as u8)
        .collect();
    let average = grey.iter().map(|&g| g as u64).sum::<u64>() / grey.len().max(1) as u64;
    if average < 128 {
        grey.iter_mut().for_each(|g| *g = 255 - *g);
    }
    let mut pgm = format!("P5\n{} {}\n255\n", big.width, big.height).into_bytes();
    pgm.extend_from_slice(&grey);
    let file = std::env::temp_dir().join(format!(
        "lazypoe2-ocr-{}-{}.pgm",
        std::process::id(),
        NEXT.fetch_add(1, Ordering::SeqCst)
    ));
    std::fs::write(&file, &pgm).map_err(|e| format!("Text recognition failed: {e}"))?;
    let output = std::process::Command::new("tesseract").arg(&file).arg("stdout").args(["-l", lang, "tsv"]).output();
    let _ = std::fs::remove_file(&file);
    let output = output.map_err(|e| format!("Text recognition failed: tesseract didn't run ({e})"))?;
    if !output.status.success() {
        return Err(format!("Text recognition failed: {}", String::from_utf8_lossy(&output.stderr).trim()));
    }

    // TSV: level page block par line word left top width height conf text; level 5 = a word.
    // By (page, block, paragraph, line): its words and their box (left, top, right, bottom).
    type Words = (Vec<String>, i32, i32, i32, i32);
    let mut lines: BTreeMap<(u32, u32, u32, u32), Words> = BTreeMap::new();
    for row in String::from_utf8_lossy(&output.stdout).lines().skip(1) {
        let cols: Vec<&str> = row.split('\t').collect();
        if cols.len() < 12 || cols[0] != "5" || cols[11].trim().is_empty() {
            continue;
        }
        let n = |i: usize| cols[i].parse::<i32>().unwrap_or(0);
        let key = (n(1) as u32, n(2) as u32, n(3) as u32, n(4) as u32);
        let (x0, y0, x1, y1) = (n(6), n(7), n(6) + n(8), n(7) + n(9));
        let entry = lines.entry(key).or_insert((Vec::new(), i32::MAX, i32::MAX, i32::MIN, i32::MIN));
        entry.0.push(cols[11].trim().to_string());
        entry.1 = entry.1.min(x0);
        entry.2 = entry.2.min(y0);
        entry.3 = entry.3.max(x1);
        entry.4 = entry.4.max(y1);
    }
    let mut result: Vec<Line> = lines
        .into_values()
        .map(|(words, x0, y0, x1, y1)| Line {
            text: words.join(" "),
            x: origin.0 + x0 / scale,
            y: origin.1 + y0 / scale,
            width: (x1 - x0) / scale,
            height: (y1 - y0) / scale,
        })
        .collect();
    result.sort_by_key(|l| (l.y, l.x));
    Ok(result)
}

#[cfg(windows)]
fn to_bitmap(image: &Image) -> windows::core::Result<SoftwareBitmap> {
    let writer = DataWriter::new()?;
    writer.WriteBytes(&image.pixels)?;
    let buffer = writer.DetachBuffer()?;
    SoftwareBitmap::CreateCopyFromBuffer(&buffer, BitmapPixelFormat::Bgra8, image.width, image.height)
}

/// An image file (PNG, JPEG, WebP…) as BGRA pixels: for tests on saved screenshots.
#[cfg(windows)]
#[allow(dead_code)]
pub fn load(bytes: &[u8]) -> windows::core::Result<Image> {
    let stream = InMemoryRandomAccessStream::new()?;
    let writer = DataWriter::CreateDataWriter(&stream)?;
    writer.WriteBytes(bytes)?;
    writer.StoreAsync()?.cast::<IAsyncOperation<u32>>()?.join()?;
    writer.DetachStream()?;
    stream.Seek(0)?;
    let decoder = BitmapDecoder::CreateAsync(&stream)?.join()?;
    let bitmap = decoder.GetSoftwareBitmapConvertedAsync(BitmapPixelFormat::Bgra8, BitmapAlphaMode::Ignore)?.join()?;
    let (width, height) = (bitmap.PixelWidth()?, bitmap.PixelHeight()?);
    let mut pixels = vec![0u8; (width * height * 4) as usize];
    let buffer = windows::Storage::Streams::Buffer::Create(pixels.len() as u32)?;
    bitmap.CopyToBuffer(&buffer)?;
    let reader = windows::Storage::Streams::DataReader::FromBuffer(&buffer)?;
    reader.ReadBytes(&mut pixels)?;
    Ok(Image { width, height, pixels })
}

#[cfg(all(test, windows))]
mod tests {
    /// Reads a saved screenshot: `OCR_IMAGE=path cargo test ocr -- --ignored --nocapture`.
    #[test]
    #[ignore]
    fn reads_a_screenshot() {
        let path = std::env::var("OCR_IMAGE").expect("OCR_IMAGE");
        let scale: u32 = std::env::var("OCR_SCALE").ok().and_then(|s| s.parse().ok()).unwrap_or(2);
        let image = super::load(&std::fs::read(path).unwrap()).unwrap();
        let start = std::time::Instant::now();
        let lines = super::read_both(&image, "en", scale, (0, 0)).unwrap();
        println!("{}x{}, scale {scale}, {} ms", image.width, image.height, start.elapsed().as_millis());
        for l in lines {
            println!("{:>5},{:<5} {}", l.x, l.y, l.text);
        }
    }
}
