//! Echo model in the STFT domain. Slow part: per bin a Kalman filter from the last TAPS reference frames of both channels to both
//! output channels, with full covariance, so correlated left/right channels converge as fast as independent ones.
//! Fast part: per band two complex gains per output channel, pooled over the band, which follow a turning head within 0.1-0.2 s.
use crate::BINS;
use realfft::num_complex::Complex32 as C;

pub const TAPS: usize = 3;
const D: usize = 2 * TAPS;
pub const GB: usize = 20;

// Settings found with sim/eval.py. Faster learning cancels more of a lone echo and follows heads better, but lets voices disturb the filter.
const PROCESS: f32 = 0.012; // how much the path may change per frame, relative to its size
const PROCESS_OLD: f32 = 0.07 * PROCESS; // the same for the taps that hold reverb
const LEAK: f32 = 0.0005;
const NEAR_FLOOR: f32 = 0.6; // unexplained power: at least this share of the current frame,
const NEAR_KEEP: f32 = 0.4; // else a running average that keeps this much
const SMOOTH: [f32; 3] = [0.9, 0.6, 0.15]; // pull towards the neighbours, weights of the first and second neighbour
const FAST_KEEP: f32 = 0.88;
const FAST_PRIOR: f32 = 20.0;

type V = [f32; BINS];
#[derive(Clone)]
pub struct Cv { pub re: Box<V>, pub im: Box<V> }
impl Cv { pub fn new() -> Self { Cv { re: vec![0.0; BINS].try_into().unwrap(), im: vec![0.0; BINS].try_into().unwrap() } }
    pub fn clear(&mut self) { self.re.fill(0.0); self.im.fill(0.0); } }
fn v() -> Box<V> { vec![0.0; BINS].try_into().unwrap() }

pub struct Filter {
    x: Vec<Cv>, head: usize,      // reference frames, ring of TAPS x 2 channels
    w: [Vec<Cv>; 2],              // w[ear][input]
    p: Vec<Cv>,                   // upper triangle of the covariance
    u: Vec<Cv>, s: Box<V>,
    pub part: [[Cv; 2]; 2],       // part[ear][ref channel]: slow estimate split by reference channel
    pub err: [Cv; 2], pub psi: Box<V>, raw: Box<V>, tmp: Box<V>, rel: Box<V>, sm: Cv,
    a: [[[f32; 4]; GB]; 2], b: [[[C; 2]; GB]; 2], g: [[[C; 2]; GB + 2]; 2],
    pub echo: [Cv; 2], pub edges: [usize; GB + 1], mid: [f32; GB], pub frames: u32,
    /// Smoothed correlation of the input with the prediction, for the delay tracker, and its expected size and noise power.
    pub corr: [Corr; 2],
}
/// One running average of it; index 0 is the long one.
pub struct Corr { pub x: Cv, pub expect: f32, pub noise: f32 }
fn tri(i: usize, j: usize) -> usize { i * D - i * (i + 1) / 2 + j }
impl Filter {
    pub fn new() -> Self {
        let mut edges = [0; GB + 1];
        for (i, e) in edges.iter_mut().enumerate() { *e = (6.0 * (BINS as f64 / 6.0).powf(i as f64 / GB as f64)).round() as usize; }
        edges[0] = 0; for i in 1..=GB { if edges[i] < edges[i - 1] + 6 { edges[i] = edges[i - 1] + 6; } } edges[GB] = BINS;
        let mut mid = [0.0; GB]; for i in 0..GB { mid[i] = (edges[i] + edges[i + 1]) as f32 / 2.0; }
        let cv = |n| (0..n).map(|_| Cv::new()).collect::<Vec<_>>(); let c2 = || [Cv::new(), Cv::new()];
        let mut f = Filter { x: cv(D), head: 0, w: [cv(D), cv(D)], p: cv(D * (D + 1) / 2), u: cv(D), s: v(), part: [c2(), c2()], err: c2(), psi: v(), raw: v(), tmp: v(), rel: v(), sm: Cv::new(),
            a: [[[0.0; 4]; GB]; 2], b: [[[C::new(0.0, 0.0); 2]; GB]; 2], g: [[[C::new(1.0, 0.0); 2]; GB + 2]; 2], echo: c2(), edges, mid, frames: 0, corr: [(); 2].map(|_| Corr { x: Cv::new(), expect: 0.0, noise: 0.0 }) };
        f.reset(); f
    }
    pub fn reset(&mut self) {
        for x in &mut self.x { x.clear(); }
        for e in 0..2 { for w in &mut self.w[e] { w.clear(); } }
        for i in 0..D { for j in i..D { let p = &mut self.p[tri(i, j)]; p.clear(); if i == j { p.re.fill(if i < 2 { 0.5 } else { 0.05 }); } } }
        self.psi.fill(0.0); self.a = [[[0.0; 4]; GB]; 2]; self.b = [[[C::new(0.0, 0.0); 2]; GB]; 2]; self.g = [[[C::new(1.0, 0.0); 2]; GB + 2]; 2]; self.frames = 0;
        for c in &mut self.corr { c.x.clear(); c.expect = 0.0; c.noise = 0.0; }
    }
    /// Makes room for the next reference frame; it goes into `current`, then call `step`.
    pub fn slot(&mut self) { self.head = (self.head + TAPS - 1) % TAPS; }
    /// Is the radio playing at the place in question?
    pub fn loud(&self) -> bool { let x = &self.x[2 * self.head..2 * self.head + 2]; x.iter().map(|x| x.re.iter().chain(x.im.iter()).map(|v| v * v).sum::<f32>()).sum::<f32>() > 1e-4 }
    pub fn current(&mut self) -> &mut [Cv] { let h = self.head; &mut self.x[2 * h..2 * h + 2] }

