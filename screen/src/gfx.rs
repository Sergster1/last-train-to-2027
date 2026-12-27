//! Compositor: premultiplied RGBA sprites with per-row spans over an opaque RGB frame, plus antialiased primitives.
//! All integer blending goes through a few row functions whose vector and scalar paths agree exactly.

use std::arch::x86_64::*;

/// Bytes R, G, B, A in memory order.
pub type Px = u32;

/// 0xRRGGBB -> opaque pixel.
#[inline]
pub const fn rgb(c: u32) -> Px {
    ((c >> 16) & 0xff) | (c & 0xff00) | ((c & 0xff) << 16) | 0xff00_0000
}

#[inline]
fn each(f: impl Fn(u32) -> u32) -> Px {
    f(0) | f(8) << 8 | f(16) << 16 | f(24) << 24
}

/// Colour between a and b.
#[inline]
pub fn mix(a: Px, b: Px, f: f32) -> Px {
    let f = (f.clamp(0.0, 1.0) * 256.0 + 0.5) as u32;
    each(|s| (((a >> s) & 0xff) * (256 - f) + ((b >> s) & 0xff) * f + 128) >> 8)
}

#[inline]
fn div255(v: u32) -> u32 {
    let v = v + 128;
    (v + (v >> 8)) >> 8
}

/// Colour with coverage 0..=255, premultiplied.
#[inline]
pub fn premul(c: Px, a: u32) -> Px {
    let ch = |s: u32| div255(((c >> s) & 0xff) * a);
    ch(0) | ch(8) << 8 | ch(16) << 16 | a << 24
}

#[inline]
pub fn over1(d: Px, s: Px) -> Px {
    let ia = 255 - (s >> 24);
    each(|sh| (div255(((d >> sh) & 0xff) * ia) + ((s >> sh) & 0xff)).min(255))
}

#[inline]
fn scale1(s: Px, op: u32) -> Px {
    each(|sh| (((s >> sh) & 0xff) * op + 128) >> 8)
}

/// dst = src * op/256 over dst, op in 0..=256.
pub fn over_row(dst: &mut [Px], src: &[Px], op: u32) {
    let n = dst.len().min(src.len());
    let mut i = 0;
    // SAFETY: SSE2 is part of x86_64, and every load and store stays below n.
    unsafe {
        let z = _mm_setzero_si128();
        let k255 = _mm_set1_epi16(255);
        let k128 = _mm_set1_epi16(128);
        let vop = _mm_set1_epi16(op as i16);
        while i + 4 <= n {
            let s = _mm_loadu_si128(src.as_ptr().add(i) as *const __m128i);
            let d = _mm_loadu_si128(dst.as_ptr().add(i) as *const __m128i);
            let (mut sl, mut sh) = (_mm_unpacklo_epi8(s, z), _mm_unpackhi_epi8(s, z));
            if op != 256 {
                sl = _mm_srli_epi16(_mm_add_epi16(_mm_mullo_epi16(sl, vop), k128), 8);
                sh = _mm_srli_epi16(_mm_add_epi16(_mm_mullo_epi16(sh, vop), k128), 8);
            }
            let al = _mm_shufflehi_epi16(_mm_shufflelo_epi16(sl, 0xff), 0xff);
            let ah = _mm_shufflehi_epi16(_mm_shufflelo_epi16(sh, 0xff), 0xff);
            let dl = _mm_add_epi16(_mm_mullo_epi16(_mm_unpacklo_epi8(d, z), _mm_sub_epi16(k255, al)), k128);
            let dh = _mm_add_epi16(_mm_mullo_epi16(_mm_unpackhi_epi8(d, z), _mm_sub_epi16(k255, ah)), k128);
            let dl = _mm_srli_epi16(_mm_add_epi16(dl, _mm_srli_epi16(dl, 8)), 8);
            let dh = _mm_srli_epi16(_mm_add_epi16(dh, _mm_srli_epi16(dh, 8)), 8);
            let out = _mm_adds_epu8(_mm_packus_epi16(dl, dh), _mm_packus_epi16(sl, sh));
            _mm_storeu_si128(dst.as_mut_ptr().add(i) as *mut __m128i, out);
            i += 4;
        }
    }
    while i < n {
        dst[i] = over1(dst[i], if op == 256 { src[i] } else { scale1(src[i], op) });
        i += 1;
    }
}

