//! "Everyone in": the group's ritual after a big midnight. 45 s of gathering, a countdown, a shutter without a flash,
//! and later the real photo as a large print. DESIGN3.md, "Everyone in".
//!
//! Which part is on is a function of the show clock. Only the prints depend on when a photo came in; `Shown::swap` keeps that.

use crate::consts::{self as k, smooth};
use crate::data;
use crate::gfx::{mix, over1, resize, Frame, Px, Rect, Sprite};
use crate::mix::{gain, loudest, Kind, Mixer};
use crate::scenes::{door, Art, View, HALF};
use crate::schedule::Stop;
use crate::text::Type;
use serde_json::Value;
use std::collections::VecDeque;
use std::path::Path;

// Seconds after a big midnight.
pub const CALL: f64 = 150.0;
pub const COUNT: f64 = 195.0;
pub const SHUTTER: f64 = 205.0;
pub const REOPEN: f64 = SHUTTER + 1.25;
/// By now the first approved photo should be here; nothing else takes the window before.
pub const EXPECT: f64 = 245.0;
/// A photo approved later than this is an ordinary postcard again.
pub const UNTIL: f64 = 600.0;
/// The next midnight must be this far away when a print starts.
const CLEAR: f64 = 75.0;

const HOLD: f64 = 12.0;
/// From one swap of pictures to the next: doors open, the picture stands, doors close.
pub const TURN: f64 = HALF + HOLD + HALF;
pub const PRINTS: usize = 4;

pub const PRINT_W: i32 = 740;
pub const PRINT_H: i32 = 364;
const STAGE: Rect = Rect::new(0, 0, k::W, k::SILL.0);
const PLATE: Rect = Rect::incl(746, 120, 1250, 385);
const PLATE_F: Rect = Rect::incl(26, 112, 615, 170);
const TAG: Rect = Rect::incl(25, 390, 414, 447);

/// An approved photo, ready at print size.
pub struct Print {
    pub id: i64,
    /// Name inside the run folder, to find it again after a restart.
    pub file: String,
    pub party: String,
    pub px: Vec<Px>,
}

/// Reads a photo for a large print. Optional in photos.jsonl: "focus":[x,y], 0 to 1, the point that must stay in the
/// picture; "contain":true shows all of it on navy.
pub fn read(path: &Path, id: i64, v: &Value) -> Option<Print> {
    let (w, h, px) = data::decode_png(std::fs::File::open(path).ok()?).ok()?;
    if w < 16 || h < 16 {
        return None;
    }
    let at = |i: usize| v["focus"][i].as_f64().filter(|f| f.is_finite()).unwrap_or(0.5) as f32;
    let px = if v["contain"] == true { contain(&px, w, h, PRINT_W, PRINT_H) } else { cover(&px, w, h, PRINT_W, PRINT_H, (at(0), at(1))) };
    let word = |k: &str| v[k].as_str().unwrap_or("").chars().take(200).collect::<String>();
    Some(Print { id, file: word("file"), party: word("caption"), px })
}

/// Fills w x h, cutting off what is outside around `focus`. Opaque on navy.
pub fn cover(px: &[Px], sw: i32, sh: i32, w: i32, h: i32, focus: (f32, f32)) -> Vec<Px> {
    let (cw, ch) = if sw as i64 * h as i64 > sh as i64 * w as i64 {
        ((sh as i64 * w as i64 / h as i64).max(1) as i32, sh)
    } else {
        (sw, (sw as i64 * h as i64 / w as i64).max(1) as i32)
    };
    let at = |f: f32, all: i32, part: i32| ((f * all as f32 - part as f32 / 2.0).round() as i32).clamp(0, all - part);
    let (x0, y0) = (at(focus.0, sw, cw), at(focus.1, sh, ch));
    let mut cut = Vec::with_capacity((cw * ch) as usize);
    for y in y0..y0 + ch {
        cut.extend(px[(y * sw + x0) as usize..(y * sw + x0 + cw) as usize].iter().map(|p| over1(k::NAVY, *p)));
    }
    resize(&cut, cw, ch, w, h)
}

