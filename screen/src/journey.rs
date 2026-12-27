//! The journey: the land the train runs through, the approach to every stop, and the station it stands in at midnight
//! (design/DESIGN4.md). scene.rs knows only these: `step` once per frame in every view, `sky` before the moon, `behind`
//! all that lies between the sky and the train, `travelled` and `part` where the train is, `front` what stands before it.
//!
//! Where everything stands is a pure function of the show clock (`Line`), so any moment can be drawn directly.
//! Pictures of the land are decoded, and landmarks brought to size, by a thread of their own (`work`).

use crate::consts::{self as k, smooth};
use crate::gfx::{mix, premul, rgb, Frame, Px, Rect, Sprite};
use crate::scene::{load_png, Tick};
use crate::schedule::Stop;
use crate::text::Type;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::Arc;
use std::time::Duration;

// Pixels per second at full speed: whole or quarter pixels per frame.
const FAR: f64 = 7.5;
const MID: f64 = 15.0;
const SUBURB: f64 = 22.5;
/// The landmark falling behind after a midnight.
const LEAVE: f64 = 45.0;

// The timetable of one call, in seconds around its midnight.
const BRAKE: f64 = -60.0;
const STAND: f64 = -8.0;
const START: f64 = 75.0;
const CRUISE: f64 = 95.0;
/// Seconds of travel a call costs.
const CALL: f64 = 119.0;
/// Travel left when the city begins.
const CITY: f64 = 146.0;
/// Travel after a call at which the next landmark takes over; the old one has long gone.
const HANDOVER: f64 = 60.0;
/// Travel after a call at which the next land enters on the right.
const CHANGE: f64 = 20.0;
/// Travel ahead for which the land must be in memory. Travel is never faster than time.
const AHEAD: f64 = 300.0;

const TILE: i64 = 1920;
/// Every picture of land is made of parts this wide with nothing standing on their seams. A land ends only there.
const PART: i64 = 480;
/// Ground at the end of a land falls away over this many columns instead of ending in a wall.
const EDGE: i64 = 40;
const LAND_Y: i32 = 180;
const GROUND: i32 = 392;
const GROUND_END: i32 = 408;
const SOIL: Px = rgb(0x302641);
/// A pair of poles and a marker pass once in so many pixels.
const RARE: i64 = 5760;
const RAIL: Px = rgb(0x985d71);
/// Sizes a landmark is made in per second of travel: its edges move by less than half a pixel from one to the next.
const SIZES: f64 = 4.0;
/// The same on the practice trip, where they grow in minutes.
const TOUR_SIZES: f64 = 8.0;
const PLACE_W: i32 = 420;
const PLACE_H: i32 = 300;
/// With the end of its ground on the right.
const PLACE_WIDE: i32 = 560;

/// The land on the way to each stop.
const LANDS: [&str; 37] = [
    "sea", "reef", "kiwi", "reef", "oz", "oz", "oz", "oz", "japan", "oz", "rice", "rice", "rice", "south", "south", "rice", "sand", "south",
    "sand", "sand", "sand", "alps", "alps", "uk", "sea", "sea", "rio", "sea", "ocean", "east", "plains", "west", "west", "ice", "morning",
    "morning", "morning",
];
const OPEN: &str = "sea";

/// The practice trip on the days before and after: every land once, in the order of the night, each with a landmark. Endless.
/// The number: seconds after the land began at which the landmark is at its full size, chosen so that nothing big stands behind
/// it, and that Liberty stands beside New York.
const TOUR: [(&str, &str, f64); 17] = [
    ("sea", "coast", 284.0), ("reef", "islands", 284.0), ("kiwi", "mountains", 284.0), ("oz", "sydney", 300.0), ("japan", "tokyo", 300.0),
    ("rice", "singapore", 284.0), ("south", "mountains", 290.0), ("sand", "coast", 290.0), ("alps", "paris", 284.0), ("uk", "london", 284.0),
    ("ocean", "halifax", 284.0), ("rio", "coast", 284.0), ("east", "nyc", 300.0), ("plains", "chicago", 284.0), ("west", "seattle", 284.0),
    ("ice", "mountains", 290.0), ("morning", "islands", 284.0),
];
/// Seconds in each land: whole parts of its pictures in both layers.
const TOUR_LAND: f64 = 384.0;
/// The practice trip is over, and the open sea before the first stop fills the window, this long before the first midnight.
const TOUR_END: f64 = 3720.0;
/// For how long a landmark has grown when it has its full size.
const TOUR_GROW: f64 = 230.0;
/// It begins to slide so long before that, and gathers speed for so long.
const TOUR_SLIDE: (f64, f64) = (45.0, 60.0);
/// Landmarks of the practice trip are counted from here.
const TOUR_KEY: usize = 1000;

/// The landmark of a stop. stops.json names one of four small ones; where that one cannot stand there, another does.
fn landmark(s: &Stop) -> &str {
    match s.name.as_str() {
        "Auckland" | "Tehran" => "mountains",
        "Adelaide" | "Eucla" | "Mumbai" | "Dubai" | "Istanbul" => "coast",
        "Darwin" => "islands",
        _ => &s.scene,
    }
}

/// The landmarks of small stops.
const SMALL: [&str; 4] = ["coast", "mountains", "desert", "islands"];

/// The name on the platform: a city, where the board names a time zone.
fn sign_name(name: &str) -> &str {
    match name {
        "Eastern" => "New York",
        "Central" => "Chicago",
        "Pacific" => "Seattle",
        n => n,
    }
}

