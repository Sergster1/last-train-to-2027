//! Type: measuring, fitting, wrapping, drawing, and a few hand-drawn stand-ins for emoji the font does not have.

use crate::consts as k;
use crate::gfx::{premul, rgb, Frame, Px, Rect, Sprite};
use ab_glyph::{Font as _, FontVec, GlyphId, PxScale};
use std::collections::HashMap;
use std::rc::Rc;

struct Glyph {
    w: i32,
    h: i32,
    left: i32,
    top: i32, // relative to the baseline, negative is up
    cov: Vec<u8>,
}

pub struct Type {
    font: FontVec,
    upem: f32,
    /// Keyed by glyph, size in quarter pixels and quarter-pixel phase.
    cache: HashMap<(u16, u16, u8), Rc<Glyph>>,
}

pub struct Line {
    pub text: String,
    pub px: f32,
    pub y: i32,
}

/// Where a title goes: two slots that shrink down to `min`, or three lines from `three.0` down to `three.1` px that
/// stand on `floor`, `pitch` times their size apart.
pub struct Block {
    pub up: k::Slot,
    pub low: k::Slot,
    pub min: f32,
    pub three: (f32, f32),
    pub floor: i32,
    pub pitch: f32,
}

/// What we draw for emoji. The font has none, and chat is full of them.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Icon {
    Spark,
    Heart,
    Smile,
    Laugh,
    Cry,
    Skull,
    Fire,
    Gem,
}

/// Private-use characters stand for icons inside prepared strings.
const ICONS: [Icon; 8] =
    [Icon::Spark, Icon::Heart, Icon::Smile, Icon::Laugh, Icon::Cry, Icon::Skull, Icon::Fire, Icon::Gem];
const ICON_BASE: u32 = 0xe000;

fn icon_for(c: char) -> Option<Icon> {
    let u = c as u32;
    Some(match u {
        0x1f386 | 0x1f387 | 0x2728 | 0x1f31f | 0x2b50 | 0x1f4a5 | 0x1f389 | 0x1f38a | 0x1f4ab | 0x1f37e => Icon::Spark,
        0x2764 | 0x1f493..=0x1f49f | 0x1f90d..=0x1f90e | 0x1f5a4 | 0x1fa75..=0x1fa77 | 0x1f970 | 0x1f60d => Icon::Heart,
        0x1f602 | 0x1f923 | 0x1f606 | 0x1f639 | 0x1f605 | 0x1f604 | 0x1f601 => Icon::Laugh,
        0x1f622 | 0x1f62d | 0x1f97a | 0x1f61e | 0x1f625 | 0x1f63f | 0x1f979 => Icon::Cry,
        0x1f480 | 0x2620 => Icon::Skull,
        0x1f525 => Icon::Fire,
        0x1f600..=0x1f64f | 0x1f910..=0x1f92f | 0x1f971..=0x1f97a | 0x1f9d0 | 0x263a | 0x1fae0..=0x1fae8 => Icon::Smile,
        0x1f000..=0x1faff | 0x2600..=0x27bf | 0x2b00..=0x2bff | 0x231a..=0x23ff => Icon::Gem,
        _ => return None,
    })
}

fn invisible(c: char) -> bool {
    c.is_control()
        || matches!(c as u32,
            0xad | 0x34f | 0x61c | 0x115f..=0x1160 | 0x17b4..=0x17b5 | 0x180b..=0x180f | 0x200b..=0x200f | 0x202a..=0x202e
            | 0x2060..=0x206f | 0xfe00..=0xfe0f | 0xfeff | 0xfff0..=0xfffb | 0x1f3fb..=0x1f3ff | 0xe0000..=0xe0fff
            | 0x300..=0x36f | 0x483..=0x489 | 0x591..=0x5c7 | 0x610..=0x61a | 0x64b..=0x65f | 0x1ab0..=0x1aff | 0x1dc0..=0x1dff | 0x20d0..=0x20ff
            | 0x3164 | 0xffa0)
}

impl Type {
    pub fn load(path: &std::path::Path) -> Result<Type, String> {
        let data = std::fs::read(path).map_err(|e| format!("{}: {e}", path.display()))?;
        let font = FontVec::try_from_vec(data).map_err(|e| format!("{}: {e}", path.display()))?;
        let upem = font.units_per_em().unwrap_or(1000.0);
        Ok(Type { font, upem, cache: HashMap::new() })
    }

