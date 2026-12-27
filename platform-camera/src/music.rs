//! Does this sound like music? A plain heuristic, used for a warning only.
//! Music holds its notes (peaks that stay on one pitch), keeps a beat, and rarely pauses. Speech glides and pauses; ambience has no peaks and no beat.
use rustfft::{Fft, FftPlanner, num_complex::Complex32};
use std::collections::VecDeque;
use std::sync::Arc;

const N: usize = 2048; // at 16 kHz: 7.8 Hz per line
const HOP: usize = 512; // 31.25 frames a second
const WINDOW: usize = 250; // 8 s
const LO: usize = 14; // 110 Hz
const HI: usize = 384; // 3 kHz

#[derive(Clone, Copy, Debug, Default)]
pub struct Features { pub held: f32, pub beat: f32, pub pauses: f32, pub score: f32 }

pub struct Music {
    fft: Arc<dyn Fft<f32>>,
    win: Vec<f32>,
    acc: (f32, u32),
    mono: VecDeque<f32>,
    prev: Vec<f32>,
    hold: Vec<u16>,
    frames: VecDeque<(f32, f32, f32)>, // energy, onset, held notes
    since: u32,
    votes: VecDeque<bool>,
    warn: bool,
    pub last: Features,
}

impl Default for Music { fn default() -> Self { Self::new() } }

impl Music {
    pub fn new() -> Music {
        Music {
            fft: FftPlanner::new().plan_fft_forward(N),
            win: (0..N).map(|i| 0.5 - 0.5 * (std::f32::consts::TAU * i as f32 / N as f32).cos()).collect(),
            acc: (0.0, 0), mono: VecDeque::new(), prev: vec![0.0; HI + 2], hold: vec![0; HI + 2], frames: VecDeque::new(), since: 0, votes: VecDeque::new(), warn: false, last: Features::default(),
        }
    }

    pub fn warning(&self) -> bool { self.warn }

    /// 48 kHz stereo in.
    pub fn feed(&mut self, x: &[[f32; 2]]) {
        for v in x {
            self.acc.0 += v[0] + v[1];
            self.acc.1 += 1;
            if self.acc.1 == 3 { self.mono.push_back(self.acc.0 / 6.0); self.acc = (0.0, 0); }
        }
        while self.mono.len() >= N {
            self.frame();
            self.mono.drain(..HOP);
        }
    }

    fn frame(&mut self) {
        let mut b: Vec<Complex32> = self.mono.iter().zip(&self.win).map(|(a, w)| Complex32::new(a * w, 0.0)).collect();
        self.fft.process(&mut b);
        let m: Vec<f32> = b[..HI + 2].iter().map(|c| (c.norm() + 1e-7).ln()).collect();
        let e = self.mono.iter().take(HOP).map(|v| v * v).sum::<f32>() / HOP as f32;
        // Onset: how much louder the lines got since the last frame.
        let on = (4..HI).map(|k| (m[k].max(-6.0) - self.prev[k].max(-6.0)).max(0.0)).sum::<f32>() / HI as f32;
        // Notes: peaks well above their surroundings that stay on the same line for 0.3 s and more.
        let quiet = e < 1e-8;
        let old = std::mem::replace(&mut self.hold, vec![0; HI + 2]);
        let mut held = 0;
        for k in LO..HI {
            let around = (m[k.saturating_sub(6)..k - 2].iter().sum::<f32>() + m[k + 3..(k + 7).min(HI + 2)].iter().sum::<f32>()) / (4 + (k + 7).min(HI + 2) - k - 3) as f32;
            if !quiet && m[k] >= m[k - 1] && m[k] > m[k + 1] && m[k] > around + 1.4 {
                // The same line, or a wobble of one line, but not a steady glide.
                let h = if old[k] > 0 { old[k] + 1 } else { old[k - 1].max(old[k + 1]) / 2 + 1 };
                self.hold[k] = h;
                // A hum that never changes for four seconds is a machine, not a note.
                if (9..125).contains(&h) { held += 1; }
            }
        }
        self.prev = m;
        self.frames.push_back((e, on, held as f32));
        if self.frames.len() > WINDOW { self.frames.pop_front(); }
        self.since += 1;
        if self.since >= 31 && self.frames.len() == WINDOW { self.since = 0; self.judge(); }
    }

