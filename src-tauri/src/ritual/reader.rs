//! The rewards of the Ritual's "Favours" window, recognised by their pictures. First the window itself, by its
//! title and its grid of 12 x 10 cells under it; then each reward, compared with every picture of its size
//! (pictures.rs). A wrong name is worse than none: a reward too far from its picture, or too close to a second
//! one, has no name. Every size follows the height of the game, whose windows do. Works on the image of the
//! screen read already made: the screen isn't looked at from here.

use serde::{Deserialize, Serialize};

use crate::ocr::{Image, Line};

/// Pixels of a cell once brought to one size, the same for every screen and every picture.
pub const CELL: usize = 32;
const COLUMNS: usize = 12;
const ROWS: usize = 10;
/// Around the grid, for the small shifts.
const PAD: usize = 4;
const GRID_W: usize = COLUMNS * CELL + 2 * PAD;
const GRID_H: usize = ROWS * CELL + 2 * PAD;
/// A cell, as a part of the game's height.
const PITCHES: [f32; 3] = [0.0486, 0.0487, 0.0488];
/// How clear the lines of the grid must be: 13 and more on real windows, whose lines count for 14 at most.
const MIN_GRID: f32 = 8.0;
/// Likeness to its picture under which a reward has no name, and the lead it needs over the next picture.
const MIN_UNIQUE: f32 = 0.80;
const MIN_STACK: f32 = 0.88;
const MIN_LEAD: f32 = 0.05;
/// Likeness to the ornament of uniques, in their corners.
const ORNAMENT: f32 = 0.62;
const LAST_ORNAMENT: f32 = 0.70;
const SIZES: [(usize, usize); 8] = [(1, 1), (1, 2), (2, 1), (1, 3), (1, 4), (2, 2), (2, 3), (2, 4)];
/// The gold (or grey) ornament the game puts in the first and the last corner of a unique, drawn from memory
/// of its shape: light from 0 to f.
const FIRST: [&[u8; 10]; 10] = [b"6aa9877655", b"6db9876543", b"6b98877322", b"5876666336", b"4766666559", b"4554555789", b"3333445788", b"3521113656", b"3521113656", b"3421114656"];
const LAST: [&[u8; 10]; 10] = [b"2222222258", b"2222222247", b"2222222247", b"2222232257", b"2222577777", b"2222577777", b"2222566556", b"2222355335", b"2222334335", b"4444434444"];

/// Rewards whose picture can't be downloaded, or is the same as another's, and would pass for these ones: never named.
const NEVER_SURE: [&str; 0] = [];

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    Unique,
    Omen,
    /// Anything else that stacks.
    Stack,
}

/// A picture, brought to `CELL` pixels a cell.
#[derive(Clone, Debug, PartialEq)]
pub struct Picture {
    pub names: Vec<String>,
    pub kind: Kind,
    /// The sizes the item can have in a grid, in cells.
    pub boxes: Vec<(usize, usize)>,
    pub width: usize,
    pub height: usize,
    /// Blue, green, red (already multiplied by it) and opacity.
    pub pixels: Vec<u8>,
}

#[derive(Clone, Debug, Serialize)]
pub struct Reward {
    /// In screen pixels.
    pub x: i32,
    pub y: i32,
    pub width: i32,
    pub height: i32,
    pub kind: Option<Kind>,
    /// None: not recognised, or not surely.
    pub name: Option<String>,
    #[serde(skip)]
    pub at: (usize, usize),
    #[serde(skip)]
    pub score: f32,
    #[serde(skip)]
    pub lead: f32,
}

/// The grid of the window, in the image's pixels.
#[derive(Clone, Copy, Debug)]
pub struct Grid {
    pub x: f32,
    pub y: f32,
    pub cell: f32,
    pub score: f32,
}

impl Grid {
    pub fn right(&self) -> i32 {
        (self.x + self.cell * COLUMNS as f32).round() as i32
    }
    pub fn bottom(&self) -> i32 {
        (self.y + self.cell * ROWS as f32).round() as i32
    }
}

// ---------- 1. The window

