//! OSC to and from VRChat on this PC, 20 times a second at most.
use crate::cameraman::{Cameraman, DEFAULT_ZOOM, ELSEWHERE, Kind, Mark, ORDINARY, Order, Pose, REEL_SIZE, SCALES, STRAYED, there, Style, back, distance, still, wrap};
use crate::clock::{SECOND, now};
use crate::osc::{Val, decode, encode};
use crate::shared::{ReadBack, Shared, State, Way, much};
use crate::{logln, procs};
use std::cell::Cell;
use std::net::UdpSocket;
use std::sync::Arc;

const TICK: i64 = SECOND / 20;

/// All we ever say to VRChat. `/dolly/Export` and `/usercamera/Capture` write files on the person's drive: those are never sent.
/// `/usercamera/Pose` switches VRChat to flying, and then their thumbsticks steer the camera (measured in the real game on Dec 29, in VR): so it is written once per shot,
/// and `/usercamera/Flying` false follows a tenth of a second later. That gave the sticks back within 0.04 to 0.2 s, and the camera stayed at its new place in the
/// world. In the same moment as the place it does nothing; 0.35 s later the sticks were gone for 0.6 s.
const ALLOWED: [&str; 12] = ["/usercamera/Lock", "/usercamera/LookAtMe", "/usercamera/Pose", "/usercamera/Zoom", "/usercamera/Mode", "/usercamera/Streaming", "/usercamera/SmoothMovement", "/usercamera/Exposure", "/usercamera/Flying", "/usercamera/FlySpeed", "/dolly/Import", "/dolly/Play"];

struct Io<'a> { s: &'a Shared, out: Option<UdpSocket>,
    /// When a place was last written, as long as flying was not switched off after it. And whether one was written at all since the last `tidy`.
    posed: Cell<i64>, ever: Cell<bool>,
    /// When to look whether that worked, and how often it was repeated.
    look: Cell<(i64, u32)> }
/// How long after a place flying is switched off.
const OFF: i64 = SECOND / 10;

impl Io<'_> {
    /// Only while VRChat itself holds the port, so nobody else gets our messages.
    fn send(&self, addr: &str, v: &[Val]) {
        // A locked camera hangs somewhere in the world and is hard to move: it is only ever unlocked.
        if addr == "/usercamera/Lock" && !matches!(v, [Val::B(false)]) { return; }
        if !ALLOWED.contains(&addr) || !self.s.args.osc_allowed() || !self.s.st().osc_on { return; }
        if let Some(o) = &self.out { let _ = o.send_to(&encode(addr, v), ("127.0.0.1", self.s.args.osc_out)); }
    }
    fn place(&self, p: &Pose) {
        if !self.s.settings().pose_fly { return; }
        self.send("/usercamera/Pose", &[p.pos[0], p.pos[1], p.pos[2], p.pitch, p.yaw, p.roll].map(Val::F));
        self.posed.set(now());
        self.ever.set(true);
    }
    /// Gives the person their thumbsticks.
    fn walk(&self, t: i64) {
        self.posed.set(0);
        self.s.st().flying = None; // only what VRChat says from now on counts
        self.send("/usercamera/Flying", &[Val::B(false)]);
        self.look.set((t + SECOND * 8 / 10, 0));
    }
    /// Every tick, whatever else happens, also after STOP: nobody may be left without their thumbsticks.
    fn owed(&self, t: i64, ask: impl Fn()) {
        if self.posed.get() != 0 && t - self.posed.get() >= OFF { self.walk(t); }
        let (at, n) = self.look.get();
        if at == 0 || t < at || self.posed.get() != 0 { return; }
        ask();
        if self.s.st().flying != Some(true) || n >= 5 { self.look.set((0, 0)); return; }
        logln!("VRChat still flies: switching it off again");
        self.walk(t);
        self.look.set((t + SECOND, n + 1));
    }
}

fn listen(s: &Shared, i: &UdpSocket, buf: &mut [u8]) {
    // Face tracking alone can send thousands of messages a second: look at the first bytes before anything else.
    for _ in 0..20_000 {
        match i.recv_from(buf) {
            Ok((n, a)) if a.ip().is_loopback() && MINE.iter().any(|p| buf[..n].starts_with(p)) => for (addr, v) in decode(&buf[..n]) { heard(s, &addr, &v); },
            Ok(_) => {}
            Err(_) => break,
        }
    }
}

fn heard(s: &Shared, addr: &str, v: &[Val]) {
    let f = v.first().and_then(Val::f);
    let mut st = s.st();
    match addr {
        "/usercamera/Pose" => {
            let f: Vec<f32> = v.iter().filter_map(Val::f).collect();
            // VRChat's status page shows only zeros until the camera has moved. That is no place: a flight around it would end in a wall somewhere.
            if f.len() != 6 || f.iter().any(|x| x.abs() > 1e5) || f[..3] == [0.0; 3] { return; }
            let p = Pose { pos: [f[0], f[1], f[2]], pitch: f[3], yaw: f[4], roll: f[5] };
            if st.pose != Some(p) { st.pose_at = now(); }
            if st.pose.is_none() { st.pose_first = Some(p); }
            st.pose = Some(p);
        }
        "/dolly/Play" => if let Some(Val::B(b)) = v.first() { st.dolly = Some((*b, now())); },
        "/usercamera/Zoom" => if let Some(z) = f.filter(|z| *z >= 1.0) { st.zoom = Some(z.clamp(20.0, 150.0)); },
        "/usercamera/Exposure" => if let Some(x) = f { st.exposure = Some(x.clamp(-10.0, 4.0)); st.exposure_at = now(); },
        "/usercamera/FlySpeed" => if let Some(x) = f { st.fly_speed = Some(x.clamp(0.1, 15.0)); },
        "/usercamera/SmoothMovement" => if let Some(Val::B(b)) = v.first() { st.smooth = Some(*b); },
        "/avatar/change" => st.avatar += 1,
        "/avatar/parameters/VelocityX" | "/avatar/parameters/VelocityZ" | "/avatar/parameters/AngularY" => if let Some(x) = f {
            let t = now();
            st.pace[match addr.as_bytes()[addr.len() - 1] { b'X' => 0, b'Z' => 1, _ => 2 }] = x;
            st.pace_at = t;
            if much(&st.pace) { st.busy_at = t; }
        },
        "/usercamera/Flying" => if let Some(Val::B(b)) = v.first() { st.flying = Some(*b); },
        "/usercamera/LookAtMe" => if let Some(Val::B(b)) = v.first() { st.look_at_me = Some(*b); },
        "/usercamera/Lock" => if let Some(Val::B(b)) = v.first() { if st.lock != Some(*b) { logln!("VRChat's camera: Lock is {b}"); } st.lock = Some(*b); },
        "/usercamera/Mode" => if let Some(m) = f { mode(&mut st, m as i32); if st.shut { drop(st); s.frames().clear(); } },
        _ => {}
    }
}

/// 0 is closed, 1 a photo camera, 2 the stream camera (docs.vrchat.com, 2025.3.3). Everything heard goes into the log: that VRChat says 0 when somebody closes it
/// was not yet seen in a real game.
fn mode(st: &mut State, m: i32) {
    if st.mode != Some(m) { logln!("VRChat's camera is in mode {m}{}", if m == 0 { ": closed" } else { "" }); }
    (st.mode, st.shut) = (Some(m), m == 0);
    if st.shut { st.pose = None; if st.dolly.is_some() { st.dolly = Some((false, now())); } } // the old place means nothing now, and a closed camera flies nowhere
}

/// One path, or a reel of many, on its way into VRChat and through its play. Import does nothing while a path plays, needs a moment to load,
/// and a stop sent while nothing plays swallows the next path: hence the steps.
/// From the end of one path to the beginning of the next VRChat shows the place where the person's own camera hangs, often somebody's feet (measured in the real game on Dec 31). So there are as few
/// breaks as possible, each as short as possible, and viewers keep the picture from before it: see `State::hold`.
struct Flight { json: String, secs: f64, step: Step, tries: u32, before: Option<Pose>,
    /// The path before this one may still be playing.
    busy: bool,
    /// Many shots. Ended by us a moment before its end, so that the break does not begin before we know.
    reel: bool,
    /// How often it was not loaded in time. Kept from one to the next.
    slow: usize,
    /// For the log: why this one begins, when the break began and where the camera was then.
    why: &'static str, gap: (i64, Option<Pose>) }
#[derive(Clone, Copy, PartialEq, Debug)]
enum Step { Clear { asked: i64 }, Load { at: i64 }, Play { at: i64, seen: bool, set: bool } }
#[derive(PartialEq, Debug)]
enum Went { On, Done, /** VRChat says that it is over, so many seconds after it began, and much too early. That is not always a person: see `ended`. */ Off(f64), Dead }
/// How long an import loads. VRChat takes in one point after the other over a few frames (measured in the real game on Dec 31, 21 points: not all after 0.1 s, all after 0.2 s; in a full world it takes longer).
/// Played too soon there is only a part of it, or VRChat says Play true, true again, and false 30 to 70 ms later. The later numbers: when that has happened.
const LOAD: [i64; 3] = [SECOND * 3 / 10, SECOND * 6 / 10, SECOND];
/// So long we look whether the camera flies on although VRChat says that the path is over.
const WAIT: i64 = SECOND * 16 / 100;
/// VRChat's word that a path is over, so soon after our Play, is never a person's doing.
const EARLY_WORD: f64 = 2.0;
/// Somebody or something stopped a reel in its middle: so long it waits. Viewers keep the last picture for 3 s, and the next import has to load in that time too.
const PAUSE: i64 = SECOND * 18 / 10;
/// Stopped again within this time, twice in a row: then it is the person's wish.
const AGAIN: f64 = 10.0;
/// So long before its end a reel makes place for the next.
const EARLY: f64 = 0.08;
/// Rounds are this short while no path plays.
const QUICK: i64 = SECOND / 100;
/// The picture of a new path is not older than this when viewers get it: the video runs 0.15 s behind, see engine.rs.
const SEEN: i64 = SECOND / 5;

impl Flight {
    fn new((json, secs): (String, f64)) -> Flight { Flight { json, secs, step: Step::Clear { asked: 0 }, tries: 0, before: None, busy: false, reel: false, slow: 0, why: "", gap: (0, None) } }
    fn after(mut self, old: &Flight, io: &Io, t: i64) -> Flight { (self.busy, self.slow) = (old.busy || old.running(io, t), old.slow); self }
    fn anew(&mut self) { (self.step, self.tries, self.gap) = (Step::Clear { asked: 0 }, 0, (0, None)); }

