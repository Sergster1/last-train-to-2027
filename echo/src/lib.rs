//! Removes our own radio from the sound a VRChat instance sends back to us, and keeps the voices.
//!
//! One `EchoCanceller` per sound feed. Push every broadcast sample with `push_reference` all the time (from server start, not only while
//! a feed is open), and run the feed through `process` before mixing it. Both must be fed at the same pace, 44.1 kHz stereo.
//! The output is exactly `LATENCY` samples late.
mod filter;
mod finder;
use filter::{Cv, Filter, GB};
use finder::{Feat, Fine, Finder, BANDS};
use realfft::{num_complex::Complex32 as C, ComplexToReal, RealFftPlanner, RealToComplex};
use std::sync::Arc;

pub const N: usize = 2048;
pub const HOP: usize = N / 4;
/// Bins that are cancelled (up to 20 kHz). Above that nothing is let through during a lock.
pub const BINS: usize = 928;
/// Added delay in samples per channel: 46.4 ms.
pub const LATENCY: usize = N;
const RING: usize = 1 << 21; // 47.5 s of reference
const MIC: usize = 1 << 17; // 3 s of input
const TAPS: usize = 24;
const PHASES: usize = 1024;
const CATCH_UP: u32 = 8; // frames per frame while catching up after a lock
const LOCK_Z: f32 = 9.0;

#[derive(Clone, Copy)]
pub struct Config {
    /// Turn the feed down while an echo may be there but is not under control yet.
    pub fallback: bool,
    pub fallback_db: f32,
    /// Residual suppressor after the filter, and the most it may turn a bin down.
    pub suppress: bool,
    pub suppress_db: f32,
    /// Lags searched, in seconds.
    pub min_delay: f32,
    pub max_delay: f32,
    /// Seconds without any echo found until the feed passes untouched.
    pub absent_after: f32,
}
impl Default for Config {
    fn default() -> Self { Config { fallback: true, fallback_db: -15.0, suppress: true, suppress_db: -12.0, min_delay: 0.15, max_delay: 40.0, absent_after: 5.0 } }
}
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Phase {
    /// An echo is possible, its delay is not known: feed turned down if `fallback`.
    Search,
    Locked,
    /// No echo for a while: untouched.
    Absent,
}
#[derive(Clone, Copy, Debug)]
pub struct State {
    pub phase: Phase,
    /// How far the echo lies behind the broadcast. Averaged over a few seconds, because it is counted from the newest pushed samples and
    /// both sides arrive in bursts; the canceller itself works to a fraction of a sample.
    pub delay_ms: f32,
    /// 0 to 1: how well the predicted echo is found in the feed.
    pub confidence: f32,
    /// How much quieter the feed is after cancelling, last second. Voices count, so this is near 0 while people talk, even if every bit of
    /// echo is gone.
    pub reduction_db: f32,
    /// How loud our radio is in the feed, relative to the whole feed (last 4 s of sound). -20: far below the voices. 0 when not locked.
    pub echo_db: f32,
    /// Speed difference of the player, parts per million.
    pub drift_ppm: f32,
    /// Gain of the fallback now.
    pub gain_db: f32,
}