    fn has(&self, c: char) -> bool {
        self.font.glyph_id(c) != GlyphId(0)
    }

    /// Makes any string drawable: one line, no invisible characters, emoji as icons, unknown scripts as boxes.
    pub fn clean(&self, s: &str) -> String {
        let mut out = String::with_capacity(s.len());
        let mut joined = false; // after a zero-width joiner: part of the emoji before
        for c in s.chars() {
            let u = c as u32;
            if u == 0x200d {
                joined = true;
                continue;
            }
            let after_joiner = std::mem::take(&mut joined);
            if (u == 0x3099 || u == 0x309a) && out.chars().last().is_some_and(|p| ('\u{3040}'..='\u{30ff}').contains(&p)) {
                // Decomposed kana, as file names from Macs have them.
                let voiced = char::from_u32(out.chars().last().unwrap() as u32 + u - 0x3098).unwrap();
                out.pop();
                out.push(voiced);
            } else if c.is_whitespace() {
                if !out.ends_with(' ') || u == 0x3000 {
                    out.push(if u == 0x3000 { c } else { ' ' });
                }
            } else if invisible(c) {
            } else if (0x1f1e6..=0x1f1ff).contains(&u) {
                out.push((b'A' + (u - 0x1f1e6) as u8) as char); // flags become their country letters
            } else if (0xe000..=0xf8ff).contains(&u) {
                out.push('□');
            } else if self.has(c) {
                out.push(c);
            } else if let Some(i) = icon_for(c) {
                if !after_joiner {
                    out.push(char::from_u32(ICON_BASE + ICONS.iter().position(|j| *j == i).unwrap() as u32).unwrap());
                }
            } else {
                out.push('□');
            }
        }
        out.trim().to_string()
    }

    fn advance(&self, c: char, px: f32) -> f32 {
        if (ICON_BASE..ICON_BASE + ICONS.len() as u32).contains(&(c as u32)) {
            return px * 1.05;
        }
        self.font.h_advance_unscaled(self.font.glyph_id(c)) / self.upem * px
    }

    pub fn width(&self, s: &str, px: f32) -> f32 {
        s.chars().map(|c| self.advance(c, px)).sum()
    }

    fn glyph(&mut self, id: GlyphId, px: f32, phase: u8) -> Rc<Glyph> {
        let key = (id.0, (px * 4.0) as u16, phase);
        if let Some(g) = self.cache.get(&key) {
            return g.clone();
        }
        if self.cache.len() > 4000 {
            self.cache.clear();
        }
        let scale = PxScale::from(px * self.font.height_unscaled() / self.upem);
        let glyph = id.with_scale_and_position(scale, ab_glyph::point(phase as f32 / 4.0, 0.0));
        let g = match self.font.outline_glyph(glyph) {
            None => Glyph { w: 0, h: 0, left: 0, top: 0, cov: Vec::new() },
            Some(o) => {
                let b = o.px_bounds();
                let (w, h) = (b.width().ceil() as i32, b.height().ceil() as i32);
                let mut cov = vec![0; (w * h) as usize];
                o.draw(|x, y, c| {
                    if (x as i32) < w && (y as i32) < h {
                        cov[(y as i32 * w + x as i32) as usize] = (c.clamp(0.0, 1.0) * 255.0 + 0.5) as u8;
                    }
                });
                Glyph { w, h, left: b.min.x as i32, top: b.min.y as i32, cov }
            }
        };
        let g = Rc::new(g);
        self.cache.insert(key, g.clone());
        g
    }

    /// Calls `f(glyph, x, y)` for every visible glyph; icons go to `icon(which, x, baseline)`.
    fn layout(&mut self, s: &str, x: f32, y: i32, px: f32, mut f: impl FnMut(&Glyph, i32, i32), mut icon: impl FnMut(Icon, f32, f32)) {
        let mut pen = x;
        for c in s.chars() {
            let adv = self.advance(c, px);
            if let Some(i) = (c as u32).checked_sub(ICON_BASE).and_then(|i| ICONS.get(i as usize)) {
                icon(*i, pen + adv / 2.0, y as f32 - px * 0.37);
            } else {
                let q = (pen * 4.0).round() as i32;
                let g = self.glyph(self.font.glyph_id(c), px, q.rem_euclid(4) as u8);
                if g.w > 0 {
                    f(&g, q.div_euclid(4) + g.left, y + g.top);
                }
            }
            pen += adv;
        }
    }

