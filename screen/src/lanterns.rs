//! "A light for each wish": every wish hangs as a paper lantern over the landscape until the next big midnight, then all of
//! them rise together. DESIGN3.md, "A light for each wish".
//!
//! What hangs and what rises follows from the list of wishes and the show clock. Only the reading aloud has a memory:
//! `State`, kept in a file, so that nothing is read twice after a restart.

use crate::consts::{self as k, smooth};
use crate::data::Flags;
use crate::gfx::{premul, resize, rgb, Frame, Px, Rect, Sprite};
use crate::photocall::diamond;
use crate::schedule::Stop;
use crate::scenes::{free, last_big, Ground, View};
use crate::text::Type;
use serde_json::{json, Value};
use std::collections::{HashMap, HashSet, VecDeque};

pub const HINT: &str = "Start a post with “wish:”";
/// Characters of a wish that are shown.
const SHOWN: usize = 90;
/// Lanterns with a hook of their own; later ones share.
const HOOKS: usize = 200;
/// More wishes than this are not kept: the oldest go first.
const KEEP: usize = 5000;

/// Over a single camera the hint shows for this long, this often.
const HINT_LONG: f64 = 12.0;
const HINT_EVERY: f64 = 180.0;
/// Over the landscape longer and more often, but not always: it stands before the foot of the landmarks.
const LAND_LONG: f64 = 20.0;
const LAND_EVERY: f64 = 120.0;
const LIFT: f64 = 0.35;
const LAND: f64 = 0.65;
/// Time to see a lantern in its place before the next wish is read.
const REST: f64 = 1.5;
const REPACK: f64 = 0.6;
/// At the start: wishes older than this were read by an earlier run.
const RECENT: f64 = 600.0;

// Seconds after a big midnight.
const RISE: f64 = 3.2;
const GATHER: f64 = 2.8;
const DRIFT: f64 = 7.0;
const CLEAR: f64 = 16.0;
const RIBBONS: [f64; 3] = [4.0, 8.0, 12.0];

const PAPER: Rect = Rect::incl(739, 149, 1259, 333);
const PLATE: Rect = Rect::incl(758, 343, 1260, 395);
const PLATE_F_Y: i32 = 112;
const LAMP: (f32, f32, f32) = (792.0, 208.0, 84.0);
const TEXT: k::Slot = (852, 246, 32.0, 386.0);

/// Board (is it /vrg/) and number.
pub type Key = (bool, i64);

/// A line of run/wishes.jsonl.
#[derive(Clone, Debug, PartialEq)]
pub struct Raw {
    pub key: Key,
    pub text: String,
    pub time: Option<f64>,
}

pub fn parse(v: &Value) -> Option<Raw> {
    if v["repeat"] == true {
        return None;
    }
    let vrg = match v["board"].as_str()? {
        "vrg" => true,
        "a" => false,
        _ => return None,
    };
    let time = v["time"].as_f64().or_else(|| v["time"].as_str().and_then(crate::schedule::parse_utc)).filter(|t| t.is_finite() && *t > 0.0);
    Some(Raw { key: (vrg, v["no"].as_i64()?), text: v["text"].as_str()?.chars().take(600).collect(), time })
}

/// A whole file, one wish per line, oldest first. Damaged lines are skipped.
pub fn parse_all(s: &str) -> Vec<Raw> {
    s.lines().filter_map(|l| serde_json::from_str::<Value>(l).ok()).filter_map(|v| parse(&v)).collect()
}

#[derive(Clone, Debug)]
pub struct Wish {
    pub key: Key,
    /// Drawable, at most SHOWN characters.
    pub text: String,
    /// Nothing was cut off.
    pub whole: bool,
    /// Show time of the wish, and when we first saw it.
    pub time: f64,
    seen: f64,
}

struct Reading {
    key: Key,
    start: f64,
    /// Each sheet of paper and the time it stays.
    pages: Vec<(Sprite, f64)>,
}

impl Reading {
    fn held(&self) -> f64 {
        LIFT + self.pages.iter().map(|p| p.1).sum::<f64>()
    }
    fn total(&self) -> f64 {
        self.held() + LAND
    }
}

/// What must survive a restart.
#[derive(Default, Clone)]
pub struct State {
    last: Option<Key>,
    waiting: Vec<Key>,
    reading: Option<(Key, f64)>,
}

fn key_json(k: Key) -> Value {
    json!([k.0, k.1])
}

fn json_key(v: &Value) -> Option<Key> {
    Some((v[0].as_bool()?, v[1].as_i64()?))
}

impl State {
    pub fn parse(v: &Value) -> Option<State> {
        Some(State {
            last: Some(json_key(&v["last"])?),
            waiting: v["waiting"].as_array().map(|a| a.iter().filter_map(json_key).collect()).unwrap_or_default(),
            reading: json_key(&v["reading"]).zip(v["start"].as_f64()),
        })
    }
}

pub struct Lanterns {
    pub all: Vec<Wish>,
    waiting: VecDeque<Key>,
    reading: Option<Reading>,
    /// Earliest start of the next reading.
    rest: f64,
    /// Before the first list has come: what an earlier run left.
    before: Option<Option<State>>,
    flags: Flags,
    version: u64,
    /// Which wishes hang and which rise, for (version, last big stop, sealed).
    sets: Option<(u64, Option<usize>, bool)>,
    hung: Vec<usize>,
    sent: Vec<usize>,
    /// The way of hanging, the one before, and the instant of the change.
    pack: (u8, u8, f64),
    lights: f32,
    plate: f32,
    fresh: bool,
    ribbons: Option<(usize, u64, Vec<Sprite>)>,
    hint: Sprite,
    pub lamps: Lamps,
    wires: HashMap<(u8, usize, bool), Sprite>,
}