/// "FAVOURS" alone on its line, one letter misread at most.
fn is_title(text: &str) -> bool {
    let letters: Vec<char> = text.chars().filter(|c| c.is_alphanumeric()).flat_map(char::to_lowercase).collect();
    letters.len() == 7 && letters.iter().zip("favours".chars()).filter(|(a, b)| **a != *b).count() <= 1
}

/// The Favours window: its title, and its grid right under it. None on any other screen.
pub fn window(image: &Image, lines: &[Line], origin: (i32, i32)) -> Option<Grid> {
    lines.iter().filter(|l| is_title(&l.text)).find_map(|title| {
        let middle = (title.x + title.width / 2 - origin.0) as f32;
        let under = (title.y + title.height / 2 - origin.1) as f32;
        grid(image, middle, under).filter(|g| g.score >= MIN_GRID)
    })
}

/// How much lighter than what is on both sides of it, up to 30: a thin line.
fn ridges(light: &[f32], w: usize, h: usize, upright: bool, thick: usize) -> Vec<f32> {
    let (step, len, far) = if upright { (1, w, 3 * thick) } else { (w, h, 3 * thick) };
    let mut out = vec![0f32; w * h];
    for y in 0..h {
        for x in 0..w {
            let (i, n) = (y * w + x, if upright { x } else { y });
            if n < far + 1 || n + far + 1 >= len {
                continue;
            }
            let mut sum = 0.0;
            for k in 0..thick {
                let at = i + k * step - (thick / 2) * step;
                let (before, after) = (at.checked_sub(far * step), at + far * step);
                if let Some(before) = before && after < light.len() {
                    sum += (2.0 * light[at] - light[before] - light[after]).max(0.0);
                }
            }
            out[i] = (sum / thick as f32).min(30.0);
        }
    }
    out
}

