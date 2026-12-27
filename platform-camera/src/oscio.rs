//! OSC to and from VRChat on this PC, 20 times a second at most.
use crate::cameraman::{Cameraman, DEFAULT_ZOOM, Kind, Mark, Pose, SCALES, Style, back, distance, still, wrap};
use crate::clock::{SECOND, now};
use crate::osc::{Val, decode, encode};
use crate::shared::{ReadBack, Shared};
use crate::{logln, procs};
use std::net::UdpSocket;
use std::sync::Arc;

const TICK: i64 = SECOND / 20;

/// All we ever say to VRChat. `/dolly/Export` and `/usercamera/Capture` write files on the person's drive, and `/usercamera/Pose` takes
/// their thumbsticks: those are never sent.
const ALLOWED: [&str; 8] = ["/usercamera/Mode", "/usercamera/Streaming", "/usercamera/SmoothMovement", "/usercamera/Exposure", "/usercamera/Flying", "/usercamera/FlySpeed", "/dolly/Import", "/dolly/Play"];

struct Io<'a> { s: &'a Shared, out: Option<UdpSocket> }

impl Io<'_> {
    /// Only while VRChat itself holds the port, so nobody else gets our messages.
    fn send(&self, addr: &str, v: &[Val]) {
        if !ALLOWED.contains(&addr) || !self.s.args.osc_allowed() || !self.s.st().osc_on { return; }
        if let Some(o) = &self.out { let _ = o.send_to(&encode(addr, v), ("127.0.0.1", self.s.args.osc_out)); }
    }
}