/// The whole picture inside w x h, the rest navy.
pub fn contain(px: &[Px], sw: i32, sh: i32, w: i32, h: i32) -> Vec<Px> {
    let (iw, ih) = if sw as i64 * h as i64 > sh as i64 * w as i64 {
        (w, (sh as i64 * w as i64 / sw as i64).max(1) as i32)
    } else {
        ((sw as i64 * h as i64 / sh as i64).max(1) as i32, h)
    };
    let flat: Vec<Px> = px.iter().map(|p| over1(k::NAVY, *p)).collect();
    let small = resize(&flat, sw, sh, iw, ih);
    let mut out = vec![k::NAVY; (w * h) as usize];
    let (x0, y0) = ((w - iw) / 2, (h - ih) / 2);
    for (y, row) in small.chunks_exact(iw as usize).enumerate() {
        let o = ((y as i32 + y0) * w + x0) as usize;
        out[o..o + iw as usize].copy_from_slice(row);
    }
    out
}

/// The ritual that belongs to `t`: index of its stop and the seconds since that midnight.
pub fn ritual(stops: &[Stop], t: f64) -> Option<(usize, f64)> {
    let i = stops.iter().rposition(|s| s.big && t >= s.at)?;
    let age = t - stops[i].at;
    (age < UNTIL + 60.0 && holds(stops, i)).then_some((i, age))
}

/// Whether there is time for the ritual before the next midnight begins.
pub fn holds(stops: &[Stop], i: usize) -> bool {
    stops[i].big && stops.get(i + 1).is_none_or(|n| n.at - stops[i].at >= REOPEN + k::PRE_ROLL)
}

pub struct Shown {
    pub id: i64,
    pub file: String,
    pub party: String,
    /// When this picture takes the stage, behind closed doors.
    pub swap: f64,
    art: Sprite,
}

#[derive(Default)]
pub struct Call {
    stop: Option<usize>,
    age: f64,
    waiting: VecDeque<Print>,
    pub shown: Vec<Shown>,
    plate: Option<Sprite>,
    plate_f: Option<Sprite>,
    tag: Option<Sprite>,
    word: Option<(Sprite, i32, i32)>,
    stamp: Option<(usize, bool, Sprite)>,
    /// The picture held by the shutter: which ritual, which layout, rows of the window.
    held: Option<(usize, bool, Vec<Px>)>,
    before: f64,
    /// What must be taken again if the shutter was pressed: the sound is made once.
    sounded: bool,
}

impl Call {
    fn end(&self) -> Option<f64> {
        self.shown.last().map(|s| s.swap + TURN)
    }

    /// Takes a photo if it belongs to the ritual. If not, it is a postcard.
    pub fn offer(&mut self, p: Print, t: f64, stops: &[Stop]) -> Result<(), Print> {
        let Some((i, age)) = ritual(stops, t) else { return Err(p) };
        self.follow(i);
        let n = self.waiting.len();
        let start = self.end().filter(|e| *e > t).unwrap_or(t + HALF) + n as f64 * TURN;
        let next = stops.get(i + 1).map_or(f64::MAX, |s| s.at - CLEAR);
        let party = p.party.trim().to_lowercase();
        let known = |q: &str, id: i64| id == p.id || (!party.is_empty() && q.trim().to_lowercase() == party);
        let twice = self.waiting.iter().any(|w| known(&w.party, w.id)) || self.shown.iter().any(|s| known(&s.party, s.id));
        if !(SHUTTER..UNTIL).contains(&age) || twice || n + self.shown.len() >= PRINTS || start > next {
            return Err(p);
        }
        self.waiting.push_back(p);
        Ok(())
    }

    pub fn has(&self, id: i64) -> bool {
        self.waiting.iter().any(|w| w.id == id) || self.shown.iter().any(|s| s.id == id)
    }

    pub fn waits(&self) -> bool {
        !self.waiting.is_empty()
    }

    /// Puts a print back where it was before a restart.
    pub fn restore(&mut self, p: Print, swap: f64, stops: &[Stop], ty: &mut Type, art: &Art) {
        if let Some((i, _)) = ritual(stops, swap) {
            self.follow(i);
            self.put(p, swap, &stops[i].name, ty, art);
        }
    }