fn ramp(u: f64) -> f64 {
    let u = u.clamp(0.0, 1.0);
    u * u * (3.0 - 2.0 * u)
}

/// Integral of `ramp` from 0 to u, u in 0..=1.
fn ramped(u: f64) -> f64 {
    u * u * u * (1.0 - u / 2.0)
}

/// One land in one layer: from where to where, in pixels of that layer.
#[derive(Clone, Debug, PartialEq)]
struct Run {
    key: &'static str,
    from: i64,
    until: i64,
    /// Where one of its pictures begins.
    origin: i64,
    /// Where the next land begins; bare ground up to there.
    next: i64,
}

/// All land of one layer: the lands of the night, and the practice trip before and after them without end.
struct Strip {
    speed: f64,
    night: Vec<Run>,
    from: i64,
    until: i64,
}

impl Strip {
    /// The lands between two places, in order.
    fn seen(&self, left: i64, right: i64) -> impl Iterator<Item = Run> + '_ {
        let len = (self.speed * TOUR_LAND) as i64;
        let tour = move |edge: i64, n: i64| {
            let from = edge + n * len;
            Run { key: TOUR[n.rem_euclid(TOUR.len() as i64) as usize].0, from, until: from + len, origin: from, next: from + len }
        };
        let numbers = |edge: i64| (left - edge).div_euclid(len)..(right - edge + len - 1).div_euclid(len);
        let (before, after) = (numbers(self.from), numbers(self.until));
        let before = (before.start..before.end.min(0)).map(move |n| tour(self.from, n));
        let after = (after.start.max(0)..after.end).map(move |n| tour(self.until, n));
        before.chain(self.night.iter().filter(move |r| r.from < right && r.next > left).cloned()).chain(after)
    }
}

/// The timetable as distances. Everything here is a pure function of time.
struct Line {
    /// Midnights in seconds after the first.
    at: Vec<f64>,
    /// Distance at which each stop is, in seconds of travel at full speed.
    stop: Vec<f64>,
    big: Vec<bool>,
    /// First midnight, in frames.
    zero: i64,
    far: Strip,
    mid: Strip,
    /// Travel at which the practice trip ends before the night and begins again after it.
    tour: (f64, f64),
    ice: Option<(f64, f64)>,
}