fn grid(image: &Image, middle: f32, under: f32) -> Option<Grid> {
    let (iw, ih) = (image.width as usize, image.height as usize);
    let usual = ih as f32 * PITCHES[1];
    // Only the part of the image the grid can be in.
    let left = (middle - 7.5 * usual).max(0.0) as usize;
    let top = under.max(0.0) as usize;
    let right = ((middle + 7.5 * usual) as usize).min(iw);
    let bottom = ((under + 15.0 * usual) as usize).min(ih);
    if right <= left || bottom <= top {
        return None;
    }
    let (w, h) = (right - left, bottom - top);
    let light: Vec<f32> = (0..w * h)
        .map(|i| {
            let p = ((top + i / w) * iw + left + i % w) * 4;
            f32::from(image.pixels[p].max(image.pixels[p + 1]).max(image.pixels[p + 2]))
        })
        .collect();
    let thick = (ih as f32 / 1440.0).round().max(1.0) as usize;
    let (upright, level) = (ridges(&light, w, h, true, thick), ridges(&light, w, h, false, thick));
    // Sums down each column and along each row.
    let mut down = vec![0f64; w * (h + 1)];
    let mut along = vec![0f64; (w + 1) * h];
    for y in 0..h {
        for x in 0..w {
            down[(y + 1) * w + x] = down[y * w + x] + f64::from(upright[y * w + x]);
            along[y * (w + 1) + x + 1] = along[y * (w + 1) + x] + f64::from(level[y * w + x]);
        }
    }
    let mut best: Option<(f32, usize, usize, f32)> = None;
    for pitch in PITCHES.map(|p| p * ih as f32) {
        let (tall, wide) = ((pitch * ROWS as f32).round() as usize, (pitch * COLUMNS as f32).round() as usize);
        let at = |n: usize| (n as f32 * pitch).round() as usize;
        // Its middle is under the title's.
        let from = (middle - left as f32 - wide as f32 / 2.0 - 1.2 * pitch).max(0.0) as usize;
        let to = ((middle - left as f32 - wide as f32 / 2.0 + 1.2 * pitch).max(0.0) as usize).min(w.saturating_sub(wide + 1));
        let lowest = ((4.5 * pitch) as usize).min(h.saturating_sub(tall + 1));
        for y in 0..lowest {
            for x in from..to {
                let columns: f64 = (0..=COLUMNS).map(|c| ((down[(y + tall) * w + x + at(c)] - down[y * w + x + at(c)]) / tall as f64).min(14.0)).sum();
                let score = columns / (COLUMNS + 1) as f64;
                if best.is_some_and(|b| score <= f64::from(b.0)) {
                    continue;
                }
                let rows: f64 = (0..=ROWS).map(|r| ((along[(y + at(r)) * (w + 1) + x + wide] - along[(y + at(r)) * (w + 1) + x]) / wide as f64).min(14.0)).sum();
                let score = score.min(rows / (ROWS + 1) as f64) as f32;
                if best.is_none_or(|b| score > b.0) {
                    best = Some((score, x, y, pitch));
                }
            }
        }
    }
    let (score, x, y, p) = best?;
    // A covered or full edge can win one cell too far: outside the grid, no line goes on.
    let ends = |x0: f32, y0: f32| -> f32 {
        let edge = |found: Vec<f32>| {
            let last = found.len() - 1;
            found[1].min(8.0) + found[last - 1].min(8.0) - found[0].min(8.0) - found[last].min(8.0)
        };
        let columns = (-1..=COLUMNS as i32)
            .map(|c| {
                let (u, v) = ((x0 + (c as f32 + 0.2) * p) as i32, (x0 + (c as f32 + 0.8) * p) as i32);
                let one = |r: usize| {
                    let y = (y0 + r as f32 * p).round() as i32;
                    let inside = u >= 0 && v <= w as i32 && y >= 0 && y < h as i32;
                    if inside { (along[y as usize * (w + 1) + v as usize] - along[y as usize * (w + 1) + u as usize]) as f32 / (v - u) as f32 } else { 0.0 }
                };
                (1..ROWS).map(one).sum::<f32>() / (ROWS - 1) as f32
            })
            .collect();
        let rows = (-1..=ROWS as i32)
            .map(|r| {
                let (u, v) = ((y0 + (r as f32 + 0.2) * p) as i32, (y0 + (r as f32 + 0.8) * p) as i32);
                let one = |c: usize| {
                    let x = (x0 + c as f32 * p).round() as i32;
                    let inside = u >= 0 && v <= h as i32 && x >= 0 && x < w as i32;
                    if inside { (down[v as usize * w + x as usize] - down[u as usize * w + x as usize]) as f32 / (v - u) as f32 } else { 0.0 }
                };
                (1..COLUMNS).map(one).sum::<f32>() / (COLUMNS - 1) as f32
            })
            .collect();
        edge(columns) + edge(rows)
    };
    let mut placed = (f32::MIN, 0.0, 0.0);
    for dx in [-1.0, 0.0, 1.0] {
        for dy in [-1.0, 0.0, 1.0] {
            let (x, y) = ((x as f32 + dx * p).round(), (y as f32 + dy * p).round());
            let clear = ends(x, y);
            if clear > placed.0 {
                placed = (clear, x, y);
            }
        }
    }
    Some(Grid { x: placed.1 + left as f32, y: placed.2 + top as f32, cell: p, score })
}

// ---------- 2. The cells, brought to one size

/// The grid at `CELL` pixels a cell, blue, green and red, with its margin.
struct Cells(Vec<[f32; 3]>);

impl Cells {
    fn at(&self, x: usize, y: usize) -> [f32; 3] {
        self.0[y * GRID_W + x]
    }
    fn light(&self, x: usize, y: usize) -> f32 {
        let p = self.at(x, y);
        p[0].max(p[1]).max(p[2])
    }
}