    fn follow(&mut self, stop: usize) {
        if self.stop != Some(stop) {
            self.stop = Some(stop);
            self.waiting.clear();
            self.shown.clear();
            self.stamp = None;
        }
    }

    fn put(&mut self, p: Print, swap: f64, place: &str, ty: &mut Type, art: &Art) {
        let sheet = sheet(&p.px, place, ty, art.night);
        self.shown.push(Shown { id: p.id, file: p.file, party: p.party, swap, art: sheet });
    }

    /// One frame. `clear`: nothing else is in the window that a print would cut off. Returns true when a print was given its
    /// place in time.
    pub fn step(&mut self, v: &View, clear: bool, ty: &mut Type, art: &Art, mixer: &mut Mixer) -> bool {
        let now = ritual(v.stops, v.t);
        self.age = now.map_or(-1.0, |r| r.1);
        let Some((i, age)) = now else {
            // Pictures are large; keep none after the ritual.
            if self.stop.take().is_some() {
                self.waiting.clear();
                self.shown.clear();
                self.held = None;
            }
            self.before = v.t;
            return false;
        };
        self.follow(i);
        let at = v.stops[i].at + SHUTTER;
        if self.before < at && v.t >= at && v.t - self.before < 1.0 {
            self.click(mixer);
        }
        self.before = v.t;
        if age > REOPEN {
            self.held = None;
        }
        if self.waiting.is_empty() || age < REOPEN {
            return false;
        }
        let swap = match self.end() {
            Some(e) if v.t < e => e,
            Some(e) if v.t < e + HALF => return false, // the doors are still opening on the scenery
            _ if clear => v.t + HALF,
            _ => return false,
        };
        let p = self.waiting.pop_front().unwrap();
        self.put(p, swap, &v.stops[i].name, ty, art);
        true
    }

    /// Two soft taps, made here; the level follows the music and there is none without it.
    fn click(&mut self, mixer: &mut Mixer) {
        const NAME: &str = "shutter";
        if mixer.meter.loudness(3.0).is_none() {
            return;
        }
        let data = shutter();
        let peak = data.iter().fold(0.0f32, |m, v| m.max(v.abs()));
        // The mixer sets its loudest 300 ms Kind::Latch (14 dB) below the music. Its peak belongs 18 dB below the peak of
        // the music, which stands about 12 dB above its loudness.
        let crest = 20.0 * peak.log10() - loudest(&data, 0.3);
        if !self.sounded {
            mixer.add(NAME, data);
            self.sounded = true;
        }
        mixer.play(NAME, Kind::Latch, gain((12.0 - 18.0) - (crest - 14.0)), 0);
    }

    /// From the first plate to the open shutter.
    pub fn calling(&self) -> bool {
        (CALL..REOPEN).contains(&self.age)
    }

    pub fn freezing(&self) -> bool {
        (SHUTTER..REOPEN).contains(&self.age)
    }

    /// A print has the stage, or is about to: from the first moving door to the last.
    pub fn printing(&self, t: f64) -> bool {
        match (self.shown.first(), self.end()) {
            (Some(_), Some(e)) => t < e + HALF && self.shown.iter().any(|s| t >= s.swap - HALF && t < s.swap + TURN + HALF),
            _ => false,
        }
    }

    pub fn doors(&self, t: f64) -> f32 {
        self.shown.iter().flat_map(|s| [s.swap, s.swap + TURN]).map(|at| door(t, at)).fold(0.0, f32::max)
    }

    /// The print on the stage.
    fn on(&self, t: f64) -> Option<&Shown> {
        self.shown.iter().rev().find(|s| t >= s.swap && t < s.swap + TURN)
    }

    pub fn full(&self, t: f64) -> bool {
        self.on(t).is_some()
    }

    pub fn draw_full(&self, f: &mut Frame, t: f64) {
        if let Some(s) = self.on(t) {
            f.sprite(&s.art, 0, 0);
        }
    }