    pub fn draw(&mut self, f: &mut Frame, x: f32, y: i32, px: f32, s: &str, c: Px) {
        let clip = f.clip;
        let mut icons = Vec::new();
        self.layout(
            s, x, y, px,
            |g, gx, gy| {
                let r = Rect::new(gx, gy, g.w, g.h).and(clip);
                for yy in r.y0..r.y1 {
                    let src = &g.cov[((yy - gy) * g.w) as usize..];
                    let o = (yy * f.w) as usize;
                    for xx in r.x0..r.x1 {
                        let a = src[(xx - gx) as usize];
                        if a > 0 {
                            let i = o + xx as usize;
                            f.px[i] = crate::gfx::over1(f.px[i], premul(c, a as u32));
                        }
                    }
                }
            },
            |i, x, y| icons.push((i, x, y)),
        );
        for (i, x, y) in icons {
            draw_icon(f, i, x, y, px, c);
        }
    }

    /// Right-aligned at x.
    pub fn draw_right(&mut self, f: &mut Frame, x: f32, y: i32, px: f32, s: &str, c: Px) {
        let w = self.width(s, px);
        self.draw(f, x - w, y, px, s, c);
    }

    pub fn draw_mid(&mut self, f: &mut Frame, x: f32, y: i32, px: f32, s: &str, c: Px) {
        let w = self.width(s, px);
        self.draw(f, x - w / 2.0, y, px, s, c);
    }

    /// The largest size from `px` down to `min` (one pixel at a time) at which the text fits.
    pub fn fit(&self, s: &str, px: f32, min: f32, max: f32) -> f32 {
        let mut p = px;
        while p > min && self.width(s, p) > max {
            p -= 1.0;
        }
        p
    }

    /// Cuts whole characters and adds an ellipsis when the text is too wide.
    pub fn ellipsize(&self, s: &str, px: f32, max: f32) -> String {
        if self.width(s, px) <= max {
            return s.to_string();
        }
        let mut w = self.width("…", px);
        let mut out = String::new();
        for c in s.chars() {
            w += self.advance(c, px);
            if w > max {
                break;
            }
            out.push(c);
        }
        format!("{}…", out.trim_end())
    }

    /// One line in a slot: shrink to `min`, then ellipsize. Returns the text and its size.
    pub fn line(&self, s: &str, slot: k::Slot, min: f32) -> (String, f32) {
        let px = self.fit(s, slot.2, min, slot.3);
        (self.ellipsize(s, px, slot.3), px)
    }

    /// Splits a title over an upper and a lower slot, shrinking as far as `min`. One line uses the lower one.
    fn two(&self, s: &str, b: &Block) -> Option<Vec<Line>> {
        let (up, low) = (b.up, b.low);
        if self.width(s, low.2) <= low.3 {
            return Some(vec![Line { text: s.into(), px: low.2, y: low.1 }]);
        }
        let breaks = break_points(s);
        for d in 0..=(up.2 - b.min) as i32 {
            let (pu, pl) = (up.2 - d as f32, (low.2 - d as f32).max(b.min.min(low.2)));
            let fits = |b: usize| self.width(s[..b].trim_end(), pu) <= up.3 && self.width(s[b..].trim_start(), pl) <= low.3;
            // A change of script reads as a natural break; otherwise fill the first line.
            let best = breaks.iter().filter(|b| b.1 && fits(b.0)).chain(breaks.iter().rev().filter(|b| fits(b.0))).next();
            if let Some((b, _)) = best {
                let line = |s: &str, px, y| Line { text: s.trim().into(), px, y };
                return Some(vec![line(&s[..*b], pu, up.1), line(&s[*b..], pl, low.1)]);
            }
        }
        None
    }

