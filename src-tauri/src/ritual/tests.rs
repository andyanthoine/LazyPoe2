use super::pictures::*;
use super::reader::*;
use super::*;

fn env(name: &str) -> String {
    std::env::var(name).unwrap_or_else(|_| panic!("{name}"))
}

/// Real screenshots, kept out of the repository: `RITUAL_IMAGES=a.png;b.png RITUAL_DIR=<folder of pictures.bin>
/// cargo test real_screens -- --ignored --nocapture`.
#[test]
#[ignore]
fn reads_real_screens() {
    let (set, pictures) = load(std::path::Path::new(&env("RITUAL_DIR"))).expect("pictures");
    let without = std::env::var("RITUAL_WITHOUT").unwrap_or_default();
    let pictures: Vec<Picture> = pictures.into_iter().filter(|p| !without.split(';').any(|w| p.names.iter().any(|n| n == w))).collect();
    println!("{set:?}");
    for path in env("RITUAL_IMAGES").split(';') {
        let image = crate::ocr::load(&std::fs::read(path).unwrap()).unwrap();
        let t = Instant::now();
        let lines = crate::ocr::read_both(&image, "en", if image.height <= 1600 { 2 } else { 1 }, (0, 0)).unwrap();
        let read = t.elapsed();
        let t = Instant::now();
        let grid = window(&image, &lines, (0, 0));
        println!("{path} {}x{} text {read:?} window {:?} {grid:?}", image.width, image.height, t.elapsed());
        println!("  titles {:?}", lines.iter().filter(|l| l.text.to_lowercase().contains("vour")).collect::<Vec<_>>());
        if std::env::var("RITUAL_LINES").is_ok() {
            lines.iter().for_each(|l| println!("  | {},{} {}x{} {}", l.x, l.y, l.width, l.height, l.text));
        }
        if let Some(grid) = grid {
            let t = Instant::now();
            let found = rewards(&image, &grid, &pictures, (0, 0));
            println!("  rewards {:?}", t.elapsed());
            for r in found {
                println!("  {:?} {}x{} {:?} {:?} {:.3} {:.3}", r.at, r.width, r.height, r.kind, r.name, r.score, r.lead);
            }
        }
    }
}

/// The real download, whole: `RITUAL_DIR=<folder> RITUAL_LEAGUE=… cargo test downloads_for_real -- --ignored --nocapture`.
/// `RITUAL_STOP`: stops after so many pictures.
#[test]
#[ignore]
fn downloads_for_real() {
    let folder = PathBuf::from(env("RITUAL_DIR"));
    let stop: usize = std::env::var("RITUAL_STOP").ok().and_then(|s| s.parse().ok()).unwrap_or(usize::MAX);
    let last = Mutex::new(Progress::default());
    let t = Instant::now();
    let end = tauri::async_runtime::block_on(download(&folder, &env("RITUAL_LEAGUE"), || lock(&last).done >= stop, |p| *lock(&last) = p));
    println!("{end:?} {:?} in {:?}, unfinished {:?}", lock(&last), t.elapsed(), unfinished(&folder));
}