fn cells(image: &Image, grid: &Grid) -> Cells {
    let (iw, ih) = (image.width as usize, image.height as usize);
    let k = grid.cell / CELL as f32;
    let soft = (0.42 * k).max(0.4);
    // For each pixel to make, those of the screen it comes from and their parts.
    let parts = |start: f32, count: usize, size: usize| -> Vec<(usize, Vec<f32>)> {
        (0..count)
            .map(|i| {
                let centre = start + (i as f32 - PAD as f32) * k;
                let from = ((centre - 3.0 * soft).ceil().max(0.0) as usize).min(size - 1);
                let to = ((centre + 3.0 * soft).floor().max(0.0) as usize).clamp(from, size - 1);
                let mut weights: Vec<f32> = (from..=to).map(|s| (-((s as f32 - centre) / soft).powi(2) / 2.0).exp()).collect();
                let all: f32 = weights.iter().sum::<f32>().max(1e-9);
                weights.iter_mut().for_each(|w| *w /= all);
                (from, weights)
            })
            .collect()
    };
    let (across, up) = (parts(grid.x, GRID_W, iw), parts(grid.y, GRID_H, ih));
    let (first, last) = (up[0].0, up[GRID_H - 1].0 + up[GRID_H - 1].1.len());
    let narrow: Vec<[f32; 3]> = (first..last)
        .flat_map(|y| {
            let row = &image.pixels[y * iw * 4..][..iw * 4];
            across.iter().map(move |(from, weights)| {
                let mut sum = [0f32; 3];
                for (i, w) in weights.iter().enumerate() {
                    for (c, sum) in sum.iter_mut().enumerate() {
                        *sum += w * f32::from(row[(from + i) * 4 + c]);
                    }
                }
                sum
            })
        })
        .collect();
    let mut out = Vec::with_capacity(GRID_W * GRID_H);
    for (from, weights) in &up {
        for x in 0..GRID_W {
            let mut sum = [0f32; 3];
            for (i, w) in weights.iter().enumerate() {
                let p = narrow[(from - first + i) * GRID_W + x];
                for c in 0..3 {
                    sum[c] += w * p[c];
                }
            }
            out.push(sum);
        }
    }
    Cells(out)
}

/// The colour the game puts behind an item (0 blue, 1 green, 2 red), seen near the edges of its cell. None: black, empty.
fn tint(cells: &Cells, c: usize, r: usize) -> Option<usize> {
    let mut count = [0; 3];
    for y in 2..CELL - 2 {
        for x in 2..CELL - 2 {
            if (9..CELL - 9).contains(&x) && (9..CELL - 9).contains(&y) {
                continue;
            }
            let p = cells.at(PAD + c * CELL + x, PAD + r * CELL + y);
            let mut sorted = p;
            sorted.sort_by(f32::total_cmp);
            if sorted[2] < 95.0 && sorted[2] - sorted[1] > 12.0 {
                count[p.iter().position(|v| *v == sorted[2]).unwrap_or(0)] += 1;
            }
        }
    }
    let most = (0..3).max_by_key(|i| count[*i])?;
    (count[most] > 40).then_some(most)
}

/// Likeness of a cell's corner with an ornament, at the best of nine places.
fn ornament(cells: &Cells, drawn: &[&[u8; 10]; 10], x: usize, y: usize) -> f32 {
    let digit = |c: u8| f32::from(if c.is_ascii_digit() { c - b'0' } else { c - b'a' + 10 });
    let mut t: Vec<f32> = drawn.iter().flat_map(|row| row.iter().map(|c| digit(*c))).collect();
    unit(&mut t);
    let mut best = -1f32;
    for dy in 0..3 {
        for dx in 0..3 {
            let mut p: Vec<f32> = (0..100).map(|i| cells.light(x + dx + i % 10 - 1, y + dy + i / 10 - 1)).collect();
            unit(&mut p);
            best = best.max(dot(&t, &p));
        }
    }
    best
}

/// Around their average, and of length 1: the product of two is then how alike they are.
fn unit(values: &mut [f32]) {
    let mean = values.iter().sum::<f32>() / values.len().max(1) as f32;
    values.iter_mut().for_each(|v| *v -= mean);
    let length = values.iter().map(|v| v * v).sum::<f32>().sqrt() + 1e-6;
    values.iter_mut().for_each(|v| *v /= length);
}

fn dot(a: &[f32], b: &[f32]) -> f32 {
    let (a, more_a) = a.as_chunks::<8>();
    let (b, more_b) = b.as_chunks::<8>();
    let mut sums = [0f32; 8];
    for (a, b) in a.iter().zip(b) {
        for i in 0..8 {
            sums[i] += a[i] * b[i];
        }
    }
    sums.iter().sum::<f32>() + more_a.iter().zip(more_b).map(|(a, b)| a * b).sum::<f32>()
}

