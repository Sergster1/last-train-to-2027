//! The scenes of DESIGN3.md behind one door: who may use the window when, and the hooks scene.rs calls.
//!
//! Priority: midnight, group photo, a wish being read, a postcard.

use crate::consts as k;
use crate::data::{Flags, Now};
use crate::gfx::{Frame, Rect, Sprite};
use crate::lanterns::{self, Lanterns};
use crate::lost::{self, Lost};
use crate::mix::Mixer;
use crate::photocall::{self, Call, Print};
use crate::schedule::{moment, Stop};
use crate::text::Type;
use serde_json::{json, Value};
use std::path::{Path, PathBuf};

/// Seconds the doors need for one way.
pub const HALF: f64 = 0.55;

/// What the window shows underneath our scenes.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Ground {
    /// The landscape with the song beside it.
    Scenery,
    /// One camera, or the landscape in its layout.
    Camera,
    /// Several cameras.
    Wall,
}

/// What scene.rs tells us about a frame.
#[derive(Clone, Copy)]
pub struct Look {
    pub t: f64,
    pub ground: Ground,
    /// A postcard is on show.
    pub card: bool,
    /// The window's own doors.
    pub doors: f32,
}

/// The same with the midnights, for the scenes themselves.
pub struct View<'a> {
    pub t: f64,
    pub stops: &'a [Stop],
    pub ground: Ground,
}

/// Pictures of the landscape, borrowed from scene.rs.
pub struct Art<'a> {
    pub night: &'a Sprite,
}

/// How far the doors are closed around a change of picture at `swap`. Fully closed a frame before and after.
pub fn door(t: f64, swap: f64) -> f32 {
    1.0 - k::smooth(((t - swap).abs() - 0.035) / (HALF - 0.035))
}

/// The lower panel comes with the first door and goes when the last has opened, like the window's own.
pub fn panel(t: f64, from: f64, to: f64) -> f32 {
    let (a, b) = ((t - from + HALF) * k::FPS / 8.0, 1.0 - (t - to - HALF) * k::FPS / 9.0);
    a.min(b).clamp(0.0, 1.0) as f32
}

/// The last big stop whose midnight has come.
pub fn last_big(stops: &[Stop], t: f64) -> Option<usize> {
    stops.iter().rposition(|s| s.big && t >= s.at)
}

/// Whether nothing with a fixed time needs the window between two instants.
pub fn free(stops: &[Stop], from: f64, to: f64) -> bool {
    let clash = |a: f64, b: f64| from < b && to > a;
    !stops.iter().enumerate().any(|(i, s)| {
        clash(s.at - k::PRE_ROLL, s.at + s.hold()) || photocall::holds(stops, i) && clash(s.at + photocall::CALL, s.at + photocall::EXPECT)
    })
}

/// News for the scenes, from the reader thread or a script.
pub enum Input {
    Wishes(Vec<lanterns::Raw>),
    Backup(Option<lost::Backup>),
    Print(Print),
}

/// Watches our files in the run folder. Belongs to the reader thread.
pub struct Inbox {
    files: [(PathBuf, Option<(std::time::SystemTime, u64)>); 2],
}

impl Inbox {
    pub fn new(dir: &Path) -> Inbox {
        Inbox { files: ["wishes.jsonl", "backup.json"].map(|n| (dir.join(n), None)) }
    }

    pub fn poll(&mut self, out: &mut dyn FnMut(Input)) {
        for (i, (path, stamp)) in self.files.iter_mut().enumerate() {
            let now = std::fs::metadata(&*path).ok().map(|m| (m.modified().unwrap_or(std::time::UNIX_EPOCH), m.len()));
            if now == *stamp {
                continue;
            }
            let text = now.filter(|n| n.1 <= 16 << 20).and_then(|_| std::fs::read(&*path).ok()).map(|b| String::from_utf8_lossy(&b).into_owned());
            if text.is_none() && now.is_some() {
                continue; // cannot be read at this moment: look again
            }
            *stamp = now;
            match (i, text) {
                (0, Some(s)) => out(Input::Wishes(lanterns::parse_all(&s))),
                (0, None) => {} // gone for a moment is not taken back
                (_, s) => out(Input::Backup(s.and_then(|s| lost::parse(&s)))),
            }
        }
    }
}