fn heard(s: &Shared, addr: &str, v: &[Val]) {
    let f = v.first().and_then(Val::f);
    let mut st = s.st();
    match addr {
        "/usercamera/Pose" => {
            let f: Vec<f32> = v.iter().filter_map(Val::f).collect();
            if f.len() != 6 || f.iter().any(|x| x.abs() > 1e5) { return; }
            let p = Pose { pos: [f[0], f[1], f[2]], pitch: f[3], yaw: f[4], roll: f[5] };
            if st.pose != Some(p) { st.pose_at = now(); }
            st.pose = Some(p);
        }
        "/dolly/Play" => if let Some(Val::B(b)) = v.first() { st.dolly = Some((*b, now())); },
        "/usercamera/Zoom" => if let Some(z) = f { st.zoom = Some(z.clamp(20.0, 150.0)); },
        "/usercamera/Exposure" => if let Some(x) = f { st.exposure = Some(x.clamp(-10.0, 4.0)); },
        "/usercamera/FlySpeed" => if let Some(x) = f { st.fly_speed = Some(x.clamp(0.1, 15.0)); },
        "/usercamera/SmoothMovement" => if let Some(Val::B(b)) = v.first() { st.smooth = Some(*b); },
        "/avatar/change" => st.avatar += 1,
        "/usercamera/Mode" if v == [Val::I(0)] => st.pose = None, // closed: the old place means nothing now
        _ => {}
    }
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
        let (dolly, pose, back) = { let st = io.s.st(); (st.dolly, st.pose, st.read_back == ReadBack::Port) };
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

enum Job { /** Three standing cameras, 1, 3 and 1 metres before the player. */ Near, Far(Pose), Again(Pose, Pose), Film, Home }
struct Man { c: Cameraman, job: Job, fly: Flight, start: Option<Pose>, zoom0: f32, smooth: Option<bool>, speed: f32, avatar: u32, zoom: f32,
    /// The person pressed MARK: what is measured next becomes the middle of the crowd.
    marking: bool, tries: u32,
    /// Whether the camera was seen where it should be in this path; how often in a row it was not, and when that was last put right.
    aimed: bool, off: u32, off_at: i64, proven: bool }

/// What the person's camera gets back when we are finished with it.
fn tidy(io: &Io, m: &Man) {
    io.send("/usercamera/Flying", &[Val::B(false)]);
    io.send("/usercamera/FlySpeed", &[Val::F(m.speed)]);
    if m.smooth == Some(true) { io.send("/usercamera/SmoothMovement", &[Val::B(true)]); }
}

fn quit(s: &Shared, note: &str) {
    s.wish().style = Style::Off;
    let mut st = s.st();
    st.cam_active = false;
    st.shot_at = 0;
    st.blocked = 0;
    st.hold = 0;
    st.cam_note = note.into();
}

pub fn run(s: Arc<Shared>) {
    let io = Io { s: &s, out: UdpSocket::bind("127.0.0.1:0").ok() };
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
    while !s.stopping() {
        next += TICK;
        if now() > next + SECOND { next = now(); }
        crate::clock::sleep_until(next);
        let t = now();
        let vr = s.vr_pid();
        if vr != last_vr {
            last_vr = vr; query_port = None; scale = None; mark = None;
            let mut st = s.st();
            st.pose = None; st.zoom = None; st.dolly = None; st.exposure = None; st.fly_speed = None; st.smooth = None; st.marked = false;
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
                let ports = query_port.map(|p| vec![p]).unwrap_or_else(|| procs::tcp_listeners(p));
                query_port = ports.into_iter().take(6).find(|port| query(&s, &web, *port, "/usercamera/Pose"));
                by_query = query_port.is_some();
                if let Some(port) = query_port { for a in ["/usercamera/Zoom", "/usercamera/Exposure"] { query(&s, &web, port, a); } }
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
            g.open_camera = false;
            g.mark = false;
            w
        };
        if w.open_camera {
            logln!("opening the stream camera");
            io.send("/usercamera/Mode", &[Val::I(2)]);
            io.send("/usercamera/Streaming", &[Val::B(true)]);
        }

        // Stop at once: one message that ends the path, nothing after it but the person's own settings.
        if w.halt != halted {
            halted = w.halt;
            mark_at = 0;
            if let Some(m) = man.take() { m.fly.stop(&io, t); tidy(&io, &m); logln!("auto camera stopped"); }
            quit(&s, "Stopped. The camera stays where it is.");
            continue;
        }

        let (on, port) = { let st = s.st(); (st.osc_on, st.read_back == ReadBack::Port) };
        let exposure = s.st().exposure.unwrap_or(0.0);
        // MARK gives the person a few seconds to walk to the middle and turn to the stage.
        if w.mark { mark_at = if on && port { t + 6 * SECOND } else { 0 }; if mark_at == 0 { s.st().cam_note = if on { "Marking needs VRChat's OSC output, and another program is using it.".into() } else { "Marking needs VRChat's OSC.".into() }; } }
        let mut mark_now = false;
        if mark_at != 0 {
            if t >= mark_at { mark_at = 0; mark_now = true; s.st().cam_note = "Stand still, measuring...".into(); }
            else { s.st().cam_note = format!("Stand in the middle of the crowd and face the stage: {}", (mark_at - t) / SECOND + 1); }
        }

        if man.is_none() {
            if w.style == Style::Off && !mark_now { continue; }
            if !on { s.st().cam_note = "Waiting for VRChat's OSC.".into(); continue; }
            let (pose, zoom, smooth, speed, avatar) = { let st = s.st(); (st.pose, st.zoom, st.smooth, st.fly_speed, st.avatar) };
            let mut c = Cameraman::new(w.style, scale.filter(|x| x.1 == avatar).map_or(1.0, |x| x.0), exposure);
            // Standing cameras two metres apart show where the player is, how VRChat stretches paths for this avatar, and that the camera obeys at all.
            let (job, fly) = if port { (Job::Near, Flight::new(still(LOOK, 1.0, exposure))) } else { c.set_mark(Mark::default()); (Job::Film, Flight::new((String::new(), 0.0))) };
            logln!("auto camera {:?}: {}, start {}", w.style, if port { "measuring" } else { "no read-back, filming around where you stand" }, if pose.is_some() { "known" } else { "not known" });
            io.send("/usercamera/SmoothMovement", &[Val::B(false)]);
            let mut m = Man { c, job, fly, start: pose, zoom0: zoom.unwrap_or(DEFAULT_ZOOM), smooth, speed: speed.filter(|v| *v < 14.9).unwrap_or(3.0), avatar, zoom: DEFAULT_ZOOM, marking: mark_now, tries: 0, aimed: false, off: 0, off_at: 0, proven: false };
            if let Job::Film = m.job { film(&s, &io, &mut m, t, to_midnight); }
            man = Some(m);
            let mut st = s.st();
            st.cam_active = true;
            st.cam_note = "Three short looks to measure, then it films.".into();
        } else if let (Some(m), true) = (&mut man, mark_now) { m.marking = true; m.tries = 0; measure(&io, m, t, exposure); }
        let Some(m) = &mut man else { continue };
        if !on {
            man = None;
            quit(&s, "OSC went off, so the auto camera stopped.");
            logln!("auto camera: OSC is gone");
            continue;
        }

        // Switched off: back to where the person had put the camera, if that is near.
        if w.style == Style::Off && !m.marking && !matches!(m.job, Job::Home) {
            let here = s.st().pose;
            match (m.start, here) {
                (Some(a), Some(b)) if distance(&a, &b) < 40.0 => {
                    m.fly = Flight::new(back(&b, &a, (m.zoom, m.zoom0), exposure)).after(&m.fly, &io, t);
                    m.job = Job::Home;
                    { let mut st = s.st(); st.shot_at = 0; st.hold = 0; st.blocked = 0; }
                }
                _ => { m.fly.stop(&io, t); tidy(&io, m); man = None; quit(&s, ""); logln!("auto camera off, stays where it is"); continue; }
            }
        } else if w.style != Style::Off && (w.style != m.c.style || matches!(m.job, Job::Home)) {
            m.c.style = w.style;
            if let Job::Home = m.job { film(&s, &io, m, t, to_midnight); }
        }

        if let Some((p, at)) = s.plan.lock().unwrap_or_else(|e| e.into_inner()).take() { if w.ai != crate::ai::Who::Nobody && t - at < 25 * SECOND { m.c.suggest(p); } }
        if let Job::Film = m.job {
            // Told that this very path shows a wall: go elsewhere at once.
            let (cut, lift) = { let mut st = s.st(); (std::mem::take(&mut st.cut), std::mem::take(&mut st.aim)) };
            if cut && m.fly.since(t).is_some() { m.c.blocked(); film(&s, &io, m, t, to_midnight); }
            m.c.lift = (m.c.lift + lift).clamp(-1.5, 1.5);
            // The last minute belongs to the view from behind.
            if to_midnight.is_some_and(|x| (8.0..74.5).contains(&x)) && m.kind() != Some(Kind::Back) && m.c.back_is_open() { logln!("midnight is near"); film(&s, &io, m, t, to_midnight); }
            if port { aim(&s, &io, m, t, to_midnight, &mut mark); }
            else if m.fly.since(t).is_some_and(|x| x > SECOND / 5) { m.aimed = true; }
        }

        let went = m.fly.tick(&io, t, exposure);
        if let Some(x) = m.fly.since(t) {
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
                            if !SCALES.contains(&k) { m.fly.stop(&io, t); tidy(&io, m); man = None; quit(&s, NO_CAMERA); continue; }
                            m.c.scale = k;
                            scale = Some((k, m.avatar));
                        }
                        let here = m.c.anchor(&c, &Pose { pos: [0.0, LOOK, 1.0], yaw: 180.0, ..Default::default() });
                        let marked = std::mem::take(&mut m.marking);
                        if marked { mark = Some(here); }
                        m.c.set_mark(mark.unwrap_or(here));
                        let elsewhere = m.c.stands(here);
                        logln!("player at {:.1} {:.1} {:.1}, facing {:.0}{}", here.feet[0], here.feet[1], here.feet[2], here.yaw, if marked { ", marked" } else if mark.is_some() && !elsewhere { ", the mark still counts" } else { ", taken as the middle for now" });
                        if elsewhere { mark = None; }
                        { let mut st = s.st(); st.marked = mark.is_some(); st.cam_note = if marked { "Marked. The cameras stand around this spot now.".into() } else { String::new() }; }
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
                    if avatar != m.avatar && port { m.avatar = avatar; m.tries = 0; measure(&io, m, t, exposure); } else { film(&s, &io, m, t, to_midnight); }
                }
                _ => { tidy(&io, m); man = None; quit(&s, NO_CAMERA); logln!("auto camera: no pose came back"); }
            },
            Went::Taken => { tidy(&io, m); man = None; quit(&s, "Somebody stopped the camera path, so I let go of the camera."); logln!("auto camera let go"); }
            Went::Dead => { tidy(&io, m); man = None; quit(&s, NO_CAMERA); logln!("auto camera: VRChat does not play the path"); }
        }
    }
    // The program closes: end the path and leave the camera to the person.
    if let Some(m) = man { m.fly.stop(&io, now()); tidy(&io, &m); }
}