/// Lantern pictures in every size asked for.
pub struct Lamps {
    big: [Sprite; 3],
    half: [Sprite; 3],
    made: HashMap<(u8, i32, u8), Sprite>,
}

/// The lantern of the design, four times its size.
fn paint(c: Px) -> Sprite {
    const Q: i32 = 4;
    let mut f = Frame::canvas(100 * Q, 132 * Q);
    for y in 0..f.h {
        for x in 0..f.w {
            let d = ((x as f32 + 0.5 - 50.5 * Q as f32).powi(2) + (y as f32 + 0.5 - 55.5 * Q as f32).powi(2)).sqrt() / Q as f32;
            let a = ((49.0 - d) * 3.0).clamp(0.0, 60.0);
            f.px[(y * f.w + x) as usize] = premul(rgb(0xffa146), a as u32);
        }
    }
    let r = |x0: i32, y0: i32, x1: i32, y1: i32| Rect::new(x0 * Q, y0 * Q, (x1 + 1 - x0) * Q, (y1 + 1 - y0) * Q);
    f.fill(r(48, 88, 51, 123), k::GOLD);
    diamond(&mut f, 50.0 * Q as f32 + 1.5, 117.0 * Q as f32 + 1.5, 11.0 * Q as f32, k::GOLD);
    f.round_rect(r(31, 14, 69, 100), 5 * Q, k::NAVY);
    f.round_rect(r(16, 21, 84, 93), 26 * Q, c);
    f.round_rect(r(31, 22, 69, 92), 18 * Q, k::GOLD);
    f.round_rect(r(42, 23, 58, 91), 8 * Q, k::CREAM);
    for y in [33, 78] {
        f.fill(r(22, y, 78, y + 2), c);
    }
    f.bake()
}

fn scaled(s: &Sprite, w: i32) -> Sprite {
    let h = (w as f32 * 1.32).round() as i32;
    Sprite::new(w, h, resize(&s.px, s.w, s.h, w, h))
}

impl Lamps {
    pub fn new() -> Lamps {
        let big = [k::MELON, k::MINT, rgb(0xed716c)].map(paint);
        let half = [0, 1, 2].map(|i: usize| scaled(&big[i], 200));
        Lamps { big, half, made: HashMap::new() }
    }

    /// The lantern hangs with the middle of its paper at (x, y).
    pub fn draw(&mut self, f: &mut Frame, x: f32, y: f32, w: i32, j: usize, opacity: f32) {
        if opacity <= 0.0 || !(1..=400).contains(&w) {
            return;
        }
        if self.made.len() > 900 {
            self.made.clear();
        }
        let top = ((y - (0.55 * w as f32).round()) * 4.0).round() as i32;
        let (top, part) = (top.div_euclid(4), top.rem_euclid(4) as u8);
        let c = (j % 3) as u8;
        let left = x.round() as i32 - w / 2;
        if !self.made.contains_key(&(c, w, part)) {
            let s = scaled(if w > 90 { &self.big[c as usize] } else { &self.half[c as usize] }, w);
            let s = if part > 0 { s.lowered(part as f32 / 4.0) } else { s };
            self.made.insert((c, w, part), s);
        }
        f.sprite_op(&self.made[&(c, w, part)], left, top, opacity);
    }
}

/// 0: up to three rows, 1: four rows closer together, 2: eight rows of 25.
fn pack(n: usize) -> u8 {
    (n > 60) as u8 + (n > 80) as u8
}

/// The cord of a row at its k-th point.
fn cord(pack: u8, r: usize, i: usize) -> (f32, f32) {
    let (r, i) = (r as f32, i as f32);
    let bow = |n: f32| (std::f32::consts::PI * i / n).sin();
    if pack == 2 {
        (733.0 + (10.88 * i).round(), 117.0 + 26.0 * r + (13.0 * bow(50.0)).round())
    } else {
        (733.0 + (13.6 * i).round(), 124.0 + if pack == 1 { 45.0 } else { 53.0 } * r + (27.0 * bow(40.0)).round())
    }
}

fn columns(pack: u8) -> usize {
    if pack == 2 { 25 } else { 20 }
}

/// Beside a camera everything moves up to the edge of the picture.
fn fringe(y: f32) -> f32 {
    110.0 + ((y - 110.0) * 0.2).round()
}

/// Place, width and colour of the i-th lantern.
fn hook(pack: u8, i: usize, live: bool) -> (f32, f32, f32, usize) {
    let i = i % HOOKS;
    let (r, c) = (i / columns(pack), i % columns(pack));
    let (x, y) = cord(pack, r, 1 + 2 * c);
    let (y, w) = if pack == 2 { (y + 9.0, 19.0) } else { (y + 13.0, 28.0) };
    if live { (x, fringe(y), 10.0, r + c) } else { (x, y, w, r + c) }
}

/// Where a lantern floats once all have risen together.
fn sky(n: usize, i: usize) -> (f32, f32, f32) {
    if n <= 40 {
        let (r, c) = (i / 20, i % 20);
        (741.0 + 27.0 * c as f32, 129.0 + 32.0 * r as f32 + (8.0 * (7.0 * i as f32).sin()).round(), 23.0)
    } else {
        let (x, y, w, _) = hook(2, i, false);
        (x, y - 12.0, w)
    }
}