/// Words of ours on the panel beside the picture.
#[derive(Clone, PartialEq, Default)]
struct Words {
    /// In the place of the DJ: text and whether it is a warning.
    slot: Option<(&'static str, bool)>,
}

/// Where the posts are in this frame.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Posts {
    Flying,
    /// Standing still behind closing or opening doors.
    Behind,
    Hidden,
}

pub struct Scenes {
    call: Call,
    wishes: Lanterns,
    lost: Lost,
    stops: Vec<Stop>,
    t: f64,
    ground: Ground,
    /// Seconds the show clock is ahead of the plain one in a rehearsal.
    offset: f64,
    store: Option<PathBuf>,
    /// Prints of an earlier run, waiting for the first frame.
    left: Vec<(Print, f64)>,
    dirty: bool,
    reserved: bool,
    words: Words,
    shown: Words,
    slot: Option<(&'static str, Sprite)>,
}

impl Scenes {
    pub fn new(ty: &mut Type, stops: &[Stop]) -> Scenes {
        Scenes {
            call: Call::default(),
            wishes: Lanterns::new(ty),
            lost: Lost::new(ty),
            stops: stops.to_vec(),
            t: 0.0,
            ground: Ground::Scenery,
            offset: 0.0,
            store: None,
            left: Vec::new(),
            dirty: false,
            reserved: false,
            words: Words::default(),
            shown: Words::default(),
            slot: None,
        }
    }

    /// Live only: remember in run/scenes.json what a restart must not repeat or lose. A rehearsal remembers nothing.
    pub fn open(&mut self, run: &Path, offset: f64) {
        self.offset = offset;
        if offset != 0.0 {
            return;
        }
        let path = run.join("scenes.json");
        let v: Value = std::fs::read(&path).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default();
        if let Some(s) = lanterns::State::parse(&v["wishes"]) {
            self.wishes.restore(s);
        }
        let now = crate::clock::unix();
        for p in v["prints"].as_array().into_iter().flatten().take(photocall::PRINTS) {
            let (Some(id), Some(file), Some(swap)) = (p["id"].as_i64(), p["file"].as_str(), p["swap"].as_f64()) else { continue };
            if (now - 900.0..now + 120.0).contains(&swap) && photo_name(file) {
                self.left.extend(photocall::read(&run.join(file), id, p).map(|p| (p, swap)));
            }
        }
        self.store = Some(path);
    }

    /// A new song from the station. Returns what to show.
    pub fn station(&mut self, n: Now) -> Now {
        self.lost.station(n)
    }

    pub fn set_flags(&mut self, f: Flags) {
        self.wishes.set_flags(f);
    }

    /// Returns a song when the one on show changes.
    pub fn event(&mut self, i: Input, t: f64, ty: &mut Type) -> Option<Now> {
        match i {
            Input::Wishes(list) => {
                self.wishes.set(list, t, self.offset, ty);
                self.dirty = true;
                None
            }
            Input::Backup(b) => Some(self.lost.set(b)),
            Input::Print(p) => {
                let _ = self.call.offer(p, t, &self.stops);
                None
            }
        }
    }

    /// Whether this photo is one of the large prints and not a postcard.
    pub fn has_print(&self, id: i64) -> bool {
        self.call.has(id)
    }

    /// One frame, before anything is drawn.
    pub fn step(&mut self, l: Look, ty: &mut Type, art: &Art, mixer: &mut Mixer) {
        (self.t, self.ground) = (l.t, l.ground);
        let v = &View { t: l.t, stops: &self.stops, ground: l.ground };
        for (p, swap) in std::mem::take(&mut self.left) {
            self.call.restore(p, swap, v.stops, ty, art);
        }
        let still = !l.card && l.doors == 0.0;
        self.dirty |= self.call.step(v, still && !self.wishes.reading(), ty, art, mixer);
        let ours = self.call.calling() || self.call.printing(v.t);
        let m = moment(v.stops, v.t);
        let midnight = matches!(m.phase, crate::schedule::Phase::Final60 | crate::schedule::Phase::Arrival);
        let hide = midnight || ours || l.card;
        self.dirty |= self.wishes.step(v, still && !ours && !self.call.waits(), hide, self.lost.on(), ty);
        self.lost.step(hide || self.wishes.reading() || v.ground != Ground::Scenery);
        self.words.slot = if self.lost.on() {
            Some((lost::FULL, true))
        } else {
            self.wishes.hint_in_panel(v.ground, hide).then_some((lanterns::HINT, false))
        };
        self.reserved = ours || self.call.waits() || self.wishes.reading() || self.wishes.waiting() > 0 || !free(v.stops, v.t, v.t + 11.5);
        if std::mem::take(&mut self.dirty) {
            self.save();
        }
    }

