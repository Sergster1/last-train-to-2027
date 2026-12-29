//! OSC to and from VRChat on this PC, 20 times a second at most.
use crate::cameraman::{Cameraman, DEFAULT_ZOOM, Kind, Mark, ORDINARY, Order, Pose, SCALES, Style, back, distance, still, wrap};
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
const ALLOWED: [&str; 11] = ["/usercamera/LookAtMe", "/usercamera/Pose", "/usercamera/Zoom", "/usercamera/Mode", "/usercamera/Streaming", "/usercamera/SmoothMovement", "/usercamera/Exposure", "/usercamera/Flying", "/usercamera/FlySpeed", "/dolly/Import", "/dolly/Play"];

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
        "/usercamera/Exposure" => if let Some(x) = f { st.exposure = Some(x.clamp(-10.0, 4.0)); },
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
        "/usercamera/Mode" => if let Some(m) = f { mode(&mut st, m as i32); if st.shut { drop(st); s.frames().clear(); } },
        _ => {}
    }
}

/// 0 is closed, 1 a photo camera, 2 the stream camera (docs.vrchat.com, 2025.3.3). Everything heard goes into the log: that VRChat says 0 when somebody closes it
/// was not yet seen in a real game.
fn mode(st: &mut State, m: i32) {
    if st.mode != Some(m) { logln!("VRChat's camera is in mode {m}{}", if m == 0 { ": closed" } else { "" }); }
    (st.mode, st.shut) = (Some(m), m == 0);
    if st.shut { st.pose = None; } // the old place means nothing now
}

/// One path on its way into VRChat and through its play. Import does nothing while a path plays, needs a moment to load,
/// and a stop sent while nothing plays swallows the next path: hence the steps.
struct Flight { json: String, secs: f64, step: Step, tries: u32, before: Option<Pose>,
    /// The path before this one may still be playing.
    busy: bool }
#[derive(Clone, Copy, PartialEq, Debug)]
enum Step { Clear { asked: i64 }, Load { at: i64 }, Play { at: i64, seen: bool, set: bool } }
#[derive(PartialEq, Debug)]
enum Went { On, Done, Taken, Dead }
const LOAD: i64 = SECOND * 45 / 100;

impl Flight {
    fn new((json, secs): (String, f64)) -> Flight { Flight { json, secs, step: Step::Clear { asked: 0 }, tries: 0, before: None, busy: false } }
    fn after(mut self, old: &Flight, io: &Io, t: i64) -> Flight { self.busy = old.busy || old.running(io, t); self }

