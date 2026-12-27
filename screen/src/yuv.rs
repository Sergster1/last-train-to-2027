//! RGB <-> planar YUV 4:2:0, BT.709 limited range.

use crate::gfx::{Px, Rect};
use std::arch::x86_64::*;

// 15-bit fixed point.
const YR: i32 = 5983;
const YG: i32 = 20127;
const YB: i32 = 2032;
const UR: i32 = -3298;
const UG: i32 = -11094;
const UB: i32 = 14392;
const VR: i32 = 14392;
const VG: i32 = -13073;
const VB: i32 = -1319;

pub const fn size(w: usize, h: usize) -> usize {
    w * h * 3 / 2
}

/// Converts rows y0..y1 (both even) of an RGB picture into the planes of `out`. Widths are even too.
pub fn from_rgb(px: &[Px], w: usize, h: usize, y0: usize, y1: usize, out: &mut [u8]) {
    let (yp, c) = out.split_at_mut(w * h);
    let (up, vp) = c.split_at_mut(w * h / 4);
    for y in (y0..y1).step_by(2) {
        let (r0, r1) = (&px[y * w..(y + 1) * w], &px[(y + 1) * w..(y + 2) * w]);
        luma(r0, &mut yp[y * w..(y + 1) * w]);
        luma(r1, &mut yp[(y + 1) * w..(y + 2) * w]);
        let o = y / 2 * w / 2;
        chroma(r0, r1, &mut up[o..o + w / 2], &mut vp[o..o + w / 2]);
    }
}

fn luma(src: &[Px], dst: &mut [u8]) {
    let n = dst.len().min(src.len());
    let mut i = 0;
    // SAFETY: SSE2 only, loads and stores stay below n.
    unsafe {
        let z = _mm_setzero_si128();
        let k = _mm_set1_epi32(YR | YG << 16);
        let kb = _mm_set1_epi32(YB);
        let bias = _mm_set1_epi32((16 << 15) + (1 << 14));
        let low = _mm_set1_epi32(0xff);
        while i + 16 <= n {
            let mut q = [z; 4];
            for (j, v) in q.iter_mut().enumerate() {
                let p = _mm_loadu_si128(src.as_ptr().add(i + j * 4) as *const __m128i);
                let g = _mm_and_si128(_mm_srli_epi32(p, 8), low);
                let rg = _mm_or_si128(_mm_and_si128(p, low), _mm_slli_epi32(g, 16));
                let b = _mm_and_si128(_mm_srli_epi32(p, 16), low);
                let sum = _mm_add_epi32(_mm_madd_epi16(rg, k), _mm_madd_epi16(b, kb));
                *v = _mm_srli_epi32(_mm_add_epi32(sum, bias), 15);
            }
            let out = _mm_packus_epi16(_mm_packs_epi32(q[0], q[1]), _mm_packs_epi32(q[2], q[3]));
            _mm_storeu_si128(dst.as_mut_ptr().add(i) as *mut __m128i, out);
            i += 16;
        }
    }
    for (d, p) in dst[i..n].iter_mut().zip(&src[i..n]) {
        let c = |s: u32| ((p >> s) & 255) as i32;
        *d = ((c(0) * YR + c(8) * YG + c(16) * YB + (16 << 15) + (1 << 14)) >> 15) as u8;
    }
}