    fn save(&self) {
        let Some(path) = &self.store else { return };
        let prints: Vec<Value> = self.call.shown.iter().map(|s| json!({"id": s.id, "file": s.file, "caption": s.party, "swap": s.swap})).collect();
        let text = json!({"wishes": self.wishes.state(), "prints": prints}).to_string();
        let tmp = path.with_extension("tmp");
        if let Err(e) = std::fs::write(&tmp, text).and_then(|_| std::fs::rename(&tmp, path)) {
            eprintln!("{}: {e}", path.display());
        }
    }

    /// One of ours has the whole window, or its doors are moving: the window must not change underneath.
    pub fn holds_window(&self) -> bool {
        self.call.freezing() || self.call.printing(self.t)
    }

    pub fn doors(&self) -> f32 {
        self.call.doors(self.t)
    }

    /// 0 the wide board, 1 the panel beside a picture.
    pub fn panel(&self) -> f32 {
        self.call.shown.iter().map(|s| panel(self.t, s.swap, s.swap + photocall::TURN)).fold(0.0, f32::max)
    }

    pub fn posts(&self) -> Posts {
        if self.call.freezing() || self.call.full(self.t) {
            Posts::Hidden
        } else if self.call.printing(self.t) {
            Posts::Behind
        } else {
            Posts::Flying
        }
    }

    /// Room for a postcard, for as long as one takes.
    pub fn card_may(&self) -> bool {
        !self.reserved
    }

    /// Draws a scene that fills the window. False: the window is not ours.
    pub fn draw_full(&mut self, f: &mut Frame) -> bool {
        self.call.draw_full(f, self.t);
        self.call.full(self.t)
    }

    /// Draws the picture held by the shutter. False: draw the window as usual.
    pub fn draw_held(&mut self, f: &mut Frame) -> bool {
        self.call.draw_held(f, self.ground != Ground::Scenery)
    }

    /// Captions step aside while the shutter holds the picture.
    pub fn captions(&self) -> bool {
        !self.call.freezing()
    }

    /// In front of the landscape or the camera, behind everything that happens at a midnight.
    pub fn draw_behind(&mut self, f: &mut Frame) {
        if self.call.freezing() {
            self.call.hold(f, self.ground != Ground::Scenery);
        } else {
            self.wishes.draw_behind(f, &View { t: self.t, stops: &self.stops, ground: self.ground });
        }
    }

    /// In front of all but the doors and the posts.
    pub fn draw_front(&mut self, f: &mut Frame, ty: &mut Type) {
        let v = &View { t: self.t, stops: &self.stops, ground: self.ground };
        self.wishes.draw_front(f, v, ty);
        if v.ground == Ground::Scenery {
            self.lost.draw(f);
        }
        if let Some((i, _)) = photocall::ritual(v.stops, v.t) {
            self.call.draw(f, v.ground != Ground::Scenery, &v.stops[i].name, ty);
        }
    }

    /// Our words on the panel have changed, so it must be drawn afresh.
    pub fn words_changed(&self) -> bool {
        self.words != self.shown
    }

    /// Our words on the panel, over what `Panel::compact` has just drawn.
    pub fn draw_words(&mut self, f: &mut Frame, ty: &mut Type, opacity: f32) {
        self.shown = self.words.clone();
        f.set_clip(Rect::new(0, k::SILL.1, k::W, k::H - k::SILL.1));
        if let Some((s, warning)) = self.words.slot {
            if self.slot.as_ref().is_none_or(|o| o.0 != s) {
                let mut c = Frame::canvas(500, 32);
                c.fill(c.clip, k::NAVY);
                let (line, px) = ty.line(s, (187, 503, 28.0, 490.0), 20.0);
                ty.draw(&mut c, 7.0, 25, px, &line, if warning { k::GOLD } else { k::MINT });
                self.slot = Some((s, c.bake()));
            }
            f.sprite_op(&self.slot.as_ref().unwrap().1, 180, 478, opacity);
        }
        f.unclip();
    }