/// As few lines as possible, narrowed until no single word is left over on the last one.
pub fn even(text: &str, px: f32, max: f32, ty: &Type) -> Vec<String> {
    let mut best = ty.wrap(text, px, max);
    let wide = |l: &[String]| l.iter().map(|l| ty.width(l, px)).fold(0.0, f32::max);
    let mut w = max;
    while best.len() > 1 && w > max / 2.0 && ty.width(best.last().unwrap(), px) < 0.5 * wide(&best) {
        w -= 8.0;
        let l = ty.wrap(text, px, w);
        if l.len() > best.len() || wide(&l) > max {
            break;
        }
        best = l;
    }
    best
}

/// Three lines to a page.
fn pages(text: &str, ty: &Type) -> Vec<Vec<String>> {
    even(text, TEXT.2, TEXT.3, ty).chunks(3).map(<[String]>::to_vec).collect()
}

/// How long a page stays: at least 3.5 s, and a second for ten characters.
fn stay(page: &[String]) -> f64 {
    (page.iter().map(|l| l.chars().count()).sum::<usize>() as f64 / 10.0).max(3.5)
}

fn paper(lines: &[String], ty: &mut Type) -> Sprite {
    let mut f = Frame::canvas(PAPER.w(), PAPER.h());
    f.round_rect(f.clip, 20, k::CREAM);
    for (i, l) in lines.iter().enumerate() {
        // 199, 246, 293 for three lines; fewer stand in the middle.
        let y = TEXT.1 as f32 + 47.0 * (i as f32 - (lines.len() - 1) as f32 / 2.0);
        ty.draw(&mut f, (TEXT.0 - PAPER.x0) as f32, y.round() as i32 - PAPER.y0, TEXT.2, l, k::NAVY);
    }
    f.bake()
}

impl Lanterns {
    pub fn new(ty: &mut Type) -> Lanterns {
        let mut f = Frame::canvas(PLATE.w(), PLATE.h());
        f.round_rect(f.clip, 14, k::NAVY);
        ty.draw_mid(&mut f, 251.0, 37, 31.0, HINT, k::MINT);
        Lanterns {
            all: Vec::new(),
            waiting: VecDeque::new(),
            reading: None,
            rest: 0.0,
            before: Some(None),
            flags: Flags::default(),
            version: 0,
            sets: None,
            hung: Vec::new(),
            sent: Vec::new(),
            pack: (0, 0, f64::MIN),
            lights: 0.0,
            plate: 0.0,
            fresh: true,
            ribbons: None,
            hint: f.bake(),
            lamps: Lamps::new(),
            wires: HashMap::new(),
        }
    }

    /// What an earlier run left. Call before the first list.
    pub fn restore(&mut self, s: State) {
        self.before = Some(Some(s));
    }

    pub fn state(&self) -> Value {
        json!({
            "last": self.all.last().map(|w| key_json(w.key)),
            "waiting": self.waiting.iter().map(|k| key_json(*k)).collect::<Vec<_>>(),
            "reading": self.reading.as_ref().map(|r| key_json(r.key)),
            "start": self.reading.as_ref().map(|r| r.start),
        })
    }

    /// Whose words may be shown.
    fn allowed(&self, k: Key) -> bool {
        !self.flags.no_posts && !if k.0 { self.flags.no_vrg } else { self.flags.no_a }
    }

    pub fn set_flags(&mut self, f: Flags) {
        self.flags = f;
        self.version += 1;
        if self.reading.as_ref().is_some_and(|r| !self.allowed(r.key)) {
            self.reading = None;
        }
    }

    /// The whole list again. `offset` turns its clock into show time (rehearsals). Returns true if something new waits.
    pub fn set(&mut self, list: Vec<Raw>, t: f64, offset: f64, ty: &mut Type) -> bool {
        let mut old: HashMap<Key, Wish> = self.all.drain(..).map(|w| (w.key, w)).collect();
        let known: HashSet<Key> = old.keys().copied().collect();
        let mut done = HashSet::new();
        let skip = list.len().saturating_sub(KEEP);
        for r in list.into_iter().skip(skip) {
            if !done.insert(r.key) {
                continue;
            }
            if let Some(w) = old.remove(&r.key) {
                self.all.push(w);
                continue;
            }
            let text = ty.clean(&r.text).split_whitespace().collect::<Vec<_>>().join(" ");
            if text.is_empty() {
                continue;
            }
            let whole = text.chars().count() <= SHOWN;
            let text = if whole { text } else { text.chars().take(SHOWN - 1).collect::<String>().trim_end().to_string() + "…" };
            let time = r.time.map_or(t, |s| (s + offset).min(t));
            let seen = if self.before.is_some() { time } else { t };
            self.all.push(Wish { key: r.key, text, whole, time, seen });
        }
        self.version += 1;
        let keys: HashSet<Key> = self.all.iter().map(|w| w.key).collect();
        self.waiting.retain(|k| keys.contains(k));
        if self.reading.as_ref().is_some_and(|r| !keys.contains(&r.key)) {
            self.reading = None; // taken back by the operator
        }
        match self.before.take() {
            Some(left) => self.resume(left, t, ty),
            None => self.waiting.extend(self.all.iter().map(|w| w.key).filter(|k| !known.contains(k))),
        }
        !self.waiting.is_empty()
    }