// ---------- 3. The names

/// The pixels compared, in a box of this size: not the ornaments, nor the count of a stack, nor the edges.
fn compared(w: usize, h: usize) -> Vec<(usize, usize)> {
    let (w, h) = (w * CELL, h * CELL);
    let kept = |x: usize, y: usize| x >= 2 && y >= 2 && x < w - 2 && y < h - 2 && !(x < 13 && y < 13) && !(x >= w - 9 && y >= h - 9);
    (0..w * h).map(|i| (i % w, i / w)).filter(|(x, y)| kept(*x, *y)).collect()
}

/// The picture in its box, over this background.
fn over(picture: &Picture, (w, h): (usize, usize), kept: &[(usize, usize)], back: [f32; 3], grey: bool) -> Vec<f32> {
    let (left, top) = ((w * CELL - picture.width) / 2, (h * CELL - picture.height) / 2);
    let mut out = Vec::with_capacity(kept.len() * 3);
    for &(x, y) in kept {
        let inside = x >= left && y >= top && x < left + picture.width && y < top + picture.height;
        let p = if inside {
            let i = ((y - top) * picture.width + x - left) * 4;
            let p = &picture.pixels[i..i + 4];
            let clear = 1.0 - f32::from(p[3]) / 255.0;
            [0, 1, 2].map(|c| f32::from(p[c]) + clear * back[c])
        } else {
            back
        };
        push(&mut out, p, grey);
    }
    unit(&mut out);
    out
}

fn push(out: &mut Vec<f32>, p: [f32; 3], grey: bool) {
    if grey { out.push((p[0] + p[1] + p[2]) / 3.0) } else { out.extend(p) }
}