    /// For status.json.
    pub fn status(&self) -> Value {
        let scene = if self.call.calling() {
            "photo call"
        } else if self.call.printing(self.t) {
            "print"
        } else if self.wishes.reading() {
            "wish"
        } else {
            "none"
        };
        json!({"scene": scene, "wishes": self.wishes.all.len(), "wishes_waiting": self.wishes.waiting(), "prints": self.call.shown.len(), "backup": self.lost.on()})
    }
}

/// Only what our own camera server writes.
pub fn photo_name(name: &str) -> bool {
    name.strip_prefix("photos/").is_some_and(|n| !n.starts_with('.') && n.ends_with(".png") && n.bytes().all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b)))
}

/// Inputs from a line of an offline script: "wishes":[{"board","no","text","time"}], "backup":{"on","title","artist"}.
pub fn script(v: &Value, all: &mut Vec<lanterns::Raw>, out: &mut dyn FnMut(Input)) {
    if let Some(a) = v["wishes"].as_array() {
        all.extend(a.iter().filter_map(lanterns::parse));
        out(Input::Wishes(all.clone()));
    }
    if v["backup"].is_object() {
        out(Input::Backup(lost::parse(&v["backup"].to_string())));
    }
}

/// Moments for --bench, twenty seconds each.
pub const BENCH: [(&str, &str); 6] = [
    ("photo call to shutter", "2027-01-01T00:03:07Z"),
    ("photo call with a camera", "2027-01-01T00:03:07Z"),
    ("print", "2027-01-01T00:03:50Z"),
    ("400 lanterns", "2026-12-31T22:36:00Z"),
    ("400 lanterns rising", "2026-12-31T15:00:01Z"),
    ("400 lanterns rising with a camera", "2026-12-31T15:00:01Z"),
];