    /// The first list: what is still to be read?
    fn resume(&mut self, left: Option<State>, t: f64, ty: &mut Type) {
        let place = |k: Key| self.all.iter().position(|w| w.key == k);
        let (from, left) = match left {
            Some(s) => (s.last.and_then(place).map(|i| i + 1), s),
            None => (None, State::default()),
        };
        let mut wait: Vec<Key> = left.waiting.iter().copied().filter(|k| place(*k).is_some()).collect();
        let late = |i: usize, w: &Wish| from.map_or(w.time > t - RECENT, |f| i >= f);
        for (i, w) in self.all.iter().enumerate() {
            if late(i, w) && !wait.contains(&w.key) && left.reading.is_none_or(|r| r.0 != w.key) {
                wait.push(w.key);
            }
        }
        self.waiting = wait.into();
        if let Some((k, start)) = left.reading {
            if let Some(w) = self.all.iter().find(|w| w.key == k && start <= t) {
                let r = open(w, start, ty);
                if t < start + r.total() {
                    self.reading = Some(r); // in the middle, where it was
                }
            }
        }
    }

    pub fn reading(&self) -> bool {
        self.reading.is_some()
    }

    pub fn waiting(&self) -> usize {
        self.waiting.len()
    }

    fn sort(&mut self, stops: &[Stop], t: f64) {
        let big = last_big(stops, t);
        // Late ones no longer join a flight that has begun.
        let sealed = big.is_some_and(|i| t >= stops[i].at + RISE);
        if self.sets == Some((self.version, big, sealed)) {
            return;
        }
        self.sets = Some((self.version, big, sealed));
        let at = big.map_or(f64::MIN, |i| stops[i].at);
        let before = stops[..big.unwrap_or(0)].iter().rev().find(|s| s.big).map_or(f64::MIN, |s| s.at);
        let every = |f: &dyn Fn(&Wish) -> bool| self.all.iter().enumerate().filter(|(_, w)| f(w)).map(|(i, _)| i).collect::<Vec<_>>();
        self.hung = every(&|w| w.time > at);
        self.sent = if big.is_some() { every(&|w| w.time > before && w.time <= at && w.seen <= at + RISE) } else { Vec::new() };
    }

    /// One frame. `clear`: the window is free for a wish now. Returns true when the memory changed.
    pub fn step(&mut self, v: &View, clear: bool, hide: bool, lost: bool, ty: &mut Type) -> bool {
        self.sort(v.stops, v.t);
        let n = pack(self.hung.len());
        if n != self.pack.0 {
            self.pack = (n, self.pack.0, if self.fresh { f64::MIN } else { v.t });
        }
        let mut changed = false;
        if self.reading.as_ref().is_some_and(|r| v.t >= r.start + r.total() || v.t < r.start - 1.0) {
            self.reading = None;
            self.rest = v.t + REST;
            changed = true;
        }
        if self.rest > v.t + REST {
            self.rest = v.t; // the clock went back
        }
        if clear && !hide && self.reading.is_none() && v.t >= self.rest && v.ground != Ground::Wall {
            while let Some(key) = self.waiting.front().copied() {
                let Some(w) = self.all.iter().find(|w| w.key == key).filter(|_| self.allowed(key)) else {
                    self.waiting.pop_front();
                    changed = true;
                    continue;
                };
                let long = LIFT + LAND + pages(&w.text, ty).iter().map(|p| stay(p)).sum::<f64>();
                if free(v.stops, v.t, v.t + long + 0.5) {
                    self.reading = Some(open(w, v.t, ty));
                    self.waiting.pop_front();
                    changed = true;
                }
                break;
            }
        }
        let landing = self.reading.as_ref().is_none_or(|r| v.t >= r.start + r.held());
        let (lights, plate) = (!hide && landing && v.ground != Ground::Wall, !hide && !lost && self.plate_fits(v.ground, v.t, v.stops));
        for (now, want) in [(&mut self.lights, lights), (&mut self.plate, plate)] {
            *now = if self.fresh { want as u8 as f32 } else { (*now + if want { 0.125 } else { -0.125 }).clamp(0.0, 1.0) };
        }
        self.fresh = false;
        changed
    }

    /// Beside a camera the lanterns take the place of the hint, and it moves to the panel.
    /// It covers something in both views, so it only looks in now and then: by the show clock, and never within a minute of a midnight.
    fn plate_fits(&self, g: Ground, t: f64, stops: &[Stop]) -> bool {
        let clear = !self.flags.no_posts && self.reading.is_none() && !stops.iter().any(|s| (t - s.at).abs() <= 60.0);
        clear && match g {
            // Midnights come at every quarter of an hour. From 80 s on, a showing is either wholly within that minute or wholly outside.
            Ground::Scenery => (t - 80.0).rem_euclid(LAND_EVERY) < LAND_LONG,
            Ground::Camera => self.hung.is_empty() && (t - 90.0).rem_euclid(HINT_EVERY) < HINT_LONG,
            Ground::Wall => false,
        }
    }

    /// Whether the panel beside a camera should carry the hint.
    pub fn hint_in_panel(&self, g: Ground, hide: bool) -> bool {
        !hide && !self.flags.no_posts && (g == Ground::Wall || (g == Ground::Camera && !self.hung.is_empty()))
    }