    /// A title in one, two or three lines, whatever keeps it largest; what still does not fit goes on further pages.
    /// Never cut.
    pub fn title(&self, s: &str, b: &Block) -> Vec<Vec<Line>> {
        if let Some(l) = self.two(s, b) {
            return vec![l];
        }
        let mut px = b.three.0;
        let mut lines = self.wrap(s, px, b.up.3);
        while lines.len() > 3 && px > b.three.1 {
            px -= 1.0;
            lines = self.wrap(s, px, b.up.3);
        }
        let pitch = (px * b.pitch).round() as i32;
        lines.chunks(3).map(|c| (0..).zip(c).map(|(i, l)| Line { text: l.clone(), px, y: b.floor - pitch * (c.len() as i32 - 1 - i) }).collect()).collect()
    }

    pub fn wrap(&self, s: &str, px: f32, max: f32) -> Vec<String> {
        let breaks = break_points(s);
        let mut out = Vec::new();
        let mut from = 0;
        while from < s.len() {
            let fits = |b: usize| self.width(s[from..b].trim(), px) <= max;
            let to = if fits(s.len()) {
                s.len()
            } else {
                breaks.iter().rev().map(|b| b.0).find(|b| *b > from && fits(*b)).unwrap_or_else(|| {
                    // One endless word: anywhere.
                    let ends = s[from..].char_indices().skip(1).map(|c| from + c.0);
                    ends.clone().take_while(|b| fits(*b)).last().or(ends.clone().next()).unwrap_or(s.len())
                })
            };
            let l = s[from..to].trim();
            if !l.is_empty() {
                out.push(l.to_string());
            }
            from = to;
        }
        out
    }

    /// Text with outlines around it (inner first: width, colour), as a sprite. Runs are (x offset, size, colour, text).
    /// Also returns the position of the sprite relative to the origin on the baseline.
    pub fn outlined(&mut self, runs: &[(f32, f32, Px, &str)], rings: &[(i32, Px)]) -> (Sprite, i32, i32) {
        let big = runs.iter().fold(1.0f32, |m, r| m.max(r.1));
        let right = runs.iter().fold(1.0f32, |m, r| m.max(r.0 + self.width(r.3, r.1)));
        let pad = rings.iter().map(|r| r.0).sum::<i32>() + 3;
        let (up, down) = ((big * 0.95) as i32 + pad, (big * 0.3) as i32 + pad);
        let mut f = Frame::canvas(right.ceil() as i32 + 2 * pad, up + down);
        for (x, px, c, s) in runs {
            self.draw(&mut f, pad as f32 + x, up, *px, s, *c);
        }
        for (r, c) in rings {
            let grown = dilate(&f, *r);
            for (p, a) in f.px.iter_mut().zip(grown) {
                if a > 0 && *p >> 24 < 255 {
                    *p = crate::gfx::over1(premul(*c, a as u32), *p);
                }
            }
        }
        (f.bake(), -pad, -up)
    }
}

/// Alpha of a picture grown by a disc of radius r.
fn dilate(f: &Frame, r: i32) -> Vec<u8> {
    let (w, h) = (f.w as usize, f.h as usize);
    let alpha: Vec<u8> = f.px.iter().map(|p| (p >> 24) as u8).collect();
    let mut out = alpha.clone();
    for dy in -r..=r {
        let half = (((r * r - dy * dy) as f32).sqrt() + 0.35) as i32;
        // Wide rows of the disc: every offset, but on whole rows at once, which the compiler vectorises.
        for dx in -half..=half {
            for y in 0..h {
                let sy = y as i32 + dy;
                if sy < 0 || sy >= h as i32 {
                    continue;
                }
                let (d0, s0) = (dx.max(0) as usize, (-dx).max(0) as usize);
                let n = w - dx.unsigned_abs() as usize;
                let src = &alpha[sy as usize * w + s0..sy as usize * w + s0 + n];
                let dst = &mut out[y * w + d0..y * w + d0 + n];
                for (d, s) in dst.iter_mut().zip(src) {
                    *d = (*d).max(*s);
                }
            }
        }
    }
    out
}

fn wide(c: char) -> bool {
    matches!(c as u32, 0x2e80..=0x9fff | 0xf900..=0xfaff | 0xff01..=0xff60 | 0x20000..=0x3ffff)
}