    /// While the shutter is open: the held picture, if there is one, with the iris over it.
    pub fn draw_held(&mut self, f: &mut Frame, live: bool) -> bool {
        let Some((stop, layout, px)) = &self.held else { return false };
        if !self.freezing() || Some(*stop) != self.stop || *layout != live {
            return false;
        }
        let n = px.len().min((f.clip.y1 * k::W) as usize);
        f.px[..n].copy_from_slice(&px[..n]);
        self.iris(f, live);
        true
    }

    /// Takes the picture: everything that is in the window now.
    pub fn hold(&mut self, f: &mut Frame, live: bool) {
        if let (true, Some(stop)) = (self.freezing(), self.stop) {
            self.held = Some((stop, live, f.px[..(f.clip.y1 * k::W) as usize].to_vec()));
            self.iris(f, live);
        }
    }

    /// 0 open, 1 as far closed as it goes.
    fn shut(&self) -> f32 {
        let a = self.age - SHUTTER;
        smooth(a / 0.18) * (1.0 - smooth((a - 0.85) / 0.4))
    }

    fn iris(&self, f: &mut Frame, live: bool) {
        let s = self.shut();
        if s <= 0.0 {
            return;
        }
        let bottom = if live { 455.0 } else { 498.0 };
        for (x, u) in [(0.0, 1.0), (1280.0, -1.0f32)] {
            for (y, v) in [(0.0, 1.0), (bottom + 1.0, -1.0f32)] {
                let p = |a: f32, b: f32| (x + a * u * s, y + b * v * s);
                f.polygon(&[p(0.0, 0.0), p(318.0, 0.0), p(133.0, 63.0), p(0.0, 184.0)], k::NAVY, 1.0);
                f.stroke(p(318.0, 0.0), p(133.0, 63.0), 5.0, k::MINT, 1.0);
                f.stroke(p(133.0, 63.0), p(0.0, 184.0), 5.0, k::MINT, 1.0);
            }
        }
    }

    /// Plates, countdown and stamp, in front of everything but the doors and the posts.
    pub fn draw(&mut self, f: &mut Frame, live: bool, place: &str, ty: &mut Type) {
        let (a, left) = (self.age, (SHUTTER - self.age).ceil().max(0.0) as u32);
        if (CALL..COUNT + 0.35).contains(&a) {
            let inside = smooth((a - CALL) / 0.45) * (1.0 - smooth((a - COUNT) / 0.35));
            let time = format!("{:02}:{:02}", left / 60, left % 60);
            if live {
                let s = self.plate_f.get_or_insert_with(|| {
                    let mut c = Frame::canvas(PLATE_F.w(), PLATE_F.h());
                    c.round_rect(c.clip, 14, k::NAVY);
                    c.bake()
                });
                let x = -PLATE_F.w() + ((PLATE_F.x0 + PLATE_F.w()) as f32 * inside).round() as i32;
                f.sprite(s, x, PLATE_F.y0);
                still(ty, f, x + 294, 152, 30.0, 560.0, &format!("Group photo in {time} · Gather here!"), k::MINT);
            } else {
                let s = self.plate.get_or_insert_with(|| plate(ty));
                let x = k::W + ((PLATE.x0 - k::W) as f32 * inside).round() as i32;
                f.sprite(s, x, PLATE.y0);
                still(ty, f, x + 252, 361, 48.0, 470.0, &format!("In  {time}"), k::MELON);
            }
        }
        if live && (COUNT..REOPEN).contains(&a) {
            // In the place and style of the camera's caption.
            let tag = self.tag.get_or_insert_with(|| {
                let mut c = Frame::canvas(TAG.w(), TAG.h());
                c.round_rect(c.clip, 14, k::NAVY);
                ty.draw(&mut c, 19.0, 39, 28.0, "●  GROUP PHOTO", k::MINT);
                c.bake()
            });
            if !self.held.is_some() {
                f.sprite(tag, TAG.x0, TAG.y0);
            }
        }
        if (COUNT..SHUTTER).contains(&a) {
            let into = left as f64 - (SHUTTER - a);
            let grow = 0.9 + 0.1 * smooth(into / 0.18);
            let end = left <= 3;
            let (x, y, r) = if live { (1165.0, 209.0, 82.0) } else { (992.0, 250.0, 105.0) };
            let (dy, px) = match (live, end) {
                (true, true) => (43.0, 118.0),
                (true, false) => (34.0, 92.0),
                (false, true) => (53.0, 146.0),
                (false, false) => (43.0, 116.0),
            };
            f.disc(x, y, (r + 4.0) * grow, k::NAVY, 1.0);
            f.disc(x, y, r * grow, if end { k::MELON } else { k::PEACH }, 1.0);
            ty.draw_mid(f, x, (y + dy * grow).round() as i32, px * grow, &left.to_string(), k::NAVY);
            if !live {
                let (s, _, dy) = self.word.get_or_insert_with(|| ty.outlined(&[(0.0, 30.0, k::CREAM, "GROUP PHOTO")], &[(4, k::NAVY)]));
                f.sprite(s, 992 - s.w / 2, 394 + *dy);
            }
        }
        if self.freezing() {
            let stop = self.stop.unwrap_or(0);
            if self.stamp.as_ref().is_none_or(|s| (s.0, s.1) != (stop, live)) {
                self.stamp = Some((stop, live, stamp(place, ty)));
            }
            let s = &self.stamp.as_ref().unwrap().2;
            let (x, y) = if live { (640, 386) } else { (998, 320) };
            f.sprite_op(s, x - s.w / 2, y, self.shut());
        }
    }
}