    fn because(mut self, why: &'static str) -> Flight { self.why = why; self }

    fn tick(&mut self, io: &Io, t: i64, exposure: f32) -> Went {
        // Filming blind we know that nothing is heard: that is no reason to try again.
        let (dolly, pose, back) = { let st = io.s.st(); (st.dolly, st.pose, st.read_back == ReadBack::Port && (st.sure || st.way != Way::Dolly)) };
        let playing = dolly.map_or(self.busy, |d| d.0);
        match self.step {
            Step::Clear { asked } => {
                if self.gap.0 == 0 { self.gap = (dolly.filter(|d| !d.0 && t - d.1 < SECOND).map_or(t, |d| d.1), pose); }
                if playing && asked == 0 { io.send("/dolly/Play", &[Val::B(false)]); self.step = Step::Clear { asked: t }; }
                else if !playing || t - asked > if dolly.is_some() { SECOND / 2 } else { SECOND / 10 } {
                    self.busy = false;
                    // No answer to our stop: nothing was playing. A second stop would swallow the next path.
                    if playing && dolly.is_some() { io.s.st().dolly = Some((false, t)); }
                    // VRChat would ignore it and play the old one again.
                    if self.json.len() > REEL_SIZE { logln!("an import of {} bytes is too long", self.json.len()); return Went::Dead; }
                    io.send("/dolly/Import", &[Val::S(self.json.clone())]);
                    self.step = Step::Load { at: t };
                }
            }
            Step::Load { at } => if t - at >= LOAD[(self.slow + self.tries as usize).min(LOAD.len() - 1)] {
                self.before = pose;
                io.send("/dolly/Play", &[Val::B(true)]);
                self.step = Step::Play { at: t, seen: false, set: false };
            },
            Step::Play { mut at, mut seen, mut set } => {
                // It says when it really began.
                if let Some((true, began)) = dolly.filter(|d| !seen && d.1 >= at) {
                    at = began;
                    if !self.why.is_empty() { logln!("no path for {} ms ({}): the camera was at {}, then at {}", (at - self.gap.0) * 1000 / SECOND, self.why, words(self.gap.1), words(self.before)); }
                }
                let run = (t - at) as f64 / SECOND as f64;
                // Playing puts the exposure back to VRChat's own.
                if !set && run > 0.15 { set = true; io.send("/usercamera/Exposure", &[Val::F(exposure)]); }
                let said = dolly.filter(|d| d.1 >= at).map(|d| d.0);
                if said == Some(true) || (said.is_none() && pose != self.before) { seen = true; }
                self.step = Step::Play { at, seen, set };
                if said == Some(false) && seen {
                    let (off, whole) = (dolly.map_or(t, |d| d.1), if self.reel { self.secs - 1.0 } else { self.secs * 0.75 });
                    let lasted = (off - at) as f64 / SECOND as f64;
                    // A moment to see whether the camera flies on all the same.
                    return if lasted >= whole { Went::Done } else if t - off < WAIT { Went::On } else { Went::Off(lasted) };
                }
                if run >= self.secs + if self.reel { -EARLY } else { 0.1 } { return Went::Done; }
                // It can be lost: nothing moved and nothing was said.
                if back && !seen && run > if self.tries < 2 { 0.8 } else { 1.2 } {
                    self.tries += 1;
                    if self.tries >= 3 { return Went::Dead; }
                    self.step = Step::Clear { asked: 0 };
                }
            }
        }
        Went::On
    }

    /// How long the picture has been on this path.
    fn since(&self, t: i64) -> Option<i64> { match self.step { Step::Play { at, .. } => Some(t - at), _ => None } }

    /// Whether a path plays now, as far as we can know: what VRChat said last, else what we started.
    fn running(&self, io: &Io, t: i64) -> bool {
        let begun = self.since(t);
        let ours = begun.is_some_and(|x| x < (self.secs * SECOND as f64) as i64);
        match io.s.st().dolly { Some((true, _)) => true, Some((false, at)) if begun.is_none_or(|x| at >= t - x) => false, _ => ours }
    }
    /// Stops the path, but says nothing when none is playing.
    fn stop(&self, io: &Io, t: i64) { if self.running(io, t) || self.busy { io.send("/dolly/Play", &[Val::B(false)]); } }
}

enum Job { /** Three standing cameras, 1, 3 and 1 metres before the player. */ Near, Far(Pose), Again(Pose, Pose),
    /** The paths do nothing. Waits until it is known where the camera hangs, and that it hangs still; since then, and so many tries to make VRChat say it. */ Wait(i64, u32),
    /** One more standing look: where is the player by now? */ Where,
    /** They did move it before: it does not answer now. Nothing is sent for a while. */ Rest(i64),
    /** Now: does the camera go where we write it? From here, 30 cm up, since then, so many times written. */ Probe(Pose, i64, u32),
    /** It cannot be flown at all. Does its zoom obey? Since then, so many times written. */ TryZoom(i64, u32), /** Then at least that, since then. */ Zoom(i64), Film, Home,
    /** STOP: the last short path, so that the camera is not left high up or far away. */ Last,
    /** The reel was stopped in its middle. Since then. */ Pause(i64) }

fn words(p: Option<Pose>) -> String { p.map_or("a place nobody told".into(), |p| format!("{:.1} {:.1} {:.1} looking {:.0} down", p.pos[0], p.pos[1], p.pos[2], wrap(p.pitch))) }

/// Seconds of one slow zoom in, or back out; how much closer; and how often it is written: VRChat can lose touch with itself when that is fast.
const BREATH: f64 = 16.0;
const CLOSER: f32 = 0.2;
/// The same within one shot of a camera that is put to its places.
const SLOWLY: f32 = 0.15;
/// So many seconds a cut waits for somebody who walks.
const PATIENCE: f64 = 6.0;
const ZOOM_EVERY: i64 = SECOND / 8;

/// The zoom `x` seconds into this, starting from the person's own.
fn breath(own: f32, x: f64) -> f32 { (own * (1.0 + CLOSER * (0.5 - 0.5 * (x * std::f64::consts::PI / BREATH).cos()) as f32)).clamp(20.0, 150.0) }

/// A shot without VRC+: the camera is put to its place once, turned to its target, and then zooms slowly.
#[derive(Default)]
struct Glide { at: i64, secs: f64, /** It is there. */ put: bool, /** This time from near to far. */ out: bool, zoom: f32, zoomed: i64, last: Option<Pose> }

/// How far along its path a shot is `x` seconds after it began. Without a glide: a good place in the middle. A short one shows a part from there, at the speed it was made for.
fn along(x: f64, secs: f64, glide: f64) -> f64 {
    let share = (glide / secs).min(1.0);
    let k = if glide <= 0.0 { 1.0 } else { (x / glide.min(secs)).clamp(0.0, 1.0) };
    (1.0 - share) * 0.4 + share * k * k * (3.0 - 2.0 * k)
}

impl Glide {
    /// `glide`: seconds of flight, normally none. `quiet`: write nothing now. `walks`: the next cut would take the thumbsticks for a moment while the person uses
    /// them. It waits for a pause, but not for ever.
    fn tick(&mut self, io: &Io, c: &Cameraman, t: i64, glide: f64, quiet: bool, walks: bool) -> Went {
        let x = (t - self.at) as f64 / SECOND as f64;
        if quiet { return Went::On; }
        if x >= self.secs { return if walks && x < self.secs + PATIENCE { Went::On } else { Went::Done }; }
        let Some((p, base)) = c.expected(along(x, self.secs, glide)) else { return Went::On };
        let new = !self.put;
        if new || x < glide { self.put = true; io.place(&p); self.last = Some(p); }
        // Slowly, and not before the camera surely hangs there.
        let k = ((x - glide - 1.0) / (self.secs - glide - 1.5).max(1.0)).clamp(0.0, 1.0);
        let k = (k * k * (3.0 - 2.0 * k)) as f32;
        let z = (base * (1.0 + SLOWLY * if self.out { 1.0 - k } else { k })).clamp(20.0, 150.0);
        if new || t - self.zoomed >= ZOOM_EVERY && (z - self.zoom).abs() > 0.02 { io.send("/usercamera/Zoom", &[Val::F(z)]); (self.zoom, self.zoomed) = (z, t); }
        Went::On
    }
}

struct Man { c: Cameraman, job: Job, fly: Flight, /** Instead of `fly`, without VRC+. */ glide: Option<Glide>, start: Option<Pose>, zoom0: f32, smooth: Option<bool>, speed: f32, avatar: u32, zoom: f32,
    /// The person pressed MARK: what is measured next becomes the middle of the crowd.
    marking: bool, tries: u32,
    /// Films blind because the camera's place was never heard.
    unseen: bool,
    /// The person's "Look-At-Me": it would turn the camera away from where we point it.
    look: Option<bool>,
    /// The camera was locked in the world before we began.
    lock: Option<bool>,
    /// Whether the camera was seen where it should be in this path; how often in a row it was not, and when that was last put right.
    aimed: bool, off: u32, off_at: i64, proven: bool,
    /// How often a reel was stopped in its middle, one soon after the other; whether the camera was at the first point of this one; and where and when it last moved.
    stops: u32, /** Imports that VRChat ignored. */ lost: u32, /** Short reels so far, only for a test in the real game. */ trials: u32, /** A path of ours was seen to move the camera: so there is VRC+, whatever goes wrong later. */ flew: bool, there: bool, moved: (Option<Pose>, i64) }

/// What the person's camera gets back when we are finished with it.
fn tidy(io: &Io, m: &Man) {
    if let Some(g) = &m.glide {
        if g.zoom != 0.0 { io.send("/usercamera/Zoom", &[Val::F(m.zoom0)]); }
        if m.smooth == Some(true) { io.send("/usercamera/SmoothMovement", &[Val::B(true)]); }
        if m.look == Some(true) { io.send("/usercamera/LookAtMe", &[Val::B(true)]); }
        // The very last word. If a place was written just now it has to wait a moment: see `owed`.
        if io.ever.replace(false) && io.posed.get() == 0 { io.walk(now()); }
        return;
    }
    let lock = io.s.st().lock;
    if m.lock != lock { logln!("Lock was {:?}, now {lock:?}", m.lock); }
    if m.lock == Some(false) && lock == Some(true) { io.send("/usercamera/Lock", &[Val::B(false)]); }
    io.send("/usercamera/Flying", &[Val::B(false)]);
    io.send("/usercamera/FlySpeed", &[Val::F(m.speed)]);
    if m.smooth == Some(true) { io.send("/usercamera/SmoothMovement", &[Val::B(true)]); }
}

/// Lets go of the camera within this very moment. Nothing is sent after it.
fn leave(io: &Io, m: &Man, t: i64) {
    let (pose, lock) = { let st = io.s.st(); (st.pose, st.lock) };
    logln!("letting go of the camera at {}, Lock {lock:?}", words(pose));
    if m.glide.is_none() { m.fly.stop(io, t); } tidy(io, m); }

/// STOP: one last short path that ends where the person's own camera hung before START, or 1 m before their eyes if that is not known or no longer near them. Then Play false and their settings.
/// Not for a camera that is closed, in a private place, or not flown by paths: then `leave`, and nothing after it.
fn last(io: &Io, m: &mut Man, t: i64) -> bool {
    { let st = io.s.st(); if m.glide.is_some() || !m.flew || st.shut || !st.osc_on || st.may() != Some(true) { return false; } }
    let home = m.start.filter(|a| m.c.world && (a.pos[0] - m.c.player().feet[0]).hypot(a.pos[2] - m.c.player().feet[2]) < 10.0);
    logln!("the last path: to {}", home.map_or("1 m before the player".into(), |h| words(Some(h))));
    let (json, _) = home.map_or_else(|| still(LOOK, 1.0, m.c.exposure), |h| there(&h, m.zoom0, m.c.exposure));
    m.fly = Flight::new((json, 0.5)).because("the last path").after(&m.fly, io, t);
    m.job = Job::Last;
    true
}

fn quit(s: &Shared, note: &str) {
    s.wish().style = Style::Off;
    let mut st = s.st();
    st.cam_active = false;
    st.shot_at = 0;
    st.blocked = 0;
    st.hold = 0;
    st.ordered.clear();
    (st.ask_flying, st.nowhere) = (false, false);
    st.cam_note = note.into();
}

pub fn run(s: Arc<Shared>) {
    let io = Io { s: &s, out: UdpSocket::bind("127.0.0.1:0").ok(), posed: Cell::new(0), ever: Cell::new(false), look: Cell::new((0, 0)) };
    let mut inp: Option<UdpSocket> = None;
    let me = std::process::id();
    let (mut next, mut look) = (now(), 0i64);
    let mut man: Option<Man> = None;
    let mut halted = s.wish().halt;
    let mut scale: Option<(f32, u32)> = None; // measured for this avatar
    let mut mark: Option<Mark> = None; // the middle of the crowd
    let mut mark_at = 0i64;
    let (mut coming, mut passed) = (0i64, i64::MIN / 2); // midnights
    let mut last_vr = None;
    let mut buf = vec![0u8; 65536];
    let web = crate::net::agent_ms(300);
    let mut query_port: Option<u16> = None;
    // Without VRC+: the middle, and where we left the camera. While it is still about there, the middle stays where it was: every shot is made from the middle, never
    // from the place of the shot before. Not exactly there, because the camera may travel along when the person walks (up to 3 m in 5 s, seen in the real game).
    let mut left: Option<(Mark, Pose)> = None;
    let (mut visit, mut asked_at, mut poll, mut seek, mut again) = (0u32, 0i64, 0i64, 0i64, 0i64);
    let mut gone = Steps::default();
    let mut quick = false;
    // The person's own brightness, while the camera is ours and after it.
    let mut mine: Option<(f32, i64)> = None;
    // Where the player was, and what was measured, when the camera was closed last: on a desktop that is all the time.
    let mut known: Option<Known> = None;
    let (mut slow, mut trials) = (0, 0);
    let mut held = 0i64;
    while !s.stopping() {
        // For the log: when viewers get a still picture, and until when.
        { let h = s.st().hold; if (h != 0) != (held != 0) { if h != 0 { logln!("viewers: still picture from now on"); held = now(); } else { logln!("viewers: live again after {} ms", (now() - held) * 1000 / SECOND); held = 0; } } }
        next += if quick { QUICK } else { TICK };
        if now() > next + SECOND { next = now(); }
        crate::clock::sleep_until(next);
        let t = now();
        let vr = s.vr_pid();
        io.owed(t, || if let Some(p) = query_port { query(&s, &web, p, "/usercamera/Flying"); });
        if vr != last_vr {
            last_vr = vr; query_port = None; seek = 0; scale = None; mark = None; left = None;
            let mut st = s.st();
            st.pose = None; st.zoom = None; st.dolly = None; mine = None; known = None; st.exposure = None; st.fly_speed = None; st.lock = None; st.smooth = None; st.marked = false; (st.way, st.sure, st.ask_flying) = (Way::Unknown, false, false); (st.mode, st.shut, st.look_at_me) = (None, false, None);
        }

        // Asking Windows and VRChat's page takes time: not in a break between two paths.
        if t >= look && !quick {
            look = t + SECOND;
            let on = vr.is_some_and(|p| procs::udp_owners(s.args.osc_out).contains(&p));
            // Take the read-back port only while nobody else wants it.
            let others = procs::udp_owners(s.args.osc_in).iter().any(|&p| p != me && Some(p) != vr);
            if others { if inp.take().is_some() { logln!("another program uses the OSC port, letting go of it"); } }
            else if inp.is_none() {
                inp = UdpSocket::bind(("127.0.0.1", s.args.osc_in)).ok();
                if let Some(i) = &inp { let _ = i.set_nonblocking(true); big_buffer(i); }
            }
            { let mut st = s.st(); st.osc_on = on; }
            // Second way to know the pose: VRChat's own OSCQuery page.
            let known = inp.is_some() && s.st().pose.is_some();
            let mut by_query = false;
            if let (Some(p), true, false) = (vr, on, known) {
                find(&s, &web, p, &mut query_port, &mut seek, t);
                if let Some(port) = query_port {
                    by_query = query(&s, &web, port, "/usercamera/Pose");
                    for a in ["/usercamera/Zoom", "/usercamera/Exposure", "/usercamera/LookAtMe"] { query(&s, &web, port, a); }
                }
            }
            // Is the camera out? Also when VRChat's own word for it goes to another program.
            if let (Some(p), true) = (vr, on) {
                find(&s, &web, p, &mut query_port, &mut seek, t);
                if let Some(port) = query_port { if !query(&s, &web, port, "/usercamera/Mode") { query_port = None; } else {
                    query(&s, &web, port, "/usercamera/Lock");
                    // Said only once, perhaps before we listened. We switch it off, so we have to know it first.
                    if man.is_none() && s.st().smooth.is_none() { query(&s, &web, port, "/usercamera/SmoothMovement"); }
                    // The same: if the camera's place came first, nobody would ask above, and it would stay off afterwards.
                    if man.is_none() && s.st().look_at_me.is_none() { query(&s, &web, port, "/usercamera/LookAtMe"); }
                } }
            }
            let mut st = s.st();
            st.read_back = if inp.is_some() { ReadBack::Port } else if by_query { ReadBack::Query } else { ReadBack::Taken };
        }

        if let Some(i) = &inp { listen(&s, i, &mut buf); }
        let at = s.st().midnight.as_ref().map_or(0, |m| m.1);
        if coming > 0 && coming <= t && t - coming < 60 * SECOND { passed = coming; }
        coming = at;
        // Also when it is far away: a reel has to be made around it.
        let to_midnight = if (coming <= t || coming - t >= 75 * SECOND) && t - passed < 75 * SECOND { Some((passed - t) as f64 / SECOND as f64 - 0.001) } else if coming > t { Some((coming - t) as f64 / SECOND as f64) } else { None };
        gone.on(&s.st(), t);

        let w = {
            let mut g = s.wish();
            let w = g.clone();
            g.mark = false;
            g.flies = None;
            w
        };
        // Stop at once: what ends the movement, the person's own settings, and nothing after it.
        if w.halt != halted {
            halted = w.halt;
            (mark_at, asked_at) = (0, 0);
            s.orders.lock().unwrap_or_else(|e| e.into_inner()).clear();
            if let Some(mut m) = man.take() { keep(&m, &mut left); if last(&io, &mut m, t) { man = Some(m); } else { leave(&io, &m, t); } quit(&s, ""); logln!("auto camera stopped"); }
            continue;
        }
        // A closed camera cannot be opened from here. So this is said until the person has taken it out: then it goes to Stream with Spout by itself.
        let (opening, out) = { let st = s.st(); (st.opening, !st.shut && t - st.pic_at < SECOND) };
        if opening != 0 {
            if s.wants() && (out || t - opening > 60 * SECOND) { s.st().opening = 0; }
            else if !out && t >= again {
                if t - opening < SECOND { logln!("asking for the stream camera"); }
                again = t + SECOND;
                io.send("/usercamera/Mode", &[Val::I(2)]);
                io.send("/usercamera/Streaming", &[Val::B(true)]);
            }
        }

        // `port`: VRChat tells us every movement. `eyes`: we can at least ask it.
        let (on, port, eyes, way, now_visit, live) = { let st = s.st(); (st.osc_on, st.read_back == ReadBack::Port, st.read_back != ReadBack::Taken && st.pose.is_some(), st.way, st.visit, !st.shut && t - st.pic_at < 3 * SECOND) };
        // Another world has other places. And a camera that the person closed is left alone; taken out again it hangs somewhere else.
        if s.st().shut { left = None; }
        if now_visit != visit {
            visit = now_visit;
            left = None;
            if man.as_ref().is_some_and(|m| m.glide.is_some()) { man = None; let mut st = s.st(); st.pose = None; st.cam_active = false; }
            // The reel is fixed in the world, and this is another one.
            else if let Some(m) = man.as_mut().filter(|m| m.c.world) { logln!("another instance: measuring anew"); m.c.world = false; m.tries = 0; let e = m.c.exposure; measure(&io, m, t, e); }
        }
        if let Some(m) = &man { (slow, trials) = (m.fly.slow, m.trials); if m.c.world && !matches!(m.job, Job::Last) { known = Some(Known { at: t, visit, mark: m.c.mark, player: m.c.player(), far: m.c.far, avatar: m.avatar, own: (m.zoom0, m.smooth, m.speed) }); } }
        if let Some(m) = man.take_if(|_| !live) { leave(&io, &m, t); keep(&m, &mut left); let mut st = s.st(); (st.cam_active, st.shot_at, st.hold, st.blocked, st.nowhere) = (false, 0, 0, 0, false); logln!("the camera is closed, the auto camera waits"); }
        let orders = std::mem::take(&mut *s.orders.lock().unwrap_or_else(|e| e.into_inner()));
        for o in orders {
            match o {
                Order::Glide(x) => s.wish().glide = Some(x),
                Order::Go => if s.st().by_host { s.film(); },
                Order::Stop => if let Some(mut m) = man.take() { keep(&m, &mut left); if last(&io, &mut m, t) { man = Some(m); } else { leave(&io, &m, t); } quit(&s, "The host stopped the camera."); s.st().by_host = true; logln!("auto camera stopped by the host"); },
                Order::Shot(..) if way == Way::Zoom => logln!("this camera cannot be flown"),
                Order::Shot(k, z) => if let Some(m) = &mut man { m.c.order(k, z); s.st().ordered = k.map_or(if z > 1.0 { "closer" } else { "wider" }, Kind::name).into(); },
            }
        }
        // The orders may have changed what is wished for.
        let w = { let g = s.wish(); crate::shared::Wishes { style: g.style, glide: g.glide, ..w } };
        // VRChat says 0 by itself whenever a path begins: that is not the person's own.
        if let Some(m) = man.as_mut() {
            let st = s.st();
            if let Some(x) = st.exposure.filter(|x| (*x != 0.0 || m.c.exposure == 0.0) && m.fly.since(t).is_some_and(|x| x > SECOND && st.exposure_at > t - x + SECOND)) { m.c.exposure = x; }
        }
        let exposure = match &man {
            Some(m) => { mine = Some((m.c.exposure, t)); m.c.exposure }
            // Changed since the camera was theirs again.
            None => { let st = s.st(); mine.filter(|(_, at)| st.exposure_at < at + SECOND).map(|m| m.0).or(st.exposure).unwrap_or(0.0) }
        };
        // MARK gives the person a few seconds to walk to the middle and turn to the stage.
        if w.mark && way != Way::Zoom { mark_at = if on && (port || way == Way::Pose) { t + 6 * SECOND } else { 0 }; if mark_at == 0 { s.st().cam_note = if on { "Another program uses VRChat's OSC port: the middle is where you stand.".into() } else { "This needs VRChat's OSC.".into() }; } }
        let mut mark_now = false;
        if mark_at != 0 {
            if t >= mark_at { mark_at = 0; mark_now = true; s.st().cam_note = "Stand still, one moment...".into(); }
            else { s.st().cam_note = format!("{}: {}", if way == Way::Pose { "Put the camera in the middle, facing the stage" } else { "Stand in the middle and face the stage" }, (mark_at - t) / SECOND + 1); }
        }

        if man.is_none() {
            if w.style == Style::Off && !mark_now { continue; }
            if !on { s.st().cam_note = "Flying needs OSC in VRChat.".into(); continue; }
            if !live || !s.sends() { s.st().cam_note = if live { String::new() } else { "Waiting for your camera.".into() }; continue; }
            if way == Way::Pose { let mut st = s.st(); st.nowhere = st.pose.is_none(); if st.nowhere { st.cam_note = NOWHERE.into(); continue; } }
            let (pose, zoom, smooth, speed, avatar) = { let st = s.st(); (st.pose, st.zoom, st.smooth, st.fly_speed, st.avatar) };
            let mut c = Cameraman::new(w.style, scale.filter(|x| x.1 == avatar).map_or(1.0, |x| x.0), exposure);
            c.most = s.settings().reel_size;
            c.trial = crate::config::trial().filter(|_| trials < 2);
            // Standing cameras two metres apart show where the player is, how VRChat stretches paths for this avatar, and that the camera obeys at all.
            let empty = || Flight::new((String::new(), 0.0));
            let same = known.filter(|k| way == Way::Dolly && port && !mark_now && k.visit == visit && k.avatar == avatar && t - k.at < 5 * 60 * SECOND);
            let (job, fly) = match (way, pose) {
                // Closed for a moment only: no measuring again. One look if the player has walked meanwhile.
                _ if same.is_some() => {
                    let k = same.expect("known");
                    c.set_mark(k.mark);
                    c.stands(k.player);
                    (c.far, c.world) = (k.far, true);
                    if gone.far() < 6.0 { (Job::Film, empty()) } else { (Job::Where, Flight::new(still(LOOK, 1.0, exposure)).because("where is the player?")) }
                }
                (Way::Zoom, _) => (Job::Zoom(t), empty()),
                (Way::Pose, Some(p)) => {
                    c.reach = ORDINARY;
                    c.set_mark(left.filter(|l| distance(&l.1, &p) < 5.0).map_or(Cameraman::under(&p), |l| l.0));
                    (Job::Film, empty())
                }
                _ if port || eyes => (Job::Near, Flight::new(still(LOOK, 1.0, exposure))),
                _ => { c.set_mark(Mark::default()); s.st().way = Way::Dolly; (Job::Film, empty()) }
            };
            asked_at = 0;
            logln!("auto camera {:?}: {}, start {}", w.style, if same.is_some() { "as before the camera was closed" } else if let Job::Near = job { "measuring" } else if way == Way::Pose { "without VRC+" } else { "no read-back, filming around where you stand" }, if pose.is_some() { "known" } else { "not known" });
            io.send("/usercamera/SmoothMovement", &[Val::B(false)]);
            let mut m = Man { c, job, fly, glide: matches!(way, Way::Pose | Way::Zoom).then(Glide::default), start: pose, zoom0: zoom.unwrap_or(DEFAULT_ZOOM), smooth, lock: s.st().lock, speed: speed.filter(|v| *v < 14.9).unwrap_or(3.0), avatar, zoom: DEFAULT_ZOOM, marking: mark_now, tries: 0, unseen: pose.is_none(), look: None, aimed: false, off: 0, off_at: 0, proven: false, stops: 0, lost: 0, trials: 0, flew: false, there: false, moved: (None, 0) };
            (m.flew, m.fly.slow, m.trials) = (same.is_some(), slow, trials);
            if let Some(k) = same { (m.zoom0, m.smooth, m.speed) = k.own; }
            if way == Way::Pose { look_away(&io, &mut m); }
            if let Job::Film = m.job { film(&s, &io, &mut m, t, to_midnight, "the first reel"); }
            man = Some(m);
            let mut st = s.st();
            st.cam_active = true;
            st.cam_note = if let Some(Man { job: Job::Near, .. }) = man { "One moment, getting ready to fly...".into() } else { String::new() };
        } else if let (Some(m), true) = (&mut man, mark_now) {
            if m.glide.is_none() { m.marking = true; m.tries = 0; measure(&io, m, t, exposure); }
            else if let Some(p) = s.st().pose { m.c.set_mark(Cameraman::under(&p)); }
            if m.glide.is_some() { logln!("the middle is where the camera is now"); film(&s, &io, m, t, to_midnight, "the first reel"); s.st().cam_note.clear(); }
        }
        let Some(m) = &mut man else { continue };
        if !on {
            man = None;
            let style = s.wish().style;
            quit(&s, "");
            s.wish().style = style; // goes on when OSC is back
            logln!("auto camera: OSC is gone");
            continue;
        }

        // Switched off: back to where the person had put the camera, if that is near.
        if w.style == Style::Off && !m.marking && !matches!(m.job, Job::Home | Job::Last) {
            let here = s.st().pose;
            match (m.start, here) {
                (Some(a), Some(b)) if m.glide.is_none() && way == Way::Dolly && distance(&a, &b) < 40.0 => {
                    m.fly = Flight::new(back(&b, &a, (m.zoom, m.zoom0), exposure)).because("back to where the person had put it").after(&m.fly, &io, t);
                    m.job = Job::Home;
                    { let mut st = s.st(); st.shot_at = 0; st.hold = 0; st.blocked = 0; }
                }
                _ if last(&io, m, t) => quit(&s, ""),
                _ => { leave(&io, m, t); keep(m, &mut left); man = None; quit(&s, ""); logln!("auto camera off, stays where it is"); continue; }
            }
        } else if w.style != Style::Off && (w.style != m.c.style || matches!(m.job, Job::Home | Job::Last)) {
            m.c.style = w.style;
            if let Job::Home | Job::Last = m.job { s.st().cam_active = true; film(&s, &io, m, t, to_midnight, "the first reel"); }
        }

        if let Some((p, at)) = s.plan.lock().unwrap_or_else(|e| e.into_inner()).take() { if w.ai != crate::ai::Who::Nobody && t - at < 25 * SECOND { m.c.suggest(p); } }
        if let Job::Film = m.job {
            // Told that this very path shows a wall: go elsewhere at once.
            let (cut, lift, wall, held) = { let mut st = s.st(); (std::mem::take(&mut st.cut), std::mem::take(&mut st.aim), std::mem::take(&mut st.wall), st.hold != 0) };
            if let Some(x) = m.since(t).filter(|_| cut) {
                m.c.blocked();
                // A reel goes on unless viewers have not seen this shot yet, or there is really just a wall for a while. The next reel does without it.
                // Around midnight only while viewers still have the old picture.
                if m.glide.is_some() || held || wall && far_from_midnight(to_midnight) && m.c.left(x as f64 / SECOND as f64) > 3.0 { film(&s, &io, m, t, to_midnight, "the view is blocked"); }
            }
            m.c.lift = (m.c.lift + lift).clamp(-1.5, 1.5);
            // The last minute belongs to the view from behind.
            // A reel brings it by itself, 60 to 75 s before, if midnight was known when it was made.
            let last = 8.0..if m.glide.is_some() { 74.5 } else { 58.0 };
            if to_midnight.is_some_and(|x| last.contains(&x)) && m.kind() != Some(Kind::Back) && m.c.back_is_open() && m.since(t).is_some() { logln!("midnight is near"); film(&s, &io, m, t, to_midnight, "midnight"); }
            if m.glide.is_some() { m.aimed = true; }
            else {
                if port && m.c.world { aim(&s, &io, m, t, to_midnight); }
                else if m.fly.since(t).is_some_and(|x| x > SECOND / 5) { m.aimed = true; }
                // Wherever it is: viewers do not wait longer than this.
                if m.fly.since(t).is_some_and(|x| x > SECOND * 8 / 10) { m.aimed = true; }
                roll(&s, &io, m, t, to_midnight, port, &gone);
            }
        }

        // When VRChat does not tell us by itself, ask it five times a second.
        if !port && matches!(m.job, Job::Near | Job::Far(_) | Job::Again(..) | Job::Where | Job::Probe(..) | Job::TryZoom(..)) && t >= poll {
            poll = t + SECOND / 5;
            if let Some(p) = query_port { query(&s, &web, p, if let Job::TryZoom(..) = m.job { "/usercamera/Zoom" } else { "/usercamera/Pose" }); }
        }
        if let Job::TryZoom(at, n) = &mut m.job {
            if t < *at { continue; } // the last try of a path has surely ended by then
            let (have, own) = (s.st().zoom, m.zoom0);
            let test = if own < 100.0 { own * 1.08 } else { own * 0.92 };
            if *n < 3 { *n += 1; io.send("/usercamera/Zoom", &[Val::F(test)]); continue; }
            let went = have.is_some_and(|z| (z - test).abs() < 0.5);
            if !went && t - *at < SECOND * 9 / 10 { continue; }
            if !went { logln!("its zoom does not obey either"); tidy(&io, m); man = None; stuck(&s); continue; }
            io.send("/usercamera/Zoom", &[Val::F(own)]);
            logln!("only its zoom obeys: slow zoom");
            { let mut st = s.st(); (st.way, st.sure) = (Way::Zoom, true); st.cam_note.clear(); st.ask_flying = false; (st.shot_at, st.hold) = (0, 0); }
            m.job = Job::Zoom(t);
            continue;
        }
        if let Job::Zoom(at) = m.job {
            if t >= poll && s.sends() && mark_at == 0 {
                poll = t + ZOOM_EVERY;
                let z = breath(m.zoom0, (t - at) as f64 / SECOND as f64);
                if let Some(g) = &mut m.glide { if (z - g.zoom).abs() > 0.02 { io.send("/usercamera/Zoom", &[Val::F(z)]); g.zoom = z; } }
            }
            continue;
        }
        if let Job::Rest(since) = m.job {
            if t - since > 10 * SECOND { logln!("trying the camera again"); m.tries = 0; measure(&io, m, t, exposure); }
            continue;
        }
        if let Job::Pause(since) = m.job {
            { let mut st = s.st(); if st.hold == 0 { st.hold = since; } st.cut = false; }
            if t - since > PAUSE { film(&s, &io, m, t, to_midnight, "it was stopped in the middle"); }
            continue;
        }
        if let Job::Wait(since, n) = &mut m.job {
            let (pose, first, still) = { let st = s.st(); (st.pose, st.pose_first, t - st.pose_at > SECOND) };
            if t - *since < SECOND * 8 / 10 { continue; } // the last try of a path has surely ended by then
            match pose {
                // VRChat says nothing about a camera that hangs still. Told to put it somewhere, it says at once where it really is (worked in the real game).
                None if port && *n < 3 => { if t - *since > SECOND * (8 + 3 * *n as i64) / 10 { *n += 1; io.place(&SOMEWHERE); } }
                None => { let mut st = s.st(); st.nowhere = true; st.cam_note = NOWHERE.into(); }
                // The first word after that. If it is only the place we made up, the real one is lost: a hand has to show it.
                Some(p) if *n > 0 && !s.st().nowhere => {
                    let p = first.unwrap_or(p);
                    if distance(&p, &SOMEWHERE) < 1.0 { logln!("only our own place came back"); *n = 3; let mut st = s.st(); st.pose = None; st.nowhere = true; continue; }
                    logln!("VRChat says where the camera is");
                    m.start = Some(p);
                    m.job = Job::Probe(p, t, 0);
                }
                // Nobody has it in their hand; or they do not let go of it.
                Some(p) => if still || t - *since > 60 * SECOND { s.st().nowhere = false; m.start = Some(p); m.job = Job::Probe(p, t, 0); }
            }
            continue;
        }
        if let Job::Probe(from, at, n) = &mut m.job {
            let x = t - *at;
            if *n == 0 { *n = 1; io.place(&Pose { pos: [from.pos[0], from.pos[1] + PROBE, from.pos[2]], ..*from }); continue; }
            let went = { let st = s.st(); st.pose_at > *at && st.pose.is_some_and(|p| (p.pos[1] - from.pos[1] - PROBE).abs() < PROBE / 2.0) };
            if !went && x < SECOND { continue; }
            let from = *from;
            if went {
                logln!("the camera goes where it is written: filming without VRC+");
                { let mut st = s.st(); (st.way, st.sure) = (Way::Pose, true); st.cam_note.clear(); }
                by_pose(&s, &io, m, from, t, to_midnight);
            } else if port {
                logln!("the camera does not go where it is written either");
                try_zoom(&s, m, t);
            } else {
                // VRChat's page may be slow to tell. The person can see it.
                logln!("nothing seen to move, but we only see VRChat's page: filming around where you stand");
                blind(&s, &io, m, t, to_midnight);
            }
            continue;
        }
        // Filming blind, and now there is word from the camera after all: look again.
        if m.unseen && eyes && matches!(m.job, Job::Film) && !s.st().sure { m.unseen = false; m.tries = 0; s.st().way = Way::Unknown; logln!("word from the camera: measuring"); measure(&io, m, t, exposure); }
        // Nobody can tell whether it moves: ask, once it had time to.
        if matches!(m.job, Job::Film) && !s.st().sure {
            if asked_at == 0 { asked_at = t + 6 * SECOND; }
            if t >= asked_at && !s.st().ask_flying && w.flies.is_none() { s.st().ask_flying = true; }
            if let Some(yes) = w.flies {
                logln!("the person says it {}", if yes { "flies" } else { "stands still" });
                asked_at = 0;
                let pose = { let mut st = s.st(); st.ask_flying = false; st.sure = yes; st.pose };
                match pose {
                    _ if yes => {}
                    Some(p) if m.glide.is_none() && s.settings().pose_fly => { m.fly.stop(&io, t); s.st().way = Way::Pose; by_pose(&s, &io, m, m.start.unwrap_or(p), t, to_midnight); }
                    _ => { leave(&io, m, t); try_zoom(&s, m, t); continue; }
                }
            }
        }

        let went = match &mut m.glide {
            Some(g) => {
                let secs = w.glide.unwrap_or(s.settings().pose_glide);
                { let walks = s.st().walks(t); g.tick(&io, &m.c, t, secs, mark_at != 0 || !s.sends(), walks) }
            }
            None => m.fly.tick(&io, t, exposure),
        };
        // In a break viewers keep the picture from before it.
        quick = m.glide.is_none() && m.fly.since(t).is_none();
        // The path is over, much too early perhaps: from here on it may be the hung camera that VRChat shows.
        if m.glide.is_none() && !quick && matches!(m.job, Job::Film) { let mut st = s.st(); if let Some((false, at)) = st.dolly.filter(|d| m.fly.since(t).is_some_and(|x| d.1 > t - x)) { if st.hold == 0 { st.hold = at - TICK; } m.aimed = false; } }
        if quick && !matches!(m.job, Job::Last) { let mut st = s.st(); if st.hold == 0 { st.hold = t - TICK; } }
        if let Some(x) = m.since(t) {
            let mut st = s.st();
            match m.job {
                Job::Film => {
                    let from = t - x + if m.glide.is_none() { (m.c.begun() * SECOND as f64) as i64 } else { 0 };
                    if st.shot_at != from { st.shot_at = from; if st.hold == 0 && !m.proven { st.hold = from - TICK; } }
                    // Viewers keep the last good picture until this one is known to be right.
                    if st.hold != 0 && m.aimed && (m.proven || st.clear == st.shot_at) && (m.glide.is_some() || x > SEEN) { st.hold = 0; }
                }
                Job::Home => if x > SEEN { st.hold = 0; },
                Job::Last => {}
                _ => if st.hold == 0 { st.hold = t - x; }, // the measuring looks are nobody's business
            }
        }
        match went {
            Went::Done | Went::Off(_) | Went::Dead if matches!(m.job, Job::Last) => { leave(&io, m, t); man = None; }
            Went::On => {
                // The standing cameras only have to stand for a moment.
                let long = m.fly.since(t).is_some_and(|x| x > SECOND * 6 / 10);
                let p = s.st().pose;
                match m.job {
                    Job::Near | Job::Far(_) | Job::Again(..) if long && !m.flew && { let st = s.st(); st.dolly.is_some() && m.fly.since(t).is_some_and(|x| st.pose_at > t - x) } => m.flew = true,
                    Job::Near if long => { let Some(p) = p else { continue }; m.job = Job::Far(p); m.fly = Flight::new(still(LOOK, 3.0, exposure)).because("measuring").after(&m.fly, &io, t); }
                    Job::Far(a) if long => { let Some(p) = p else { continue }; m.job = Job::Again(a, p); m.fly = Flight::new(still(LOOK, 1.0, exposure)).because("measuring").after(&m.fly, &io, t); }
                    Job::Again(a, b) if long => {
                        let Some(c) = p else { continue };
                        let k = (a.pos[0] - b.pos[0]).hypot(a.pos[2] - b.pos[2]) / 2.0;
                        // Only counts if they stood still: the first and the last look must be from the same place.
                        if distance(&a, &c) > 0.06 || wrap(a.yaw - c.yaw).abs() > 4.0 {
                            // A reel does not need to know how paths are stretched, only about where the player stands.
                            m.tries += 1;
                            logln!("the player moved while measuring");
                            if m.marking && m.tries < 3 { s.st().cam_note = "Please stand still for three seconds.".into(); measure(&io, m, t, exposure); continue; }
                        } else {
                            logln!("paths are stretched by {k:.3}");
                            if !SCALES.contains(&k) && !m.flew { probe(&s, &io, m, t, to_midnight); continue; }
                            // One of the three looks was lost on its way.
                            if !SCALES.contains(&k) && m.tries < 3 { m.tries += 1; measure(&io, m, t, exposure); continue; }
                            if SCALES.contains(&k) { m.c.scale = k; scale = Some((k, m.avatar)); }
                        }
                        { let mut st = s.st(); (st.way, st.sure) = (Way::Dolly, true); }
                        // Without word of every movement we cannot follow the person: then the shots stand around wherever they are.
                        if !port { m.marking = false; m.c.set_mark(Mark::default()); s.st().cam_note.clear(); film(&s, &io, m, t, to_midnight, "the first reel"); continue; }
                        let here = m.c.anchor(&c, &Pose { pos: [0.0, LOOK, 1.0], yaw: 180.0, ..Default::default() });
                        let marked = std::mem::take(&mut m.marking);
                        if marked { mark = Some(here); }
                        m.c.set_mark(mark.unwrap_or(here));
                        let elsewhere = m.c.stands(here);
                        logln!("player at {:.1} {:.1} {:.1}, facing {:.0}{}", here.feet[0], here.feet[1], here.feet[2], here.yaw, if marked { ", marked" } else if mark.is_some() && !elsewhere { ", the mark still counts" } else { ", taken as the middle for now" });
                        if elsewhere { mark = None; }
                        m.c.far = if mark.is_some() { ELSEWHERE } else { STRAYED };
                        m.c.world = true;
                        gone = Steps { at: t, looked: t, ..gone.fresh() };
                        { let mut st = s.st(); st.marked = mark.is_some(); st.cam_note.clear(); }
                        if m.c.style == Style::Off || w.style == Style::Off { m.job = Job::Film; continue; } // only marked: the next round brings the camera home
                        film(&s, &io, m, t, to_midnight, "the first reel");
                    }
                    Job::Where if m.fly.since(t).is_some_and(|x| x > SECOND * 3 / 10) && { let st = s.st(); m.fly.since(t).is_some_and(|x| st.pose_at > t - x + SECOND / 10 || !port) } => {
                        let Some(p) = p else { continue };
                        let here = m.c.anchor(&p, &Pose { pos: [0.0, LOOK, 1.0], yaw: 180.0, ..Default::default() });
                        logln!("player at {:.1} {:.1} {:.1}, {:.1} m from the middle", here.feet[0], here.feet[1], here.feet[2], (here.feet[0] - m.c.mark.feet[0]).hypot(here.feet[2] - m.c.mark.feet[2]));
                        gone = gone.fresh();
                        gone.looked = t;
                        let away = m.c.stands(here);
                        if away { logln!("the player is somewhere else now, filming there"); mark = None; m.c.far = STRAYED; s.st().marked = false; }
                        film(&s, &io, m, t, to_midnight, if away { "the player is somewhere else" } else { "after looking where the player is" });
                    }
                    _ => {}
                }
            }
            Went::Done => match m.job {
                Job::Home => { leave(&io, m, t); man = None; quit(&s, ""); logln!("auto camera off, back at the start"); }
                Job::Film => {
                    if s.st().blocked == 0 { m.c.clear(); }
                    m.avatar = s.st().avatar;
                    // Now and then: is the player still about here?
                    if m.c.world && port && t - gone.looked > 60 * SECOND && far_from_midnight(to_midnight) { find_player(&io, m, t, exposure); } else { film(&s, &io, m, t, to_midnight, "the reel is over"); }
                }
                Job::Pause(_) => {}
                Job::Where => film(&s, &io, m, t, to_midnight, "the player was not found"),
                _ => probe(&s, &io, m, t, to_midnight),
            },
            Went::Off(x) if matches!(m.job, Job::Home) && x > EARLY_WORD => { leave(&io, m, t); man = None; quit(&s, ""); logln!("the way back was stopped"); }
            Went::Off(lasted) => if ended(&s, &io, m, t, to_midnight, port, lasted) {
                tidy(&io, m);
                man = None;
                quit(&s, "The camera's flight was stopped three times, so I let go. Press THE PROGRAM FILMS to go on.");
                logln!("auto camera let go: stopped again and again");
            },
            // Perhaps it was too much at once.
            Went::Dead if matches!(m.job, Job::Film) && m.glide.is_none() && m.c.place().1 > 1 => halved(&s, &io, m, t, to_midnight),
            Went::Dead => probe(&s, &io, m, t, to_midnight),
        }
    }
    // The program closes: end the path and leave the camera to the person.
    if let Some(mut m) = man {
        let end = now() + SECOND * 2;
        if matches!(m.job, Job::Last) || last(&io, &mut m, now()) {
            while now() < end {
                if let Some(i) = &inp { listen(&s, i, &mut buf); }
                if !matches!(m.fly.tick(&io, now(), m.c.exposure), Went::On) { break; }
                crate::clock::sleep_until(now() + QUICK);
            }
        }
        leave(&io, &m, now());
    }
    if io.posed.get() != 0 { crate::clock::sleep_until(io.posed.get() + OFF); io.walk(now()); }
}

/// Height of the measuring looks, in metres.
const LOOK: f32 = 1.7;
const NOWHERE: &str = "Your camera stands: I do not know yet where it is.";
/// Not all zeros: those mean nothing.
const SOMEWHERE: Pose = Pose { pos: [0.0, 1.5, 0.0], pitch: 0.0, yaw: 0.0, roll: 0.0 };
/// How far up the camera should go when we try whether it goes where it is written, in metres.
const PROBE: f32 = 0.3;
const MINE: [&[u8]; 7] = [b"/usercamera/", b"/dolly/Play\0", b"/avatar/change\0", b"/avatar/parameters/VelocityX\0", b"/avatar/parameters/VelocityZ\0", b"/avatar/parameters/AngularY\0", b"#bundle\0"];

/// Where the player has walked since we last saw where they stand, as their avatar tells its speed. About right, and only a reason to look.
#[derive(Default, Clone, Copy)]
struct Steps { at: i64, turned: f32, gone: [f32; 2], looked: i64 }

impl Steps {
    fn fresh(self) -> Steps { Steps { at: self.at, looked: self.looked, ..Default::default() } }
    fn on(&mut self, st: &State, t: i64) {
        let dt = (t - self.at).clamp(0, SECOND / 5) as f32 / SECOND as f32;
        self.at = t;
        if t - st.pace_at > SECOND { return; }
        self.turned += st.pace[2] * dt;
        let (s, c) = self.turned.to_radians().sin_cos();
        self.gone[0] += (st.pace[0] * c + st.pace[1] * s) * dt;
        self.gone[1] += (st.pace[1] * c - st.pace[0] * s) * dt;
    }
    fn far(&self) -> f32 { self.gone[0].hypot(self.gone[1]) }
}

/// What is kept while the camera is closed.
#[derive(Clone, Copy)]
struct Known { at: i64, visit: u32, mark: Mark, player: Mark, far: f32, avatar: u32, /** The person's own: zoom, smooth movement, speed. What VRChat says after a flight may be ours. */ own: (f32, Option<bool>, f32) }

/// Then a break does no harm.
fn far_from_midnight(x: Option<f64>) -> bool { x.is_none_or(|x| !(-75.0..90.0).contains(&x)) }

impl Man {
    fn kind(&self) -> Option<Kind> { self.c.kind() }
    /// How long the picture has been on this shot.
    fn since(&self, t: i64) -> Option<i64> { match &self.glide { Some(g) => Some(t - g.at), None => self.fly.since(t) } }
}

/// Remembers where a camera without VRC+ was left.
fn keep(m: &Man, left: &mut Option<(Mark, Pose)>) { if let Some(p) = m.glide.as_ref().and_then(|g| g.last) { *left = Some((m.c.mark, p)); } }

/// VRChat's camera paths were not seen to move the camera: that is so without VRC+. Next: writing its place ourselves, 30 cm up and back.
fn probe(s: &Shared, io: &Io, m: &mut Man, t: i64, to_midnight: Option<f64>) {
    // It flew before, so it can. Closed without a word, or another menu holds it: wait, and say nothing wrong about VRC+.
    if { let st = s.st(); st.sure && st.way == Way::Dolly } {
        logln!("the camera does not answer any more: is it closed?");
        { let mut st = s.st(); st.cam_note = "Your camera does not answer. Is it still out?".into(); st.shot_at = 0; st.hold = 0; }
        m.marking = false;
        m.job = Job::Rest(t);
        return;
    }
    let (told, known) = { let st = s.st(); (st.read_back == ReadBack::Port, st.pose.is_some()) };
    // Only VRChat's page, and it knows nothing: maybe the camera flies all the same.
    let fly = s.settings().pose_fly;
    if !told && !known { logln!("no word from the camera: filming around where you stand"); return blind(s, io, m, t, to_midnight); }
    if !fly { logln!("VRChat's camera paths do not move the camera (they need VRC+)"); return try_zoom(s, m, t + SECOND); }
    logln!("VRChat's camera paths do not move the camera (they need VRC+), trying without{}", if known { "" } else { ": but where is it?" });
    m.marking = false;
    m.job = Job::Wait(t, 0);
}

/// As with VRC+, and nobody knows whether it works: the person will be asked.
fn blind(s: &Shared, io: &Io, m: &mut Man, t: i64, to_midnight: Option<f64>) {
    m.unseen = { let mut st = s.st(); (st.way, st.sure) = (Way::Dolly, false); st.cam_note.clear(); st.pose.is_none() };
    m.marking = false;
    m.c.set_mark(Mark::default());
    m.c.world = false;
    film(s, io, m, t, to_midnight, "filming blind");
}

/// From now on we write the places ourselves, around where the person hung the camera.
fn by_pose(s: &Shared, io: &Io, m: &mut Man, from: Pose, t: i64, to_midnight: Option<f64>) {
    io.send("/usercamera/SmoothMovement", &[Val::B(false)]);
    look_away(io, m);
    m.glide = Some(Glide::default());
    m.c.reach = ORDINARY;
    m.c.set_mark(Cameraman::under(&from));
    film(s, io, m, t, to_midnight, "");
}

fn look_away(io: &Io, m: &mut Man) {
    if m.look.is_none() { m.look = io.s.st().look_at_me; }
    if m.look != Some(false) { io.send("/usercamera/LookAtMe", &[Val::B(false)]); }
}

/// Neither way flies it. Before giving up: does at least the zoom obey?
fn try_zoom(s: &Shared, m: &mut Man, t: i64) {
    // If shots were written already, what we hear is the zoom of the last one: the person's own is the one from before.
    let wrote = m.glide.as_ref().is_some_and(|g| g.zoom != 0.0);
    let own = if wrote { Some(m.zoom0) } else { s.st().zoom };
    if own.is_none() { logln!("its zoom is not known, taking VRChat's usual {DEFAULT_ZOOM}"); }
    m.zoom0 = own.unwrap_or(DEFAULT_ZOOM);
    // With `zoom` set the person's own comes back at the end, and no message about flying is sent.
    m.glide = Some(Glide { zoom: m.zoom0, ..Default::default() });
    m.marking = false;
    m.job = Job::TryZoom(t, 0);
}

fn stuck(s: &Shared) {
    quit(s, "");
    let mut st = s.st();
    (st.way, st.stuck_note) = (Way::Stuck, true);
    logln!("the camera cannot be moved: it stays where the person put it");
}

fn measure(io: &Io, m: &mut Man, t: i64, exposure: f32) {
    m.fly = Flight::new(still(LOOK, 1.0, exposure)).because("measuring").after(&m.fly, io, t);
    m.job = Job::Near;
    let mut st = io.s.st();
    st.shot_at = 0;
    st.cut = false;
}

/// One standing look: where is the player? Then a new reel, because the look ended the old one.
fn find_player(io: &Io, m: &mut Man, t: i64, exposure: f32) {
    m.fly = Flight::new(still(LOOK, 1.0, exposure)).because("where is the player?").after(&m.fly, io, t);
    m.job = Job::Where;
    let mut st = io.s.st();
    st.shot_at = 0;
    st.cut = false;
}

/// Follows the reel from shot to shot. A new one begins only for a good reason, and then between two shots.
fn roll(s: &Shared, io: &Io, m: &mut Man, t: i64, to_midnight: Option<f64>, port: bool, gone: &Steps) {
    let Some(x) = m.fly.since(t) else { return };
    // Walked away: when they stand again, or are really far.
    if m.c.world && port && t - gone.looked > 20 * SECOND && (gone.far() > 12.0 && !s.st().walks(t) || gone.far() > 30.0) && far_from_midnight(to_midnight) {
        logln!("the player has walked about {:.0} m", gone.far());
        return find_player(io, m, t, m.c.exposure);
    }
    let told = port && m.c.world;
    let seen = { let st = s.st(); st.pose.filter(|_| told && t - st.pose_at < SECOND * 15 / 100 && st.pose_at > t - x) };
    if let Some(p) = seen {
        if m.moved.0.is_none_or(|q| distance(&p, &q) > 0.005 || wrap(p.yaw - q.yaw).abs() > 0.03 || (p.pitch - q.pitch).abs() > 0.03) { m.moved = (Some(p), t); }
        if !m.there && x < SECOND {
            let d = m.c.expected(0.0).map_or(99.0, |(e, _)| distance(&p, &e));
            m.there = d < 2.5;
            if m.there { logln!("check: at the first point {} ms after Play, {d:.2} m from it", x * 1000 / SECOND); }
        }
    }
    let late = -m.c.left(x as f64 / SECOND as f64);
    // Play was confirmed, but is there really a whole reel? At its first point, then always moving, and each shot comes.
    if told && (!m.there && x > SECOND * 4 / 10 && far_from_midnight(to_midnight) || x > SECOND * 3 / 2 && t - m.moved.1.max(t - x) > SECOND) { return halved(s, io, m, t, to_midnight); }
    let mut cut = m.c.cuts(x as f64 / SECOND as f64, seen.as_ref(), told);
    // It still flies along the old shot: around midnight that has to be good enough, and the cut is waited for.
    if m.c.missed && !far_from_midnight(to_midnight) { m.c.missed = false; cut = false; }
    if cut { logln!("check: {} {:.0} ms after its time", if m.c.missed { "the next shot did not come," } else { "the next shot came" }, late * 1000.0); }
    if m.c.missed { return halved(s, io, m, t, to_midnight); }
    if !cut { return; }
    if s.st().blocked == 0 { m.c.clear(); }
    let calm = far_from_midnight(to_midnight);
    let why = if m.c.has_order() { "the host ordered a shot" } else if calm && m.c.next_is_spoilt() { "the next view was blocked before" } else if calm && x > 60 * SECOND && m.c.has_wish() { "the AI wants another shot" } else { "" };
    if !why.is_empty() { return film(s, io, m, t, to_midnight, why); }
    let i = m.c.place().0 + 1;
    begin(s, m, i);
    // The jump was seen: it is where it should be.
    m.aimed = seen.is_some() || !port || !m.c.world;
}

/// VRChat says that a path is over, `lasted` seconds after it began. Often that is no person: it says it twice, late, and when a reel was not loaded in time (all measured in the real game on Dec 31).
/// True: it is really somebody's wish.
fn ended(s: &Shared, io: &Io, m: &mut Man, t: i64, to_midnight: Option<f64>, port: bool, lasted: f64) -> bool {
    let film_it = matches!(m.job, Job::Film);
    if film_it && port && m.c.world {
        let mut st = s.st();
        let x = m.fly.since(t).unwrap_or(0) as f64 / SECOND as f64;
        let near = match (st.pose, m.c.expected(((x - m.c.begun()) / (m.c.left(0.0) - m.c.begun())).clamp(0.0, 1.0))) { (Some(p), Some((e, _))) => distance(&p, &e) < 1.5, _ => false };
        if near && t - st.pose_at < SECOND / 10 && st.dolly.is_some_and(|d| st.pose_at > d.1 + WAIT / 2) {
            logln!("VRChat says that the path is over after {lasted:.2} s, but the camera flies on");
            st.dolly = Some((true, t));
            return false;
        }
    }
    if lasted < EARLY_WORD {
        logln!("VRChat says that the path is over {:.0} ms after it began: it was not loaded in time", lasted * 1000.0);
        if film_it { halved(s, io, m, t, to_midnight); }
        else if m.fly.slow < LOAD.len() - 1 { m.fly.slow += 1; m.fly.anew(); }
        else { m.fly.tries += 1; if m.fly.tries > 3 { probe(s, io, m, t, to_midnight); } else { let n = m.fly.tries; m.fly.anew(); m.fly.tries = n; } }
        return false;
    }
    if !film_it { return true; }
    m.stops = if lasted < AGAIN { m.stops + 1 } else { 1 };
    logln!("the reel was stopped after {lasted:.1} s, {} in a row", m.stops);
    if m.stops >= 3 { return true; }
    m.fly = Flight::new((String::new(), 0.0)).after(&m.fly, io, t);
    m.job = Job::Pause(s.st().dolly.map_or(t, |d| d.1));
    s.st().shot_at = 0;
    false
}

/// Only a part of the reel was loaded, or nothing of it: more time for it, and if that does not help, fewer shots at once.
fn halved(s: &Shared, io: &Io, m: &mut Man, t: i64, to_midnight: Option<f64>) {
    logln!("check failed: {} at the first point, moved {} ms ago, camera at {}", if m.there { "was" } else { "never" }, (t - m.moved.1) * 1000 / SECOND, words(s.st().pose));
    // VRChat plays something else and says no word against it: that is the old reel. This one was lost on the way, or, the second time, too long. More time does not help then.
    let ignored = !m.there && s.st().dolly.is_some_and(|d| d.0);
    if ignored { m.lost += 1; }
    let half = if ignored { m.lost > 1 } else { m.fly.slow == LOAD.len() - 1 };
    if half { if m.c.place().1 > 1 { m.c.most = m.fly.json.len() / 2 + 100; } else { return probe(s, io, m, t, to_midnight); } } else if !ignored { m.fly.slow += 1; }
    logln!("only a part of the reel was loaded: {} characters, now at most {}, loading time {} ms", m.fly.json.len(), m.c.most, LOAD[m.fly.slow] * 1000 / SECOND);
    film(s, io, m, t, to_midnight, "only a part of the reel was loaded");
}

/// Shot `i` of the reel is on, or will be as soon as it plays.
fn begin(s: &Shared, m: &mut Man, i: usize) {
    let Some(p) = m.c.enter(i) else { return };
    let (i, n) = m.c.place();
    logln!("shot: {}, size {:.2}, {:.1} s, {} of {n}", p.kind.name(), p.size, p.secs, i + 1);
    (m.zoom, m.proven, m.aimed) = (p.zoom, p.proven, false);
    let mut st = s.st();
    st.ordered = if p.ordered { p.kind.name().into() } else { String::new() };
    st.moves = m.c.moves.iter().copied().collect();
    st.cut = false;
}

/// Compares where the camera is with where the reel has it. The player's walking does not move a path in the world, but in VR turning with the stick carried a running one along (measured). As long as the
/// crowd is well in the picture that is no reason for a break.
fn aim(s: &Shared, io: &Io, m: &mut Man, t: i64, to_midnight: Option<f64>) {
    let Some(x) = m.fly.since(t).filter(|x| *x > SECOND * 15 / 100) else { return };
    let (pose, at, over) = { let st = s.st(); (st.pose, st.pose_at, st.dolly.is_some_and(|d| !d.0)) };
    // A path that is over says nothing: then this is where the person's own camera hangs.
    let Some(p) = pose.filter(|_| !over && at > t - x + SECOND / 10 && t - at < SECOND * 15 / 100) else { return };
    let (run, secs) = (x as f64 / SECOND as f64, m.c.left(0.0) - m.c.begun());
    // Not in the moment of a cut: the old and the new shot are both right then.
    if m.c.left(run) < 0.4 || run - m.c.begun() < 0.1 { return; }
    let done = |late: f64| ((run - late - m.c.begun()) / secs).clamp(0.0, 1.0);
    let wrong = |late: f64| m.c.expected(done(late)).map_or(0.0, |(e, _)| (distance(&p, &e) / 1.5).max(wrap(p.yaw - e.yaw).abs() / 15.0));
    let least = [-0.1, 0.0, 0.1, 0.2, 0.3].into_iter().map(wrong).fold(f32::MAX, f32::min);
    if least < 1.0 { (m.aimed, m.off, m.off_at) = (true, 0, 0); return; }
    if m.off_at == 0 { m.off_at = t; }
    if t - m.off_at < SECOND * 6 / 10 { return; }
    let shows = m.c.shows(&p, done(0.0));
    if m.off == 0 { m.off = 1; logln!("the camera is {:.1} m from where the reel has it, {}", m.c.expected(done(0.0)).map_or(0.0, |(e, _)| distance(&p, &e)), if shows { "the crowd is still in the picture" } else { "the crowd is not in the picture" }); }
    if shows { m.aimed = true; return; }
    // Whatever keeps moving it: no storm of breaks.
    if x < 8 * SECOND || !far_from_midnight(to_midnight) { return; }
    (m.off, m.off_at) = (0, 0);
    film(s, io, m, t, to_midnight, "the player turned and carried the path along");
}

/// The next shot, and with VRC+ the next reel. `why`: for the log.
fn film(s: &Shared, io: &Io, m: &mut Man, t: i64, to_midnight: Option<f64>, why: &'static str) {
    // For whoever reads the log later: did VRChat hold the camera back, or did somebody move it?
    if let (Some(a), Some(b)) = (m.glide.as_ref().and_then(|g| g.last), s.st().pose) { let d = distance(&a, &b); if d > 0.5 { logln!("the camera is {d:.1} m from where it was written"); } }
    if m.glide.is_none() {
        let reel = m.c.reel(to_midnight);
        if m.c.trial.is_some() { m.trials += 1; if m.trials >= 2 { m.c.trial = None; } }
        logln!("a reel of {} shots, {} bytes, {:.0} s, Lock {:?}: {why}", m.c.place().1, reel.0.len(), reel.1, s.st().lock);
        m.fly = Flight { reel: true, ..Flight::new(reel).because(why).after(&m.fly, io, t) };
        m.job = Job::Film;
        (m.off, m.off_at) = (0, 0);
        (m.there, m.moved) = (false, (None, t));
        s.st().shot_at = 0;
        return begin(s, m, 0);
    }
    let p = m.c.next(to_midnight);
    logln!("shot: {}, size {:.2}, {:.1} s", p.kind.name(), p.size, p.secs);
    (m.zoom, m.proven, m.aimed) = (p.zoom, p.proven, false);
    if let Some(g) = &mut m.glide { (g.at, g.secs, g.put, g.out) = (t, p.secs, false, !g.out); }
    m.job = Job::Film;
    let mut st = s.st();
    st.ordered = if p.ordered { p.kind.name().into() } else { String::new() };
    st.moves = m.c.moves.iter().copied().collect();
    st.shot_at = 0;
    st.cut = false;
}

fn big_buffer(s: &UdpSocket) {
    use std::os::windows::io::AsRawSocket;
    use windows::Win32::Networking::WinSock::{SO_RCVBUF, SOCKET, SOL_SOCKET, setsockopt};
    unsafe { setsockopt(SOCKET(s.as_raw_socket() as usize), SOL_SOCKET, SO_RCVBUF, Some(&(2i32 << 20).to_ne_bytes())); }
}

/// The port of VRChat's status page, looked for at most every ten seconds.
fn find(s: &Shared, web: &ureq::Agent, vr: u32, port: &mut Option<u16>, seek: &mut i64, t: i64) {
    if port.is_some() || t < *seek { return; }
    *seek = t + 10 * SECOND;
    *port = procs::tcp_listeners(vr).into_iter().take(6).find(|p| query(s, web, *p, "/usercamera/Mode"));
}

/// Asks VRChat's status page. True: it knew.
fn query(s: &Shared, web: &ureq::Agent, port: u16, what: &str) -> bool {
    let Ok(mut r) = web.get(format!("http://127.0.0.1:{port}{what}")).call() else { return false };
    let Ok(t) = r.body_mut().with_config().limit(20_000).read_to_string() else { return false };
    let Ok(v) = serde_json::from_str::<serde_json::Value>(&t) else { return false };
    let vals = values(&v);
    // In the real game this page was wrong more than once: zeros for a camera that was open, "Stream" for a closed one that had only been told so. So it is not
    // believed at all while VRChat tells us itself; and otherwise its "closed" counts only after it has once said something else.
    if what == "/usercamera/Mode" && s.st().read_back == ReadBack::Port { return !vals.is_empty(); }
    if what == "/usercamera/Mode" && vals.first().and_then(Val::f) == Some(0.0) && s.st().mode.is_none_or(|m| m == 0) { return true; }
    heard(s, what, &vals);
    if what == "/usercamera/Pose" { vals.len() == 6 && s.st().pose.is_some() } else { !vals.is_empty() }
}

/// The numbers of a status page: `"VALUE":[45.0]`, and for the pose `"VALUE":[[x,y,z,pitch,yaw,roll]]`.
fn values(v: &serde_json::Value) -> Vec<Val> {
    let list = v["VALUE"].as_array().map_or(&[][..], |a| a);
    list.first().and_then(|x| x.as_array()).map_or(list, |a| a).iter().filter_map(|x| x.as_bool().map(Val::B).or(x.as_f64().map(|x| Val::F(x as f32)))).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::{Args, Settings};
    #[test]
    fn listens_with_care() {
        let s = Shared::new(Args::default(), Settings::default());
        heard(&s, "/usercamera/Pose", &[Val::F(1.0)]);
        heard(&s, "/usercamera/Pose", &[1e30, 0.0, 0.0, 0.0, 0.0, 0.0].map(Val::F));
        assert!(s.st().pose.is_none());
        heard(&s, "/usercamera/Pose", &[1.0, 2.0, 3.0, 4.0, 5.0, 0.0].map(Val::F));
        heard(&s, "/usercamera/Zoom", &[Val::F(900.0)]);
        heard(&s, "/dolly/Play", &[Val::B(true)]);
        for (a, v) in [("/avatar/parameters/VelocityZ", 1.4), ("/avatar/parameters/AngularY", 3.0)] { heard(&s, a, &[Val::F(v)]); }
        assert!(s.st().walks(now()) && !s.st().walks(now() + 2 * SECOND), "no word for two seconds: we do not know");
        heard(&s, "/avatar/parameters/VelocityZ", &[Val::F(0.0)]);
        assert!(s.st().walks(now()) && !s.st().walks(now() + SECOND / 2), "stopped");
        // A page that knows nothing yet says zeros.
        heard(&s, "/usercamera/Pose", &[0.0; 6].map(Val::F));
        heard(&s, "/usercamera/Pose", &[0.0, 0.0, 0.0, 0.0, 90.0, 0.0].map(Val::F));
        let st = s.st().clone();
        assert_eq!((st.zoom, st.pose.unwrap().yaw, st.dolly.unwrap().0), (Some(150.0), 5.0, true));
        s.frames().push_back(Arc::new(crate::shared::Frame { t: now(), nv12: vec![] }));
        heard(&s, "/usercamera/Mode", &[Val::I(0)]);
        assert!(s.st().pose.is_none() && s.st().shut && s.latest(9).is_none(), "closed: nothing of it is used any more");
        heard(&s, "/usercamera/Mode", &[Val::F(1.0)]);
        assert!(!s.st().shut);
    }
    #[test]
    fn a_slow_zoom_is_modest_and_comes_back() {
        for own in [20.0, 45.0, 90.0, 149.0] {
            assert!(breath(own, 0.0) == own && (breath(own, 2.0 * BREATH) - own).abs() < 0.01);
            for i in 0..640 { let (a, b) = (breath(own, i as f64 * 0.125), breath(own, (i + 1) as f64 * 0.125)); assert!(a >= own - 0.01 && a <= own * 1.21 && a <= 150.0 && (a - b).abs() < 0.4, "{own}: {a} {b}"); }
        }
    }
    #[test]
    fn both_shapes_of_the_status_page() {
        let of = |t: &str| values(&serde_json::from_str(t).unwrap());
        assert_eq!(of(r#"{"VALUE":[45.0]}"#), [Val::F(45.0)]);
        for t in [r#"{"VALUE":[[1,2,3,4,5,6]]}"#, r#"{"VALUE":[1,2,3,4,5,6]}"#] { assert_eq!(of(t), [1.0, 2.0, 3.0, 4.0, 5.0, 6.0].map(Val::F)); }
        for t in ["{}", r#"{"VALUE":[]}"#, r#"{"VALUE":[[]]}"#, r#"{"VALUE":"x"}"#] { assert!(of(t).is_empty()); }
    }
    #[test]
    fn never_writes_files() {
        for a in ["/dolly/Export", "/usercamera/Capture", "/usercamera/Close"] { assert!(!ALLOWED.contains(&a)); }
    }
    /// Whatever happens after a place was written: a tenth of a second later the person can walk, once, and as the last word.
    #[test]
    fn the_sticks_come_back() {
        let rx = UdpSocket::bind("127.0.0.1:0").unwrap();
        rx.set_nonblocking(true).unwrap();
        let s = Shared::new(Args { vrchat_exe: "fake.exe".into(), osc_out: rx.local_addr().unwrap().port(), ..Default::default() }, Settings::default());
        s.st().osc_on = true;
        let io = Io { s: &s, out: UdpSocket::bind("127.0.0.1:0").ok(), posed: Cell::new(0), ever: Cell::new(false), look: Cell::new((0, 0)) };
        let got = || { std::thread::sleep(std::time::Duration::from_millis(20)); let (mut v, mut b) = (vec![], [0u8; 2048]); while let Ok((n, _)) = rx.recv_from(&mut b) { v.extend(decode(&b[..n]).into_iter().map(|m| m.0)); } v };
        let man = || Man { c: Cameraman::new(Style::Gentle, 1.0, 0.0), job: Job::Film, fly: Flight::new((String::new(), 0.0)), glide: Some(Glide { zoom: 30.0, ..Default::default() }), start: None, zoom0: 45.0, smooth: Some(true), lock: None, speed: 3.0, avatar: 0, zoom: 45.0,
            marking: false, tries: 0, unseen: false, look: None, aimed: true, off: 0, off_at: 0, proven: true, stops: 0, lost: 0, trials: 0, flew: false, there: false, moved: (None, 0) };
        // STOP right after a cut: not in the same moment, that would do nothing.
        io.place(&SOMEWHERE);
        let t = io.posed.get();
        leave(&io, &man(), t);
        assert_eq!(got(), ["/usercamera/Pose", "/usercamera/Zoom", "/usercamera/SmoothMovement"]);
        io.owed(t + OFF / 2, || {});
        assert!(got().is_empty());
        for k in 1..40 { io.owed(t + k * OFF, || {}); }
        assert_eq!(got(), ["/usercamera/Flying"], "one message, then nothing");
        // STOP later in a shot: the last word at once.
        io.place(&SOMEWHERE);
        let t = io.posed.get();
        io.owed(t + OFF, || {});
        got();
        leave(&io, &man(), t + SECOND);
        assert_eq!(got().last().unwrap(), "/usercamera/Flying");
        for k in 1..40 { io.owed(t + SECOND + k * OFF, || {}); }
        assert!(got().is_empty());
        // VRChat says that it still flies: again, but not for ever.
        io.place(&SOMEWHERE);
        let t = io.posed.get();
        for k in 1..200 { io.owed(t + k * OFF, || s.st().flying = Some(true)); }
        assert_eq!(got().len(), 1 + 6);
        // Nothing was written: nothing is said about flying.
        leave(&io, &man(), t);
        assert_eq!(got().iter().filter(|a| *a == "/usercamera/Flying").count(), 1, "for the place before");
        leave(&io, &man(), t);
        assert!(!got().contains(&"/usercamera/Flying".to_string()));
    }
    #[test]
    fn glides_then_stands() {
        for secs in [10.0, 16.0] {
            // The whole shot, a part of it, only cuts.
            assert_eq!((along(0.0, secs, 99.0), along(secs, secs, 99.0)), (0.0, 1.0));
            assert!(along(0.0, secs, 3.0) > 0.2 && along(3.0, secs, 3.0) < 0.7 && along(9.0, secs, 3.0) == along(3.0, secs, 3.0));
            assert!(along(0.0, secs, 0.0) == along(9.0, secs, 0.0));
            for g in [3.0, 99.0] { let mut old = 0.0; for i in 0..200 { let a = along(i as f64 * secs / 200.0, secs, g); assert!(a >= old && a <= 1.0); old = a; } }
        }
    }
}