struct Fft { fwd: Arc<dyn RealToComplex<f32>>, inv: Arc<dyn ComplexToReal<f32>>, win: Vec<f32>, buf: Vec<f32>, sp: Vec<C>, scr: Vec<C> }
impl Fft {
    /// Spectrum of `buf` (windowed), scaled so that bin power is comparable to sample power.
    fn forward(&mut self) {
        for (b, w) in self.buf.iter_mut().zip(&self.win) { *b *= w; }
        let _ = self.fwd.process_with_scratch(&mut self.buf, &mut self.sp, &mut self.scr);
    }
    fn backward(&mut self) {
        self.sp[0].im = 0.0; self.sp[N / 2].im = 0.0;
        let _ = self.inv.process_with_scratch(&mut self.sp, &mut self.buf, &mut self.scr);
    }
}
const FS: f32 = 1.0 / 32.0;
/// Reference sound with band-limited reading between samples.
struct Ring { ch: [Vec<f32>; 2], total: u64, sinc: Vec<[f32; TAPS]> }
impl Ring {
    fn new() -> Self {
        let sinc = (0..=PHASES).map(|p| {
            let f = p as f64 / PHASES as f64; let mut t = [0.0f32; TAPS]; let mut sum = 0.0;
            let v: Vec<f64> = (0..TAPS).map(|i| {
                let x = i as f64 - (TAPS / 2 - 1) as f64 - f; let a = std::f64::consts::PI * x; let u = (x / (TAPS as f64 / 2.0)).clamp(-1.0, 1.0);
                let w = 0.42 + 0.5 * (std::f64::consts::PI * u).cos() + 0.08 * (2.0 * std::f64::consts::PI * u).cos();
                let s = if x.abs() < 1e-9 { 1.0 } else { (0.96 * a).sin() / a / 0.96 }; sum += s * w; s * w }).collect();
            for i in 0..TAPS { t[i] = (v[i] / sum) as f32; } t }).collect();
        Ring { ch: [vec![0.0; RING], vec![0.0; RING]], total: 0, sinc }
    }
    fn has(&self, pos: f64, len: f64) -> bool { pos > TAPS as f64 && pos + len + (TAPS as f64) < self.total as f64 && pos - (TAPS as f64) > self.total as f64 - RING as f64 }
    fn read(&self, c: usize, pos: f64, step: f64, out: &mut [f32]) {
        for (i, o) in out.iter_mut().enumerate() {
            let p = pos + i as f64 * step; let b = p.floor(); let t = &self.sinc[((p - b) * PHASES as f64 + 0.5) as usize]; let a = (b as i64 - (TAPS as i64 / 2 - 1)) as usize & (RING - 1);
            *o = if a + TAPS <= RING { let s: &[f32; TAPS] = self.ch[c][a..a + TAPS].try_into().unwrap(); let mut l = [0.0f32; 8]; for q in 0..TAPS / 8 { for j in 0..8 { l[j] += s[q * 8 + j] * t[q * 8 + j]; } } l.iter().sum() }
                 else { (0..TAPS).map(|j| self.ch[c][(a + j) & (RING - 1)] * t[j]).sum() };
        }
    }
    fn mono(&self, pos: i64, out: &mut [f32]) {
        for (i, o) in out.iter_mut().enumerate() { let q = pos + i as i64; *o = if q < 0 || q as u64 >= self.total { 0.0 } else { let j = q as usize & (RING - 1); self.ch[0][j] + self.ch[1][j] }; }
    }
}

pub struct EchoCanceller {
    cfg: Config,
    fft: Fft, find: Finder, filt: Filter, refs: Ring, rfeat: Feat, mfeat: Feat, bedges: [usize; BANDS + 1],
    mic: [Vec<f32>; 2], mic_total: u64,
    y: [Cv; 2], full: [Vec<C>; 2], ola: [Vec<f32>; 2], out: [Vec<f32>; 2], fill: usize,
    phase: Phase, pos: f64, rate: f64, conf: f32, quiet: u32, hops: u64,
    spot: f32, strikes: u32, behind: u32, late: bool, todo: [f64; 3], todo_n: usize, best: (Fine, f64), risk: f32, lvl: [f32; 2], ahead: f64, gain: f32, red: [f32; 2],
    tail: Vec<f32>, se: Vec<f32>, g: Vec<f32>, g2: Vec<f32>, eta: [f32; GB], rb: [[f32; 2]; GB],
}
impl EchoCanceller {
    pub fn new(sample_rate: u32) -> Self { Self::with_config(sample_rate, Config::default()) }
    pub fn with_config(sample_rate: u32, cfg: Config) -> Self {
        assert_eq!(sample_rate, 44100, "only 44.1 kHz");
        let mut p = RealFftPlanner::<f32>::new(); let (fwd, inv) = (p.plan_fft_forward(N), p.plan_fft_inverse(N)); let z = C::new(0.0, 0.0);
        let scr = vec![z; fwd.get_scratch_len().max(inv.get_scratch_len())]; let two = || [vec![0.0; HOP], vec![0.0; HOP]];
        EchoCanceller {
            fft: Fft { fwd, inv, win: (0..N).map(|i| (std::f32::consts::PI * i as f32 / N as f32).sin()).collect(), buf: vec![0.0; N], sp: vec![z; N / 2 + 1], scr },
            find: Finder::new(&mut p), filt: Filter::new(), refs: Ring::new(), rfeat: Feat::new(), mfeat: Feat::new(), bedges: finder::edges(),
            mic: [vec![0.0; MIC], vec![0.0; MIC]], mic_total: 0, y: [Cv::new(), Cv::new()], full: [vec![z; N / 2 + 1], vec![z; N / 2 + 1]],
            ola: [vec![0.0; N], vec![0.0; N]], out: two(), fill: 0,
            phase: Phase::Search, pos: 0.0, rate: 0.0, conf: 0.0, quiet: 0, hops: 0, spot: 0.0, strikes: 0, behind: 0, late: false, todo: [0.0; 3], todo_n: 0, best: (Fine::default(), 0.0), risk: 1.0, lvl: [0.0, 1e-12], ahead: f64::MAX, gain: if cfg.fallback { 10f32.powf(cfg.fallback_db / 20.0) } else { 1.0 }, red: [1e-12; 2],
            tail: vec![0.0; BINS], se: vec![0.0; BINS], g: vec![1.0; BINS], g2: vec![1.0; BINS], eta: [0.03; GB], rb: [[0.0; 2]; GB], cfg,
        }
    }
    pub fn set_fallback(&mut self, on: bool) { self.cfg.fallback = on; }
    pub fn set_suppressor(&mut self, on: bool) { self.cfg.suppress = on; }
    /// Forget the current feed (a new camera, or the same one after a break) and keep the broadcast history.
    pub fn restart(&mut self) { self.phase = Phase::Search; self.quiet = 0; self.conf = 0.0; self.risk = 1.0; self.behind = 0; self.late = false; self.todo_n = 0; self.filt.reset(); self.mfeat.clear(); }