fn chroma(a: &[Px], b: &[Px], u: &mut [u8], v: &mut [u8]) {
    let n = u.len();
    let mut i = 0;
    // SAFETY: the target CPU has SSSE3 (hadd); indices stay below n and 2n.
    unsafe {
        let z = _mm_setzero_si128();
        // Sums of four pixels have ten bits, so the shift is 15 + 2.
        let ku = _mm_setr_epi16(UR as i16, UG as i16, UB as i16, 0, UR as i16, UG as i16, UB as i16, 0);
        let kv = _mm_setr_epi16(VR as i16, VG as i16, VB as i16, 0, VR as i16, VG as i16, VB as i16, 0);
        let bias = _mm_set1_epi32((128 << 17) + (1 << 16));
        while i + 8 <= n {
            let mut s = [z; 4];
            for (j, out) in s.iter_mut().enumerate() {
                let p0 = _mm_loadu_si128(a.as_ptr().add(i * 2 + j * 4) as *const __m128i);
                let p1 = _mm_loadu_si128(b.as_ptr().add(i * 2 + j * 4) as *const __m128i);
                let lo = _mm_add_epi16(_mm_unpacklo_epi8(p0, z), _mm_unpacklo_epi8(p1, z));
                let hi = _mm_add_epi16(_mm_unpackhi_epi8(p0, z), _mm_unpackhi_epi8(p1, z));
                *out = _mm_add_epi16(_mm_unpacklo_epi64(lo, hi), _mm_unpackhi_epi64(lo, hi));
            }
            let conv = |k: __m128i| {
                let m = |x: __m128i, y: __m128i| {
                    let h = _mm_hadd_epi32(_mm_madd_epi16(x, k), _mm_madd_epi16(y, k));
                    _mm_srai_epi32(_mm_add_epi32(h, bias), 17)
                };
                let w = _mm_packs_epi32(m(s[0], s[1]), m(s[2], s[3]));
                _mm_packus_epi16(w, w)
            };
            _mm_storel_epi64(u.as_mut_ptr().add(i) as *mut __m128i, conv(ku));
            _mm_storel_epi64(v.as_mut_ptr().add(i) as *mut __m128i, conv(kv));
            i += 8;
        }
    }
    while i < n {
        let mut s = [0i32; 3];
        for p in [a[i * 2], a[i * 2 + 1], b[i * 2], b[i * 2 + 1]] {
            for (c, t) in s.iter_mut().enumerate() {
                *t += ((p >> (8 * c)) & 255) as i32;
            }
        }
        let f = |k: [i32; 3]| ((s[0] * k[0] + s[1] * k[1] + s[2] * k[2] + (128 << 17) + (1 << 16)) >> 17).clamp(0, 255) as u8;
        u[i] = f([UR, UG, UB]);
        v[i] = f([VR, VG, VB]);
        i += 1;
    }
}

/// Draws a 4:2:0 picture (w x h, both even) into an RGB frame of width `fw`, its top left at x, y.
pub fn blit(yuv: &[u8], w: i32, h: i32, dst: &mut [Px], fw: i32, x: i32, y: i32, clip: Rect) {
    let r = Rect::new(x, y, w, h).and(clip);
    if r.empty() || yuv.len() < size(w as usize, h as usize) {
        return;
    }
    let (yp, c) = yuv.split_at((w * h) as usize);
    let (up, vp) = c.split_at((w * h / 4) as usize);
    let half = (w / 2) as usize;
    for yy in r.y0..r.y1 {
        let (sy, sx) = ((yy - y) as usize, (r.x0 - x) as usize);
        let co = sy / 2 * half;
        let row = &yp[sy * w as usize..(sy + 1) * w as usize];
        let out = &mut dst[(yy * fw + r.x0) as usize..(yy * fw + r.x1) as usize];
        row_to_rgb(&row[sx..], &up[co..co + half], &vp[co..co + half], sx, out);
    }
}

// Inverse in 13-bit fixed point; everything fits signed 16-bit words.
const CY: i32 = 9539;
const CRV: i32 = 14688;
const CGU: i32 = -1747;
const CGV: i32 = -4366;
const CBU: i32 = 17307;

#[inline]
fn px_from(y: i32, u: i32, v: i32) -> Px {
    let l = (y - 16) * CY + (1 << 12);
    let (u, v) = (u - 128, v - 128);
    let c = |k: i32| ((l + k) >> 13).clamp(0, 255) as u32;
    c(CRV * v) | c(CGU * u + CGV * v) << 8 | c(CBU * u) << 16 | 0xff00_0000
}