/// dst += src * op/256, saturating.
pub fn add_row(dst: &mut [Px], src: &[Px], op: u32) {
    let n = dst.len().min(src.len());
    let mut i = 0;
    // SAFETY: as in over_row.
    unsafe {
        let z = _mm_setzero_si128();
        let k128 = _mm_set1_epi16(128);
        let vop = _mm_set1_epi16(op as i16);
        while i + 4 <= n {
            let s = _mm_loadu_si128(src.as_ptr().add(i) as *const __m128i);
            let d = _mm_loadu_si128(dst.as_ptr().add(i) as *const __m128i);
            let sl = _mm_srli_epi16(_mm_add_epi16(_mm_mullo_epi16(_mm_unpacklo_epi8(s, z), vop), k128), 8);
            let sh = _mm_srli_epi16(_mm_add_epi16(_mm_mullo_epi16(_mm_unpackhi_epi8(s, z), vop), k128), 8);
            _mm_storeu_si128(dst.as_mut_ptr().add(i) as *mut __m128i, _mm_adds_epu8(d, _mm_packus_epi16(sl, sh)));
            i += 4;
        }
    }
    while i < n {
        let (s, d) = (scale1(src[i], op), dst[i]);
        dst[i] = each(|sh| (((d >> sh) & 0xff) + ((s >> sh) & 0xff)).min(255));
        i += 1;
    }
}