    fn judge(&mut self) {
        let n = self.frames.len() as f32;
        let mean = self.frames.iter().map(|f| f.0).sum::<f32>() / n;
        let mut f = Features::default();
        if mean > 1e-7 { // about -70 dBFS
            f.held = self.frames.iter().map(|x| x.2).sum::<f32>() / n;
            // Share of the time that is much quieter than the average, over 160 ms so a drum's gaps do not count.
            let en: Vec<f32> = self.frames.iter().map(|x| x.0).collect();
            f.pauses = en.windows(5).filter(|w| w.iter().sum::<f32>() / 5.0 < mean * 0.1).count() as f32 / n;
            let on: Vec<f32> = self.frames.iter().map(|x| x.1).collect();
            f.beat = beat(&on);
            f.score = f.held / 2.0 + (f.beat - 0.15).max(0.0) * 2.0 - f.pauses * 2.5;
        }
        self.last = f;
        // One vote a second. Warn on 9 of the last 12, let go on 3 of 12.
        self.votes.push_back(f.score > 1.0);
        if self.votes.len() > 12 { self.votes.pop_front(); }
        let yes = self.votes.iter().filter(|v| **v).count();
        self.warn = if self.warn { yes > 3 } else { yes >= 9 };
    }
}

/// How strongly the onsets repeat at a steady pace between 60 and 190 beats a minute (0..1).
fn beat(on: &[f32]) -> f32 {
    let mean = on.iter().sum::<f32>() / on.len() as f32;
    let x: Vec<f32> = on.iter().map(|v| (v - mean).min(3.0 * mean.max(1e-6))).collect();
    let e = x.iter().map(|v| v * v).sum::<f32>().max(1e-9);
    let ac = |l: usize| x.iter().zip(&x[l..]).map(|(a, b)| a * b).sum::<f32>() / e * x.len() as f32 / (x.len() - l) as f32;
    let a: Vec<f32> = (0..=66).map(ac).collect();
    // A real beat repeats at twice its length too.
    (10..=31).map(|l| a[l].min(a[2 * l].max(a[2 * l + 1]).max(a[2 * l - 1]))).fold(0.0, f32::max)
}

#[cfg(test)]
mod tests {
    use super::*;
    fn run(x: impl Iterator<Item = f32>) -> (f32, bool, Features) {
        let mut m = Music::new();
        let (mut yes, mut all, mut end) = (0, 0, Features::default());
        for c in x.collect::<Vec<_>>().chunks(48000) {
            m.feed(&c.iter().map(|&v| [v, v]).collect::<Vec<_>>());
            all += 1;
            yes += m.warning() as u32;
            end = m.last;
        }
        (yes as f32 / all as f32, m.warning(), end)
    }
    fn noise() -> impl FnMut() -> f32 { let mut s = 1u32; move || { s = s.wrapping_mul(1664525).wrapping_add(1013904223); (s >> 16) as f32 / 32768.0 - 1.0 } }
    fn tau(k: usize, f: f32) -> f32 { (k as f64 / 48000.0 * f as f64 * std::f64::consts::TAU).sin() as f32 }

    #[test]
    fn chords_with_a_beat_are_music() {
        let mut n = noise();
        let r = run((0..48000 * 30).map(|k| {
            let bar = [[220.0, 277.2, 329.6], [196.0, 246.9, 293.7], [174.6, 220.0, 261.6], [196.0, 246.9, 293.7]][k / 96000 % 4];
            let b = k % 24000;
            0.02 * bar.iter().map(|f| tau(k, *f) + 0.5 * tau(k, 2.0 * f)).sum::<f32>() + 0.08 * n() * (-(b as f32) / 1500.0).exp()
        }));
        assert!(r.1, "{:?}", r.2);
    }
    #[test]
    fn noise_silence_and_babble_are_not() {
        let mut n = noise();
        assert!(!run((0..48000 * 30).map(|_| 0.05 * n())).1);
        assert!(!run((0..48000 * 20).map(|_| 0.0)).1);
        // Gliding voice-like tones with syllables and pauses.
        let mut ph = 0f32;
        let r = run((0..48000 * 40).map(|k| {
            let t = k as f32 / 48000.0;
            ph += (150.0 + 45.0 * (t * 2.3).sin() + 30.0 * (t * 5.1).sin()) / 48000.0;
            let syl = ((t * 3.7 + (t * 0.9).sin()).fract() * std::f32::consts::PI).sin().powi(2) * if (t * 0.31).fract() < 0.7 { 1.0 } else { 0.0 };
            0.1 * syl * (1..12).map(|h| (ph * h as f32 * std::f32::consts::TAU).sin() / h as f32).sum::<f32>()
        }));
        assert!(!r.1, "{:?}", r.2);
    }
    /// MUSIC_FILES=a.f32;b.f32 (48 kHz mono float) cargo test -- --ignored files --nocapture
    #[test]
    #[ignore]
    fn files() {
        for p in std::env::var("MUSIC_FILES").unwrap().split(';') {
            let b = std::fs::read(p).unwrap();
            let x: Vec<f32> = b.chunks_exact(4).map(|b| f32::from_le_bytes([b[0], b[1], b[2], b[3]])).collect();
            let x: Vec<f32> = x.iter().cycle().take(48000 * 40.max(x.len() / 48000)).copied().collect();
            let r = run(x.into_iter());
            println!("{:28} warned {:3.0} % of the time, at the end {:5}, {:?}", p.rsplit('/').next().unwrap(), r.0 * 100.0, r.1, r.2);
        }
    }
}
