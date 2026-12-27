//! Delay finder. Coarse: correlates the change of 24 log band energies over up to 40 s of lag, which survives codecs, volume,
//! panning, drift and loud talk. Fine: phase correlation (GCC-PHAT) of short segments, combined over a grid of
//! clock rates, which confirms the candidate and gives the delay to a few samples plus the drift.
use crate::{BINS, HOP, N};
use realfft::{num_complex::Complex32 as C, ComplexToReal, RealFftPlanner, RealToComplex};
use std::sync::Arc;

pub const BANDS: usize = 24;
/// Frames of band features kept (47.5 s).
pub const HIST: usize = 4096;
/// Frames of input the coarse stage matches: 1.2, 2 and 6 s.
const WINDOWS: [usize; 3] = [100, 172, 516];
const SEGS: usize = 20; // fine stage: 20 segments of N samples, 0.93 s
const SPOT: usize = 6; // 0.28 s
const FB: usize = 512; // fine stage: bins of a 2N FFT used, up to 5.5 kHz
const RATES: usize = 33;
const RSTEP: f64 = 0.000375;

/// Ring of per-frame features. `count` frames were written so far.
pub struct Feat { ring: Vec<[f32; BANDS]>, prev: [[f32; BANDS]; 3], pub count: u64, energy: Vec<f32> }
impl Feat {
    pub fn new() -> Self { Feat { ring: vec![[0.0; BANDS]; HIST], prev: [[-20.7; BANDS]; 3], count: 0, energy: vec![0.0; HIST] } }
    pub fn clear(&mut self) { self.count = 0; self.prev = [[-20.7; BANDS]; 3]; }
    /// `pw` gives the power of a bin (both channels summed).
    pub fn push(&mut self, edges: &[usize; BANDS + 1], pw: impl Fn(usize) -> f32) {
        let (mut l, mut tot) = ([0.0f32; BANDS], 0.0);
        for b in 0..BANDS {
            let e: f32 = (edges[b]..edges[b + 1]).map(&pw).sum::<f32>() / (edges[b + 1] - edges[b]) as f32;
            l[b] = (e + 1e-9).ln(); tot += e;
        }
        let i = (self.count % HIST as u64) as usize; let old = self.prev[(self.count % 3) as usize];
        for b in 0..BANDS { self.ring[i][b] = (l[b] - old[b]).clamp(-2.0, 2.0); }
        self.energy[i] = tot; self.prev[(self.count % 3) as usize] = l; self.count += 1;
    }
    /// Share of the last `n` frames with sound in them.
    pub fn active(&self, n: usize) -> f32 {
        let n = n.min(self.count as usize).max(1) as u64;
        (self.count.saturating_sub(n)..self.count).filter(|i| self.energy[(i % HIST as u64) as usize] > 1e-7).count() as f32 / n as f32
    }
}
pub fn edges() -> [usize; BANDS + 1] {
    let mut e = [0; BANDS + 1]; let (lo, hi) = (5.0f64, 460.0f64); // 108 Hz to 9.9 kHz
    for (i, v) in e.iter_mut().enumerate() { *v = (lo * (hi / lo).powf(i as f64 / BANDS as f64)).round() as usize; }
    for i in 1..=BANDS { if e[i] <= e[i - 1] { e[i] = e[i - 1] + 1; } }
    e
}
#[derive(Clone, Copy, Default, Debug)]
pub struct Cand { pub lag: usize, pub z: f32 }
#[derive(Clone, Copy, Default, Debug)]
pub struct Fine { pub shift: f64, pub rate: f64, pub z: f32 }