/// Byte positions where a line may break, and whether that is a change between Japanese and Latin.
fn break_points(s: &str) -> Vec<(usize, bool)> {
    const NOT_FIRST: &str = "、。，．・：；？！゛゜ヽヾゝゞ々ー」』）］｝〉》】〕〜～…‥ぁぃぅぇぉっゃゅょゎァィゥェォッャュョヮヵヶ,.!?:;)]}%";
    const NOT_LAST: &str = "「『（［｛〈《【〔([{";
    let mut out = Vec::new();
    let mut prev: Option<char> = None;
    let mut seen_wide = None; // script of the last letter before a space
    for (i, c) in s.char_indices() {
        if let Some(p) = prev {
            let after_space = p.is_whitespace() && !c.is_whitespace();
            let cjk = (wide(p) || wide(c)) && !c.is_whitespace() && !p.is_whitespace();
            if (after_space || cjk) && !NOT_FIRST.contains(c) && !NOT_LAST.contains(p) {
                out.push((i, seen_wide.is_some_and(|w| w != wide(c)) && c.is_alphanumeric()));
            }
        }
        if c.is_alphanumeric() {
            seen_wide = Some(wide(c));
        }
        prev = Some(c);
    }
    out
}

fn draw_icon(f: &mut Frame, i: Icon, x: f32, y: f32, px: f32, ink: Px) {
    let r = px * 0.42;
    let face = rgb(0xffca78);
    let dark = k::NAVY;
    let dot = |f: &mut Frame, dx: f32, dy: f32, q: f32, c: Px| f.disc(x + dx * r, y + dy * r, q * r, c, 1.0);
    let line = |f: &mut Frame, a: (f32, f32), b: (f32, f32), w: f32, c: Px| {
        f.stroke((x + a.0 * r, y + a.1 * r), (x + b.0 * r, y + b.1 * r), w * r, c, 1.0)
    };
    match i {
        Icon::Spark => {
            for j in 0..8 {
                let a = j as f32 * std::f32::consts::FRAC_PI_4;
                let c = [k::GOLD, k::MELON, k::MINT, k::CREAM][j % 4];
                line(f, (a.cos() * 0.35, a.sin() * 0.35), (a.cos(), a.sin()), 0.22, c);
            }
        }
        Icon::Heart => {
            let c = rgb(0xf46a68);
            dot(f, -0.42, -0.3, 0.5, c);
            dot(f, 0.42, -0.3, 0.5, c);
            let p = [(-0.86, -0.06), (0.86, -0.06), (0.0, 0.92)].map(|(a, b)| (x + a * r, y + b * r));
            f.polygon(&p, c, 1.0);
        }
        Icon::Smile | Icon::Laugh | Icon::Cry => {
            dot(f, 0.0, 0.0, 1.0, face);
            for s in [-1.0, 1.0] {
                if i == Icon::Laugh {
                    line(f, (s * 0.55, -0.12), (s * 0.36, -0.34), 0.16, dark);
                    line(f, (s * 0.36, -0.34), (s * 0.17, -0.12), 0.16, dark);
                } else {
                    dot(f, s * 0.36, -0.22, 0.14, dark);
                }
                if i == Icon::Cry {
                    line(f, (s * 0.5, 0.1), (s * 0.5, 0.75), 0.26, rgb(0x6fc3f0));
                }
            }
            match i {
                Icon::Laugh => {
                    dot(f, 0.0, 0.32, 0.38, dark);
                    let bar = Rect::new((x - 0.45 * r) as i32, (y - 0.12 * r) as i32, (0.9 * r) as i32, (0.38 * r) as i32);
                    f.fill(bar, face);
                    line(f, (-0.36, 0.26), (0.36, 0.26), 0.14, dark);
                }
                Icon::Cry => {
                    line(f, (-0.25, 0.5), (0.0, 0.36), 0.15, dark);
                    line(f, (0.0, 0.36), (0.25, 0.5), 0.15, dark);
                }
                _ => {
                    for (a, b) in [((-0.42, 0.26), (-0.18, 0.46)), ((-0.18, 0.46), (0.18, 0.46)), ((0.18, 0.46), (0.42, 0.26))] {
                        line(f, a, b, 0.15, dark);
                    }
                }
            }
        }
        Icon::Skull => {
            dot(f, 0.0, -0.15, 0.85, ink);
            line(f, (-0.3, 0.62), (0.3, 0.62), 0.55, ink);
            dot(f, -0.34, -0.08, 0.24, dark);
            dot(f, 0.34, -0.08, 0.24, dark);
            line(f, (0.0, 0.55), (0.0, 0.8), 0.1, dark);
        }
        Icon::Fire => {
            for (c, q, dy) in [(k::MELON, 1.0, 0.0), (k::GOLD, 0.55, 0.35)] {
                dot(f, 0.0, 0.3 + dy * 0.5, 0.68 * q, c);
                let p = [(-0.62 * q, 0.1 + dy * 0.7), (0.05, -1.0 * q + dy * 0.6), (0.62 * q, 0.1 + dy * 0.7)];
                f.polygon(&p.map(|(a, b)| (x + a * r, y + b * r)), c, 1.0);
            }
        }
        Icon::Gem => {
            let p = [(0.0, -0.8), (0.6, 0.0), (0.0, 0.8), (-0.6, 0.0)].map(|(a, b)| (x + a * r, y + b * r));
            f.polygon(&p, k::GOLD, 1.0);
        }
    }
}

