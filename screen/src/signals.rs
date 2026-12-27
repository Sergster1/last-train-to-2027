//! What the picture knows about the music: 32 bands, bass, treble, loudness and beats.

use crate::consts::{RATE, SAMPLES};

const N: usize = 2048;
pub const BANDS: usize = 32;

pub struct Signals {
    pub band: [f32; BANDS],
    pub bass: f32,
    pub treble: f32,
    /// Jumps to its strength on a beat and fades.
    pub beat: f32,
    /// A beat stronger than the design's threshold began in this frame.
    pub hit: bool,
    history: Vec<f32>,
    window: Vec<f32>,
    twiddle: Vec<(f32, f32)>,
    edges: [usize; BANDS + 1],
    low: [f32; BANDS],
    high: [f32; BANDS],
    known: [bool; BANDS],
    last: [f32; BANDS],
    flux: [f32; 45],
    at: usize,
    since: u32,
}

impl Signals {
    pub fn new() -> Signals {
        let tau = std::f32::consts::TAU;
        let mut edges = [0; BANDS + 1];
        let hz = RATE as f32 / N as f32;
        for (i, e) in edges.iter_mut().enumerate() {
            *e = (45.0 * (12000.0f32 / 45.0).powf(i as f32 / BANDS as f32) / hz).round() as usize;
        }
        for i in 1..=BANDS {
            edges[i] = edges[i].max(edges[i - 1] + 1);
        }
        Signals {
            band: [0.0; BANDS],
            bass: 0.0,
            treble: 0.0,
            beat: 0.0,
            hit: false,
            history: vec![0.0; N],
            window: (0..N).map(|i| 0.5 - 0.5 * (tau * i as f32 / N as f32).cos()).collect(),
            twiddle: (0..N / 2).map(|i| tau * i as f32 / N as f32).map(|a| (a.cos(), -a.sin())).collect(),
            edges,
            low: [-60.0; BANDS],
            high: [-50.0; BANDS],
            known: [false; BANDS],
            last: [-90.0; BANDS],
            flux: [0.0; 45],
            at: 0,
            since: 99,
        }
    }

    /// Feeds one frame of stereo music.
    pub fn feed(&mut self, stereo: &[f32]) {
        self.history.copy_within(SAMPLES.., 0);
        for (h, s) in self.history[N - SAMPLES..].iter_mut().zip(stereo.chunks_exact(2)) {
            *h = (s[0] + s[1]) * 0.5;
        }
        let mut x: Vec<(f32, f32)> = self.history.iter().zip(&self.window).map(|(h, w)| (h * w, 0.0)).collect();
        fft(&mut x, &self.twiddle);

        let mut raw = [0f32; BANDS];
        let mut flux = 0.0;
        for b in 0..BANDS {
            let e: f32 = x[self.edges[b]..self.edges[b + 1]].iter().map(|c| c.0 * c.0 + c.1 * c.1).sum();
            let db = 10.0 * (e / (N as f32 * N as f32 / 16.0) + 1e-10).log10();
            // Each band has its own floor and ceiling: levels it is above for 70 % and 6 % of the time. Between them it
            // uses the whole height, so loud and dense music dances as much as sparse music.
            if db > -72.0 {
                // Silence teaches nothing: after a gap the bars go on as before.
                if !std::mem::replace(&mut self.known[b], true) {
                    (self.low[b], self.high[b]) = (db - 8.0, db + 2.0);
                }
                let step = |q: &mut f32, above: f32| *q += 0.5 * if db > *q { 1.0 - above } else { -above };
                step(&mut self.low[b], 0.70);
                step(&mut self.high[b], 0.06);
            }
            let span = (self.high[b] - self.low[b]).max(5.0);
            raw[b] = (0.06 + 0.88 * (db - self.low[b]) / span).clamp(0.0, 1.0) * ((db + 70.0) / 14.0).clamp(0.0, 1.0);
            let rise = (db.max(-70.0) - self.last[b]).max(0.0);
            flux += rise.min(18.0) * if b < 9 { 2.0 } else { 0.5 };
            self.last[b] = db.max(-70.0);
        }
        let (up, down) = (1.0 - (-1.0f32 / 30.0 / 0.02).exp(), 1.0 - (-1.0f32 / 30.0 / 0.17).exp());
        let ease = |v: &mut f32, to: f32| {
            *v += (to - *v) * if to > *v { up } else { down };
            if *v < 0.002 {
                *v = 0.0;
            }
        };
        for b in 0..BANDS {
            ease(&mut self.band[b], raw[b]);
        }
        ease(&mut self.bass, raw[..8].iter().sum::<f32>() / 8.0);
        ease(&mut self.treble, raw[22..].iter().sum::<f32>() / 10.0);

        // A beat is a sudden rise well above the last second and a half.
        let mean = self.flux.iter().sum::<f32>() / self.flux.len() as f32;
        let dev = (self.flux.iter().map(|f| (f - mean) * (f - mean)).sum::<f32>() / self.flux.len() as f32).sqrt();
        self.flux[self.at] = flux;
        self.at = (self.at + 1) % self.flux.len();
        self.since += 1;
        let strength = ((flux - mean) / (dev * 2.2 + 12.0)).clamp(0.0, 1.0);
        self.beat *= (-1.0f32 / 30.0 / 0.17).exp();
        self.hit = false;
        if strength > self.beat && self.since >= 7 {
            self.beat = strength;
            if strength > crate::consts::BEAT {
                self.hit = true;
                self.since = 0;
            }
        }
    }
}