    fn tick(&mut self, io: &Io, t: i64, exposure: f32) -> Went {
        // Filming blind we know that nothing is heard: that is no reason to try again.
        let (dolly, pose, back) = { let st = io.s.st(); (st.dolly, st.pose, st.read_back == ReadBack::Port && (st.sure || st.way != Way::Dolly)) };
        let playing = dolly.map_or(self.busy, |d| d.0);
        match self.step {
            Step::Clear { asked } => {
                if playing && asked == 0 { io.send("/dolly/Play", &[Val::B(false)]); self.step = Step::Clear { asked: t }; }
                else if !playing || t - asked > SECOND / 2 {
                    self.busy = false;
                    io.send("/dolly/Import", &[Val::S(self.json.clone())]);
                    self.step = Step::Load { at: t };
                }
            }
            Step::Load { at } => if t - at >= LOAD {
                self.before = pose;
                io.send("/dolly/Play", &[Val::B(true)]);
                self.step = Step::Play { at: t, seen: false, set: false };
            },
            Step::Play { at, mut seen, mut set } => {
                let run = (t - at) as f64 / SECOND as f64;
                // Playing puts the exposure back to VRChat's own.
                if !set && run > 0.15 { set = true; io.send("/usercamera/Exposure", &[Val::F(exposure)]); }
                let said = dolly.filter(|d| d.1 >= at).map(|d| d.0);
                if said == Some(true) || (said.is_none() && pose != self.before) { seen = true; }
                self.step = Step::Play { at, seen, set };
                if said == Some(false) && seen { return if run < self.secs * 0.75 { Went::Taken } else { Went::Done }; }
                if run >= self.secs + 0.1 { return Went::Done; }
                // It can be lost: nothing moved and nothing was said.
                if back && !seen && run > 1.2 {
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
    /** They did move it before: it does not answer now. Nothing is sent for a while. */ Rest(i64),
    /** Now: does the camera go where we write it? From here, 30 cm up, since then, so many times written. */ Probe(Pose, i64, u32),
    /** It cannot be flown at all. Does its zoom obey? Since then, so many times written. */ TryZoom(i64, u32), /** Then at least that, since then. */ Zoom(i64), Film, Home }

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
    /// Whether the camera was seen where it should be in this path; how often in a row it was not, and when that was last put right.
    aimed: bool, off: u32, off_at: i64, proven: bool }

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
    io.send("/usercamera/Flying", &[Val::B(false)]);
    io.send("/usercamera/FlySpeed", &[Val::F(m.speed)]);
    if m.smooth == Some(true) { io.send("/usercamera/SmoothMovement", &[Val::B(true)]); }
}

/// Lets go of the camera within this very moment. Nothing is sent after it.
fn leave(io: &Io, m: &Man, t: i64) { if m.glide.is_none() { m.fly.stop(io, t); } tidy(io, m); }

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
    while !s.stopping() {
        next += TICK;
        if now() > next + SECOND { next = now(); }
        crate::clock::sleep_until(next);
        let t = now();
        let vr = s.vr_pid();
        io.owed(t, || if let Some(p) = query_port { query(&s, &web, p, "/usercamera/Flying"); });
        if vr != last_vr {
            last_vr = vr; query_port = None; seek = 0; scale = None; mark = None; left = None;
            let mut st = s.st();
            st.pose = None; st.zoom = None; st.dolly = None; st.exposure = None; st.fly_speed = None; st.smooth = None; st.marked = false; (st.way, st.sure, st.ask_flying) = (Way::Unknown, false, false); (st.mode, st.shut, st.look_at_me) = (None, false, None);
        }

        if t >= look {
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
                if let Some(port) = query_port { if !query(&s, &web, port, "/usercamera/Mode") { query_port = None; } }
            }
            let mut st = s.st();
            st.read_back = if inp.is_some() { ReadBack::Port } else if by_query { ReadBack::Query } else { ReadBack::Taken };
        }

        if let Some(i) = &inp {
            // Face tracking alone can send thousands of messages a second: look at the first bytes before anything else.
            for _ in 0..20_000 {
                match i.recv_from(&mut buf) {
                    Ok((n, a)) if a.ip().is_loopback() && MINE.iter().any(|p| buf[..n].starts_with(p)) => for (addr, v) in decode(&buf[..n]) { heard(&s, &addr, &v); },
                    Ok(_) => {}
                    Err(_) => break,
                }
            }
        }
        let at = s.st().midnight.as_ref().map_or(0, |m| m.1);
        if coming > 0 && coming <= t && t - coming < 60 * SECOND { passed = coming; }
        coming = at;
        let to_midnight = if coming > t && coming - t < 75 * SECOND { Some((coming - t) as f64 / SECOND as f64) } else if t - passed < 75 * SECOND { Some((passed - t) as f64 / SECOND as f64 - 0.001) } else { None };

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
            if let Some(m) = man.take() { leave(&io, &m, t); keep(&m, &mut left); quit(&s, ""); logln!("auto camera stopped"); }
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
        }
        if let Some(m) = man.take_if(|_| !live) { leave(&io, &m, t); keep(&m, &mut left); let mut st = s.st(); (st.cam_active, st.shot_at, st.hold, st.blocked, st.nowhere) = (false, 0, 0, 0, false); logln!("the camera is closed, the auto camera waits"); }
        let orders = std::mem::take(&mut *s.orders.lock().unwrap_or_else(|e| e.into_inner()));
        for o in orders {
            match o {
                Order::Glide(x) => s.wish().glide = Some(x),
                Order::Go => if s.st().by_host { s.film(); },
                Order::Stop => if let Some(m) = man.take() { leave(&io, &m, t); keep(&m, &mut left); quit(&s, "The host stopped the camera."); s.st().by_host = true; logln!("auto camera stopped by the host"); },
                Order::Shot(..) if way == Way::Zoom => logln!("this camera cannot be flown"),
                Order::Shot(k, z) => if let Some(m) = &mut man { m.c.order(k, z); s.st().ordered = k.map_or(if z > 1.0 { "closer" } else { "wider" }, Kind::name).into(); },
            }
        }
        // The orders may have changed what is wished for.
        let w = { let g = s.wish(); crate::shared::Wishes { style: g.style, glide: g.glide, ..w } };
        let exposure = s.st().exposure.unwrap_or(0.0);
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
            // Standing cameras two metres apart show where the player is, how VRChat stretches paths for this avatar, and that the camera obeys at all.
            let empty = || Flight::new((String::new(), 0.0));
            let (job, fly) = match (way, pose) {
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
            logln!("auto camera {:?}: {}, start {}", w.style, if let Job::Near = job { "measuring" } else if way == Way::Pose { "without VRC+" } else { "no read-back, filming around where you stand" }, if pose.is_some() { "known" } else { "not known" });
            io.send("/usercamera/SmoothMovement", &[Val::B(false)]);
            let mut m = Man { c, job, fly, glide: matches!(way, Way::Pose | Way::Zoom).then(Glide::default), start: pose, zoom0: zoom.unwrap_or(DEFAULT_ZOOM), smooth, speed: speed.filter(|v| *v < 14.9).unwrap_or(3.0), avatar, zoom: DEFAULT_ZOOM, marking: mark_now, tries: 0, unseen: pose.is_none(), look: None, aimed: false, off: 0, off_at: 0, proven: false };
            if way == Way::Pose { look_away(&io, &mut m); }
            if let Job::Film = m.job { film(&s, &io, &mut m, t, to_midnight); }
            man = Some(m);
            let mut st = s.st();
            st.cam_active = true;
            st.cam_note = if let Some(Man { job: Job::Near, .. }) = man { "One moment, getting ready to fly...".into() } else { String::new() };
        } else if let (Some(m), true) = (&mut man, mark_now) {
            if m.glide.is_none() { m.marking = true; m.tries = 0; measure(&io, m, t, exposure); }
            else if let Some(p) = s.st().pose { m.c.set_mark(Cameraman::under(&p)); }
            if m.glide.is_some() { logln!("the middle is where the camera is now"); film(&s, &io, m, t, to_midnight); s.st().cam_note.clear(); }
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
        if w.style == Style::Off && !m.marking && !matches!(m.job, Job::Home) {
            let here = s.st().pose;
            match (m.start, here) {
                (Some(a), Some(b)) if m.glide.is_none() && way == Way::Dolly && distance(&a, &b) < 40.0 => {
                    m.fly = Flight::new(back(&b, &a, (m.zoom, m.zoom0), exposure)).after(&m.fly, &io, t);
                    m.job = Job::Home;
                    { let mut st = s.st(); st.shot_at = 0; st.hold = 0; st.blocked = 0; }
                }
                _ => { leave(&io, m, t); keep(m, &mut left); man = None; quit(&s, ""); logln!("auto camera off, stays where it is"); continue; }
            }
        } else if w.style != Style::Off && (w.style != m.c.style || matches!(m.job, Job::Home)) {
            m.c.style = w.style;
            if let Job::Home = m.job { film(&s, &io, m, t, to_midnight); }
        }

        if let Some((p, at)) = s.plan.lock().unwrap_or_else(|e| e.into_inner()).take() { if w.ai != crate::ai::Who::Nobody && t - at < 25 * SECOND { m.c.suggest(p); } }
        if let Job::Film = m.job {
            // Told that this very path shows a wall: go elsewhere at once.
            let (cut, lift) = { let mut st = s.st(); (std::mem::take(&mut st.cut), std::mem::take(&mut st.aim)) };
            if cut && m.since(t).is_some() { m.c.blocked(); film(&s, &io, m, t, to_midnight); }
            m.c.lift = (m.c.lift + lift).clamp(-1.5, 1.5);
            // The last minute belongs to the view from behind.
            if to_midnight.is_some_and(|x| (8.0..74.5).contains(&x)) && m.kind() != Some(Kind::Back) && m.c.back_is_open() { logln!("midnight is near"); film(&s, &io, m, t, to_midnight); }
            if m.glide.is_some() { m.aimed = true; }
            else if port { aim(&s, &io, m, t, to_midnight, &mut mark); }
            else if m.fly.since(t).is_some_and(|x| x > SECOND / 5) { m.aimed = true; }
        }

        // When VRChat does not tell us by itself, ask it five times a second.
        if !port && matches!(m.job, Job::Near | Job::Far(_) | Job::Again(..) | Job::Probe(..) | Job::TryZoom(..)) && t >= poll {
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
        if let Some(x) = m.since(t) {
            let mut st = s.st();
            match m.job {
                Job::Film => {
                    if st.shot_at != t - x { st.shot_at = t - x; if st.hold == 0 { st.hold = t - x; } }
                    // Viewers keep the last good picture until this one is known to be right.
                    if st.hold != 0 && m.aimed && (m.proven || st.clear == st.shot_at) { st.hold = 0; }
                }
                Job::Home => {}
                _ => if st.hold == 0 { st.hold = t - x; }, // the measuring looks are nobody's business
            }
        }
        match went {
            Went::On => {
                // The standing cameras only have to stand for a moment.
                let long = m.fly.since(t).is_some_and(|x| x > SECOND * 6 / 10);
                let p = s.st().pose;
                match m.job {
                    Job::Near if long => { let Some(p) = p else { continue }; m.job = Job::Far(p); m.fly = Flight::new(still(LOOK, 3.0, exposure)).after(&m.fly, &io, t); }
                    Job::Far(a) if long => { let Some(p) = p else { continue }; m.job = Job::Again(a, p); m.fly = Flight::new(still(LOOK, 1.0, exposure)).after(&m.fly, &io, t); }
                    Job::Again(a, b) if long => {
                        let Some(c) = p else { continue };
                        let k = (a.pos[0] - b.pos[0]).hypot(a.pos[2] - b.pos[2]) / 2.0;
                        // Only counts if they stood still: the first and the last look must be from the same place.
                        if distance(&a, &c) > 0.06 || wrap(a.yaw - c.yaw).abs() > 4.0 {
                            m.tries += 1;
                            logln!("the player moved while measuring");
                            if m.tries < 8 { s.st().cam_note = "Please stand still for three seconds.".into(); measure(&io, m, t, exposure); continue; }
                            m.marking = false;
                        } else {
                            logln!("paths are stretched by {k:.3}");
                            if !SCALES.contains(&k) { probe(&s, &io, m, t, to_midnight); continue; }
                            m.c.scale = k;
                            scale = Some((k, m.avatar));
                        }
                        { let mut st = s.st(); (st.way, st.sure) = (Way::Dolly, true); }
                        // Without word of every movement we cannot follow the person: then the shots stand around wherever they are.
                        if !port { m.marking = false; m.c.set_mark(Mark::default()); s.st().cam_note.clear(); film(&s, &io, m, t, to_midnight); continue; }
                        let here = m.c.anchor(&c, &Pose { pos: [0.0, LOOK, 1.0], yaw: 180.0, ..Default::default() });
                        let marked = std::mem::take(&mut m.marking);
                        if marked { mark = Some(here); }
                        m.c.set_mark(mark.unwrap_or(here));
                        let elsewhere = m.c.stands(here);
                        logln!("player at {:.1} {:.1} {:.1}, facing {:.0}{}", here.feet[0], here.feet[1], here.feet[2], here.yaw, if marked { ", marked" } else if mark.is_some() && !elsewhere { ", the mark still counts" } else { ", taken as the middle for now" });
                        if elsewhere { mark = None; }
                        { let mut st = s.st(); st.marked = mark.is_some(); st.cam_note.clear(); }
                        if m.c.style == Style::Off || w.style == Style::Off { m.job = Job::Film; continue; } // only marked: the next round brings the camera home
                        film(&s, &io, m, t, to_midnight);
                    }
                    _ => {}
                }
            }
            Went::Done => match m.job {
                Job::Home => { tidy(&io, m); man = None; quit(&s, ""); logln!("auto camera off, back at the start"); }
                Job::Film => {
                    if s.st().blocked == 0 { m.c.clear(); }
                    // Another avatar means another size: measure again.
                    let avatar = s.st().avatar;
                    if avatar != m.avatar && port && m.glide.is_none() { m.avatar = avatar; m.tries = 0; measure(&io, m, t, exposure); } else { film(&s, &io, m, t, to_midnight); }
                }
                _ => probe(&s, &io, m, t, to_midnight),
            },
            Went::Taken => { tidy(&io, m); man = None; quit(&s, "Somebody stopped the camera path, so I let go."); logln!("auto camera let go"); }
            Went::Dead => probe(&s, &io, m, t, to_midnight),
        }
    }
    // The program closes: end the path and leave the camera to the person.
    if let Some(m) = man { leave(&io, &m, now()); }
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
    film(s, io, m, t, to_midnight);
}

/// From now on we write the places ourselves, around where the person hung the camera.
fn by_pose(s: &Shared, io: &Io, m: &mut Man, from: Pose, t: i64, to_midnight: Option<f64>) {
    io.send("/usercamera/SmoothMovement", &[Val::B(false)]);
    look_away(io, m);
    m.glide = Some(Glide::default());
    m.c.reach = ORDINARY;
    m.c.set_mark(Cameraman::under(&from));
    film(s, io, m, t, to_midnight);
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
    m.fly = Flight::new(still(LOOK, 1.0, exposure)).after(&m.fly, io, t);
    m.job = Job::Near;
    let mut st = io.s.st();
    st.shot_at = 0;
    st.cut = false;
}

/// Compares where the camera is with where it should be. VRChat plays a path around the player as they stand at that moment, so
/// if they moved or turned meanwhile, the rest of the shot is aimed anew.
fn aim(s: &Shared, io: &Io, m: &mut Man, t: i64, to_midnight: Option<f64>, mark: &mut Option<Mark>) {
    let Some(x) = m.fly.since(t).filter(|x| *x > SECOND * 15 / 100) else { return };
    let (pose, at) = { let st = s.st(); (st.pose, st.pose_at) };
    let Some(p) = pose.filter(|_| at > t - x + SECOND / 10 && t - at < SECOND * 15 / 100) else { return };
    // VRChat's own start may be a little later than our message.
    let done = |late: i64| ((x - (t - at) - late).max(0) as f64 / SECOND as f64 / m.fly.secs).min(1.0);
    let wrong = |late: i64| m.c.expected(done(late)).map_or(0.0, |(e, _)| distance(&p, &e) / 0.5 + wrap(p.yaw - e.yaw).abs() / 6.0);
    let late = [0, 1, 2, 3].map(|i| i * SECOND / 10).into_iter().min_by(|a, b| wrong(*a).total_cmp(&wrong(*b))).unwrap_or(0);
    // Right at the start this is exact. Later VRChat's way between two points may differ a little from ours, so only much counts.
    if wrong(late) < if x < SECOND * 3 / 2 { 1.0 } else { 5.0 } { m.aimed = true; if x > SECOND { m.off = 0; } return; }
    // At most three times in quick succession, then every few seconds: somebody who runs is not worth a storm of cuts.
    if m.off >= 3 && t - m.off_at < 4 * SECOND { m.aimed = true; return; }
    if m.off >= 20 { return; }
    m.off += 1;
    m.off_at = t;
    let Some(l) = m.c.local(done(late)) else { return };
    let here = m.c.anchor(&p, &l);
    if m.c.stands(here) {
        logln!("the player is somewhere else now, filming there");
        *mark = None;
        s.st().marked = false;
        film(s, io, m, t, to_midnight);
        return;
    }
    if let Some(p) = m.c.again(done(late)) {
        logln!("the player moved, aiming again ({})", m.off);
        m.aimed = false;
        m.proven = false;
        m.fly = Flight::new((p.json, p.secs)).after(&m.fly, io, t);
    }
}

/// The next shot.
fn film(s: &Shared, io: &Io, m: &mut Man, t: i64, to_midnight: Option<f64>) {
    m.c.exposure = s.st().exposure.unwrap_or(0.0);
    // For whoever reads the log later: did VRChat hold the camera back, or did somebody move it?
    if let (Some(a), Some(b)) = (m.glide.as_ref().and_then(|g| g.last), s.st().pose) { let d = distance(&a, &b); if d > 0.5 { logln!("the camera is {d:.1} m from where it was written"); } }
    let p = m.c.next(to_midnight);
    logln!("shot: {}, size {:.2}, {:.1} s", p.kind.name(), p.size, p.secs);
    (m.zoom, m.proven, m.aimed) = (p.zoom, p.proven, false);
    if let Some(g) = &mut m.glide { (g.at, g.secs, g.put, g.out) = (t, p.secs, false, !g.out); } else { m.fly = Flight::new((p.json, p.secs)).after(&m.fly, io, t); }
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
        let man = || Man { c: Cameraman::new(Style::Gentle, 1.0, 0.0), job: Job::Film, fly: Flight::new((String::new(), 0.0)), glide: Some(Glide { zoom: 30.0, ..Default::default() }), start: None, zoom0: 45.0, smooth: Some(true), speed: 3.0, avatar: 0, zoom: 45.0,
            marking: false, tries: 0, unseen: false, look: None, aimed: true, off: 0, off_at: 0, proven: true };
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