impl Line {
    fn new(stops: &[Stop]) -> Line {
        let at: Vec<f64> = stops.iter().map(|s| s.at - stops[0].at).collect();
        let stop: Vec<f64> = at.iter().enumerate().map(|(i, t)| t - CALL * i as f64 - 34.0).collect();
        let land = |i: usize| LANDS.get(i).copied().unwrap_or(OPEN);
        // Distance and land of every change.
        let mut change: Vec<(f64, &'static str)> = (1..at.len()).filter(|i| land(*i) != land(i - 1)).map(|i| (stop[i - 1] + CHANGE, land(i))).collect();
        // Open sea again once the sun of the last stop has set: the first land of the practice trip.
        change.push((stop[at.len() - 1] + k::SUNRISE_END - 85.0, OPEN));
        // In New York the Statue of Liberty stands beside the skyline at midnight.
        let pin = |key: &str| (key == "east").then(|| LANDS.iter().position(|l| *l == key)).flatten().and_then(|i| stop.get(i)).map(|s| (MID * s) as i64 + 890 - k::W as i64 - 68);
        let runs = |speed: f64, pinned: bool| {
            let first = (speed * change[0].0).round() as i64;
            let parts = ((first as f64 + speed * TOUR_END) / PART as f64).ceil() as i64;
            let mut v = vec![Run { key: land(0), from: first - parts * PART, until: first, origin: first - RARE, next: first }];
            for w in 0..change.len() {
                let start = v[w].until;
                let mut run = Run { key: change[w].1, from: start, until: start, origin: start, next: start };
                if let Some(p) = pin(run.key).filter(|_| pinned) {
                    run.from = p + (start - p + TILE - 1).div_euclid(TILE) * TILE;
                    run.origin = run.from;
                    // The land before goes on for as many whole parts as fit; bare ground fills the rest.
                    v[w].until += (run.from - start).div_euclid(PART) * PART;
                }
                v[w].next = run.from;
                if let Some(next) = change.get(w + 1) {
                    let parts = ((speed * next.0 - run.from as f64) / PART as f64).ceil().max(1.0) as i64;
                    run.until = run.from + parts * PART;
                }
                v.push(run);
            }
            let until = v.pop().map_or(0, |open| open.from);
            Strip { speed, from: v[0].from, until, night: v }
        };
        let far = runs(FAR, false);
        let mid = runs(MID, true);
        let ice = change.iter().position(|c| c.1 == "ice").map(|i| (change[i].0, change.get(i + 1).map_or(1e12, |n| n.0)));
        let tour = [(far.from, mid.from), (far.until, mid.until)].map(|(f, m)| (f as f64 / FAR).max(m as f64 / MID));
        Line { tour: (tour[0], tour[1]), stop, big: stops.iter().map(|s| s.big).collect(), zero: (stops[0].at * k::FPS).round() as i64, far, mid, ice, at }
    }

    /// Seconds after the first midnight at a frame of the show clock.
    fn seconds(&self, frame: i64) -> f64 {
        (frame - self.zero) as f64 / k::FPS
    }

    /// How far the train has come, in seconds of travel at full speed.
    fn travel(&self, t: f64) -> f64 {
        let Some(i) = self.at.iter().rposition(|at| *at + BRAKE <= t) else { return t };
        let a = t - self.at[i];
        let base = self.at[i] - CALL * i as f64;
        if a < STAND {
            let d = STAND - BRAKE;
            base + a - d * ramped((a - BRAKE) / d)
        } else if a <= START {
            base - 34.0
        } else if a < CRUISE {
            let d = CRUISE - START;
            base - 34.0 + d * ramped((a - START) / d)
        } else {
            t - CALL * (i + 1) as f64
        }
    }

    /// The stop whose landmark is in the window, and the travel left to it (negative behind it).
    fn ahead(&self, m: f64) -> (usize, f64) {
        let i = self.stop.iter().position(|s| m < s + HANDOVER).unwrap_or(self.stop.len() - 1);
        (i, self.stop[i] - m)
    }

    /// On the practice trip: which of its lands the train is in, and for how long.
    fn tour(&self, m: f64) -> Option<(usize, f64)> {
        let d = match () {
            _ if m < self.tour.0 => m - self.tour.0,
            _ if m >= self.tour.1 => m - self.tour.1,
            _ => return None,
        };
        let n = d.div_euclid(TOUR_LAND);
        Some((n.rem_euclid(TOUR.len() as f64) as usize, d - n * TOUR_LAND))
    }

    /// How bright the northern lights are.
    fn ice(&self, m: f64) -> f64 {
        let glow = |since: f64, until: f64| ramp(since / 150.0) * (1.0 - ramp(until / 90.0));
        match self.tour(m) {
            Some((i, s)) => {
                let ice = TOUR.iter().position(|t| t.0 == "ice").unwrap_or(0);
                let since = ((i + TOUR.len() - ice) % TOUR.len()) as f64 * TOUR_LAND + s;
                glow(since, since - TOUR_LAND)
            }
            None => self.ice.map_or(0.0, |(from, until)| glow(m - from, m - until)),
        }
    }

    /// Size and place of a landmark `q` seconds of travel before its stop.
    fn approach(&self, i: usize, q: f64) -> Geo {
        let leg = if i > 0 { self.stop[i] - self.stop[i - 1] - HANDOVER } else { 3600.0 };
        let last = (0.72 * leg).min(600.0);
        Geo::grown(0.48 * ramp((leg - q) / (leg - last)) + 0.52 * ramp(1.0 - q / last), self.big[i])
    }
}

/// How far a landmark of the practice trip has slid to the left, `q` seconds before its full size.
fn slid(q: f64) -> f64 {
    let (u, d) = (TOUR_SLIDE.0 - q, TOUR_SLIDE.1);
    LEAVE * (d / 4.0 * (u / d).clamp(0.0, 1.0).powi(4) + (u - d).max(0.0))
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct Geo {
    x: f64,
    y: f64,
    w: f64,
    h: f64,
}

impl Geo {
    /// A landmark between the horizon, 0, and its full size, 1.
    fn grown(f: f64, big: bool) -> Geo {
        let full = if big { PLACE_H as f64 } else { 212.0 };
        let h = 48.0 + (full - 48.0) * f;
        let w = h * PLACE_W as f64 / PLACE_H as f64;
        let x = 1314.0 - 244.0 * f - 53.0 * (std::f64::consts::PI * f).sin();
        // The smallest ones stand on the ground, not above it.
        let base = (380.0 + 80.0 * f).max(GROUND as f64 + 1.0);
        Geo { x: x - w / 2.0, y: base - h, w, h }
    }

    /// On the practice trip, `q` seconds before its full size: faster and faster, as things do that come nearer.
    fn passing(q: f64, big: bool) -> Geo {
        Geo::grown(ramp((1.0 - q / TOUR_GROW).max(0.0).powf(1.6)), big)
    }
}

/// The two layers of a land, each in quarter or half pixel steps.
struct Land {
    far: Layer,
    mid: Layer,
}

struct Layer {
    y: i32,
    phases: Vec<Sprite>,
}

/// A landmark in one size.
struct Mark {
    key: (usize, i64),
    geo: Geo,
    x: i32,
    y: i32,
    phases: Vec<Sprite>,
}

enum Job {
    Land(&'static str),
    Mark { key: (usize, i64), scene: String, geo: Geo, slides: bool },
}

enum Done {
    Land(&'static str, Result<Land, String>),
    Mark((usize, i64), Option<Mark>),
}

pub struct Journey {
    line: Line,
    /// Frames of the show clock at frame 0 of the program. Moves only when the two are most of a frame apart, so that the small
    /// corrections of the clock never show as an uneven step.
    offset: Option<i64>,
    /// Wait for pictures instead of drawing without them: offline and in tests.
    pub patient: bool,
    fresh: bool,
    lands: HashMap<&'static str, Option<Land>>,
    asked: Vec<&'static str>,
    /// The landscape of old, for a land that cannot be read.
    old: Land,
    marks: Vec<Mark>,
    wanted: Vec<(usize, i64)>,
    scenes: Vec<String>,
    jobs: Sender<Job>,
    done: Receiver<Done>,
    lights: Lights,
    shade: Sprite,
    bridge: Vec<Sprite>,
    suburb: Vec<Sprite>,
    rails: Vec<Sprite>,
    poles: Vec<Sprite>,
    marker: Vec<Sprite>,
    /// Country and city: the floor, and one lamp.
    decks: [Option<Deck>; 2],
    signs: Vec<Sprite>,
    sign: Option<(usize, Vec<Sprite>)>,
}

struct Deck {
    floor: Vec<Sprite>,
    lamp: Vec<Sprite>,
    /// Left edge when the train stands, and the distance of the lamps.
    x: i32,
    gap: i32,
}

/// A picture that may be missing. The place where it would stand stays empty.
fn maybe(path: PathBuf) -> Option<Sprite> {
    load_png(&path).map_err(|e| eprintln!("journey: {e}")).ok()
}

fn phased(s: Option<Sprite>, n: usize, looping: bool) -> Vec<Sprite> {
    s.map(|s| s.phases(n, !looping)).unwrap_or_default()
}

impl Journey {
    pub fn load(dir: &Path, stops: &[Stop], ty: &mut Type) -> Result<Journey, String> {
        let get = |n: &str| load_png(&dir.join(format!("{n}.png")));
        let new = |n: &str| maybe(dir.join(format!("land_{n}.png")));
        let scenes: Vec<String> = stops.iter().map(|s| landmark(s).to_string()).collect();
        let mut places = HashMap::new();
        for key in scenes.iter().map(String::as_str).chain(TOUR.map(|t| t.1)) {
            if places.contains_key(key) {
                continue;
            }
            // The wide one goes on beyond the right edge, where the old one is cut.
            let sized = |n: String, w: i32| maybe(dir.join(n)).filter(|s| (s.w, s.h) == (w, PLACE_H));
            let Some(mut s) = sized(format!("land_place_{key}.png"), PLACE_WIDE).or_else(|| sized(format!("place_{key}.png"), PLACE_W)) else { continue };
            if let Some((x, y, r)) = clock_of(key) {
                // The painted hands stand still; ours are drawn on top.
                let face = s.px[((y as i32 + 20) * s.w + x as i32) as usize];
                for (i, p) in s.px.iter_mut().enumerate() {
                    let (dx, dy) = ((i as i32 % s.w) as f32 - x, (i as i32 / s.w) as f32 - y);
                    if dx * dx + dy * dy < (r - 5.0) * (r - 5.0) {
                        *p = face;
                    }
                }
            }
            places.insert(key.to_string(), (s.w, s.px));
        }
        let deck = |n: &str, x: i32, gap: i32| {
            let s = new(n)?;
            let lamp = s.crop(Rect::new(37, 0, 36, 101));
            let floor = s.crop(Rect::new(0, 101, s.w, s.h - 101));
            Some(Deck { floor: floor.phases(4, true), lamp: lamp.phases(4, true), x, gap })
        };
        let decks = [deck("halt", 240, 290), deck("grand", -160, 214)];
        let (jobs, inbox) = channel();
        let (out, done) = channel();
        let (dir2, places) = (dir.to_path_buf(), Arc::new(places));
        std::thread::Builder::new().name("journey".into()).spawn(move || work(&dir2, &places, inbox, out)).map_err(|e| e.to_string())?;
        Ok(Journey {
            line: Line::new(stops),
            offset: None,
            patient: false,
            fresh: true,
            lands: HashMap::new(),
            asked: Vec::new(),
            old: Land {
                far: Layer { y: k::RIDGE.0, phases: get("ridge")?.phases(4, false) },
                mid: Layer { y: k::HILL.0, phases: get("hill")?.phases(2, false) },
            },
            marks: Vec::new(),
            wanted: Vec::new(),
            scenes,
            jobs,
            done,
            lights: Lights::new(),
            shade: get("shade")?.crop(Rect::new(k::SHADE.0, 0, 840 - k::SHADE.0, 450)),
            bridge: get("bridge")?.phases(4, false),
            suburb: phased(new("suburb"), 4, true),
            rails: rails().phases(4, false),
            poles: phased(new("poles"), 2, false),
            marker: phased(new("marker"), 2, false),
            decks,
            signs: stops.iter().map(|s| sign(ty, sign_name(&s.name))).collect(),
            sign: None,
        })
    }

    /// Once per frame, before anything is drawn, also while the land cannot be seen: keeps the clock and what must be in memory.
    pub fn step(&mut self, tick: &Tick) {
        let now = tick.t * k::FPS - tick.n as f64;
        let moved = self.offset.is_none_or(|o| (now - o as f64).abs() > 0.75);
        if moved {
            self.offset = Some(now.round() as i64);
        }
        while let Ok(d) = self.done.try_recv() {
            self.take(d);
        }
        if !moved && tick.n % 30 != 0 {
            return;
        }
        let m = self.travel(tick.n, tick.t);
        let mut need = Vec::new();
        for strip in [&self.line.far, &self.line.mid] {
            // Coordinates of the layer at the left and the right edge of the window.
            let at = (strip.speed * m).floor() as i64;
            let (left, right) = (at - (k::W - k::SHADE.0) as i64 - 8, at + 8);
            need.extend(strip.seen(left, right + (strip.speed * AHEAD) as i64).map(|r| (r.key, r.from < right)));
        }
        self.lands.retain(|key, _| need.iter().any(|n| n.0 == *key));
        for (key, _) in &need {
            if !self.lands.contains_key(key) && !self.asked.contains(key) && self.jobs.send(Job::Land(key)).is_ok() {
                self.asked.push(key);
            }
        }
        // Before the first picture nobody is waiting yet.
        if self.patient || std::mem::take(&mut self.fresh) {
            while need.iter().any(|n| n.1 && !self.lands.contains_key(n.0)) && self.wait() {}
        }
        let (i, q) = self.line.ahead(m);
        if q.abs() < 60.0 && self.sign.as_ref().is_none_or(|s| s.0 != i) {
            self.sign = Some((i, self.signs[i].crop(Rect::new(0, 0, self.signs[i].w, self.signs[i].h)).phases(4, true)));
        }
    }

    /// Waits for the worker. False when nothing more comes.
    fn wait(&mut self) -> bool {
        match self.done.recv_timeout(Duration::from_secs(5)) {
            Ok(d) => {
                self.take(d);
                true
            }
            Err(_) => false,
        }
    }

    fn take(&mut self, d: Done) {
        match d {
            Done::Land(key, land) => {
                self.asked.retain(|a| *a != key);
                self.lands.insert(key, land.map_err(|e| eprintln!("journey: {e}; the old hills stay")).ok());
            }
            Done::Mark(key, mark) => {
                self.wanted.retain(|w| *w != key);
                self.marks.extend(mark);
                if self.marks.len() > 3 {
                    self.marks.remove(0);
                }
            }
        }
    }

    /// The frame of the show clock that frame `n`, shown at `t`, is.
    fn frame(&self, n: u64, t: f64) -> i64 {
        self.offset.map_or_else(|| (t * k::FPS).round() as i64, |o| n as i64 + o)
    }

    fn travel(&self, n: u64, t: f64) -> f64 {
        self.line.travel(self.line.seconds(self.frame(n, t)))
    }

    /// Pixels the train has come, rounded up. `n` and `t` name the same frame: the count of frames and the time of the show.
    /// Asked for earlier frames too. The viaduct has come half as far.
    pub fn travelled(&self, n: u64, t: f64) -> i64 {
        -(-self.quarters(n, t)).div_euclid(4)
    }

    /// Quarter pixels by which the train is further right than `travelled` says. 0 at full speed and at rest.
    pub fn part(&self, n: u64, t: f64) -> usize {
        (-self.quarters(n, t)).rem_euclid(4) as usize
    }

    fn quarters(&self, n: u64, t: f64) -> i64 {
        (self.travel(n, t) * k::TRAIN.1 * 4.0).round() as i64
    }

    /// Northern lights, behind the moon.
    pub fn sky(&mut self, f: &mut Frame, tick: &Tick) {
        let strength = self.line.ice(self.travel(tick.n, tick.t));
        if strength > 0.0 {
            let frame = self.frame(tick.n, tick.t) - self.line.zero;
            self.lights.draw(f, frame, strength);
        }
    }

    /// Everything between the sky and the train, down to `floor`. Sets the clip as it likes.
    pub fn behind(&mut self, f: &mut Frame, tick: &Tick, stops: &[Stop], floor: i32) {
        let m = self.travel(tick.n, tick.t);
        // Not where the title stands: there the shade is solid.
        let clip = Rect::new(k::SHADE.0, 0, k::W - k::SHADE.0, floor);
        self.layer(f, clip, &self.line.far, m, |l| &l.far);
        self.layer(f, clip, &self.line.mid, m, |l| &l.mid);
        self.rare(f, clip, MID * m);
        f.set_clip(clip);
        let q = self.line.ahead(m).1;
        if q > -HANDOVER && q < CITY && !self.suburb.is_empty() {
            let x = k::W as f64 - SUBURB * (CITY - q);
            let w = self.suburb[0].w;
            f.glide(&self.suburb, x, 300, 1.0);
            // As long as the whole way in, and a little more.
            f.set_clip(Rect { x1: clip.x1.min(x as i32 + w + 1400), ..clip });
            f.glide(&self.suburb, x + w as f64, 300, 1.0);
            f.set_clip(clip);
        }
        self.mark(f, tick, m, stops);
        f.set_clip(Rect::new(0, 0, k::W, floor));
        f.sprite(&self.shade, k::SHADE.0, 0);
    }

    /// One layer of land after `m` seconds of travel.
    fn layer(&self, f: &mut Frame, clip: Rect, strip: &Strip, m: f64, of: impl Fn(&Land) -> &Layer) {
        // Quarter pixels, so that all pieces of a layer move as one.
        let at = (strip.speed * m * 4.0).round() as i64;
        let x_of = |c: i64| (4 * (k::W as i64 + c) - at) as f64 / 4.0;
        let (left, right) = (at.div_euclid(4) - k::W as i64 + clip.x0 as i64 - 2, at.div_euclid(4) + 2);
        for r in strip.seen(left, right) {
            let l = of(self.lands.get(r.key).and_then(Option::as_ref).unwrap_or(&self.old));
            if l.phases.is_empty() {
                continue;
            }
            let tiles = |f: &mut Frame| {
                let first = (left.max(r.from) - r.origin).div_euclid(TILE);
                let mut c = r.origin + first * TILE;
                while c < right.min(r.until) {
                    f.glide(&l.phases, x_of(c), l.y, 1.0);
                    c += TILE;
                }
            };
            let edge = |c: i64| (x_of(c.clamp(left - 4, right + 4)).round() as i32).clamp(clip.x0, clip.x1);
            let (from, until) = (edge(r.from), edge(r.until));
            let (a, b) = (edge(r.from + EDGE), edge(r.until - EDGE));
            f.set_clip(Rect { x0: a, x1: b, ..clip });
            tiles(f);
            // The ends of a land slope down to the ground.
            for (x, d) in (from..a).map(|x| (x, x - from)).chain((b..until).map(|x| (x, until - 1 - x))) {
                let h = 212.0 * smooth((d as f64 + 0.5) / EDGE as f64);
                f.set_clip(Rect { x0: x, x1: x + 1, y0: GROUND - h as i32, ..clip });
                tiles(f);
            }
            if r.next > r.until {
                f.set_clip(clip);
                f.fill(Rect { x0: until, y0: GROUND, x1: edge(r.next), y1: GROUND_END }, SOIL);
            }
        }
        f.set_clip(clip);
    }

    /// Things beside the line that pass only now and then.
    fn rare(&self, f: &mut Frame, clip: Rect, at: f64) {
        let at = (at * 4.0).round() / 4.0;
        let (left, right) = (at.floor() as i64 - k::W as i64 + clip.x0 as i64, at.floor() as i64 + 2);
        for r in self.line.mid.seen(left, right) {
            for (offset, s) in [(0, &self.poles), (2770, &self.marker)] {
                // No wires across the Statue of Liberty.
                if s.is_empty() || offset == 0 && r.key == "east" {
                    continue;
                }
                let w = s[0].w as i64;
                let c = r.origin + offset + (left - w - r.origin - offset).div_euclid(RARE) * RARE + RARE;
                if c >= r.from && c + w <= r.until && c < right {
                    f.glide(s, k::W as f64 + c as f64 - at, 312, 1.0);
                }
            }
        }
    }

    /// The landmark of the stop ahead, or falling behind; on the practice trip the one of the land.
    fn mark(&mut self, f: &mut Frame, tick: &Tick, m: f64, stops: &[Stop]) {
        let tour = self.line.tour(m);
        // Which one, how long until it has its full size, how far it has slid away.
        let (i, q, gone) = match tour {
            Some((r, s)) => (TOUR_KEY + r, TOUR[r].2 - s, slid(TOUR[r].2 - s)),
            None => {
                let (i, q) = self.line.ahead(m);
                (i, q, LEAVE * (-q).max(0.0))
            }
        };
        let scene = tour.map_or_else(|| self.scenes[i].as_str(), |(r, _)| TOUR[r].1);
        let geo = |q: f64| if tour.is_some() { Geo::passing(q, !SMALL.contains(&scene)) } else { self.line.approach(i, q) };
        let now = geo(q.max(0.0));
        if now.x - gone >= k::W as f64 || now.x + now.w * PLACE_WIDE as f64 / PLACE_W as f64 - gone < k::SHADE.0 as f64 {
            return;
        }
        let sizes = if tour.is_some() { TOUR_SIZES } else { SIZES };
        let step = (q.max(0.0) * sizes - 1e-6).ceil() as i64;
        let mut wait = false;
        for s in [step, step - 1] {
            if s < 0 || self.marks.iter().any(|m| m.key == (i, s)) || self.wanted.contains(&(i, s)) {
                continue;
            }
            // Only what slides needs parts of a pixel.
            let job = Job::Mark { key: (i, s), scene: scene.to_string(), geo: geo(s as f64 / sizes), slides: s == 0 || gone > 0.0 };
            if self.jobs.send(job).is_ok() {
                self.wanted.push((i, s));
            }
            wait |= s == step;
        }
        let scene = scene.to_string();
        while wait && self.patient && self.wanted.contains(&(i, step)) && self.wait() {}
        // The right one, or until it is ready the one before; never one from before a camera was open.
        let near = |m: &&Mark| m.key.0 == i && (m.key.1 - step).abs() as f64 <= 2.0 * sizes;
        let Some(m) = self.marks.iter().filter(near).min_by_key(|m| (m.key.1 - step).abs()) else { return };
        let gone = (gone * 4.0).round() / 4.0;
        f.glide(&m.phases, m.x as f64 - gone, m.y, 1.0);
        // Its clock stands at five to twelve all the days before and after.
        let to_go = tour.map_or_else(|| stops[i].at - tick.t, |_| 1e6);
        hands(f, &scene, to_go, &m.geo, gone);
    }

    /// What stands between the train and us: the viaduct, more tracks before a station, the platform.
    pub fn front(&self, f: &mut Frame, tick: &Tick) {
        let m = self.travel(tick.n, tick.t);
        let speed = k::BRIDGE.1;
        f.strip(&self.bridge, (speed * m * 4.0).round() / 4.0, k::BRIDGE.0);
        let (i, q) = self.line.ahead(m);
        if q <= -HANDOVER || q >= CITY {
            return;
        }
        let area = f.clip;
        let x = (speed * q * 4.0).round() / 4.0;
        f.set_clip(area.and(Rect::new(0, 0, k::W, 498)));
        let w = self.rails[0].w;
        for z in 0..6 {
            f.glide(&self.rails, k::W as f64 - speed * CITY + x + (z * w) as f64, 448, 1.0);
        }
        f.set_clip(area);
        if let Some(d) = &self.decks[self.line.big[i] as usize] {
            let left = x + d.x as f64;
            f.glide(&d.floor, left, 449, 1.0);
            let mut c = 55;
            while c < d.floor[0].w {
                // They go out before they reach the title.
                let light = smooth((left + c as f64 - 737.0) / 13.0);
                f.glide(&d.lamp, left + (c - 18) as f64, 348, light);
                c += d.gap;
            }
        }
        // In the low window of a camera there is no room for a sign.
        if let Some((_, s)) = self.sign.as_ref().filter(|s| s.0 == i && area.y1 >= 499) {
            f.glide(s, x + 904.0 - ((s[0].w - 1) / 2) as f64, 450, 1.0);
        }
    }
}

/// The plaque with the name of a stop.
fn sign(ty: &mut Type, name: &str) -> Sprite {
    let mut size = 34.0;
    while size > 28.0 && ty.width(name, size) > 340.0 {
        size -= 1.0;
    }
    let w = (ty.width(name, size).ceil() as i32 + 44).max(208) / 2 * 2;
    let mut c = Frame::canvas(w, 49);
    c.round_rect(Rect::new(0, 0, w, 49), 9, k::NAVY);
    c.round_rect(Rect::new(3, 3, w - 6, 43), 6, k::CREAM);
    ty.draw_mid(&mut c, w as f32 / 2.0, 36, size, name, k::NAVY);
    c.bake()
}

/// Tracks that part and join, on the viaduct. Drawn at y 448.
fn rails() -> Sprite {
    let mut c = Frame::canvas(1584, 56);
    for y in [21.5, 34.5] {
        let p = [(0.0, y + 19.0), (540.0, y - 19.0), (1584.0, y + 19.0)];
        c.stroke(p[0], p[1], 3.0, RAIL, 1.0);
        c.stroke(p[1], p[2], 3.0, RAIL, 1.0);
    }
    c.bake()
}

/// The worker: decodes land and brings landmarks to size, one job after the other.
fn work(dir: &Path, places: &HashMap<String, (i32, Vec<Px>)>, inbox: Receiver<Job>, out: Sender<Done>) {
    while let Ok(job) = inbox.recv() {
        let done = match job {
            Job::Land(key) => {
                let land = std::panic::catch_unwind(|| land(dir, key)).unwrap_or_else(|_| Err(format!("land_{key}: damaged")));
                Done::Land(key, land)
            }
            Job::Mark { key, scene, geo, slides } => {
                let mark = std::panic::catch_unwind(|| {
                    let (w, px) = places.get(&scene)?;
                    let (s, x, y) = fit(px, *w, PLACE_H, &Geo { w: geo.w * *w as f64 / PLACE_W as f64, ..geo });
                    let phases = if slides { s.phases(4, true) } else { vec![s] };
                    Some(Mark { key, geo, x, y, phases })
                });
                Done::Mark(key, mark.unwrap_or(None))
            }
        };
        if out.send(done).is_err() {
            return;
        }
    }
}

fn land(dir: &Path, key: &str) -> Result<Land, String> {
    let layer = |n: &str, phases: usize| {
        let name = format!("land_{key}_{n}.png");
        let s = load_png(&dir.join(&name))?;
        if (s.w as i64, s.h) != (TILE, GROUND_END - LAND_Y) {
            return Err(format!("{name}: {} x {} is not the size of a land", s.w, s.h));
        }
        let top = s.px.iter().position(|p| *p != 0).map_or(0, |i| i as i32 / s.w);
        Ok(Layer { y: LAND_Y + top, phases: s.crop(Rect::new(0, top, s.w, s.h - top)).phases(phases, false) })
    };
    Ok(Land { far: layer("far", 4)?, mid: layer("mid", 2)? })
}

/// Which source samples make each output pixel along one axis, for a picture laid over `at .. at + size`. What lies outside
/// the source counts as empty, so edges are soft where they do not fall on a pixel.
fn spread(src: i32, at: f64, size: f64) -> (i32, Vec<(usize, Vec<f32>)>) {
    let step = src as f64 / size;
    let radius = step.max(1.0);
    let (a, b) = ((at + 1e-6).floor() as i32, (at + size - 1e-6).ceil() as i32);
    let list = (a..b).map(|p| {
        let c = (p as f64 + 0.5 - at) * step - 0.5;
        let near: Vec<(i32, f64)> = ((c - radius).ceil() as i32..=(c + radius).floor() as i32).map(|s| (s, 1.0 - (s as f64 - c).abs() / radius)).collect();
        let sum: f64 = near.iter().map(|n| n.1).sum();
        let first = near.iter().map(|n| n.0).find(|s| *s >= 0).unwrap_or(0).min(src - 1);
        (first as usize, near.iter().filter(|n| (0..src).contains(&n.0)).map(|n| (n.1 / sum) as f32).collect())
    });
    (a, list.collect())
}

/// The picture at an exact size and place. Returns it with its corner on the screen.
fn fit(px: &[Px], sw: i32, sh: i32, g: &Geo) -> (Sprite, i32, i32) {
    let ((x, ax), (y, ay)) = (spread(sw, g.x, g.w), spread(sh, g.y, g.h));
    let w = ax.len();
    let mut mid = vec![[0f32; 4]; w * sh as usize];
    for (row, dst) in px.chunks_exact(sw as usize).zip(mid.chunks_exact_mut(w)) {
        for ((a, ws), out) in ax.iter().zip(dst) {
            for (p, k) in row[*a..].iter().zip(ws) {
                for (c, v) in out.iter_mut().enumerate() {
                    *v += ((p >> (8 * c)) & 0xff) as f32 * k;
                }
            }
        }
    }
    let mut out = Vec::with_capacity(w * ay.len());
    let mut acc = vec![[0f32; 4]; w];
    for (a, ws) in &ay {
        acc.fill([0.0; 4]);
        for (j, k) in ws.iter().enumerate() {
            for (s, d) in mid[(a + j) * w..(a + j + 1) * w].iter().zip(&mut acc) {
                (0..4).for_each(|c| d[c] += s[c] * k);
            }
        }
        out.extend(acc.iter().map(|p| {
            let alpha = ((p[3] + 0.5) as u32).min(255);
            (0..3).fold(alpha << 24, |v, c| v | ((p[c] + 0.5) as u32).min(alpha) << (8 * c))
        }));
    }
    (Sprite::new(w as i32, ay.len() as i32, out), x, y)
}

/// Northern lights: two curtains that sway slowly, brightest near their lower hem. They move by less than a pixel while the
/// picture is renewed column by column, a few in every frame.
struct Lights {
    px: Vec<Px>,
    /// Light by height above the hem.
    shape: Vec<f32>,
    /// Frame up to which the picture is right.
    frame: i64,
}

impl Lights {
    const W: usize = (k::W - k::SHADE.0) as usize;
    const TOP: i32 = 52;
    const H: usize = 256;
    /// Frames in which the whole picture is renewed.
    const ROUND: i64 = 12;
    /// Hem, height, light, pace, difference.
    const CURTAINS: [(f64, f64, f64, f64, f64); 2] = [(206.0, 120.0, 0.26, -0.7, 2.6), (272.0, 156.0, 0.55, 1.0, 0.0)];

    fn new() -> Lights {
        let shape = |i: usize| {
            let u = i as f64 / 256.0;
            smooth(u / 0.22) * (1.0 - smooth((u - 0.16) / 0.84))
        };
        Lights { px: Vec::new(), shape: (0..256).map(shape).collect(), frame: 0 }
    }

    fn draw(&mut self, f: &mut Frame, frame: i64, strength: f64) {
        let step = Self::W / Self::ROUND as usize;
        if self.px.is_empty() || frame != self.frame + 1 && frame != self.frame {
            self.px = vec![0; Self::W * Self::H];
            self.columns(0, Self::W, frame);
        } else if frame != self.frame {
            let x = frame.rem_euclid(Self::ROUND) as usize * step;
            self.columns(x, x + step, frame);
        }
        self.frame = frame;
        let r = Rect::new(k::SHADE.0, Self::TOP, Self::W as i32, Self::H as i32).and(f.clip);
        for y in r.y0..r.y1 {
            let o = (y - Self::TOP) as usize * Self::W;
            let src = &self.px[o + (r.x0 - k::SHADE.0) as usize..o + (r.x1 - k::SHADE.0) as usize];
            crate::gfx::over_row(f.row(y, r.x0, r.x1), src, (strength * 256.0) as u32);
        }
    }

    fn columns(&mut self, from: usize, to: usize, frame: i64) {
        for x in from..to {
            (0..Self::H).for_each(|y| self.px[y * Self::W + x] = 0);
            for (base, tall, light, pace, d) in Self::CURTAINS {
                let (u, t) = (x as f64, frame as f64 / k::FPS * pace);
                let hem = base + 24.0 * (u * 0.0143 + t * 0.11 + d).sin() + 9.0 * (u * 0.037 - t * 0.17 + d * 2.0).sin();
                let rays = 0.72 + 0.16 * (u * 0.061 + t * 0.23 + d).sin() + 0.12 * (u * 0.149 - t * 0.31).sin();
                let glow = (light * rays * 255.0) as f32;
                let first = (hem - tall) as i32 - Self::TOP;
                for y in first.max(0)..((hem as i32) - Self::TOP).min(Self::H as i32) {
                    let up = (hem as f32 - (y + Self::TOP) as f32) / tall as f32;
                    let a = (self.shape[((up * 256.0) as usize).min(255)] * glow) as u32;
                    if a > 0 {
                        // Mint at the hem, violet above.
                        let p = &mut self.px[y as usize * Self::W + x];
                        *p = crate::gfx::over1(*p, premul(mix(rgb(0x62e1c8), rgb(0x7f6fd0), 1.5 * up - 0.35), a));
                    }
                }
            }
        }
    }
}

/// Middle and radius of the clock on a landmark.
fn clock_of(scene: &str) -> Option<(f32, f32, f32)> {
    match scene {
        "london" => Some((281.5, 137.0, 26.0)),
        "halifax" => Some((231.5, 147.0, 30.0)),
        _ => None,
    }
}

/// Minutes to twelve on a landmark's clock: five, until the last minute carries it to midnight.
fn minutes_to(to_go: f64) -> f32 {
    5.0 * smooth(to_go / 60.0)
}

fn hands(f: &mut Frame, scene: &str, to_go: f64, g: &Geo, gone: f64) {
    let Some((cx, cy, r)) = clock_of(scene) else { return };
    let s = (g.h / PLACE_H as f64) as f32;
    let (cx, cy) = ((g.x - gone) as f32 + (cx + 0.5) * s, g.y as f32 + (cy + 0.5) * s);
    let left = minutes_to(to_go);
    for (degrees, length, width) in [(left * 0.5, 0.46, 5.0), (left * 6.0, 0.74, 3.2)] {
        let (sin, cos) = degrees.to_radians().sin_cos();
        f.stroke((cx, cy), (cx - sin * length * r * s, cy - cos * length * r * s), (width * s).max(1.2), k::INK, 1.0);
    }
}

#[cfg(test)]
mod tests;