fn fft(x: &mut [(f32, f32)], tw: &[(f32, f32)]) {
    let n = x.len();
    let shift = usize::BITS - n.trailing_zeros();
    for i in 0..n {
        let j = i.reverse_bits() >> shift;
        if i < j {
            x.swap(i, j);
        }
    }
    let mut len = 2;
    while len <= n {
        let step = n / len;
        for block in x.chunks_exact_mut(len) {
            let (lo, hi) = block.split_at_mut(len / 2);
            for (i, (a, b)) in lo.iter_mut().zip(hi).enumerate() {
                let w = tw[i * step];
                let t = (b.0 * w.0 - b.1 * w.1, b.0 * w.1 + b.1 * w.0);
                *b = (a.0 - t.0, a.1 - t.1);
                *a = (a.0 + t.0, a.1 + t.1);
            }
        }
        len *= 2;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_tone_lights_its_band_and_silence_is_dark() {
        let mut s = Signals::new();
        for n in 0..30 {
            let block: Vec<f32> = (0..SAMPLES)
                .flat_map(|i| [(std::f32::consts::TAU * 1000.0 * (n * SAMPLES + i) as f32 / RATE as f32).sin() * 0.5; 2])
                .collect();
            s.feed(&block);
        }
        let hz = RATE as f32 / N as f32;
        let b = (0..BANDS).find(|b| (s.edges[*b]..s.edges[b + 1]).contains(&((1000.0 / hz) as usize))).unwrap();
        assert!(s.band[b] > 0.35 && s.band[3] < 0.1, "{:?}", s.band);
        for _ in 0..90 {
            s.feed(&[0.0; SAMPLES * 2]);
        }
        assert!(s.band.iter().all(|v| *v < 0.01) && s.beat < 0.05);
    }

    /// Real station music from the server folder, when it is there.
    #[test]
    fn real_music_moves_the_bars() {
        let Ok(b) = std::fs::read(concat!(env!("CARGO_MANIFEST_DIR"), "/../server/sample.pcm")) else { return };
        let x: Vec<f32> = b.chunks_exact(2).map(|b| i16::from_le_bytes([b[0], b[1]]) as f32 / 32768.0).collect();
        let mut s = Signals::new();
        let mut seen: Vec<[f32; BANDS]> = Vec::new();
        for c in x.chunks_exact(SAMPLES * 2) {
            s.feed(c);
            seen.push(s.band);
        }
        let seen = &seen[90..];
        let n = seen.len() as f32;
        let (mut spread, mut step) = (0.0, 0.0);
        for b in 0..BANDS {
            let mean = seen.iter().map(|v| v[b]).sum::<f32>() / n;
            let dev = (seen.iter().map(|v| (v[b] - mean).powi(2)).sum::<f32>() / n).sqrt();
            let top = seen.iter().filter(|v| v[b] > 0.85).count() as f32 / n;
            let low = seen.iter().filter(|v| v[b] < 0.25).count() as f32 / n;
            println!("band {b:2}: mean {mean:.2} deviation {dev:.2} high {top:.2} low {low:.2}");
            assert!(top > 0.02 && low > 0.02, "band {b} does not use its height");
            spread += dev / BANDS as f32;
        }
        for w in seen.windows(2) {
            step += (0..BANDS).map(|b| (w[1][b] - w[0][b]).abs()).sum::<f32>() / BANDS as f32 / n;
        }
        println!("mean deviation {spread:.3}, mean change per frame {step:.3}");
        assert!(spread > 0.2);
    }

    #[test]
    fn kicks_are_beats() {
        let mut s = Signals::new();
        let mut hits = 0;
        for n in 0..300 {
            let block: Vec<f32> = (0..SAMPLES)
                .flat_map(|i| {
                    let t = ((n * SAMPLES + i) % 22050) as f32 / RATE as f32;
                    [(std::f32::consts::TAU * 60.0 * t).sin() * (-t * 18.0).exp() * 0.8; 2]
                })
                .collect();
            s.feed(&block);
            hits += s.hit as u32;
        }
        assert!((17..=21).contains(&hits), "{hits} hits in 10 s at 120 bpm");
    }
}