#[cfg(test)]
pub mod tests {
    use super::*;

    pub fn font() -> Type {
        Type::load(std::path::Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/../assets/font.otf"))).unwrap()
    }

    #[test]
    fn titles_fit_and_break_well() {
        let t = font();
        let set = |s: &str| t.title(&t.clean(s), &k::TITLE);
        let p = set("夜明けまで、あと一駅 One Stop Till Sunrise");
        assert_eq!((p[0][0].text.as_str(), p[0][1].text.as_str()), ("夜明けまで、あと一駅", "One Stop Till Sunrise"));
        assert_eq!((set("Pre-Parade")[0].len(), set("Pre-Parade")[0][0].px), (1, k::TITLE_LOW.2));
        let p = set("ハッピーエンドプリンセス (Tearmoon chan Maji kawaii song)");
        assert_eq!(p.len(), 1);
        for s in [
            "", "a", "Supercalifragilisticexpialidociousandthensomemoreofthesameforever".repeat(3).as_str(),
            "とても長い日本語の曲名がここに入っていてどうしても二行には収まらないので省略されるはずです",
            "The Quick Brown Fox Jumps Over The Lazy Dog And Then Keeps Running Until The Morning Comes (Extended Version)",
            "「かぎ」、ーー。ッャ", "👨‍👩‍👧‍👦🎆 \u{202e}abc\u{200b}", "한국어 제목", "مرحبا بالعالم",
        ] {
            for b in [&k::TITLE, &k::TITLE_LIVE] {
                let pages = t.title(&t.clean(s), b);
                assert!(!pages.is_empty() && pages.iter().all(|p| (1..=3).contains(&p.len())));
                let all: String = pages.iter().flatten().map(|l| l.text.as_str()).collect();
                let bare = |s: &str| s.replace([' ', '　'], "");
                assert_eq!(bare(&all), bare(&t.clean(s)), "nothing may be lost");
                for l in pages.iter().flatten() {
                    assert!(t.width(&l.text, l.px) <= b.low.3, "{s}: {}", l.text);
                    assert!(l.px >= b.three.1);
                }
            }
        }
    }

    #[test]
    fn cleaning_survives_anything() {
        let t = font();
        assert_eq!(t.clean("  a\u{200b}\n\n b\u{fe0f} "), "a b");
        assert_eq!(t.clean("か\u{3099}は\u{309a}"), "がぱ");
        assert_eq!(t.clean("🇯🇵"), "JP");
        assert_eq!(t.clean("👨‍👩‍👧‍👦").chars().count(), 1);
        assert_eq!(t.clean("\u{0}\u{7}\u{200b}\u{202e}"), "");
        for u in (0..0x110000).step_by(7).filter_map(char::from_u32) {
            t.clean(&u.to_string());
        }
    }

    #[test]
    fn odd_strings_draw_without_trouble() {
        let mut t = font();
        for s in ["", " ", "🎆❤😂😭😀💀🔥🚃", "□한", "ｱｲｳ", "Z̸a̷l̴g̷o"] {
            let s = t.clean(s);
            let (sp, _, _) = t.outlined(&[(0.0, 40.0, k::WHITE, &s)], &[(5, k::NAVY)]);
            assert!(sp.w > 0);
        }
    }

    #[test]
    fn ellipsis_keeps_within_width() {
        let t = font();
        let s = t.ellipsize("星野ひかり feat. Midnight Orchestra and many more friends", 30.0, 300.0);
        assert!(s.ends_with('…') && t.width(&s, 30.0) <= 300.0);
    }
}