/// Every picture of this size and these kinds, the most alike first: its likeness and its place in `pictures`.
fn ranked(cells: &Cells, pictures: &[Picture], kinds: &[Kind], (c, r): (usize, usize), size: (usize, usize), grey: bool) -> Vec<(f32, usize)> {
    let kept = compared(size.0, size.1);
    let (x, y) = (PAD + c * CELL, PAD + r * CELL);
    let shifts: Vec<(i32, i32)> = (-2..=2).flat_map(|dy| (-2..=2).map(move |dx| (dx, dy))).collect();
    let seen: Vec<Vec<f32>> = shifts
        .iter()
        .map(|(dx, dy)| {
            let mut p = Vec::with_capacity(kept.len() * 3);
            for (u, v) in &kept {
                push(&mut p, cells.at((x + u).wrapping_add_signed(*dx as isize), (y + v).wrapping_add_signed(*dy as isize)), grey);
            }
            unit(&mut p);
            p
        })
        .collect();
    // The background: the middle of the darkest third.
    let mut dark: Vec<[f32; 3]> = (0..size.0 * size.1 * CELL * CELL).map(|i| cells.at(x + i % (size.0 * CELL), y + i / (size.0 * CELL))).collect();
    let light = |p: &[f32; 3]| p[0].max(p[1]).max(p[2]);
    dark.sort_by(|a, b| light(a).total_cmp(&light(b)));
    dark.truncate(dark.len() * 35 / 100);
    let back = [0, 1, 2].map(|c| {
        let mut one: Vec<f32> = dark.iter().map(|p| p[c]).collect();
        one.sort_by(f32::total_cmp);
        one[one.len() / 2]
    });
    let candidates: Vec<usize> = (0..pictures.len()).filter(|i| kinds.contains(&pictures[*i].kind) && pictures[*i].boxes.contains(&size)).collect();
    if candidates.is_empty() {
        return Vec::new();
    }
    let workers = std::thread::available_parallelism().map_or(2, |n| n.get().clamp(1, 6));
    let mut found: Vec<(f32, usize, usize)> = std::thread::scope(|all| {
        let (seen, kept) = (&seen, &kept);
        let jobs: Vec<_> = candidates
            .chunks(candidates.len().div_ceil(workers))
            .map(|part| {
                all.spawn(move || {
                    part.iter()
                        .map(|&i| {
                            let t = over(&pictures[i], size, kept, back, grey);
                            let (at, score) = seen.iter().map(|s| dot(&t, s)).enumerate().max_by(|a, b| a.1.total_cmp(&b.1)).unwrap_or((12, 0.0));
                            (score, i, at)
                        })
                        .collect::<Vec<_>>()
                })
            })
            .collect();
        jobs.into_iter().flat_map(|job| job.join().unwrap_or_default()).collect()
    });
    found.sort_by(|a, b| b.0.total_cmp(&a.0));
    // The best ones again, by quarters of a pixel around the best place.
    let (dx, dy) = shifts[found[0].2];
    let near: Vec<Vec<f32>> = found.iter().take(12).map(|f| over(&pictures[f.1], size, &kept, back, grey)).collect();
    for step in 0..49 {
        let (fx, fy) = (x as f32 + dx as f32 + (step % 7) as f32 * 0.25 - 0.75, y as f32 + dy as f32 + (step / 7) as f32 * 0.25 - 0.75);
        let (ix, iy) = (fx.floor(), fy.floor());
        let (ax, ay) = (fx - ix, fy - iy);
        let clamp = |v: f32, last: usize| (v.max(0.0) as usize).min(last);
        let mut p = Vec::with_capacity(kept.len() * 3);
        for (u, v) in &kept {
            let (x0, x1) = (clamp(ix + *u as f32, GRID_W - 1), clamp(ix + *u as f32 + 1.0, GRID_W - 1));
            let (y0, y1) = (clamp(iy + *v as f32, GRID_H - 1), clamp(iy + *v as f32 + 1.0, GRID_H - 1));
            let (a, b, c, d) = (cells.at(x0, y0), cells.at(x1, y0), cells.at(x0, y1), cells.at(x1, y1));
            push(&mut p, [0, 1, 2].map(|i| (a[i] * (1.0 - ax) + b[i] * ax) * (1.0 - ay) + (c[i] * (1.0 - ax) + d[i] * ax) * ay), grey);
        }
        unit(&mut p);
        for (f, t) in found.iter_mut().zip(&near) {
            f.0 = f.0.max(dot(t, &p));
        }
    }
    found.sort_by(|a, b| b.0.total_cmp(&a.0));
    found.into_iter().map(|(score, i, _)| (score, i)).collect()
}

/// The name, its likeness and its lead over the next one. No name: too far from every picture, or two too close.
fn verdict(pictures: &[Picture], ranked: &[(f32, usize)], unique: bool) -> (Option<usize>, f32, f32) {
    let Some(&(score, first)) = ranked.first() else { return (None, 0.0, 0.0) };
    let names = &pictures[first].names;
    let next = ranked.iter().find(|(_, i)| pictures[*i].names != *names).map_or(0.0, |n| n.0);
    let lead = score - next;
    let sure = score >= if unique { MIN_UNIQUE } else { MIN_STACK } && lead >= MIN_LEAD && names.len() == 1 && !NEVER_SURE.contains(&names[0].as_str());
    (sure.then_some(first), score, lead)
}