/// Height of the measuring looks, in metres.
const LOOK: f32 = 1.7;
const NO_CAMERA: &str = "The camera does not follow. Close it, open it again as Stream camera, then try once more.";
const MINE: [&[u8]; 4] = [b"/usercamera/", b"/dolly/Play\0", b"/avatar/change\0", b"#bundle\0"];

impl Man { fn kind(&self) -> Option<Kind> { self.c.kind() } }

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
    let p = m.c.next(to_midnight);
    logln!("shot: {}, size {:.2}, {:.1} s", p.kind.name(), p.size, p.secs);
    (m.zoom, m.proven, m.aimed) = (p.zoom, p.proven, false);
    m.fly = Flight::new((p.json, p.secs)).after(&m.fly, io, t);
    m.job = Job::Film;
    let mut st = s.st();
    st.moves = m.c.moves.iter().copied().collect();
    st.shot_at = 0;
    st.cut = false;
}

fn big_buffer(s: &UdpSocket) {
    use std::os::windows::io::AsRawSocket;
    use windows::Win32::Networking::WinSock::{SO_RCVBUF, SOCKET, SOL_SOCKET, setsockopt};
    unsafe { setsockopt(SOCKET(s.as_raw_socket() as usize), SOL_SOCKET, SO_RCVBUF, Some(&(2i32 << 20).to_ne_bytes())); }
}