pub struct Finder {
    fwd: Arc<dyn RealToComplex<f32>>, inv: Arc<dyn ComplexToReal<f32>>, rs: Vec<Vec<C>>, buf: Vec<f32>, ms: Vec<C>, acc: Vec<C>, out: Vec<f32>, cum: Vec<f32>, scr: Vec<C>,
    ref_at: u64,
    f2: Arc<dyn RealToComplex<f32>>, i2: Arc<dyn ComplexToReal<f32>>, seg: Vec<f32>, a: Vec<C>, b: Vec<C>, cross: Vec<C>, rot: Vec<C>, sum: Vec<C>, tim: Vec<f32>, win: Vec<f32>,
}
impl Finder {
    pub fn new(p: &mut RealFftPlanner<f32>) -> Self {
        let (fwd, inv, f2, i2) = (p.plan_fft_forward(HIST), p.plan_fft_inverse(HIST), p.plan_fft_forward(2 * N), p.plan_fft_inverse(1024));
        let s = [fwd.get_scratch_len(), inv.get_scratch_len(), f2.get_scratch_len(), i2.get_scratch_len()].into_iter().max().unwrap();
        let z = C::new(0.0, 0.0); let h = HIST / 2 + 1;
        let mut rot = vec![z; RATES * SEGS * FB];
        for r in 0..RATES { for m in 0..SEGS { for k in 0..FB {
            let w = -std::f64::consts::TAU * k as f64 / (2 * N) as f64 * Self::rate(r) * (m * N) as f64;
            rot[(r * SEGS + m) * FB + k] = C::new(w.cos() as f32, w.sin() as f32);
        } } }
        Finder { fwd, inv, rs: vec![vec![z; h]; BANDS], buf: vec![0.0; HIST], ms: vec![z; h], acc: vec![z; h], out: vec![0.0; HIST], cum: vec![0.0; HIST + 1], scr: vec![z; s],
            ref_at: 0, f2, i2, seg: vec![0.0; 2 * N], a: vec![z; N + 1], b: vec![z; N + 1], cross: vec![z; SEGS * FB], rot, sum: vec![z; 513], tim: vec![0.0; 1024],
            win: (0..N).map(|i| (std::f32::consts::PI * (i as f32 + 0.5) / N as f32).sin().powi(2)).collect() }
    }
    fn rate(r: usize) -> f64 { (r as f64 - (RATES / 2) as f64) * RSTEP }

    /// Best three lags in frames (mic behind reference, both counted from their newest frame).
    pub fn coarse(&mut self, reff: &Feat, mic: &Feat, window: usize, min_lag: usize, max_lag: usize) -> [Cand; 3] {
        let w = WINDOWS[window]; let mut top = [Cand::default(); 3];
        if (mic.count as usize) < w + 3 { return top; }
        let lags = max_lag.min((reff.count as usize).saturating_sub(w + 4)).min(HIST - w - 1);
        if lags < min_lag + 50 { return top; }
        // Reference laid out so that index i is the frame (lags + w - 1 - i) before the newest one.
        let base = reff.count - (lags + w) as u64;
        if self.ref_at != reff.count << 13 | (lags + w) as u64 {
            self.ref_at = reff.count << 13 | (lags + w) as u64;
            self.cum[0] = 0.0;
            for i in 0..lags + w { let f = &reff.ring[((base + i as u64) % HIST as u64) as usize]; self.cum[i + 1] = self.cum[i] + f.iter().map(|x| x * x).sum::<f32>(); }
            for b in 0..BANDS {
                self.buf.fill(0.0);
                for i in 0..lags + w { self.buf[i] = reff.ring[((base + i as u64) % HIST as u64) as usize][b]; }
                let _ = self.fwd.process_with_scratch(&mut self.buf, &mut self.rs[b], &mut self.scr);
            }
        }
        let mb = mic.count - w as u64; let mut me = 0.0;
        self.acc.fill(C::new(0.0, 0.0));
        for b in 0..BANDS {
            self.buf.fill(0.0);
            for i in 0..w { let v = mic.ring[((mb + i as u64) % HIST as u64) as usize][b]; self.buf[i] = v; me += v * v; }
            let _ = self.fwd.process_with_scratch(&mut self.buf, &mut self.ms, &mut self.scr);
            for ((a, r), m) in self.acc.iter_mut().zip(&self.rs[b]).zip(&self.ms) { *a += r * m.conj(); }
        }
        self.acc[0].im = 0.0; self.acc[HIST / 2].im = 0.0;
        let _ = self.inv.process_with_scratch(&mut self.acc, &mut self.out, &mut self.scr);
        // out[i]: mic window starts at reference index i, so lag = lags - i.
        let (mut mean, mut var) = (0.0f64, 0.0f64); let n = (lags - min_lag) as f64;
        for i in 0..lags - min_lag {
            let e = (self.cum[i + w] - self.cum[i]).max(1.0); let v = self.out[i] / HIST as f32 / (e * me.max(1.0)).sqrt();
            self.out[i] = v; mean += v as f64; var += (v * v) as f64;
        }
        mean /= n; let sd = (var / n - mean * mean).max(1e-8).sqrt();
        for k in 0..3 {
            let (mut bi, mut bv) = (0, f32::MIN);
            for i in 0..lags - min_lag { if self.out[i] > bv { bv = self.out[i]; bi = i; } }
            top[k] = Cand { lag: lags - bi, z: ((bv as f64 - mean) / sd) as f32 };
            for i in bi.saturating_sub(6)..(bi + 7).min(lags - min_lag) { self.out[i] = f32::MIN; }
        }
        top
    }

