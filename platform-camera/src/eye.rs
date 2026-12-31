//! Judges the auto camera's picture without any AI: too dark, nearly one colour, hardly any detail, the same all over (a wall), one large
//! blank thing in front of the lens, or nothing moving. All numbers come from the band of the picture that viewers see.
use crate::clock::{SECOND, now};
use crate::shared::Shared;
use crate::{BAND, H, W, logln};
use std::sync::Arc;

const COLS: usize = 16;
const ROWS: usize = 6;

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Block { Dark, Plain, Wall, Near, Still }
impl Block { pub fn words(self) -> &'static str { match self { Block::Dark => "too dark", Block::Plain => "nothing in it", Block::Wall => "the same all over", Block::Near => "something right before the lens", Block::Still => "nothing moves" } } }

#[derive(Debug, Clone, Copy, Default)]
pub struct Look {
    /// Share of places with an edge; brightness that only 1 in 200 places exceeds (16 is black).
    pub edges: f32, pub bright: f32,
    /// Share of the tiles that look like the most common kind of tile; share of tiles without any edge.
    pub same: f32, pub flat: f32,
}

pub fn look(nv12: &[u8]) -> Look {
    let (th, tw) = ((BAND.1 - BAND.0) / ROWS, W / COLS);
    let mut tiles = [[0f32; 4]; ROWS * COLS]; // brightness, two colour numbers, share of edges
    let mut hist = [0u32; 256];
    let uv = &nv12[W * H..];
    for (i, t) in tiles.iter_mut().enumerate() {
        let (y0, x0) = (BAND.0 + i / COLS * th, i % COLS * tw);
        let (mut l, mut e, mut n) = (0u32, 0u32, 0u32);
        for y in (y0..y0 + th).step_by(4) {
            for x in (x0..x0 + tw).step_by(4) {
                let p = nv12[y * W + x];
                hist[p as usize] += 1;
                l += p as u32;
                n += 1;
                let right = if x + 4 < W { nv12[y * W + x + 4] } else { p };
                e += (p.abs_diff(right).max(p.abs_diff(nv12[(y + 4) * W + x])) > 6) as u32;
            }
        }
        let (mut u, mut v, mut m) = (0u32, 0u32, 0u32);
        for y in (y0 / 2..(y0 + th) / 2).step_by(4) { for x in (x0 / 2..(x0 + tw) / 2).step_by(4) { let k = y * W + 2 * x; u += uv[k] as u32; v += uv[k + 1] as u32; m += 1; } }
        *t = [l as f32 / n as f32, u as f32 / m as f32, v as f32 / m as f32, e as f32 / n as f32];
    }
    let all: u32 = hist.iter().sum();
    let mut left = all / 200;
    let bright = (0..256).rev().find(|b| { let h = hist[*b]; if h > left { true } else { left -= h; false } }).unwrap_or(0) as f32;
    // In a dark picture small differences count as much as large ones do in a bright one.
    let k = ((bright - 16.0) / 170.0).clamp(0.2, 1.0);
    let same = tiles.iter().map(|q| tiles.iter().filter(|c| (c[0] - q[0]).abs() < 14.0 * k && (c[1] - q[1]).abs() < 4.0 * k && (c[2] - q[2]).abs() < 4.0 * k && (c[3] - q[3]).abs() < 0.25).count()).max().unwrap_or(0);
    let n = tiles.len() as f32;
    Look { edges: tiles.iter().map(|t| t[3]).sum::<f32>() / n, bright, same: same as f32 / n, flat: tiles.iter().filter(|t| t[3] < 0.02).count() as f32 / n }
}

pub fn judge(l: &Look) -> Option<Block> {
    if l.bright < 48.0 { Some(Block::Dark) }
    else if l.edges < 0.006 { Some(Block::Plain) }
    else if l.same >= 0.68 { Some(Block::Wall) }
    else if l.flat >= 0.62 && l.same >= 0.5 { Some(Block::Near) }
    else { None }
}

/// A few hundred brightness samples, to see whether anything moves.
fn samples(nv12: &[u8]) -> Vec<u8> { (BAND.0..BAND.1).step_by(16).flat_map(|y| (0..W).step_by(16).map(move |x| y * W + x)).map(|k| nv12[k]).collect() }

pub fn run(s: Arc<Shared>) {
    let (mut shot, mut bad, mut said, mut moved, mut old) = (0i64, 0u32, false, 0i64, Vec::new());
    // A foggy world can look like one large wall. If every side seems walled, this one sign is not believed for a while.
    let (mut walls, mut doubt) = (0u32, 0i64);
    let mut seen = 0i64;
    while !s.stopping() {
        std::thread::sleep(std::time::Duration::from_millis(if shot == 0 { 100 } else { 30 }));
        let (at, ai) = { let st = s.st(); (if st.cam_active { st.shot_at } else { 0 }, now() - st.ai.answered < 40 * SECOND && st.ai.answered != 0) };
        if at != shot { (shot, bad, said, moved, old) = (at, 0, false, now(), Vec::new()); }
        // The first frames of a shot may still show the last one.
        if shot == 0 || now() - shot < SECOND * 35 / 100 { continue; }
        let Some(f) = s.latest(1) else { continue };
        if f.t - seen < SECOND * 12 / 100 || f.t < shot + SECOND / 4 { continue; }
        seen = f.t;
        let l = look(&f.nv12);
        let mut b = judge(&l).filter(|b| *b != Block::Wall || now() > doubt);
        let x = samples(&f.nv12);
        if old.is_empty() || x.iter().zip(&old).map(|(a, b)| a.abs_diff(*b) as u32).sum::<u32>() as f32 > 0.25 * x.len() as f32 { moved = now(); old = x; }
        if b.is_none() && now() - moved > 10 * SECOND { b = Some(Block::Still); }
        match b {
            Some(b) => {
                bad += 1;
                // At the start of a shot two looks are enough; later something may just have walked through the picture.
                if bad >= if now() - shot < SECOND { 2 } else { 5 } {
                    logln!("view blocked: {} (edges {:.3}, bright {:.0}, same {:.2}, blank {:.2})", b.words(), l.edges, l.bright, l.same, l.flat);
                    if b == Block::Wall { walls += 1; if walls >= 9 { walls = 0; doubt = now() + 180 * SECOND; logln!("every side looks like a wall: not believing it for three minutes"); } }
                    { let mut st = s.st(); st.wall = b != Block::Still; st.judge(shot, true); }
                    // One verdict for one shot.
                    while s.st().shot_at == at && s.st().cam_active && !s.stopping() { std::thread::sleep(std::time::Duration::from_millis(20)); }
                    shot = 0;
                }
            }
            None => {
                bad = 0;
                let mut st = s.st();
                st.clear = shot;
                if !said && now() - shot > SECOND * 6 / 10 { said = true; walls = 0; if !ai { st.judge(shot, false); } }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::gpu;
    fn paint(f: impl Fn(usize, usize) -> [f32; 3]) -> Vec<u8> {
        let rgb: Vec<u8> = (0..H).flat_map(|y| (0..W).map(move |x| (x, y))).flat_map(|(x, y)| f(x, y).map(|v| v.clamp(0.0, 255.0) as u8)).collect();
        gpu::nv12_from_rgb(&rgb)
    }
    fn noise(a: usize, b: usize) -> f32 { let h = (a.wrapping_mul(73856093) ^ b.wrapping_mul(19349663)).wrapping_mul(83492791); (h >> 7 & 255) as f32 / 255.0 }
    fn brick(x: usize, y: usize, light: f32, size: usize) -> [f32; 3] {
        let row = y / size;
        let x2 = x + row % 2 * size;
        let gap = y % size < 4 || x2 % (size * 2) < 4;
        let far = ((x as f32 / 1280.0 - 0.5).powi(2) + (y as f32 / 720.0 - 0.4).powi(2)).sqrt();
        let v = if gap { 0.55 } else { 0.85 + 0.3 * noise(row, x2 / (size * 2)) } * light * (1.0 - 0.5 * far);
        [v * 1.15, v * 0.85, v * 0.75]
    }
    #[test]
    fn walls_and_darkness_are_blocked() {
        for (n, f) in [("black", paint(|_, _| [2.0; 3])), ("brick", paint(|x, y| brick(x, y, 60.0, 40))), ("large brick", paint(|x, y| brick(x, y, 120.0, 100))), ("dark brick", paint(|x, y| brick(x, y, 30.0, 60))),
            ("plaster", paint(|x, _| [150.0 + x as f32 / 60.0; 3])), ("table before the lens", paint(|x, y| if x < 900 { [50.0, 40.0, 38.0] } else { [noise(x / 9, y / 9) * 200.0, noise(x / 7, y / 11) * 180.0, 90.0] }))] {
            assert!(judge(&look(&f)).is_some(), "{n}: {:?}", look(&f));
        }
    }
    #[test]
    fn a_party_is_not_a_wall() {
        // Two dressed figures before a dim room with a few lamps, also with little light.
        for light in [1.0, 0.45] {
            let f = paint(|x, y| {
                let v = if (420..620).contains(&x) && y > 180 { [200.0 * noise(x / 20, y / 25), 120.0, 160.0] } else if (700..860).contains(&x) && y > 240 { [90.0, 170.0 * noise(x / 15, y / 30), 210.0] }
                    else if y < 200 && x % 300 < 40 { [250.0, 220.0, 150.0] } else { [30.0 + x as f32 / 30.0, 25.0 + 20.0 * noise(x / 60, y / 60), 45.0 + y as f32 / 20.0] };
                v.map(|c| c * light)
            });
            assert!(judge(&look(&f)).is_none(), "{light}: {:?}", look(&f));
        }
    }
    /// EYE_FILES=folder cargo test pictures -- --ignored --nocapture
    #[test]
    #[ignore]
    fn pictures() {
        for e in std::fs::read_dir(std::env::var("EYE_FILES").unwrap()).unwrap().flatten() {
            let Ok(i) = image::open(e.path()) else { continue };
            let i = i.resize_exact(W as u32, H as u32, image::imageops::FilterType::Triangle).to_rgb8();
            for k in [1.0f32, 0.3] {
                let l = look(&gpu::nv12_from_rgb(&i.as_raw().iter().map(|v| (*v as f32 * k) as u8).collect::<Vec<_>>()));
                println!("{:?} x{k} {:?} {l:?}", e.file_name(), judge(&l));
            }
        }
    }
}