    /// One frame: predicts the echo in `y`, learns, leaves the estimate in `self.echo`.
    pub fn step(&mut self, y: &[Cv; 2]) {
        let head = self.head; let idx = |i: usize| 2 * ((head + i / 2) % TAPS) + i % 2;
        self.frames += 1;
        self.predict(&idx);
        for e in 0..2 { for k in 0..BINS {
            self.err[e].re[k] = y[e].re[k] - self.part[e][0].re[k] - self.part[e][1].re[k];
            self.err[e].im[k] = y[e].im[k] - self.part[e][0].im[k] - self.part[e][1].im[k];
        } }
        // Everything the model does not explain in this bin (voices, codec noise) sets how much the filter may learn from it.
        for k in 0..BINS { self.raw[k] = 0.5 * (self.err[0].re[k].powi(2) + self.err[0].im[k].powi(2) + self.err[1].re[k].powi(2) + self.err[1].im[k].powi(2)); }
        let (r, t) = (&self.raw, &mut self.tmp);
        for k in 2..BINS - 2 { t[k] = 0.2 * (r[k - 2] + r[k - 1] + r[k] + r[k + 1] + r[k + 2]); }
        (t[0], t[1], t[BINS - 2], t[BINS - 1]) = (t[2], t[2], t[BINS - 3], t[BINS - 3]);
        for k in 0..BINS { let n = self.tmp[k]; let o = self.psi[k]; self.psi[k] = if self.frames == 1 { n } else { (NEAR_KEEP * o + (1.0 - NEAR_KEEP) * n).max(NEAR_FLOOR * n) + 1e-10 }; }
        self.correlate(y);
        self.learn(&idx); if self.frames % 2 == 0 { self.smooth(); } self.predict(&idx);
        self.fast(y);
    }
    fn correlate(&mut self, y: &[Cv; 2]) {
        self.sm.clear(); let (mut b, mut n) = ([0.0f32; 8], [0.0f32; 8]);
        for e in 0..2 {
            let (l, r, y, psi) = (&self.part[e][0], &self.part[e][1], &y[e], &self.psi);
            for c in (8..BINS).step_by(8) { for j in 0..8 { let k = c + j;
                let (pr, pi) = (l.re[k] + r.re[k], l.im[k] + r.im[k]); let q = pr * pr + pi * pi; let w = 1.0 / (psi[k] + q);
                self.sm.re[k] += w * (y.re[k] * pr + y.im[k] * pi); self.sm.im[k] += w * (y.im[k] * pr - y.re[k] * pi);
                b[j] += w * q; n[j] += w * w * q * psi[k];
            } }
        }
        let (b, n) = (b.iter().sum::<f32>(), n.iter().sum::<f32>());
        for (c, m) in self.corr.iter_mut().zip([0.87f32, 0.5]) {
            for k in 0..BINS { c.x.re[k] = m * c.x.re[k] + self.sm.re[k]; c.x.im[k] = m * c.x.im[k] + self.sm.im[k]; }
            c.expect = m * c.expect + b; c.noise = m * m * c.noise + 0.5 * n;
        }
    }
    fn predict(&mut self, idx: &impl Fn(usize) -> usize) {
        for e in 0..2 {
            for c in 0..2 { self.part[e][c].clear(); }
            for i in 0..D {
                let (x, w, o) = (&self.x[idx(i)], &self.w[e][i], &mut self.part[e][i % 2]);
                let (xr, xi, wr, wi, or, oi) = (&*x.re, &*x.im, &*w.re, &*w.im, &mut *o.re, &mut *o.im);
                for k in 0..BINS { or[k] += xr[k] * wr[k] - xi[k] * wi[k]; oi[k] += xr[k] * wi[k] + xi[k] * wr[k]; }
            }
        }
    }
    fn learn(&mut self, idx: &impl Fn(usize) -> usize) {
        let keep = 1.0 - LEAK;
        // Process noise follows the size of the filter itself.
        for k in 0..BINS { self.tmp[k] = 1e-5; }
        for e in 0..2 { for i in 0..2 { let w = &self.w[e][i]; for k in 0..BINS { self.tmp[k] += 0.25 * (w.re[k] * w.re[k] + w.im[k] * w.im[k]); } } }
        for i in 0..D {
            let q = if i < 2 { PROCESS } else { PROCESS_OLD }; let p = &mut self.p[tri(i, i)].re;
            for k in 0..BINS { p[k] = (p[k] + q * self.tmp[k]).min(4.0); }
        }
        // u = P conj(x)
        for i in 0..D {
            let (ur, ui) = { let u = &mut self.u[i]; (&mut *u.re, &mut *u.im) };
            ur.fill(0.0); ui.fill(0.0);
            for j in 0..D {
                let x = &self.x[idx(j)]; let (p, sg) = if j >= i { (&self.p[tri(i, j)], 1.0) } else { (&self.p[tri(j, i)], -1.0f32) };
                let (pr, pi, xr, xi) = (&*p.re, &*p.im, &*x.re, &*x.im);
                for k in 0..BINS { let q = sg * pi[k]; ur[k] += pr[k] * xr[k] + q * xi[k]; ui[k] += q * xr[k] - pr[k] * xi[k]; }
            }
        }
        self.s.copy_from_slice(&*self.psi);
        for i in 0..D { let (x, u) = (&self.x[idx(i)], &self.u[i]); for k in 0..BINS { self.s[k] += x.re[k] * u.re[k] - x.im[k] * u.im[k]; } }
        for k in 0..BINS { self.s[k] = 1.0 / self.s[k].max(1e-12); }
        for e in 0..2 { for i in 0..D {
            let (u, w, er) = (&self.u[i], &mut self.w[e][i], &self.err[e]);
            for k in 0..BINS { let (a, b) = (u.re[k] * self.s[k], u.im[k] * self.s[k]);
                w.re[k] = keep * w.re[k] + a * er.re[k] - b * er.im[k]; w.im[k] = keep * w.im[k] + a * er.im[k] + b * er.re[k]; }
        } }
        for i in 0..D { for j in i..D {
            let (a, b, p) = (&self.u[i], &self.u[j], &mut self.p[tri(i, j)]);
            for k in 0..BINS { let s = self.s[k]; p.re[k] -= s * (a.re[k] * b.re[k] + a.im[k] * b.im[k]); p.im[k] -= s * (a.im[k] * b.re[k] - a.re[k] * b.im[k]); }
            if i == j { for k in 0..BINS { p.re[k] = p.re[k].max(1e-7); p.im[k] = 0.0; } }
        } }
    }
    /// The real path is short, so neighbouring bins have similar weights. Pulling each towards its neighbours, the reliable ones counting
    /// more, removes estimation noise and fills bins the music has not excited yet.
    fn smooth(&mut self) {
        let [mu, c1, c2] = SMOOTH;
        for i in 0..D {
            let p = &self.p[tri(i, i)].re; let (r, n) = (&mut self.rel, &mut self.tmp);
            for k in 0..BINS { r[k] = 1.0 / p[k]; }
            for k in 2..BINS - 2 { n[k] = mu / (r[k] + c1 * (r[k - 1] + r[k + 1]) + c2 * (r[k - 2] + r[k + 2])); }
            for e in 0..2 { let w = &mut self.w[e][i]; for v in [&mut w.re, &mut w.im] {
                let a = &mut self.sm.re; for k in 0..BINS { a[k] = v[k] * r[k]; }
                for k in 2..BINS - 2 { v[k] = (1.0 - mu) * v[k] + n[k] * (a[k] + c1 * (a[k - 1] + a[k + 1]) + c2 * (a[k - 2] + a[k + 2])); }
            } }
        }
    }
    /// Delay in samples that has crept into the weights instead of the reading position.
    pub fn offset(&self) -> f64 {
        let (mut re, mut im) = (0.0f64, 0.0f64);
        for i in 0..2 { let p = &self.p[tri(i, i)].re; for e in 0..2 { let w = &self.w[e][i]; let (mut a, mut b) = (0.0f32, 0.0f32);
            for k in 4..BINS - 1 { let r = 1.0 / (p[k] + p[k + 1]); a += r * (w.re[k + 1] * w.re[k] + w.im[k + 1] * w.im[k]); b += r * (w.im[k + 1] * w.re[k] - w.re[k + 1] * w.im[k]); }
            re += a as f64; im += b as f64;
        } }
        if re == 0.0 && im == 0.0 { 0.0 } else { -im.atan2(re) * crate::N as f64 / std::f64::consts::TAU }
    }
    /// Moves `d` samples of delay out of the weights; the caller moves the reading position back by the same amount. The prediction stays the same.
    pub fn recentre(&mut self, d: f64) {
        let a = std::f64::consts::TAU * d / crate::N as f64;
        for k in 0..BINS { let (s, c) = (a * k as f64).sin_cos(); self.sm.re[k] = c as f32; self.sm.im[k] = s as f32; }
        let r = &self.sm;
        let turn = |v: &mut Cv, sg: f32| for k in 0..BINS { let (x, y, c, s) = (v.re[k], v.im[k], r.re[k], sg * r.im[k]); v.re[k] = x * c - y * s; v.im[k] = x * s + y * c; };
        for e in 0..2 { for w in &mut self.w[e] { turn(w, 1.0); } }
        for x in &mut self.x { turn(x, -1.0); }
    }
    fn fast(&mut self, y: &[Cv; 2]) {
        
        for k in 0..BINS { self.s[k] = 1.0 / (self.psi[k] + 1e-10); }
        for e in 0..2 {
            let (l, r) = (&self.part[e][0], &self.part[e][1]);
            for b in 0..GB {
                let z = self.edges[b]..self.edges[b + 1];
                let (w, lr, li, rr, ri, yr, yi) = (&self.s[z.clone()], &l.re[z.clone()], &l.im[z.clone()], &r.re[z.clone()], &r.im[z.clone()], &y[e].re[z.clone()], &y[e].im[z]);
                let a = [dot(w, lr, lr, li, li, 1.0), dot(w, rr, rr, ri, ri, 1.0), dot(w, lr, rr, li, ri, 1.0), dot(w, lr, ri, li, rr, -1.0)];
                let h = [C::new(dot(w, lr, yr, li, yi, 1.0), dot(w, lr, yi, li, yr, -1.0)), C::new(dot(w, rr, yr, ri, yi, 1.0), dot(w, rr, yi, ri, yr, -1.0))];
                let (aa, bb) = (&mut self.a[e][b], &mut self.b[e][b]);
                for i in 0..4 { aa[i] = FAST_KEEP * aa[i] + a[i]; } for i in 0..2 { bb[i] = bb[i] * FAST_KEEP + h[i]; }
                let lam = FAST_PRIOR; let (a1, a2, c) = (aa[0] + lam, aa[1] + lam, C::new(aa[2], aa[3])); let (h1, h2) = (bb[0] + lam, bb[1] + lam);
                let det = (a1 * a2 - c.norm_sqr()).max(1e-9);
                let lim = |g: C| { let n = g.norm(); if n > 2.0 { g * (2.0 / n) } else { g } };
                self.g[e][b + 1] = [lim((h1 * a2 - c * h2) / det), lim((h2 * a1 - c.conj() * h1) / det)];
            }
            self.g[e][0] = self.g[e][1]; self.g[e][GB + 1] = self.g[e][GB];
            // Gains run straight from one band centre to the next.
            let mut from = 0;
            for b in 0..=GB {
                let (m0, m1) = (if b == 0 { 0.0 } else { self.mid[b - 1] }, if b == GB { BINS as f32 } else { self.mid[b] }); let to = if b == GB { BINS } else { m1.ceil() as usize };
                let (p, q) = (&self.g[e][b], &self.g[e][b + 1]); let s = 1.0 / (m1 - m0); let (d1, d2) = ((q[0] - p[0]) * s, (q[1] - p[1]) * s); let o = &mut self.echo[e];
                for k in from..to {
                    let f = k as f32 - m0; let (ar, ai, br, bi) = (p[0].re + d1.re * f, p[0].im + d1.im * f, p[1].re + d2.re * f, p[1].im + d2.im * f);
                    o.re[k] = ar * l.re[k] - ai * l.im[k] + br * r.re[k] - bi * r.im[k]; o.im[k] = ar * l.im[k] + ai * l.re[k] + br * r.im[k] + bi * r.re[k];
                }
                from = to;
            }
        }
    }
}
/// Sum of w (a b + s c d), eight at a time.
fn dot(w: &[f32], a: &[f32], b: &[f32], c: &[f32], d: &[f32], s: f32) -> f32 {
    let n = w.len(); let (a, b, c, d) = (&a[..n], &b[..n], &c[..n], &d[..n]); let mut t = [0.0f32; 8]; let m = n / 8 * 8;
    for i in (0..m).step_by(8) { let (w, a, b, c, d): (&[f32; 8], &[f32; 8], &[f32; 8], &[f32; 8], &[f32; 8]) = (w[i..i + 8].try_into().unwrap(), a[i..i + 8].try_into().unwrap(), b[i..i + 8].try_into().unwrap(), c[i..i + 8].try_into().unwrap(), d[i..i + 8].try_into().unwrap());
        for j in 0..8 { t[j] += w[j] * (a[j] * b[j] + s * c[j] * d[j]); } }
    t.iter().sum::<f32>() + (m..n).map(|i| w[i] * (a[i] * b[i] + s * c[i] * d[i])).sum::<f32>()
}