/// The rewards in this grid. `origin`: the image's place on screen.
pub fn rewards(image: &Image, grid: &Grid, pictures: &[Picture], origin: (i32, i32)) -> Vec<Reward> {
    let cells = cells(image, grid);
    let mut used = [[false; COLUMNS]; ROWS];
    let tints: Vec<Vec<Option<usize>>> = (0..ROWS).map(|r| (0..COLUMNS).map(|c| tint(&cells, c, r)).collect()).collect();
    let first = |c: usize, r: usize| ornament(&cells, &FIRST, PAD + c * CELL, PAD + r * CELL);
    let last = |c: usize, r: usize| ornament(&cells, &LAST, PAD + (c + 1) * CELL - 10, PAD + (r + 1) * CELL - 10);
    let starts: Vec<Vec<bool>> = (0..ROWS).map(|r| (0..COLUMNS).map(|c| first(c, r) > ORNAMENT).collect()).collect();
    let mut out = Vec::new();
    let mut unknown: Vec<(usize, usize)> = Vec::new();
    for r in 0..ROWS {
        for c in 0..COLUMNS {
            let unique = starts[r][c];
            if used[r][c] || (tints[r][c].is_none() && !unique) {
                continue;
            }
            // One the player can't afford is drawn in grey.
            let mut spread: Vec<f32> = (0..100)
                .map(|i| cells.at(PAD + c * CELL + i % 10, PAD + r * CELL + i / 10))
                .filter(|p| p[0].max(p[1]).max(p[2]) > 45.0)
                .map(|p| p[0].max(p[1]).max(p[2]) - p[0].min(p[1]).min(p[2]))
                .collect();
            spread.sort_by(f32::total_cmp);
            let grey = unique && !spread.is_empty() && spread[spread.len() / 2] < 25.0;
            let kinds: &[Kind] = if unique { &[Kind::Unique] } else { &[Kind::Omen, Kind::Stack] };
            let mut best: Option<(f32, (usize, usize), Option<usize>, f32, f32)> = None;
            for &(w, h) in if unique { &SIZES[..] } else { &SIZES[..1] } {
                let inside = r + h <= ROWS && c + w <= COLUMNS;
                let free = |y: usize, x: usize| !used[y][x] && (!starts[y][x] || (y, x) == (r, c));
                if !inside || !(r..r + h).all(|y| (c..c + w).all(|x| free(y, x))) {
                    continue;
                }
                let (name, score, lead) = verdict(pictures, &ranked(&cells, pictures, kinds, (c, r), (w, h), grey), unique);
                // The ornament of its last corner settles the size of a unique.
                let key = score + if unique && last(c + w - 1, r + h - 1) > LAST_ORNAMENT { 0.15 } else { 0.0 };
                if best.is_none_or(|b| key > b.0) {
                    best = Some((key, (w, h), name, score, lead));
                }
            }
            let Some((_, (w, h), name, score, lead)) = best else { continue };
            for row in &mut used[r..r + h] {
                row[c..c + w].fill(true);
            }
            if name.is_none() && !unique {
                unknown.push((c, r));
                continue;
            }
            out.push(reward(grid, (c, r), (w, h), origin, name.map(|i| &pictures[i]), unique, score, lead));
        }
    }
    // Something of several cells that is neither an omen nor a unique: one "?", not one a cell.
    while let Some(start) = unknown.pop() {
        let (mut group, mut i) = (vec![start], 0);
        while i < group.len() {
            let (c, r) = group[i];
            let (beside, others): (Vec<_>, Vec<_>) = unknown.iter().copied().partition(|&(x, y)| x.abs_diff(c) + y.abs_diff(r) == 1 && tints[y][x] == tints[r][c]);
            group.extend(beside);
            unknown = others;
            i += 1;
        }
        let ends = |of: fn(&(usize, usize)) -> usize| (group.iter().map(of).min().unwrap_or(0), group.iter().map(of).max().unwrap_or(0));
        let ((c0, c1), (r0, r1)) = (ends(|g| g.0), ends(|g| g.1));
        out.push(reward(grid, (c0, r0), (c1 - c0 + 1, r1 - r0 + 1), origin, None, false, 0.0, 0.0));
    }
    out.sort_by_key(|r| (r.at.1, r.at.0));
    out
}

#[allow(clippy::too_many_arguments)]
fn reward(grid: &Grid, at: (usize, usize), size: (usize, usize), origin: (i32, i32), picture: Option<&Picture>, unique: bool, score: f32, lead: f32) -> Reward {
    let edge = |start: f32, n: usize| (start + grid.cell * n as f32).round() as i32;
    let (x, y) = (edge(grid.x, at.0), edge(grid.y, at.1));
    Reward {
        x: x + origin.0,
        y: y + origin.1,
        width: edge(grid.x, at.0 + size.0) - x,
        height: edge(grid.y, at.1 + size.1) - y,
        kind: picture.map(|p| p.kind).or(unique.then_some(Kind::Unique)),
        name: picture.map(|p| p.names[0].clone()),
        at,
        score,
        lead,
    }
}