/// What a bench scene needs.
pub fn demo(name: &str, at: f64) -> Vec<Input> {
    let wish = |i: i64, time: f64| lanterns::Raw {
        key: (i % 2 == 0, i),
        text: format!("wish {i}: may the friends we made here be the ones we grow old with"),
        time: Some(time),
    };
    if name.contains("lanterns") {
        let mut l: Vec<_> = (0..400).map(|i| wish(i, at - 2000.0)).collect();
        l.extend((400..403).map(|i| wish(i, at)));
        vec![Input::Wishes(l)]
    } else if name == "print" {
        vec![Input::Print(photocall::sample(1)), Input::Print(photocall::sample(2))]
    } else {
        Vec::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::data::{Cast, Event, Feed, Photo, Post};
    use crate::scene::{Scene, Tick};
    use crate::signals::Signals;
    use crate::window::{Sources, Window};

    struct Rig {
        s: Scene,
        f: Frame,
        m: Mixer,
        sig: Signals,
        n: u64,
    }

    fn tick(t: f64) -> Tick {
        Tick { t, real: t, n: ((t - 1_798_000_000.0) * 30.0).round() as u64, silent: false }
    }

    impl Rig {
        fn new() -> Rig {
            let assets = Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/../assets"));
            let mut s = Scene::new(assets).unwrap();
            s.journey.patient = true;
            let club = std::sync::Arc::new(vec![Sprite::new(8, 4, vec![k::MINT; 32])]);
            s.window = Window::new(Sources::Test(club));
            Rig { s, f: Frame::new(k::W, k::H), m: Mixer::new(), sig: Signals::new(), n: 0 }
        }
        fn tell(&mut self, e: Event, t: f64) {
            self.s.event(e, &Tick { n: self.n.max(tick(t).n), ..tick(t) });
        }
        fn wishes(&mut self, n: i64, t: f64, now: f64) {
            self.tell(Event::Scene(Input::Wishes((0..n).map(|i| lanterns::Raw { key: (true, i + 1), text: format!("wish {i}"), time: Some(t) }).collect())), now);
        }
        fn run(&mut self, from: f64, to: f64, mut look: impl FnMut(&mut Rig, f64)) {
            let first = (from * 30.0).round() as i64;
            for n in first..(to * 30.0).round() as i64 {
                let t = n as f64 / 30.0;
                self.s.window.step(true, false);
                self.n = tick(t).n.max(self.n + 1); // frames only ever count up
                self.s.draw(&mut self.f, &Tick { n: self.n, ..tick(t) }, &self.sig, &mut self.m);
                look(self, t);
            }
        }
    }

    fn at(i: usize) -> f64 {
        crate::schedule::tests::stops()[i].at
    }

    fn photo(id: i64) -> [Event; 2] {
        let px = vec![k::MINT; (crate::data::CARD_W * crate::data::CARD_H) as usize];
        [Event::Scene(Input::Print(photocall::sample(id))), Event::Photo(Photo { id, caption: format!("party {id}"), px })]
    }

    #[test]
    fn one_thing_at_a_time_after_london() {
        let london = at(23);
        let mut r = Rig::new();
        r.wishes(0, london, london + 100.0);
        r.tell(Event::Post(Post { id: 1, vrg: true, no: 77, text: "a post on its way".into(), repeat: false }), london + 203.0);
        let (mut reads, mut prints, mut cards, mut queued) = (0, 0, 0, 0);
        let mut told = 0;
        r.run(london + 140.0, london + 330.0, |r, t| {
            let a = t - london;
            // A postcard before the call, wishes and photos in the middle of things.
            for (n, when) in [(1, 141.0), (2, 160.0), (3, 226.0), (4, 230.0)] {
                if told < n && a >= when {
                    told = n;
                    match n {
                        1 => photo(90).into_iter().for_each(|e| r.tell(e, t)),
                        2 => r.wishes(3, t, t),
                        3 => photo(91).into_iter().chain(photo(92)).for_each(|e| r.tell(e, t)),
                        _ => r.tell(Event::Live(Cast { feeds: vec![Feed::new("obs")], focus: None }), t),
                    }
                }
            }
            let (c, w) = (&r.s.scenes.call, &r.s.scenes.wishes);
            let n = [c.calling(), c.printing(t), w.reading(), r.s.cards.showing()].iter().filter(|b| **b).count();
            assert!(n <= 1, "two at once at {a}");
            reads += w.reading() as i32;
            prints += c.printing(t) as i32;
            cards += r.s.cards.showing() as i32;
            queued = queued.max(r.s.posts.waiting());
            if c.printing(t) {
                assert!(r.s.window.view == crate::window::View::Scenery, "the window waits");
            }
        });
        assert!(prints > 30 * 25 && reads > 30 * 10, "{prints} {reads}");
        assert_eq!(r.s.window.view, crate::window::View::Live, "the camera came afterwards");
        assert!(r.s.cards.waiting() == 1 || cards > 0, "the first photo is a postcard");
        assert_eq!((r.s.scenes.panel(), r.s.scenes.doors(), r.s.scenes.posts()), (0.0, 0.0, Posts::Flying));
    }

    #[test]
    fn a_restart_lands_in_the_same_picture() {
        let paris = at(22);
        for (from, look) in [(150.0, 151.0), (150.1, 170.0), (194.9, 202.5), (3.0, 5.0), (6.0, 9.0), (3400.0, 3401.0)] {
            let mut pics = Vec::new();
            for early in [4.0, 0.2] {
                let mut r = Rig::new();
                r.wishes(40, paris - 700.0, paris + from);
                r.run(paris + look - early, paris + look, |_, _| {});
                pics.push(r.f.px.clone());
            }
            // Fireworks answer the music and are not repeated; compare where only our scenes and the landscape are.
            let differ = pics[0].iter().zip(&pics[1]).filter(|(a, b)| a != b).count();
            assert!(differ < if look < 100.0 { 90_000 } else { 200 }, "{differ} pixels at {look}");
        }
    }

    #[test]
    fn everything_at_once_never_fails() {
        // Many wishes, a camera that comes and goes, backup music, flags: through a midnight and the ritual, in big steps.
        let tokyo = at(8);
        let mut r = Rig::new();
        let mut n = 0;
        r.run(tokyo - 70.0, tokyo - 40.0, |r, t| {
            n += 1;
            if n % 40 == 0 {
                r.wishes(n / 2, t, t);
                r.tell(Event::Live(Cast { feeds: (0..n / 40 % 4).map(|i| Feed { caption: "🎆".repeat(40), ..Feed::new(&format!("cam/{i}")) }).collect(), focus: None }), t);
                let b = lost::parse(&format!("{{\"on\":{},\"title\":\"\u{200b}\"}}", n % 120 == 0));
                r.tell(Event::Scene(Input::Backup(b)), t);
                r.tell(Event::Flags(Flags { no_posts: n % 200 == 0, ..Default::default() }), t);
            }
        });
        // The clock may jump.
        for a in [0.0, 5.0, 200.0, 205.5, 150.0, -10.0, 1e5, 230.0] {
            r.run(tokyo + a, tokyo + a + 0.3, |_, _| {});
        }
    }

    #[test]
    fn the_backup_swaps_the_song_and_gives_it_back() {
        let t = at(21) + 600.0;
        let mut r = Rig::new();
        let song = Now { title: "Station song".into(), artist: "Station".into(), dj: "Claud".into(), start: t, end: t + 200.0, listeners: 5 };
        r.tell(Event::Now(song.clone()), t);
        let set = |r: &mut Rig, s: &str| r.tell(Event::Scene(Input::Backup(lost::parse(s))), t);
        set(&mut r, r#"{"on":true,"title":"Ours","artist":"Us"}"#);
        assert_eq!((r.s.now.title.as_str(), r.s.now.artist.as_str(), r.s.now.dj.as_str(), r.s.now.end), ("Ours", "Us", "", 0.0));
        // The station's own news waits.
        r.tell(Event::Now(Now { title: "Next".into(), ..song.clone() }), t);
        assert_eq!(r.s.now.title, "Ours");
        r.run(t, t + 1.0, |_, _| {});
        set(&mut r, r#"{"on":true}"#);
        assert_eq!((r.s.now.title.as_str(), r.s.now.artist.as_str()), ("Backup music", ""));
        set(&mut r, "{}");
        assert_eq!((r.s.now.title.as_str(), r.s.now.dj.as_str()), ("Next", "Claud"));
        for bad in ["", "[]", "null", "{\"on\":1}", "{\"on\":\"true\"}", "{\"on\":tr"] {
            assert!(lost::parse(bad).is_none());
        }
    }

    #[test]
    fn files_in_the_run_folder() {
        let d = std::env::temp_dir().join(format!("radio-screen-scenes-{}", std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        let mut i = Inbox::new(&d);
        let poll = |i: &mut Inbox| {
            let mut out = Vec::new();
            i.poll(&mut |x| {
                out.push(match x {
                    Input::Wishes(w) => w.len() as i32,
                    Input::Backup(b) => -1 - b.is_some() as i32,
                    _ => 99,
                })
            });
            out
        };
        assert!(poll(&mut i).is_empty());
        std::fs::write(d.join("wishes.jsonl"), "{\"id\":1,\"board\":\"a\",\"no\":1,\"text\":\"x\",\"time\":5}\n{\"id\"").unwrap();
        std::fs::write(d.join("backup.json"), "{\"on\":true,\"title\":\"x\"}").unwrap();
        assert_eq!(poll(&mut i), [1, -2]);
        assert!(poll(&mut i).is_empty());
        std::fs::remove_file(d.join("wishes.jsonl")).unwrap();
        std::fs::remove_file(d.join("backup.json")).unwrap();
        assert_eq!(poll(&mut i), [-1], "wishes stay, the backup ends");
        // The memory: written, read again, and harmless when damaged.
        let mut ty = crate::text::tests::font();
        let stops = crate::schedule::tests::stops();
        for text in ["", "{\"wishes\":{\"last\":7},\"prints\":[{\"id\":1,\"file\":\"../x.png\",\"swap\":1}]}", "\u{0}"] {
            std::fs::write(d.join("scenes.json"), text).unwrap();
            let mut s = Scenes::new(&mut ty, &stops);
            s.open(&d, 0.0);
            assert!(s.left.is_empty());
            s.save();
            assert!(serde_json::from_slice::<Value>(&std::fs::read(d.join("scenes.json")).unwrap()).unwrap()["wishes"].is_object());
        }
        assert!(photo_name("photos/ab_1.png") && !photo_name("photos/../x.png") && !photo_name("photos/.png") && !photo_name("/etc/x.png"));
        let _ = std::fs::remove_dir_all(&d);
    }
}