    /// Checks one candidate. `get_mic(back, out)` writes N mono mic samples ending `back` before the newest frame's end, `get_ref(back, out)`
    /// writes 2N mono reference samples centred on the place the candidate predicts for the same segment.
    /// `shift`: how many samples later than predicted the echo really is, at the newest sample; `rate`: growth of the delay per sample.
    pub fn verify(&mut self, get_mic: impl Fn(usize, &mut [f32]), get_ref: impl Fn(usize, &mut [f32])) -> Fine {
        self.segments(SEGS, get_mic, get_ref);
        let mut best = Fine::default();
        for r in 0..RATES {
            self.sum.fill(C::new(0.0, 0.0));
            for m in 0..SEGS {
                let (c, t) = (&self.cross[m * FB..(m + 1) * FB], &self.rot[(r * SEGS + m) * FB..(r * SEGS + m + 1) * FB]);
                for k in 0..FB { self.sum[k].re += c[k].re * t[k].re - c[k].im * t[k].im; self.sum[k].im += c[k].re * t[k].im + c[k].im * t[k].re; }
            }
            let f = self.peak(230); if f.z > best.z { best = Fine { rate: Self::rate(r), ..f }; }
        }
        best
    }
    /// The cheap version for a lock that is being tracked: is there still a peak where the echo should be, in the last `SPOT` segments?
    pub fn spot(&mut self, get_mic: impl Fn(usize, &mut [f32]), get_ref: impl Fn(usize, &mut [f32])) -> f32 {
        self.segments(SPOT, get_mic, get_ref);
        self.sum.fill(C::new(0.0, 0.0));
        for m in 0..SPOT { for k in 0..FB { self.sum[k] += self.cross[m * FB + k]; } }
        self.peak(6).z
    }
    fn segments(&mut self, n: usize, get_mic: impl Fn(usize, &mut [f32]), get_ref: impl Fn(usize, &mut [f32])) {
        for m in 0..n {
            self.seg.fill(0.0); get_mic(m * N, &mut self.seg[N / 2..N / 2 + N]);
            for i in 0..N { self.seg[N / 2 + i] *= self.win[i]; }
            let _ = self.f2.process_with_scratch(&mut self.seg, &mut self.a, &mut self.scr);
            get_ref(m * N, &mut self.seg);
            let _ = self.f2.process_with_scratch(&mut self.seg, &mut self.b, &mut self.scr);
            for k in 0..FB { let c = self.a[k] * self.b[k].conj(); let n = c.norm(); self.cross[m * FB + k] = if n > 1e-12 && k > 3 { c / n } else { C::new(0.0, 0.0) }; }
        }
    }
    /// Highest peak of `sum` within `reach` * 4 samples, in units of the standard deviation of the rest.
    fn peak(&mut self, reach: i32) -> Fine {
        self.sum[0].im = 0.0; self.sum[512] = C::new(0.0, 0.0); let mut best = Fine::default();
        let _ = self.i2.process_with_scratch(&mut self.sum, &mut self.tim, &mut self.scr);
        let sd = (self.tim.iter().map(|x| x * x).sum::<f32>() / 1024.0).sqrt().max(1e-6);
        for l in -reach..=reach {
            let i = (l + 1024) as usize % 1024; let z = self.tim[i] / sd;
            if z > best.z {
                let (p, q) = (self.tim[(i + 1023) % 1024], self.tim[(i + 1) % 1024]); let d = p - 2.0 * self.tim[i] + q;
                let f = if d < -1e-6 { (0.5 * (p - q) / d).clamp(-0.5, 0.5) } else { 0.0 };
                best = Fine { shift: (l as f64 + f as f64) * 4.0, rate: 0.0, z };
            }
        }
        best
    }
}
const _: () = assert!(BINS <= N / 2 && HOP * 4 == N);