/// Centred text whose digits keep their places while they count.
fn still(ty: &mut Type, f: &mut Frame, x: i32, y: i32, px: f32, max: f32, s: &str, c: Px) {
    let wide = |ty: &Type, px: f32| s.chars().map(|c| if c.is_ascii_digit() { ty.width("0", px) } else { ty.width(c.encode_utf8(&mut [0; 4]), px) }).sum::<f32>();
    let mut px = px;
    while px > 10.0 && wide(ty, px) > max {
        px -= 1.0;
    }
    let right = x as f32 + wide(ty, px) / 2.0;
    crate::panel::figures(ty, f, right, y, px, max + 40.0, s, c);
}

fn plate(ty: &mut Type) -> Sprite {
    let mut f = Frame::canvas(PLATE.w(), PLATE.h());
    let (x, y) = (PLATE.x0, PLATE.y0);
    f.round_rect(f.clip, 14, k::NAVY);
    f.round_rect_ends(Rect::incl(0, 0, 504, 61), 14, 0, k::MINT);
    // The camera.
    f.round_rect(Rect::incl(774 - x, 140 - y, 819 - x, 169 - y), 6, k::NAVY);
    f.round_rect(Rect::incl(785 - x, 134 - y, 806 - x, 143 - y), 2, k::NAVY);
    f.disc(797.5 - x as f32, 154.5 - y as f32, 10.5, k::MINT, 1.0);
    ty.draw(&mut f, (841 - x) as f32, 162 - y, 32.0, "GROUP PHOTO", k::NAVY);
    ty.draw_mid(&mut f, (998 - x) as f32, 242 - y, 48.0, "Everyone in!", k::CREAM);
    ty.draw_mid(&mut f, (998 - x) as f32, 294 - y, 33.0, "Gather by the camera", k::CREAM);
    f.bake()
}

/// "London / 2027", as wide as the place needs.
fn stamp(place: &str, ty: &mut Type) -> Sprite {
    let place = ty.clean(place);
    let tail = "   /   2027";
    let px = ty.fit(&format!("{place}{tail}"), 32.0, 28.0, 520.0);
    let s = ty.ellipsize(&place, px, 520.0 - ty.width(tail, px)) + tail;
    let w = (ty.width(&s, px).ceil() as i32 + 40).clamp(329, 560);
    let mut f = Frame::canvas(w, 58);
    f.round_rect(f.clip, 14, k::CREAM);
    ty.draw_mid(&mut f, w as f32 / 2.0, 40, px, &s, k::NAVY);
    f.bake()
}