fn row_to_rgb(yr: &[u8], ur: &[u8], vr: &[u8], x0: usize, dst: &mut [Px]) {
    let n = dst.len();
    let mut i = 0;
    if x0 % 2 == 0 {
        // SAFETY: SSE2 only; the loop condition keeps luma, chroma and output in range.
        unsafe {
            let z = _mm_setzero_si128();
            let k128 = _mm_set1_epi16(128);
            let k16 = _mm_set1_epi16(16);
            let round = _mm_set1_epi32(1 << 12);
            let pair = |a: i32, b: i32| _mm_set1_epi32((a & 0xffff) | b << 16);
            let (kr, kb, ky, kuv) = (pair(CY, CRV), pair(CY, CBU), pair(CY, 0), pair(CGU, CGV));
            while i + 8 <= n && i + 8 <= yr.len() && (x0 + i) / 2 + 4 <= ur.len() {
                let l = _mm_sub_epi16(_mm_unpacklo_epi8(_mm_loadl_epi64(yr.as_ptr().add(i) as *const __m128i), z), k16);
                let c = (x0 + i) / 2;
                let load = |p: &[u8]| {
                    let q = _mm_cvtsi32_si128(i32::from_le_bytes([p[c], p[c + 1], p[c + 2], p[c + 3]]));
                    _mm_sub_epi16(_mm_unpacklo_epi8(_mm_unpacklo_epi8(q, q), z), k128)
                };
                let (u, v) = (load(ur), load(vr));
                let shift = |a: __m128i| _mm_srai_epi32(_mm_add_epi32(a, round), 13);
                let two = |c: __m128i, k: __m128i| {
                    let a = shift(_mm_madd_epi16(_mm_unpacklo_epi16(l, c), k));
                    let b = shift(_mm_madd_epi16(_mm_unpackhi_epi16(l, c), k));
                    _mm_packs_epi32(a, b)
                };
                let r = two(v, kr);
                let b = two(u, kb);
                let ga = _mm_add_epi32(_mm_madd_epi16(_mm_unpacklo_epi16(l, z), ky), _mm_madd_epi16(_mm_unpacklo_epi16(u, v), kuv));
                let gb = _mm_add_epi32(_mm_madd_epi16(_mm_unpackhi_epi16(l, z), ky), _mm_madd_epi16(_mm_unpackhi_epi16(u, v), kuv));
                let g = _mm_packs_epi32(shift(ga), shift(gb));
                let rb = _mm_packus_epi16(r, b);
                let ga = _mm_packus_epi16(g, _mm_set1_epi16(255));
                let (rg, ba) = (_mm_unpacklo_epi8(rb, ga), _mm_unpackhi_epi8(rb, ga));
                _mm_storeu_si128(dst.as_mut_ptr().add(i) as *mut __m128i, _mm_unpacklo_epi16(rg, ba));
                _mm_storeu_si128(dst.as_mut_ptr().add(i + 4) as *mut __m128i, _mm_unpackhi_epi16(rg, ba));
                i += 8;
            }
        }
    }
    while i < n {
        let c = (x0 + i) / 2;
        dst[i] = px_from(yr[i] as i32, ur[c] as i32, vr[c] as i32);
        i += 1;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::gfx::rgb;

    #[test]
    fn known_colours_and_round_trip() {
        let mut out = vec![0; size(32, 2)];
        for (c, y, u, v) in [(0x000000, 16, 128, 128), (0xffffff, 235, 128, 128), (0xff0000, 63, 102, 240), (0x0000ff, 32, 240, 118)] {
            from_rgb(&[rgb(c); 64], 32, 2, 0, 2, &mut out);
            for (got, want) in [(out[0], y), (out[31], y), (out[64], u), (out[79], u), (out[80], v)] {
                assert!((got as i32 - want).abs() <= 1, "{c:06x}: {got} {want}");
            }
            let mut back = vec![0; 64];
            blit(&out, 32, 2, &mut back, 32, 0, 0, Rect::new(0, 0, 32, 2));
            for p in back {
                for s in [0, 8, 16] {
                    assert!((((p >> s) & 255) as i32 - ((rgb(c) >> s) & 255) as i32).abs() <= 3);
                }
            }
        }
    }

    #[test]
    fn vector_and_scalar_paths_agree() {
        let px: Vec<Px> = (0..76u32).map(|i| rgb(i.wrapping_mul(7_654_321) & 0xffffff)).collect();
        let mut a = vec![0; size(38, 2)];
        from_rgb(&px, 38, 2, 0, 2, &mut a);
        for x in 0..19 {
            let two = [px[2 * x], px[2 * x + 1], px[38 + 2 * x], px[39 + 2 * x]];
            let mut b = vec![0; size(2, 2)];
            from_rgb(&two, 2, 2, 0, 2, &mut b);
            assert_eq!([a[2 * x], a[2 * x + 1], a[38 + 2 * x], a[76 + x], a[95 + x]], [b[0], b[1], b[2], b[4], b[5]]);
        }
        let mut whole = vec![0; 76];
        blit(&a, 38, 2, &mut whole, 38, 0, 0, Rect::new(0, 0, 38, 2));
        for x in 0..38 {
            let mut one = vec![0; 76];
            blit(&a, 38, 2, &mut one, 38, 0, 0, Rect::new(x, 0, 1, 2));
            assert_eq!((one[x as usize], one[38 + x as usize]), (whole[x as usize], whole[38 + x as usize]));
        }
    }
}