/// `{"FULL_PATH":"/usercamera/Pose","TYPE":"ffffff","VALUE":[...]}`
fn query(s: &Shared, web: &ureq::Agent, port: u16, what: &str) -> bool {
    let Ok(mut r) = web.get(format!("http://127.0.0.1:{port}{what}")).call() else { return false };
    let Ok(t) = r.body_mut().with_config().limit(20_000).read_to_string() else { return false };
    let Ok(v) = serde_json::from_str::<serde_json::Value>(&t) else { return false };
    let vals: Vec<Val> = v["VALUE"].as_array().into_iter().flatten().filter_map(|x| x.as_f64()).map(|x| Val::F(x as f32)).collect();
    if vals.is_empty() { return false; }
    heard(s, what, &vals);
    true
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
        let st = s.st().clone();
        assert_eq!((st.zoom, st.pose.unwrap().yaw, st.dolly.unwrap().0), (Some(150.0), 5.0, true));
        heard(&s, "/usercamera/Mode", &[Val::I(0)]);
        assert!(s.st().pose.is_none());
    }
    #[test]
    fn never_writes_files_or_takes_the_sticks() {
        for a in ["/dolly/Export", "/usercamera/Capture", "/usercamera/Pose", "/usercamera/LookAtMe"] { assert!(!ALLOWED.contains(&a)); }
    }
}