/// A four-pointed star as the design draws it.
pub fn diamond(f: &mut Frame, x: f32, y: f32, r: f32, c: Px) {
    let p: Vec<(f32, f32)> = [(0.0, -1.0), (0.25, -0.25), (1.0, 0.0), (0.25, 0.25), (0.0, 1.0), (-0.25, 0.25), (-1.0, 0.0), (-0.25, -0.25)]
        .iter()
        .map(|(u, v)| (x + 0.5 + u * r, y + 0.5 + v * r))
        .collect();
    f.polygon(&p, c, 1.0);
}

/// The whole stage with the photo on it, opaque.
fn sheet(px: &[Px], place: &str, ty: &mut Type, night: &Sprite) -> Sprite {
    let mut f = Frame::new(STAGE.w(), STAGE.h());
    f.sprite(night, 0, 0);
    for x in [156.0, 1124.0] {
        for i in 0..9 {
            let c = [k::GOLD, k::MELON, k::MINT][i % 3];
            diamond(&mut f, x + (56.0 * (i as f32 * 8.0).sin()).round(), (56 + 43 * i) as f32, (9 + i % 3 * 5) as f32, c);
        }
    }
    f.round_rect(Rect::incl(258, 8, 1022, 447), 14, k::CREAM);
    for (y, row) in px.chunks_exact(PRINT_W as usize).enumerate().take(PRINT_H as usize) {
        f.row(20 + y as i32, 270, 270 + PRINT_W).copy_from_slice(row);
    }
    let place = ty.clean(place);
    let (s, size) = ty.line(&place, (290, 429, 38.0, 510.0), 28.0);
    ty.draw(&mut f, 290.0, 429, size, &s, k::NAVY);
    if ty.width(&s, size) <= 290.0 {
        ty.draw_mid(&mut f, 639.0, 428, 32.0, "/vrg/", k::NAVY);
    }
    f.round_rect(Rect::incl(843, 393, 1008, 439), 9, k::MELON);
    ty.draw_mid(&mut f, 925.0, 429, 38.0, "2027", k::NAVY);
    f.bake()
}

/// Filtered noise at 0 and 85 ms: 1 ms attack, 35 ms decay, nothing above 3 kHz.
fn shutter() -> Vec<f32> {
    let rate = k::RATE as f32;
    let mut out = vec![0.0f32; (rate * 0.34) as usize];
    let (mut r, mut low) = (0x2027u32, [0.0f32; 2]);
    let a = 1.0 - (-std::f32::consts::TAU * 3000.0 / rate).exp();
    for (i, v) in out.iter_mut().enumerate() {
        r = r.wrapping_mul(1664525).wrapping_add(1013904223);
        let noise = (r >> 16) as f32 / 32768.0 - 1.0;
        low[0] += (noise - low[0]) * a;
        low[1] += (low[0] - low[1]) * a;
        let t = i as f32 / rate;
        let tap = |t: f32| if t < 0.0 { 0.0 } else { (t / 0.001).min(1.0) * (-t / 0.035).exp() };
        *v = low[1] * (tap(t) + 0.8 * tap(t - 0.085)) * 0.8;
    }
    let n = out.len();
    out.iter_mut().rev().take(400).enumerate().for_each(|(i, v)| *v *= i as f32 / 400.0);
    out.truncate(n);
    out
}