    /// The lanterns on their cords, or on their way up.
    pub fn draw_behind(&mut self, f: &mut Frame, v: &View) {
        let live = v.ground != Ground::Scenery;
        if self.lights > 0.0 && v.ground != Ground::Wall && !self.hung.is_empty() {
            self.draw_hung(f, v.t, live);
        }
        let Some(a) = last_big(v.stops, v.t).map(|i| v.t - v.stops[i].at) else { return };
        if (RISE..CLEAR).contains(&a) && !self.sent.is_empty() {
            let clip = f.clip;
            f.set_clip(if live { Rect::incl(0, 109, 549, 379) } else { Rect::incl(730, 109, 1279, 400) }.and(clip));
            let n = self.sent.len();
            let u = smooth((a - RISE) / GATHER);
            let up = 360.0 * ((a - RISE - GATHER) / DRIFT).max(0.0) as f32;
            let shown = smooth((a - RISE) / 0.45);
            for i in 0..n.min(HOOKS) {
                let (x0, y0, w0, c) = hook(pack(n), i, live);
                let (x1, y1, w1) = sky(n, i);
                let (x, y) = (x0 + (x1 - x0) * u, y0 + (y1 - y0) * u - up);
                let x = if live { 1279.0 - x } else { x };
                self.lamps.draw(f, x, y, (w0 + (w1 - w0) * u).round() as i32, c, shown);
            }
            f.set_clip(clip);
        }
    }

    fn draw_hung(&mut self, f: &mut Frame, t: f64, live: bool) {
        let n = self.hung.len();
        let (now, before, at) = self.pack;
        let u = smooth((t - at) / REPACK);
        for (p, o) in [(before, 1.0 - u), (now, u)] {
            if o > 0.0 {
                let rows = n.min(HOOKS).div_ceil(columns(p));
                let s = self.wires.entry((p, rows, live)).or_insert_with(|| wires(p, rows, live));
                f.sprite_op(s, 730, 107, o * self.lights);
            }
        }
        // Lit once read; a shared hook glows if any of its wishes has been.
        let dark: HashSet<Key> = self.waiting.iter().copied().chain(self.reading.as_ref().map(|r| r.key)).collect();
        for i in 0..n.min(HOOKS) {
            let (a, b) = (hook(before, i, live), hook(now, i, live));
            let mid = |a: f32, b: f32| a + (b - a) * u;
            let (x, y, w) = (mid(a.0, b.0).round(), mid(a.1, b.1).round(), mid(a.2, b.2).round());
            let lit = dark.is_empty() || (i..n).step_by(HOOKS).any(|j| !dark.contains(&self.all[self.hung[j]].key));
            self.lamps.draw(f, x, y, w as i32, b.3, self.lights * if lit { 1.0 } else { 0.6 });
            if n > i + HOOKS {
                f.disc(x + 0.5, y + 0.77 * w, 2.0, k::GOLD, self.lights);
            }
        }
    }

    /// The hint, a wish being read, and the wishes that can be read on the way up.
    pub fn draw_front(&mut self, f: &mut Frame, v: &View, ty: &mut Type) {
        let live = v.ground != Ground::Scenery;
        if self.plate > 0.0 {
            f.sprite_op(&self.hint, PLATE.x0, if live { PLATE_F_Y } else { PLATE.y0 }, self.plate);
        }
        self.draw_ribbons(f, v, ty);
        let Some(r) = &self.reading else { return };
        let a = v.t - r.start;
        let at = self.hung.iter().position(|i| self.all[*i].key == r.key);
        let up = smooth(a / LIFT);
        let away = smooth((a - r.held()) / LAND);
        let mut left = a - LIFT;
        let page = r.pages.iter().find(|p| {
            left -= p.1;
            left < 0.0
        });
        let page = &page.or(r.pages.last()).expect("a wish has words").0;
        let rise = ((1.0 - up) * 50.0).round();
        f.sprite_op(page, PAPER.x0 + (550.0 * away).round() as i32, PAPER.y0 + rise as i32, up);
        let (x, y, w, c) = match at {
            Some(i) => hook(self.pack.0, i, live),
            None => (LAMP.0, -70.0, LAMP.2, r.key.1.rem_euclid(3) as usize),
        };
        let mid = |a: f32, b: f32| a + (b - a) * away;
        // A little arc, so that it looks thrown and not pulled.
        let arc = if at.is_some() { (away * std::f32::consts::PI).sin() * 24.0 } else { 0.0 };
        self.lamps.draw(f, mid(LAMP.0, x), mid(LAMP.1 + rise, y) - arc, mid(LAMP.2, w).round() as i32, c, up);
    }

    fn draw_ribbons(&mut self, f: &mut Frame, v: &View, ty: &mut Type) {
        let Some(big) = last_big(v.stops, v.t) else { return };
        let a = v.t - v.stops[big].at;
        if !(RIBBONS[0]..CLEAR).contains(&a) {
            self.ribbons = None;
            return;
        }
        if self.ribbons.as_ref().is_none_or(|r| (r.0, r.1) != (big, self.version)) {
            let words = self.choose(ty);
            let made = words.iter().enumerate().map(|(i, s)| ribbon(s, i, ty, &mut self.lamps)).collect();
            self.ribbons = Some((big, self.version, made));
        }
        let made = &self.ribbons.as_ref().unwrap().2;
        if v.ground == Ground::Wall {
            let slot = ((a - RIBBONS[0]) / 2.0) as usize;
            let into = (a - RIBBONS[0]) % 2.0;
            if let Some(s) = made.get(slot) {
                f.sprite_op(s, 746 - 380, 229 - 34, smooth(into / 0.25) * (1.0 - smooth((into - 1.75) / 0.25)));
            }
            return;
        }
        let (dx, dy) = if v.ground == Ground::Camera { (-380, -65) } else { (0, 0) };
        for (i, s) in made.iter().enumerate() {
            let into = a - RIBBONS[i / 2];
            if (0.0..4.0).contains(&into) {
                let (on, off) = (smooth(into / 0.45), smooth((into - 3.4) / 0.6));
                let y = [302, 357][i % 2] - 34 + (22.0 * (1.0 - on) - 30.0 * off).round() as i32;
                f.sprite_op(s, 746 + dx, y + dy, on * (1.0 - off));
            }
        }
    }