    pub fn push_reference(&mut self, x: &[f32]) {
        for f in x.chunks_exact(2) {
            let i = self.refs.total as usize & (RING - 1); self.refs.ch[0][i] = f[0]; self.refs.ch[1][i] = f[1]; self.refs.total += 1;
            let t = self.refs.total as usize;
            if t >= N && (t - N) % HOP == 0 {
                // Two channels in one go would need a complex FFT; two real ones cost the same.
                for c in 0..2 {
                    for j in 0..N { self.fft.buf[j] = self.refs.ch[c][(t - N + j) & (RING - 1)] * FS; }
                    self.fft.forward(); for k in 0..BINS { let p = self.fft.sp[k].norm_sqr(); self.se_ref(c, k, p); }
                }
                let g = &self.full; self.rfeat.push(&self.bedges, |k| g[0][k].re);
            }
        }
    }
    fn se_ref(&mut self, c: usize, k: usize, p: f32) { let v = &mut self.full[0][k].re; *v = if c == 0 { p } else { *v + p }; }

    pub fn process(&mut self, x: &mut [f32]) {
        for f in x.chunks_exact_mut(2) {
            let i = self.mic_total as usize & (MIC - 1);
            for c in 0..2 { self.mic[c][i] = if f[c].is_finite() { f[c] } else { 0.0 }; f[c] = self.out[c][self.fill]; }
            self.mic_total += 1; self.fill += 1;
            if self.fill == HOP { self.fill = 0; self.frame(); }
        }
        // How far the reference is ahead of the feed, smoothed over some 2 s, for `state` only.
        let ahead = self.refs.total as f64 - self.mic_total as f64; let d = ahead - self.ahead;
        self.ahead = if d.abs() > 22050.0 { ahead } else { self.ahead + d * (x.len() as f64 / 200e3).min(1.0) };
    }
    pub fn state(&self) -> State {
        let start = (self.mic_total - self.fill as u64) as f64 - N as f64; let on = self.phase == Phase::Locked; // `start`: of the frame `pos` belongs to
        State { phase: self.phase, delay_ms: if on { ((self.ahead + start - self.pos - (self.behind as usize * HOP) as f64) / 44.1) as f32 } else { 0.0 },
            echo_db: if on { 10.0 * (self.lvl[0] / self.lvl[1]).max(1e-9).log10() } else { 0.0 },
            confidence: if self.phase == Phase::Locked { self.conf } else { 0.0 }, reduction_db: 10.0 * (self.red[0] / self.red[1]).log10(), drift_ppm: (self.rate * 1e6) as f32, gain_db: 20.0 * self.gain.log10() }
    }