/// dst = a + (b - a) * f/256.
pub fn lerp_row(dst: &mut [Px], a: &[Px], b: &[Px], f: u32) {
    let n = dst.len().min(a.len()).min(b.len());
    let mut i = 0;
    // SAFETY: as in over_row.
    unsafe {
        let z = _mm_setzero_si128();
        let (vb, va) = (_mm_set1_epi16(f as i16), _mm_set1_epi16((256 - f) as i16));
        let k = _mm_set1_epi16(128);
        while i + 4 <= n {
            let pa = _mm_loadu_si128(a.as_ptr().add(i) as *const __m128i);
            let pb = _mm_loadu_si128(b.as_ptr().add(i) as *const __m128i);
            let m = |x: __m128i, y: __m128i| {
                _mm_srli_epi16(_mm_add_epi16(_mm_add_epi16(_mm_mullo_epi16(x, va), _mm_mullo_epi16(y, vb)), k), 8)
            };
            let lo = m(_mm_unpacklo_epi8(pa, z), _mm_unpacklo_epi8(pb, z));
            let hi = m(_mm_unpackhi_epi8(pa, z), _mm_unpackhi_epi8(pb, z));
            _mm_storeu_si128(dst.as_mut_ptr().add(i) as *mut __m128i, _mm_packus_epi16(lo, hi));
            i += 4;
        }
    }
    while i < n {
        dst[i] = each(|s| (((a[i] >> s) & 0xff) * (256 - f) + ((b[i] >> s) & 0xff) * f + 128) >> 8);
        i += 1;
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Rect {
    pub x0: i32,
    pub y0: i32,
    pub x1: i32,
    pub y1: i32,
}

impl Rect {
    pub const fn new(x: i32, y: i32, w: i32, h: i32) -> Rect {
        Rect { x0: x, y0: y, x1: x + w, y1: y + h }
    }
    /// From inclusive corner pixels, as the design writes them.
    pub const fn incl(x0: i32, y0: i32, x1: i32, y1: i32) -> Rect {
        Rect { x0, y0, x1: x1 + 1, y1: y1 + 1 }
    }
    pub fn and(self, o: Rect) -> Rect {
        Rect { x0: self.x0.max(o.x0), y0: self.y0.max(o.y0), x1: self.x1.min(o.x1), y1: self.y1.min(o.y1) }
    }
    pub fn empty(self) -> bool {
        self.x1 <= self.x0 || self.y1 <= self.y0
    }
    pub fn w(self) -> i32 {
        self.x1 - self.x0
    }
    pub fn h(self) -> i32 {
        self.y1 - self.y0
    }
}

#[derive(Clone, Copy)]
struct Span {
    x: u32,
    n: u32,
    opaque: bool,
}

/// A picture ready for drawing: premultiplied pixels and, per row, the runs that are not fully transparent.
pub struct Sprite {
    pub w: i32,
    pub h: i32,
    pub px: Vec<Px>,
    spans: Vec<Span>,
    rows: Vec<(u32, u32)>,
}

impl Sprite {
    pub fn new(w: i32, h: i32, px: Vec<Px>) -> Sprite {
        assert_eq!(px.len(), (w * h) as usize);
        let mut spans: Vec<Span> = Vec::new();
        let mut rows = Vec::with_capacity(h as usize);
        let kind = |p: Px| match p >> 24 {
            0 if p == 0 => 0u8,
            255 => 2,
            _ => 1,
        };
        for row in px.chunks_exact(w as usize) {
            let first = spans.len();
            let mut x = 0;
            while x < row.len() {
                let (k, s) = (kind(row[x]), x);
                while x < row.len() && kind(row[x]) == k {
                    x += 1;
                }
                if k == 0 {
                    continue;
                }
                let n = (x - s) as u32;
                // Short opaque runs next to soft ones are cheaper as part of them.
                if spans.len() > first {
                    let last = spans.last_mut().unwrap();
                    let touching = last.x + last.n == s as u32;
                    if touching && ((!last.opaque && (k == 1 || n < 8)) || (last.opaque && last.n < 8 && k == 1)) {
                        last.n += n;
                        last.opaque = false;
                        continue;
                    }
                }
                spans.push(Span { x: s as u32, n, opaque: k == 2 });
            }
            rows.push((first as u32, spans.len() as u32));
        }
        Sprite { w, h, px, spans, rows }
    }

    /// The same looping picture shifted right by a fraction of a pixel.
    pub fn shifted(&self, frac: f32) -> Sprite {
        let f = (frac * 256.0).round() as u32;
        let w = self.w as usize;
        let mut out = vec![0; self.px.len()];
        for (row, dst) in self.px.chunks_exact(w).zip(out.chunks_exact_mut(w)) {
            let mut prev = row.to_vec();
            prev.rotate_right(1);
            lerp_row(dst, row, &prev, f);
        }
        Sprite::new(self.w, self.h, out)
    }

    /// n versions, each 1/n px further right, for smooth slow movement. `pad` adds an empty column so nothing wraps.
    pub fn phases(self, n: usize, pad: bool) -> Vec<Sprite> {
        let base = if pad { self.padded() } else { self };
        let mut v: Vec<Sprite> = (1..n).map(|i| base.shifted(i as f32 / n as f32)).collect();
        v.insert(0, base);
        v
    }

    fn padded(&self) -> Sprite {
        let mut px = Vec::with_capacity(((self.w + 1) * self.h) as usize);
        for row in self.px.chunks_exact(self.w as usize) {
            px.extend_from_slice(row);
            px.push(0);
        }
        Sprite::new(self.w + 1, self.h, px)
    }

    /// Moved down by a fraction of a pixel; one row is added below.
    pub fn lowered(&self, frac: f32) -> Sprite {
        let w = self.w as usize;
        let mut a = self.px.clone();
        a.resize(a.len() + w, 0);
        let mut b = vec![0; w];
        b.extend_from_slice(&self.px);
        let mut out = vec![0; a.len()];
        lerp_row(&mut out, &a, &b, (frac * 256.0).round() as u32);
        Sprite::new(self.w, self.h + 1, out)
    }

    pub fn crop(&self, r: Rect) -> Sprite {
        let r = r.and(Rect::new(0, 0, self.w, self.h));
        let mut px = Vec::with_capacity((r.w() * r.h()) as usize);
        for y in r.y0..r.y1 {
            let o = (y * self.w) as usize;
            px.extend_from_slice(&self.px[o + r.x0 as usize..o + r.x1 as usize]);
        }
        Sprite::new(r.w(), r.h(), px)
    }
}

/// Weights of source samples for each output sample along one axis (triangle filter, area-wide when shrinking).
fn axis(src: i32, dst: i32) -> Vec<(usize, Vec<f32>)> {
    let step = src as f32 / dst as f32;
    let radius = step.max(1.0);
    (0..dst)
        .map(|i| {
            let c = (i as f32 + 0.5) * step - 0.5;
            let a = ((c - radius).ceil().max(0.0) as i32).min(src - 1);
            let b = ((c + radius).floor() as i32).clamp(a, src - 1);
            let mut w: Vec<f32> = (a..=b).map(|s| (1.0 - (s as f32 - c).abs() / radius).max(0.0)).collect();
            let sum: f32 = w.iter().sum();
            if sum <= 0.0 {
                w = vec![1.0];
            } else {
                w.iter_mut().for_each(|v| *v /= sum);
            }
            (a as usize, w)
        })
        .collect()
}

pub fn resize(px: &[Px], sw: i32, sh: i32, w: i32, h: i32) -> Vec<Px> {
    let (ax, ay) = (axis(sw, w), axis(sh, h));
    let mut mid = vec![[0f32; 4]; (w * sh) as usize];
    for (row, dst) in px.chunks_exact(sw as usize).zip(mid.chunks_exact_mut(w as usize)) {
        for ((a, ws), out) in ax.iter().zip(dst) {
            for (p, k) in row[*a..].iter().zip(ws) {
                for (c, v) in out.iter_mut().enumerate() {
                    *v += ((p >> (8 * c)) & 0xff) as f32 * k;
                }
            }
        }
    }
    let mut out = Vec::with_capacity((w * h) as usize);
    for (a, ws) in &ay {
        for x in 0..w as usize {
            let mut acc = [0f32; 4];
            for (j, k) in ws.iter().enumerate() {
                let m = &mid[(a + j) * w as usize + x];
                (0..4).for_each(|c| acc[c] += m[c] * k);
            }
            out.push(acc.iter().enumerate().fold(0, |p, (c, v)| p | ((v + 0.5) as u32).min(255) << (8 * c)));
        }
    }
    out
}

pub struct Frame {
    pub w: i32,
    pub h: i32,
    pub px: Vec<Px>,
    /// Everything draws inside this.
    pub clip: Rect,
}

impl Frame {
    pub fn new(w: i32, h: i32) -> Frame {
        Frame { w, h, px: vec![0xff00_0000; (w * h) as usize], clip: Rect::new(0, 0, w, h) }
    }

    /// Fully transparent, for building sprites; blending keeps correct premultiplied alpha.
    pub fn canvas(w: i32, h: i32) -> Frame {
        let mut f = Frame::new(w, h);
        f.px.fill(0);
        f
    }

    pub fn bake(self) -> Sprite {
        Sprite::new(self.w, self.h, self.px)
    }

    pub fn set_clip(&mut self, r: Rect) {
        self.clip = r.and(Rect::new(0, 0, self.w, self.h));
    }

    pub fn unclip(&mut self) {
        self.clip = Rect::new(0, 0, self.w, self.h);
    }

    #[inline]
    pub fn row(&mut self, y: i32, x0: i32, x1: i32) -> &mut [Px] {
        let o = (y * self.w) as usize;
        &mut self.px[o + x0 as usize..o + x1 as usize]
    }

    pub fn sprite(&mut self, s: &Sprite, x: i32, y: i32) {
        self.draw(s, x, y, 1.0, false)
    }

    pub fn sprite_op(&mut self, s: &Sprite, x: i32, y: i32, opacity: f32) {
        self.draw(s, x, y, opacity, false)
    }

    pub fn sprite_add(&mut self, s: &Sprite, x: i32, y: i32, amount: f32) {
        self.draw(s, x, y, amount, true)
    }

    fn draw(&mut self, s: &Sprite, x: i32, y: i32, opacity: f32, add: bool) {
        let op = (opacity.clamp(0.0, 1.0) * 256.0 + 0.5) as u32;
        let r = Rect::new(x, y, s.w, s.h).and(self.clip);
        if op == 0 || r.empty() {
            return;
        }
        for yy in r.y0..r.y1 {
            let sy = (yy - y) as usize;
            let (a, b) = s.rows[sy];
            let srow = &s.px[sy * s.w as usize..(sy + 1) * s.w as usize];
            for sp in &s.spans[a as usize..b as usize] {
                let left = x + sp.x as i32;
                if left >= r.x1 {
                    break;
                }
                let (x0, x1) = (left.max(r.x0), (left + sp.n as i32).min(r.x1));
                if x1 <= x0 {
                    continue;
                }
                let src = &srow[(x0 - x) as usize..(x1 - x) as usize];
                let dst = self.row(yy, x0, x1);
                if add {
                    add_row(dst, src, op);
                } else if sp.opaque && op == 256 {
                    dst.copy_from_slice(src);
                } else {
                    over_row(dst, src, op);
                }
            }
        }
    }

    /// Sprite at a fractional x; `phases` come from `Sprite::phases`.
    pub fn glide(&mut self, phases: &[Sprite], x: f64, y: i32, opacity: f32) {
        let n = phases.len() as i64;
        let q = (x * n as f64).round() as i64;
        self.sprite_op(&phases[q.rem_euclid(n) as usize], q.div_euclid(n) as i32, y, opacity);
    }

    /// A looping strip whose left edge has travelled `offset` pixels leftwards.
    pub fn strip(&mut self, phases: &[Sprite], offset: f64, y: i32) {
        let w = phases[0].w;
        let x = -offset.rem_euclid(w as f64);
        self.glide(phases, x, y, 1.0);
        self.glide(phases, x + w as f64, y, 1.0);
    }

    pub fn fill(&mut self, r: Rect, c: Px) {
        let r = r.and(self.clip);
        if !r.empty() {
            for y in r.y0..r.y1 {
                self.row(y, r.x0, r.x1).fill(c);
            }
        }
    }

    pub fn fill_a(&mut self, r: Rect, c: Px, alpha: f32) {
        let a = (alpha.clamp(0.0, 1.0) * 255.0 + 0.5) as u32;
        if a == 255 {
            return self.fill(r, c);
        }
        let r = r.and(self.clip);
        if a > 0 && !r.empty() {
            let s = premul(c, a);
            for y in r.y0..r.y1 {
                self.row(y, r.x0, r.x1).iter_mut().for_each(|d| *d = over1(*d, s));
            }
        }
    }

    #[inline]
    pub fn plot(&mut self, i: usize, c: Px, cov: f32) {
        let a = (cov.clamp(0.0, 1.0) * 255.0 + 0.5) as u32;
        if a > 0 {
            self.px[i] = over1(self.px[i], premul(c, a));
        }
    }

    /// Filled circle with soft edge, made for small radii.
    pub fn disc(&mut self, cx: f32, cy: f32, r: f32, c: Px, alpha: f32) {
        if alpha <= 0.004 || r <= 0.0 {
            return;
        }
        let reach = r + 0.5;
        let b = Rect {
            x0: (cx - reach).floor() as i32,
            y0: (cy - reach).floor() as i32,
            x1: (cx + reach).ceil() as i32,
            y1: (cy + reach).ceil() as i32,
        }
        .and(self.clip);
        for y in b.y0..b.y1 {
            let dy = y as f32 + 0.5 - cy;
            let o = (y * self.w) as usize;
            for x in b.x0..b.x1 {
                let dx = x as f32 + 0.5 - cx;
                let d2 = dx * dx + dy * dy;
                if d2 < reach * reach {
                    self.plot(o + x as usize, c, (reach - d2.sqrt()).min(1.0) * alpha);
                }
            }
        }
    }

    /// Thick line with round ends.
    pub fn stroke(&mut self, a: (f32, f32), b: (f32, f32), width: f32, c: Px, alpha: f32) {
        if alpha <= 0.004 {
            return;
        }
        let h = width * 0.5 + 0.5;
        let bb = Rect {
            x0: (a.0.min(b.0) - h).floor() as i32,
            y0: (a.1.min(b.1) - h).floor() as i32,
            x1: (a.0.max(b.0) + h).ceil() as i32,
            y1: (a.1.max(b.1) + h).ceil() as i32,
        }
        .and(self.clip);
        let (dx, dy) = (b.0 - a.0, b.1 - a.1);
        let len2 = (dx * dx + dy * dy).max(1e-6);
        for y in bb.y0..bb.y1 {
            let py = y as f32 + 0.5 - a.1;
            let o = (y * self.w) as usize;
            let (mut x0, mut x1) = (bb.x0, bb.x1);
            if dy.abs() > 0.5 {
                // Only the part of the row near the line.
                let reach = h * len2.sqrt() / dy.abs() + 1.0;
                let mid = a.0 + dx * (py / dy);
                x0 = x0.max((mid - reach).floor() as i32);
                x1 = x1.min((mid + reach).ceil() as i32);
            }
            for x in x0..x1 {
                let px = x as f32 + 0.5 - a.0;
                let t = ((px * dx + py * dy) / len2).clamp(0.0, 1.0);
                let (ex, ey) = (px - t * dx, py - t * dy);
                let d2 = ex * ex + ey * ey;
                if d2 < h * h {
                    self.plot(o + x as usize, c, (h - d2.sqrt()).min(1.0) * alpha);
                }
            }
        }
    }

    pub fn round_rect(&mut self, r: Rect, rad: i32, c: Px) {
        self.round_rect_ends(r, rad, rad, c)
    }

    /// Different radii for the top and the bottom corners.
    pub fn round_rect_ends(&mut self, r: Rect, top: i32, bottom: i32, c: Px) {
        let b = r.and(self.clip);
        for y in b.y0..b.y1 {
            let (rad, dy) = if y < r.y0 + top {
                (top, (r.y0 + top) as f32 - (y as f32 + 0.5))
            } else if y >= r.y1 - bottom {
                (bottom, y as f32 + 0.5 - (r.y1 - bottom) as f32)
            } else {
                (0, 0.0)
            };
            self.fill(Rect { x0: r.x0 + rad, y0: y, x1: r.x1 - rad, y1: y + 1 }, c);
            let o = (y * self.w) as usize;
            for i in 0..rad {
                let dx = rad as f32 - (i as f32 + 0.5);
                let cov = rad as f32 + 0.5 - (dx * dx + dy * dy).sqrt();
                for x in [r.x0 + i, r.x1 - 1 - i] {
                    if x >= b.x0 && x < b.x1 {
                        self.plot(o + x as usize, c, cov);
                    }
                }
            }
        }
    }

    /// Filled polygon, 4x4 supersampled.
    pub fn polygon(&mut self, pts: &[(f32, f32)], c: Px, alpha: f32) {
        let (mut lo, mut hi) = ((1e6f32, 1e6f32), (-1e6f32, -1e6f32));
        for p in pts {
            lo = (lo.0.min(p.0), lo.1.min(p.1));
            hi = (hi.0.max(p.0), hi.1.max(p.1));
        }
        let b = Rect { x0: lo.0.floor() as i32, y0: lo.1.floor() as i32, x1: hi.0.ceil() as i32 + 1, y1: hi.1.ceil() as i32 + 1 }
            .and(self.clip);
        if b.empty() {
            return;
        }
        let mut cov = vec![0u8; b.w() as usize];
        for y in b.y0..b.y1 {
            cov.fill(0);
            for sy in 0..4 {
                let py = y as f32 + (sy as f32 + 0.5) / 4.0;
                let mut xs: Vec<f32> = Vec::new();
                for i in 0..pts.len() {
                    let (p, q) = (pts[i], pts[(i + 1) % pts.len()]);
                    if (p.1 <= py) != (q.1 <= py) {
                        xs.push(p.0 + (py - p.1) / (q.1 - p.1) * (q.0 - p.0));
                    }
                }
                xs.sort_by(f32::total_cmp);
                for pair in xs.chunks_exact(2) {
                    let s0 = (((pair[0] - b.x0 as f32) * 4.0).round() as i32).max(0);
                    let s1 = (((pair[1] - b.x0 as f32) * 4.0).round() as i32).min(b.w() * 4);
                    (s0..s1).for_each(|s| cov[(s / 4) as usize] += 1);
                }
            }
            let o = (y * self.w + b.x0) as usize;
            for (i, v) in cov.iter().enumerate() {
                self.plot(o + i, c, *v as f32 / 16.0 * alpha);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn simd_and_scalar_blend_agree() {
        let src: Vec<Px> = (0..64u32).map(|i| premul(rgb((i * 263_143) & 0xffffff), (i * 37) % 256)).collect();
        let base: Vec<Px> = (0..64u32).map(|i| rgb((i * 99_991) & 0xffffff)).collect();
        for op in [0, 1, 100, 255, 256] {
            for f in [over_row as fn(&mut [Px], &[Px], u32), add_row] {
                let mut a = base.clone();
                f(&mut a, &src, op);
                for i in 0..64 {
                    let mut one = [base[i]];
                    f(&mut one, &src[i..i + 1], op);
                    assert_eq!(a[i], one[0]);
                }
            }
        }
    }

    #[test]
    fn opaque_stays_opaque_and_clipping_is_safe() {
        let mut f = Frame::new(40, 30);
        let s = Sprite::new(8, 8, vec![premul(rgb(0xff8800), 120); 64]);
        for (x, y) in [(-100, 0), (-4, -4), (36, 28), (400, 5), (3, 3)] {
            f.sprite_op(&s, x, y, 0.7);
            f.sprite_add(&s, x, y, 0.7);
            f.disc(x as f32, y as f32, 6.3, rgb(0xffffff), 0.5);
            f.stroke((x as f32, y as f32), (20.0, 10.0), 4.0, rgb(0xffffff), 1.0);
            f.round_rect(Rect::new(x, y, 30, 20), 7, rgb(0x123456));
            f.polygon(&[(x as f32, y as f32), (20.0, 2.0), (5.0, 25.0)], rgb(0xff), 1.0);
        }
        assert!(f.px.iter().all(|p| p >> 24 == 255));
    }

    #[test]
    fn strip_covers_the_whole_width_without_gaps() {
        let c = rgb(0x010203);
        let phases = Sprite::new(64, 1, vec![c; 64]).phases(4, false);
        for i in 0..1000 {
            let mut f = Frame::canvas(60, 1);
            f.strip(&phases, i as f64 * 0.13, 0);
            assert!(f.px.iter().all(|p| *p == c), "gap at {i}");
        }
    }

    #[test]
    fn resize_keeps_flat_colour() {
        let c = rgb(0x336699);
        for (w, h) in [(3, 5), (40, 9), (17, 100)] {
            assert!(resize(&vec![c; 17 * 11], 17, 11, w, h).iter().all(|p| *p == c));
        }
    }
}