    /// Up to six different wishes for the way up: those that fit, shortest first; longer ones only if there are too few.
    fn choose(&self, ty: &Type) -> Vec<String> {
        let mut seen = HashSet::new();
        let mut list: Vec<(bool, f32, &Wish)> = self
            .sent
            .iter()
            .map(|i| &self.all[*i])
            .filter(|w| self.allowed(w.key) && seen.insert(w.text.to_lowercase()))
            .map(|w| {
                let wide = ty.width(&w.text, 30.0);
                (!w.whole || wide > 424.0, wide, w)
            })
            .collect();
        list.sort_by(|a, b| a.0.cmp(&b.0).then(a.1.total_cmp(&b.1)));
        list.iter().take(6).map(|(_, _, w)| ty.ellipsize(&w.text, 30.0, 424.0)).collect()
    }
}

fn open(w: &Wish, start: f64, ty: &mut Type) -> Reading {
    let pages = pages(&w.text, ty).iter().map(|p| (paper(p, ty), stay(p))).collect();
    Reading { key: w.key, start, pages }
}

fn wires(pack: u8, rows: usize, live: bool) -> Sprite {
    let mut f = Frame::canvas(550, 240);
    let last = if pack == 2 { 50 } else { 40 };
    for r in 0..rows {
        let p = |i: usize| {
            let (x, y) = cord(pack, r, i);
            (x - 729.5, if live { fringe(y) } else { y } - 106.5)
        };
        (0..last).for_each(|i| f.stroke(p(i), p(i + 1), if live { 1.5 } else { 3.0 }, k::NAVY, 1.0));
    }
    f.bake()
}