    fn load_mic(&mut self, start: i64) {
        for c in 0..2 {
            for j in 0..N { let q = start + j as i64; self.fft.buf[j] = if q < 0 { 0.0 } else { self.mic[c][q as usize & (MIC - 1)] * FS }; }
            self.fft.forward(); self.full[c].copy_from_slice(&self.fft.sp);
            for k in 0..BINS { self.y[c].re[k] = self.fft.sp[k].re; self.y[c].im[k] = self.fft.sp[k].im; }
        }
    }
    /// One frame of cancelling at the current position.
    fn cancel(&mut self) -> bool {
        if !self.refs.has(self.pos, N as f64 * 1.02) { return false; }
        for c in 0..2 {
            self.refs.read(c, self.pos, 1.0 - self.rate, &mut self.fft.buf); for b in &mut self.fft.buf { *b *= FS; }
            self.fft.forward();
            if c == 0 { self.filt.slot(); }
            let x = &mut self.filt.current()[c]; for k in 0..BINS { x.re[k] = self.fft.sp[k].re; x.im[k] = self.fft.sp[k].im; }
        }
        self.filt.step(&self.y);
        if self.filt.frames > 12 { self.track(); }
        if self.filt.frames % 16 == 15 { let d = self.filt.offset(); if d.abs() > 1.0 { let d = d.clamp(-32.0, 32.0); self.filt.recentre(d); self.pos -= d; } }
        true
    }
    /// Keeps the prediction lined up: the peak of the input/prediction correlation says how far the echo has moved. The short average
    /// follows a player that changes speed; the long one takes over when voices cover the short one.
    fn track(&mut self) {
        let mut use_ = None;
        for s in [0, 1] {
            let c = &self.filt.corr[s];
            for k in 0..BINS { self.fft.sp[k] = C::new(c.x.re[k], c.x.im[k]); } for k in BINS..=N / 2 { self.fft.sp[k] = C::new(0.0, 0.0); }
            let (expect, sd) = (c.expect + 1e-9, c.noise.sqrt() + 1e-9);
            self.fft.backward(); let b = &self.fft.buf; let at = |l: i32| b[(l + N as i32) as usize % N];
            let mut l = 0; for i in -64..=64 { if at(i) > at(l) { l = i; } }
            let (p, m, n) = (at(l - 1), at(l), at(l + 1)); let d = p - 2.0 * m + n; let d = l as f64 + if d < 0.0 { (0.5 * (p - n) / d).clamp(-0.5, 0.5) as f64 } else { 0.0 };
            let (peak, q) = (m * 0.5 / sd, m * 0.5 / expect);
            if s == 0 && expect / sd > 8.0 { self.conf += 0.3 * ((q / 0.9).clamp(0.0, 1.0) - self.conf); }
            if peak > 9.0 && q > 0.3 { use_ = Some((d, s)); }
        }
        if let Some((d, s)) = use_ {
            let (a, b) = if s == 1 { (0.35, 0.05) } else { (0.2, 0.02) };
            let k = a * d; self.pos -= k; self.rate = (self.rate + b * d / HOP as f64).clamp(-0.009, 0.009);
            let w = std::f64::consts::TAU * k / N as f64; let s = C::new(w.cos() as f32, w.sin() as f32);
            for c in &mut self.filt.corr { let mut r = C::new(1.0, 0.0);
                for k in 0..BINS { let v = C::new(c.x.re[k], c.x.im[k]) * r; c.x.re[k] = v.re; c.x.im[k] = v.im; r *= s; } }
        }
    }
    fn verify(&mut self, start: f64, n0: i64) -> Fine {
        let (mic, refs) = (&self.mic, &self.refs); let p = start.round() as i64;
        let mut r = self.find.verify(
            |back, o| for (j, o) in o.iter_mut().enumerate() { let q = n0 - back as i64 + j as i64; *o = if q < 0 { 0.0 } else { let i = q as usize & (MIC - 1); mic[0][i] + mic[1][i] }; },
            |back, o| refs.mono(p - back as i64 - (N / 2) as i64, o));
        r.shift += start - p as f64; r
    }
    fn spot(&mut self, pos: f64, rate: f64, n0: i64) -> f32 {
        let (mic, refs) = (&self.mic, &self.refs);
        self.find.spot(
            |back, o| for (j, o) in o.iter_mut().enumerate() { let q = n0 - back as i64 + j as i64; *o = if q < 0 { 0.0 } else { let i = q as usize & (MIC - 1); mic[0][i] + mic[1][i] }; },
            |back, o| refs.mono((pos - back as f64 * (1.0 - rate)).round() as i64 - (N / 2) as i64, o))
    }
    /// Looks for places the echo may come from; `check` then tries them one per frame, to spread the work.
    fn search(&mut self, window: usize) {
        if self.mfeat.active(86) < 0.3 { return; }
        let (lo, hi) = ((self.cfg.min_delay * 44100.0 / HOP as f32) as usize, (self.cfg.max_delay * 44100.0 / HOP as f32) as usize);
        let top = self.find.coarse(&self.rfeat, &self.mfeat, window, lo, hi); let newest = (self.rfeat.count - 1) as f64 * HOP as f64;
        self.todo_n = 0; self.best = (Fine::default(), 0.0);
        for (i, c) in top.iter().enumerate() {
            if c.lag == 0 || c.z < if i == 0 { 3.5 } else { 4.5 } { continue; }
            let p = newest - (c.lag * HOP) as f64;
            if self.phase == Phase::Locked && (p - self.pos).abs() < 4.0 * HOP as f64 { continue; }
            self.todo[self.todo_n] = p + HOP as f64; /* checked one frame from now */ self.todo_n += 1;
        }
    }
    fn check(&mut self, n0: i64) {
        self.todo_n -= 1; let p = self.todo[self.todo_n]; let f = self.verify(p, n0);
        for t in &mut self.todo { *t += HOP as f64; }
        if f.z > self.best.0.z { self.best = (f, p - f.shift); }
        let (f, p) = self.best;
        if self.todo_n > 0 { self.best.1 += HOP as f64 * (1.0 - f.rate); return; }
        if f.z < LOCK_Z { return; }
        if self.phase == Phase::Locked && f.z < 1.3 * self.verify(self.pos, n0).z { return; }
        // `verify` looks back almost a second, so right after a jump it may still like the old place; the last 0.3 s decide.
        if self.spot(p, f.rate, n0) < 4.0 { return; }
        // Learn from the past second, or from as much of it as already had the echo at this place.
        let mut r = 100u32; for (back, frames) in [(22, 30), (50, 60)] { let d = back * HOP; if self.spot(p - d as f64 * (1.0 - f.rate), f.rate, n0 - d as i64) < 4.0 { r = frames; break; } }
        self.filt.reset(); self.strikes = 0; self.rate = f.rate; self.conf = 0.5; self.phase = Phase::Locked; self.quiet = 0; self.lvl = [0.0, 1e-12];
        self.behind = r.min(self.mfeat.count as u32 - 1); self.pos = p - ((self.behind as usize + 1) * HOP) as f64 * (1.0 - f.rate);
    }
    fn frame(&mut self) {
        self.hops += 1; let n0 = self.mic_total as i64 - N as i64;
        self.load_mic(n0);
        let y = &self.y; self.mfeat.push(&self.bedges, |k| y[0].re[k].powi(2) + y[0].im[k].powi(2) + y[1].re[k].powi(2) + y[1].im[k].powi(2));
        if self.todo_n > 0 { self.check(n0); }
        if self.phase == Phase::Locked { if self.hops % 86 == 0 && self.behind == 0 { self.search(2); } }
        else if self.hops % if self.phase == Phase::Search { 8 } else { 12 } == 0 { self.search((self.hops / 8 % 3) as usize); }
        if self.phase == Phase::Locked {
            // Normally one frame. After a lock several, until the filter has caught up with the present.
            self.behind += 1; let mut ok = true;
            for _ in 0..CATCH_UP {
                self.pos += HOP as f64 * (1.0 - self.rate); self.behind -= 1;
                if self.behind > 0 || self.late { self.load_mic(n0 - (self.behind as usize * HOP) as i64); }
                ok = self.cancel(); if self.behind == 0 || !ok { break; }
            }
            self.late = self.behind > 0; if self.late { self.load_mic(n0); }
            if !ok { self.phase = Phase::Search; self.quiet = 0; self.behind = 0; self.late = false; }
            if ok && !self.late && self.hops % 6 == 0 && self.mfeat.active(24) > 0.9 && self.filt.loud() {
                self.spot = self.spot(self.pos, self.rate, n0);
                // Loud voices can cover the echo for a moment; the quieter the echo was, the longer a miss is tolerated.
                if self.spot < 3.2 || self.spot < 4.5 && self.conf < 0.6 { self.strikes += 1; } else { self.strikes = 0; }
                if self.strikes >= if self.risk > 0.25 { 1 } else if self.risk > 0.06 { 3 } else { 10 } { self.phase = Phase::Search; self.quiet = 0; self.conf = 0.0; }
            }
        }
        let on = self.phase == Phase::Locked && !self.late;
        if self.phase == Phase::Search {
            // Only time with sound on both sides counts, and only once the history is long enough to have seen every possible delay.
            let known = self.rfeat.count as f32 * HOP as f32 / 44100.0 > (self.cfg.max_delay + 3.0).min(finder::HIST as f32 * HOP as f32 / 44100.0 - 1.0);
            if known && self.mfeat.active(20) > 0.5 { self.quiet += 1; }
            if self.quiet as f32 * HOP as f32 / 44100.0 > self.cfg.absent_after { self.phase = Phase::Absent; self.risk = 1.0; }
        }
        if on { self.residual(); }
        // Fallback gain.
        // An echo that was already far below the voices needs no turning down.
        let low = if self.cfg.fallback { (0.1 / self.risk.max(1e-6).sqrt()).max(10f32.powf(self.cfg.fallback_db / 20.0)).min(1.0) } else { 1.0 };
        let want = match self.phase { Phase::Search => low, Phase::Absent => 1.0, Phase::Locked if self.late => low, Phase::Locked => low + (1.0 - low) * ((self.conf - 0.35) / 0.25).clamp(0.0, 1.0) };
        let g0 = self.gain; let g1 = if (want - g0).abs() < 1e-4 { want } else { g0 + (want - g0) * if want < g0 { 0.35 } else { 0.06 } }; self.gain = g1;
        let (mut pin, mut pout, mut pe) = (0.0, 0.0, 0.0);
        for c in 0..2 {
            for k in 0..=N / 2 {
                let y = self.full[c][k];
                self.fft.sp[k] = if on && k < BINS { pe += self.filt.echo[c].re[k].powi(2) + self.filt.echo[c].im[k].powi(2); let e = C::new(self.y[c].re[k] - self.filt.echo[c].re[k], self.y[c].im[k] - self.filt.echo[c].im[k]) * self.g[k]; pin += y.norm_sqr(); pout += e.norm_sqr(); e } else if on { C::new(0.0, 0.0) } else { y };
            }
            self.fft.backward();
            let o = &mut self.ola[c]; o.copy_within(HOP.., 0); o[N - HOP..].fill(0.0);
            for j in 0..N { o[j] += self.fft.buf[j] * self.fft.win[j] * (32.0 / N as f32 / 2.0); }
            for j in 0..HOP { self.out[c][j] = o[j] * (g0 + (g1 - g0) * j as f32 / HOP as f32); }
        }
        if on && self.conf > 0.6 { self.lvl[0] = 0.997 * self.lvl[0] + pe; self.lvl[1] = 0.997 * self.lvl[1] + pin + 1e-12; self.risk = self.lvl[0] / self.lvl[1]; }
        self.red[0] = 0.98 * self.red[0] + pin + 1e-12; self.red[1] = 0.98 * self.red[1] + if on { pout } else { pin } + 1e-12;
    }
    /// Turns down what the filter left behind, only where it is not clearly covered by other sound.
    fn residual(&mut self) {
        if !self.cfg.suppress { self.g.fill(1.0); return; }
        let floor = 10f32.powf(self.cfg.suppress_db / 20.0);
        let f = &self.filt;
        let pw = |k: usize| { let (mut e, mut h) = (0.0, 0.0); for c in 0..2 { let (a, b) = (f.echo[c].re[k], f.echo[c].im[k]); h += a * a + b * b; e += (self.y[c].re[k] - a).powi(2) + (self.y[c].im[k] - b).powi(2); } (e, h) };
        for b in 0..GB {
            let (mut e, mut h) = (0.0, 0.0);
            for k in f.edges[b]..f.edges[b + 1] { let (ek, hk) = pw(k); e += ek; h += hk; self.se[k] = 0.4 * self.se[k] + (0.6) * ek; self.tail[k] = (0.85 * self.tail[k]).max(hk); }
            let r = &mut self.rb[b]; r[0] = 0.85 * r[0] + e; r[1] = 0.85 * r[1] + h; let q = r[0] / (r[1] + 1e-9);
            let t = &mut self.eta[b]; *t = if q < *t { *t + 0.2 * (q - *t) } else { *t * 1.004 }.clamp(0.002, 0.3);
        }
        for b in 0..GB { for k in f.edges[b]..f.edges[b + 1] {
            let (a, z) = (k.saturating_sub(1), (k + 2).min(BINS)); let n = (z - a) as f32;
            let s = self.se[a..z].iter().sum::<f32>() / n; let t = self.tail[a..z].iter().sum::<f32>() / n;
            self.g2[k] = (1.0 - 2.0 * self.eta[b] * t / (s + 1e-12)).max(floor);
        } }
        for k in 0..BINS {
            let (a, z) = (k.saturating_sub(1), (k + 2).min(BINS)); let g = self.g2[a..z].iter().sum::<f32>() / (z - a) as f32;
            self.g[k] += if g > self.g[k] { 0.8 } else { 0.4 } * (g - self.g[k]);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::alloc::{GlobalAlloc, Layout, System};
    use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
    thread_local!(static MINE: AtomicU64 = const { AtomicU64::new(0) });
    struct Count;
    unsafe impl GlobalAlloc for Count {
        unsafe fn alloc(&self, l: Layout) -> *mut u8 { let _ = MINE.try_with(|c| c.fetch_add(1, Relaxed)); unsafe { System.alloc(l) } }
        unsafe fn dealloc(&self, p: *mut u8, l: Layout) { unsafe { System.dealloc(p, l) } }
    }
    #[global_allocator]
    static A: Count = Count;
    fn noise(s: &mut u32) -> f32 { *s ^= *s << 13; *s ^= *s >> 17; *s ^= *s << 5; *s as f32 / u32::MAX as f32 - 0.5 }
    /// Noise bursts, stereo: enough structure for the finder.
    fn sound(n: usize, seed: u32) -> Vec<f32> {
        let (mut s, mut e, mut o) = (seed, 0.0f32, Vec::with_capacity(2 * n));
        for i in 0..n { if i % 3000 == 0 { e = noise(&mut s).abs() * 0.6; } e *= 0.9997; let m = noise(&mut s); o.push(e * (m + noise(&mut s))); o.push(e * (m + noise(&mut s))); } o
    }
    fn rms(x: &[f32]) -> f32 { (x.iter().map(|v| v * v).sum::<f32>() / x.len() as f32).sqrt() }

    #[test]
    fn locks_cancels_and_never_allocates() {
        let r = sound(44100 * 66, 7); let d = 44100 * 5 * 2; let pre = 44100 * 46 * 2;
        let mut e = EchoCanceller::new(44100); e.push_reference(&r[..pre]);
        let mut x: Vec<f32> = r[pre - d..r.len() - d].iter().map(|v| v * 0.3).collect(); let before = rms(&x[x.len() - 88200..]);
        let a = MINE.with(|c| c.load(Relaxed));
        for (i, c) in x.chunks_mut(1470).enumerate() { e.push_reference(&r[pre + i * 1470..pre + i * 1470 + c.len()]); e.process(c); }
        assert_eq!(MINE.with(|c| c.load(Relaxed)), a);
        let s = e.state(); assert_eq!(s.phase, Phase::Locked); assert!((s.delay_ms - 5000.0).abs() < 1.0, "{s:?}");
        assert!(rms(&x[x.len() - 88200..]) < before * 0.02, "{s:?}");
    }
    #[test]
    fn untouched_without_echo_and_quiet_in_silence() {
        let (r, m) = (sound(44100 * 66, 7), sound(44100 * 20, 99)); let pre = 44100 * 46 * 2;
        let mut e = EchoCanceller::new(44100); e.push_reference(&r[..pre]); let mut y = m.clone();
        for (i, c) in y.chunks_mut(1000).enumerate() { e.push_reference(&r[pre + i * 1000..pre + i * 1000 + c.len()]); e.process(c); }
        assert_eq!(e.state().phase, Phase::Absent); let n = 44100 * 8 * 2;
        assert!(y[n..].iter().zip(&m[n - 2 * LATENCY..]).all(|(a, b)| (a - b).abs() < 1e-5));
        let mut z = vec![0.0; 88200 * 3]; for c in z.chunks_mut(1000) { e.push_reference(&vec![0.0; c.len()]); e.process(c); }
        assert!(z[88200..].iter().all(|v| v.abs() < 1e-6));
    }
}