/// A picture of a party for tests and the bench: bands of colour, no file needed.
pub fn sample(id: i64) -> Print {
    let px = (0..PRINT_W * PRINT_H).map(|i| mix(k::VEIL, if id % 2 == 0 { k::MINT } else { k::MELON }, ((i % PRINT_W) / 37 % 4) as f32 / 6.0));
    Print { id, file: format!("photos/{id}.png"), party: format!("party {id}"), px: px.collect() }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::scenes::{free, Ground};
    use crate::schedule::tests::stops;

    fn font() -> Type {
        crate::text::tests::font()
    }

    fn night() -> Sprite {
        Sprite::new(1280, 456, vec![k::NIGHT; 1280 * 456])
    }

    fn every(from: f64, to: f64) -> impl Iterator<Item = f64> {
        (0..((to - from) * 30.0) as u64).map(move |n| from + n as f64 / 30.0)
    }

    fn step(c: &mut Call, t: f64, stops: &[Stop], ty: &mut Type, clear: bool) {
        c.step(&View { t, stops, ground: Ground::Scenery }, clear, ty, &Art { night: &night() }, &mut Mixer::new());
    }

    #[test]
    fn the_call_keeps_its_times() {
        let (s, mut ty) = (stops(), font());
        let london = s[23].at;
        let mut c = Call::default();
        for (a, calling, freezing) in [(149.99, false, false), (150.0, true, false), (204.99, true, false), (205.0, true, true), (206.24, true, true), (206.26, false, false)] {
            step(&mut c, london + a, &s, &mut ty, true);
            assert_eq!((c.calling(), c.freezing()), (calling, freezing), "{a}");
        }
        // Small stops have none, before the first there is none, and the place stays the one that called.
        step(&mut c, s[24].at + 160.0, &s, &mut ty, true);
        assert!(!c.calling() && ritual(&s, s[0].at).is_none());
        assert_eq!(ritual(&s, london + 160.0).map(|r| r.0), Some(23));
    }

    #[test]
    fn two_big_midnights_close_together() {
        let all = stops();
        let two = |gap: f64| {
            let mut s = all[7..9].to_vec();
            s[0].big = true;
            s[1].at = s[0].at + gap;
            s
        };
        let s = two(1800.0);
        assert!(holds(&s, 0) && holds(&s, 1));
        assert_eq!(ritual(&s, s[1].at + 160.0).map(|r| r.0), Some(1));
        assert!(!holds(&two(240.0), 0), "no time before the next midnight");
        assert!(ritual(&two(240.0), s[0].at + 160.0).is_none());
        assert!(!free(&s, s[0].at + 149.0, s[0].at + 151.0) && free(&s, s[0].at + 73.0, s[0].at + 149.0));
        // Photos of the first do not reach into the second.
        let s = two(600.0);
        let mut c = Call::default();
        assert!(c.offer(sample(1), s[0].at + 500.0, &s).is_ok());
        assert!(c.offer(sample(2), s[0].at + 520.0, &s).is_err());
    }

    #[test]
    fn four_prints_of_twelve_seconds_behind_closed_doors() {
        let (s, mut ty) = (stops(), font());
        let at = s[23].at;
        let mut c = Call::default();
        assert!(c.offer(sample(1), at + 204.0, &s).is_err(), "too early: a postcard");
        for i in 1..=4 {
            assert!(c.offer(sample(i), at + 231.0, &s).is_ok());
        }
        assert!(c.offer(sample(1), at + 231.0, &s).is_err() && c.offer(sample(5), at + 231.0, &s).is_err());
        let (mut open, mut seen, mut before) = (0, Vec::new(), (None, 0.0));
        for t in every(at + 231.0, at + 300.0) {
            step(&mut c, t, &s, &mut ty, t > at + 235.0);
            let on = c.on(t).map(|s| s.id);
            let shut = c.doors(t);
            assert!(t > at + 235.0 || shut == 0.0, "waits until the window is free");
            if on != before.0 {
                assert!(shut == 1.0 && before.1 == 1.0, "changed in sight at {}", t - at);
                seen.extend(on);
            }
            open += (on == Some(1) && shut == 0.0) as i32;
            before = (on, shut);
        }
        assert_eq!(seen, [1, 2, 3, 4]);
        assert!((open - 360).abs() <= 3, "{open} frames");
        assert!(!c.printing(at + 300.0) && c.doors(at + 300.0) == 0.0);
        // Same party, another photo: a postcard.
        let twin = Print { id: 9, party: " Party 4 ".into(), ..sample(9) };
        assert!(c.offer(twin, at + 301.0, &s).is_err());
        step(&mut c, at + 700.0, &s, &mut ty, true);
        assert!(c.shown.is_empty(), "the pictures are let go");
    }

    #[test]
    fn a_restart_finds_the_print_again() {
        let (s, mut ty, night) = (stops(), font(), night());
        let at = s[23].at;
        let (mut a, mut b) = (Call::default(), Call::default());
        a.offer(sample(3), at + 230.0, &s).ok().unwrap();
        step(&mut a, at + 230.0, &s, &mut ty, true);
        b.restore(sample(3), a.shown[0].swap, &s, &mut ty, &Art { night: &night });
        let (mut f, mut g) = (Frame::new(1280, 720), Frame::new(1280, 720));
        for t in every(at + 231.0, at + 246.0) {
            step(&mut a, t, &s, &mut ty, true);
            step(&mut b, t, &s, &mut ty, true);
            assert_eq!((a.doors(t), a.full(t)), (b.doors(t), b.full(t)));
        }
        a.draw_full(&mut f, at + 235.0);
        b.draw_full(&mut g, at + 235.0);
        assert!(f.px == g.px && f.px.contains(&k::CREAM));
    }

    #[test]
    fn long_names_stay_in_their_boxes() {
        let mut ty = font();
        for name in ["London", "", "Llanfairpwllgwyngyllgogerychwyrndrobwllllantysiliogogogoch and all the villages around it", "🎆🎆 مرحبا 夜明けまであと一駅夜明けまであと一駅夜明けまであと一駅夜明けまであと一駅"] {
            assert!((329..=560).contains(&stamp(name, &mut ty).w));
            let s = sheet(&sample(1).px, name, &mut ty, &night());
            // Between the name and the year the card stays clean.
            assert!((400..440).all(|y| (806..842).all(|x| s.px[(y * 1280 + x) as usize] == k::CREAM)));
        }
    }

    #[test]
    fn any_shape_of_picture_fits() {
        for (w, h) in [(1, 1), (16, 16), (1280, 720), (720, 1280), (3000, 2), (2, 3000)] {
            let px = vec![k::MINT; (w * h) as usize];
            assert!(cover(&px, w, h, 740, 364, (0.0, 1.0)).iter().all(|p| *p == k::MINT));
            let c = contain(&px, w, h, 740, 364);
            assert!(c.len() == 740 * 364 && c.contains(&k::MINT));
        }
        assert!(read(Path::new("no/such/file.png"), 1, &Value::Null).is_none());
    }

    #[test]
    fn the_shutter_is_soft_and_silent_without_music() {
        let (s, mut ty, night) = (stops(), font(), night());
        let at = s[23].at + SHUTTER;
        for music in [0.0f32, 0.2] {
            let (mut c, mut m, mut out) = (Call::default(), Mixer::new(), Vec::new());
            let tone: Vec<f32> = (0..k::SAMPLES * 2).map(|i| (i as f32 / 2.0).floor() * 0.06).map(|p| p.sin() * music).collect();
            let mut peak = 0.0f32;
            for t in every(at - 4.0, at + 1.0) {
                m.meter.feed(&tone);
                c.step(&View { t, stops: &s, ground: Ground::Scenery }, true, &mut ty, &Art { night: &night }, &mut m);
                m.frame(&tone, &[], &mut out);
                peak = m.bus.iter().fold(peak, |p, v| p.max(v.abs()));
            }
            let below = 20.0 * (peak / (music * 0.7071 * 4.0).max(1e-9)).log10();
            assert!(if music == 0.0 { peak == 0.0 } else { (-19.5..-16.5).contains(&below) }, "{below} dB");
        }
    }

    #[test]
    fn draws_at_every_moment_in_both_layouts() {
        let (s, mut ty) = (stops(), font());
        let at = s[22].at;
        for live in [false, true] {
            let mut c = Call::default();
            let mut f = Frame::new(1280, 720);
            for t in every(at + 149.0, at + 207.0) {
                step(&mut c, t, &s, &mut ty, true);
                f.set_clip(Rect::new(0, 0, 1280, if live { 456 } else { 499 }));
                if !c.draw_held(&mut f, live) {
                    f.fill(f.clip, k::NIGHT);
                    c.hold(&mut f, live);
                }
                c.draw(&mut f, live, &s[22].name, &mut ty);
            }
            assert!(c.held.is_none());
            assert!(f.px[..1280 * 456].iter().all(|p| *p == k::NIGHT), "nothing is left behind");
        }
    }
}