fn ribbon(s: &str, i: usize, ty: &mut Type, lamps: &mut Lamps) -> Sprite {
    let mut f = Frame::canvas(505, 58);
    f.round_rect(Rect::incl(0, 0, 504, 47), 14, k::NAVY);
    lamps.draw(&mut f, 29.0, 22.0, 39, i, 1.0);
    ty.draw(&mut f, 64.0, 34, 30.0, s, k::CREAM);
    f.bake()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::schedule::tests::stops;

    pub fn raw(n: i64, time: f64) -> Raw {
        Raw { key: (n % 2 == 0, 100 + n), text: format!("wish number {n}"), time: Some(time) }
    }

    fn font() -> Type {
        crate::text::tests::font()
    }

    /// Runs a stretch of time and lists what is read, with its start.
    fn run(l: &mut Lanterns, from: f64, to: f64, ty: &mut Type) -> Vec<(i64, f64)> {
        let (stops, mut out) = (stops(), Vec::new());
        for n in 0..((to - from) * 30.0) as u64 {
            let t = from + n as f64 / 30.0;
            l.step(&View { t, stops: &stops, ground: Ground::Scenery }, true, false, false, ty);
            if let Some(r) = &l.reading {
                if out.last() != Some(&(r.key.1, r.start)) {
                    out.push((r.key.1, r.start));
                }
            }
        }
        out
    }

    #[test]
    fn lines_of_the_file() {
        let s = "{\"id\":1,\"board\":\"vrg\",\"no\":5,\"text\":\"a\",\"time\":1798700000}\nnonsense\n[]\n{\"board\":\"g\",\"no\":1,\"text\":\"b\"}\n\
                 {\"board\":\"a\",\"no\":6,\"text\":\"c\",\"time\":\"2026-12-31T10:00:00Z\"}\n{\"board\":\"a\",\"no\":7,\"text\":\"d\",\"repeat\":true}\n{\"board\":\"a\",\"no\":8}\n{\"boa";
        let l = parse_all(s);
        assert_eq!(l.iter().map(|r| (r.key, r.time)).collect::<Vec<_>>(), [((true, 5), Some(1_798_700_000.0)), ((false, 6), Some(1_798_711_200.0))]);
    }

    #[test]
    fn every_lantern_has_its_place_above_the_hint() {
        for n in [1usize, 5, 40, 60, 61, 80, 81, 200, 400] {
            for live in [false, true] {
                let p = pack(n);
                for i in 0..n {
                    let (x, y, w, _) = hook(p, i, live);
                    let (low, high) = if live { (110.0, 160.0) } else { (110.0, 342.0) };
                    assert!(x - w / 2.0 >= 731.0 && x + w / 2.0 <= 1280.0, "{n} {i} x {x}");
                    assert!(y - 0.55 * w >= low - 6.0 && y + 0.77 * w <= high, "{n} {i} y {y}");
                }
            }
        }
        assert_eq!(hook(0, 0, false), (747.0, 139.0, 28.0, 0));
        assert_eq!(hook(2, 0, false), hook(2, 200, false));
    }

    #[test]
    fn a_wish_is_read_once_and_in_order() {
        let mut ty = font();
        let mut l = Lanterns::new(&mut ty);
        let t = stops()[21].at + 600.0;
        l.set(vec![raw(1, t - 5000.0)], t, 0.0, &mut ty); // old when we start: only a light
        assert!(run(&mut l, t, t + 10.0, &mut ty).is_empty());
        let list = |n: i64| (1..=n).map(|i| raw(i, if i == 1 { t - 5000.0 } else { t })).collect::<Vec<_>>();
        l.set(list(4), t + 10.0, 0.0, &mut ty);
        let seen = run(&mut l, t + 10.0, t + 40.0, &mut ty);
        assert_eq!(seen.iter().map(|s| s.0).collect::<Vec<_>>(), [102, 103, 104]);
        assert!(seen.windows(2).all(|w| w[1].1 - w[0].1 >= LIFT + 3.5 + LAND + REST - 0.05));
        // The same file again, and one taken back while it waits.
        l.set(list(4), t + 40.0, 0.0, &mut ty);
        assert!(run(&mut l, t + 40.0, t + 60.0, &mut ty).is_empty());
        l.set(list(6), t + 60.0, 0.0, &mut ty);
        l.set(list(6).into_iter().filter(|r| r.key.1 != 105).collect(), t + 60.0, 0.0, &mut ty);
        assert_eq!(run(&mut l, t + 60.0, t + 80.0, &mut ty).iter().map(|s| s.0).collect::<Vec<_>>(), [106]);
        assert_eq!(l.all.len(), 5);
    }

    #[test]
    fn a_restart_goes_on_where_it_was() {
        let mut ty = font();
        let t = stops()[21].at + 600.0;
        let mut l = Lanterns::new(&mut ty);
        l.set(vec![], t, 0.0, &mut ty);
        let list: Vec<Raw> = (0..5).map(|i| raw(i, t)).collect();
        l.set(list.clone(), t, 0.0, &mut ty);
        let first = run(&mut l, t, t + 8.0, &mut ty);
        assert_eq!(first.len(), 2);
        let state = State::parse(&serde_json::from_str(&l.state().to_string()).unwrap()).unwrap();
        // The program was away for 1 s, and one more wish came.
        let mut m = Lanterns::new(&mut ty);
        m.restore(state.clone());
        let more: Vec<Raw> = list.iter().cloned().chain([raw(5, t + 8.5)]).collect();
        m.set(more.clone(), t + 9.0, 0.0, &mut ty);
        assert_eq!(m.reading.as_ref().map(|r| (r.key.1, r.start)), Some(first[1]));
        assert_eq!(run(&mut m, t + 9.0, t + 60.0, &mut ty).iter().map(|s| s.0).collect::<Vec<_>>(), [101, 102, 103, 104, 105]);
        // Away for a minute: what was being read then is over.
        let mut m = Lanterns::new(&mut ty);
        m.restore(state);
        m.set(more, t + 70.0, 0.0, &mut ty);
        assert_eq!(run(&mut m, t + 70.0, t + 120.0, &mut ty).iter().map(|s| s.0).collect::<Vec<_>>(), [102, 103, 104, 105]);
        assert!(State::parse(&Value::Null).is_none());
    }

    #[test]
    fn batches_are_sealed_at_the_big_midnights() {
        let (s, mut ty) = (stops(), font());
        let tokyo = s[8].at;
        let mut l = Lanterns::new(&mut ty);
        let list = vec![raw(1, s[4].at - 5.0), raw(2, s[4].at + 5.0), raw(3, tokyo - 0.5), raw(4, tokyo + 0.5)];
        l.set(list.clone(), tokyo - 1.0, 0.0, &mut ty);
        let sets = |l: &mut Lanterns, t: f64| {
            l.sort(&s, t);
            (l.hung.clone(), l.sent.clone())
        };
        assert_eq!(sets(&mut l, tokyo - 1.0), (vec![1, 2, 3], vec![0]));
        // Known only from time to time: the last one was clamped to the moment it came.
        let mut l = Lanterns::new(&mut ty);
        l.set(list[..3].to_vec(), tokyo - 0.4, 0.0, &mut ty);
        l.set(list.clone(), tokyo + 1.0, 0.0, &mut ty);
        assert_eq!(sets(&mut l, tokyo + 1.0), (vec![3], vec![1, 2]));
        // Posted before midnight, seen after the lanterns have left: it does not appear in mid-air.
        let mut late = list.clone();
        late.push(raw(5, tokyo - 2.0));
        l.set(late, tokyo + 9.0, 0.0, &mut ty);
        assert_eq!(sets(&mut l, tokyo + 9.0), (vec![3], vec![1, 2]));
        // Small midnights change nothing.
        assert_eq!(sets(&mut l, s[9].at + 9.0).0, vec![3]);
        // A rehearsal shifts the clock, not the batches.
        let mut l = Lanterns::new(&mut ty);
        l.set(vec![raw(1, tokyo - 5000.0)], tokyo - 1.0, 5010.0, &mut ty);
        assert!(l.all[0].time == tokyo - 1.0);
    }

    #[test]
    fn nothing_is_read_into_a_midnight() {
        let (s, mut ty) = (stops(), font());
        for i in [8usize, 9, 28] {
            let t = s[i].at - 90.0;
            let mut l = Lanterns::new(&mut ty);
            l.set(vec![], t, 0.0, &mut ty);
            l.set((0..40).map(|n| raw(n, t)).collect(), t, 0.0, &mut ty);
            for (_, start) in run(&mut l, t, s[i].at + 320.0, &mut ty) {
                let a = start - s[i].at;
                let busy = if s[i].big { a > -65.0 && a < 72.0 || a > 144.0 && a < 245.0 } else { a > -65.0 && a < 40.0 };
                assert!(!busy, "{} {a}", s[i].name);
            }
        }
    }

    const ODD: [&str; 14] = [
        "", " ", "\u{200b}\u{200d}\u{fe0f}", "WWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWW",
        "来年もみんなで集まれますように。来年もみんなで集まれますように。来年もみんなで集まれますように。来年もみんなで集まれますように。来年もみんなで集まれますように。来年もみんなで集まれますように。",
        "אני מקווה שנה טובה لكل الأصدقاء", "👨‍👩‍👧‍👦👨‍👩‍👧‍👦🏳️‍🌈🇯🇵❤️‍🔥", "a\u{301}\u{302}\u{303}\u{304}\u{305}\u{306}b", "line\nbreak\ttab\u{3000}wide\u{0}nul", "\u{202e}reversed\u{2066}",
        "ẅ̷̱̈́ȉ̶̡s̵͉̈́h̸̰̽", "□□□", "\u{e000}\u{f8ff}\u{10ffff}", "https://example.com/an/endless/link/without/any/place/to/break/it/at/all/0123456789012345678901234567890123456789",
    ];

    #[test]
    fn strange_and_endless_words_stay_on_the_paper() {
        let mut ty = font();
        let t = stops()[21].at + 600.0;
        let mut l = Lanterns::new(&mut ty);
        let list = ODD.iter().enumerate().map(|(i, s)| Raw { key: (true, i as i64), text: s.to_string(), time: None }).collect();
        l.set(list, t, 0.0, &mut ty);
        assert_eq!(l.all.len(), ODD.len() - 3, "empty wishes are no wishes");
        for w in l.all.clone() {
            assert!(w.text.chars().count() <= SHOWN && w.whole != w.text.ends_with('…'), "{}", w.text);
            for (s, _) in &open(&w, t, &mut ty).pages {
                for (i, p) in s.px.iter().enumerate() {
                    let (x, y) = (i as i32 % s.w + PAPER.x0, i as i32 / s.w + PAPER.y0);
                    let ink = *p != 0 && *p != k::CREAM;
                    let edge = x < PAPER.x0 + 21 && !(170..312).contains(&y) || x > PAPER.x1 - 21; // round corners
                    assert!(!ink || edge || (x >= 848 && x < 1242 && y > 156 && y < 326), "{} at {x},{y}", w.text);
                }
            }
            ribbon(&ty.ellipsize(&w.text, 30.0, 424.0), 0, &mut ty, &mut Lamps::new());
        }
    }

    #[test]
    fn no_lone_word_on_the_last_line() {
        let ty = font();
        let l = pages("I hope we still meet here when we’re old and grey.", &ty);
        assert_eq!(l, [["I hope we still meet", "here when we’re", "old and grey."]]);
    }

    #[test]
    fn readable_ones_first_and_none_twice() {
        let mut ty = font();
        let at = stops()[8].at;
        let mut l = Lanterns::new(&mut ty);
        let texts = ["a very long wish that can never be shown on one of these ribbons in a single line", "Peace", "peace", "more trains", "a cat"];
        l.set(texts.iter().enumerate().map(|(i, s)| Raw { key: (true, i as i64), text: s.to_string(), time: Some(at - 9.0) }).collect(), at, 0.0, &mut ty);
        l.sort(&stops(), at + 4.0);
        let got = l.choose(&ty);
        assert_eq!(got[..3], ["a cat", "Peace", "more trains"].map(String::from));
        assert!(got.len() == 4 && got[3].ends_with('…') && ty.width(&got[3], 30.0) <= 424.0);
        l.set_flags(Flags { no_vrg: true, ..Default::default() });
        assert!(l.choose(&ty).is_empty());
    }

    #[test]
    fn the_hint_only_looks_in() {
        let (s, mut ty) = (stops(), font());
        let l = Lanterns::new(&mut ty);
        let seen = |g: Ground, from: f64, to: f64| (0..((to - from) * 30.0) as i64).filter(|n| l.plate_fits(g, from + *n as f64 / 30.0, &s)).count();
        for stop in &s {
            // Twelve seconds in every three minutes, and none in the minute before or after a midnight.
            assert!((359..=361).contains(&seen(Ground::Camera, stop.at + 200.0, stop.at + 380.0)));
            assert_eq!(seen(Ground::Camera, stop.at - 60.0, stop.at + 60.0), 0, "{}", stop.name);
            assert_eq!(seen(Ground::Scenery, stop.at - 60.0, stop.at + 60.0), 0, "{}", stop.name);
            assert!((1199..=1201).contains(&seen(Ground::Scenery, stop.at + 120.0, stop.at + 360.0)), "{}", stop.name);
        }
        // Each showing is complete: twenty seconds or nothing.
        let mut long = 0;
        for n in 0..(s[36].at - s[0].at + 7200.0) as i64 * 10 {
            if l.plate_fits(Ground::Scenery, s[0].at - 3600.0 + n as f64 / 10.0, &s) {
                long += 1;
            } else if long > 0 {
                assert!((199..=201).contains(&long), "{long} tenths of a second at {n}");
                long = 0;
            }
        }
        assert_eq!(seen(Ground::Wall, s[8].at + 200.0, s[8].at + 380.0), 0);
    }

    #[test]
    fn draws_any_number_at_any_time() {
        let (s, mut ty) = (stops(), font());
        let at = s[8].at;
        let mut f = Frame::new(1280, 720);
        for n in [0, 1, 40, 200, 400] {
            let mut l = Lanterns::new(&mut ty);
            l.set((0..n).map(|i| raw(i, at - 400.0)).collect(), at - 300.0, 0.0, &mut ty);
            for ground in [Ground::Scenery, Ground::Camera, Ground::Wall] {
                for a in [-300.0, -299.0, -295.0, 3.1, 3.2, 3.3, 5.0, 6.0, 8.5, 12.9, 13.0, 15.99, 16.0, 80.0] {
                    let v = View { t: at + a, stops: &s, ground };
                    l.step(&v, true, false, false, &mut ty);
                    f.unclip();
                    l.draw_behind(&mut f, &v);
                    l.draw_front(&mut f, &v, &mut ty);
                }
            }
        }
    }
}
