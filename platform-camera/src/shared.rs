//! What the threads and the window know about each other.
use crate::cameraman::{Order, Pose, Style};
use crate::config::{Args, Settings};
use crate::join::Join;
use crate::place::Place;
use crate::sound::Timeline;
use crate::clock::{SECOND, now};
use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, AtomicI64, AtomicU32, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};

pub struct Frame { pub t: i64, pub nv12: Vec<u8> }

#[derive(Clone, Copy, PartialEq, Debug, Default)]
pub enum Tally { #[default] Off, Ready, Next, Live }

#[derive(Clone, PartialEq, Debug, Default)]
pub enum Server { /** No address known. */ #[default] Nowhere, /** Not accepted yet. */ Outside, Trying, Ok, BadTicket, SwitchedOff, /** The program and the server do not fit together: a sentence that says which one is too old. */ Old(String), Away(String) }

#[derive(Clone, PartialEq, Debug, Default)]
pub enum Sending { #[default] Off, Starting, On, Retry { at: i64, why: String } }

#[derive(Clone, PartialEq, Debug, Default)]
pub enum Source { #[default] None, Spout(String), Window }

#[derive(Clone, PartialEq, Debug, Default)]
pub enum ReadBack { #[default] None, Port, Query, Taken }

/// How many people are in the instance, see passengers.rs. `Unknown`: not looked yet, or it is switched off.
#[derive(Clone, Copy, PartialEq, Debug, Default)]
pub enum Aboard { #[default] Unknown, Closed, NoLog, /** The radio was not opened in this instance. */ Elsewhere, Here(u32) }

/// How the camera is moved, found out once per VRChat session (oscio.rs).
#[derive(Clone, Copy, PartialEq, Debug, Default)]
pub enum Way { #[default] Unknown, /** Paths of VRChat's Camera Dolly, which needs VRC+. */ Dolly, /** The same shots, written as positions. */ Pose, /** Neither moves it: only its zoom, slowly. */ Zoom, /** Not even that. */ Stuck }

/// A question that covers the window until it is answered.
#[derive(Clone, Copy, PartialEq, Debug, Default)]
pub enum Card { #[default] None, /** The camera was stopped because the instance is private. */ Stopped, /** Send from a private instance? */ Sure, /** Send although private instances cannot be noticed? */ Blind }

#[derive(Clone, PartialEq, Debug)]
pub struct Hello { pub n: u8, pub rtsp: String, pub user: String, pub kbps: u32 }

#[derive(Clone, Default)]
pub struct State {
    pub osc_on: bool,
    pub read_back: ReadBack,
    pub senders: Vec<String>,
    pub source: Source,
    pub pic_error: String,
    pub pic_size: (u32, u32),
    pub pic_fps: f32,
    /// When a picture last came in, and when it last looked different.
    pub pic_at: i64,
    pub pic_changed: i64,
    pub sound_open: bool,
    pub sound_error: String,
    pub db: f32,
    pub sound_at: i64,
    pub music: bool,
    pub server: Server,
    pub join: Join,
    /// How often in a row asking did not work.
    pub join_fails: u32,
    /// The server makes its own previews most of the time.
    pub no_preview: bool,
    /// The host lets this camera use their AI at the moment.
    pub host_ai: bool,
    pub hello: Option<Hello>,
    /// For counting passengers: the server's key to scramble instances with, and the address of its radio.
    pub radio: Option<(String, String)>,
    pub aboard: Aboard,
    /// `NAME #NUMBER` of the last instance that was not private, from VRChat's log.
    pub plate: String,
    /// The full instance id. Only for `passengers::tell`.
    pub room: String,
    pub place: Place,
    /// Rises with every instance that is joined. What the person allowed holds for one visit only.
    pub visit: u32,
    pub anyway: bool,
    pub card: Card,
    /// The program itself stopped the camera, and the person has not started it again.
    pub stopped: bool,
    pub beat_at: i64,
    /// The mode VRChat's camera is in, as far as it told us. `shut`: closed. VRChat goes on sharing the picture of a closed camera (its notes on 2024.3.3),
    /// but whoever closes it may want to stop being filmed: nothing of it is used.
    pub mode: Option<i32>,
    pub shut: bool,
    /// Since then the camera is to come out: VRChat is asked for Stream and Spout again and again, because it cannot open a closed camera for us, only set one
    /// that is out. After START this begins the sending. And: when that was given up, or START found no way.
    pub opening: i64,
    pub unopened: i64,
    /// When the host let us in, in this run of the program.
    pub in_at: i64,
    /// Our own picture is missing since then (0: it is there), and when that ended last after how long.
    pub dark_at: i64,
    pub dark_was: (i64, i64),
    /// On the radio screen since then (0: no). When that ended without the person's doing, and whether a missing picture was the reason.
    pub live_at: i64,
    pub off_air: Option<(i64, bool)>,
    pub tally: Tally,
    /// The server went on saying "next" while we had stopped or our line was broken. It does so for a camera that was taken off by hand's picture, and only the host
    /// can bring that one back: so this "next" counts for nothing until the server has said something else.
    pub old_next: bool,
    pub message: String,
    pub midnight: Option<(String, i64)>,
    pub sending: Sending,
    pub sent_fps: f32,
    pub kbps: u32,
    pub encoder: String,
    pub encoder_error: String,
    pub notice: String,
    pub photo_note: Option<(String, i64)>,
    pub pose: Option<Pose>,
    pub pose_at: i64,
    /// The first place we heard of after knowing none.
    pub pose_first: Option<Pose>,
    /// How fast the person walks (two directions, m/s) and turns (degrees a second), as their avatar tells it; when that was last heard, and when it was last much.
    pub pace: [f32; 3],
    pub pace_at: i64,
    pub busy_at: i64,
    /// VRChat's flying mode: then the person's thumbsticks steer the camera.
    pub flying: Option<bool>,
    pub zoom: Option<f32>,
    pub smooth: Option<bool>,
    pub look_at_me: Option<bool>,
    /// The camera is fixed in the world. Nothing here ever switches it on.
    pub lock: Option<bool>,
    pub exposure: Option<f32>,
    pub fly_speed: Option<f32>,
    pub exposure_at: i64,
    /// Whether VRChat plays a camera path, and when it said so.
    pub dolly: Option<(bool, i64)>,
    /// How often the avatar changed.
    pub avatar: u32,
    /// When the path now on screen began (0: none), and how many views in a row were blocked by a wall.
    pub shot_at: i64,
    pub blocked: u32,
    /// The shot last seen to be clear. While `hold` is not 0, viewers keep the picture of that moment: a new shot is not known to be right yet.
    pub clear: i64,
    pub hold: i64,
    /// The person has marked the middle of the crowd.
    pub marked: bool,
    /// Leave this path now; look a little higher or lower.
    pub cut: bool,
    /// Because nothing but a wall or darkness was in the picture.
    pub wall: bool,
    pub aim: f32,
    pub cam_active: bool,
    pub cam_note: String,
    pub way: Way,
    /// Nobody can tell whether the camera moves: the person is asked. And: they answered, or it was seen.
    pub ask_flying: bool,
    pub sure: bool,
    /// VRChat has not said where the camera is, so it cannot be flown without VRC+ yet: it says so when a hand moves it.
    pub nowhere: bool,
    /// The person has not yet read that their camera cannot be flown.
    pub stuck_note: bool,
    /// The last order of the host, as long as it counts. And: it was the host who stopped the camera.
    pub ordered: String,
    pub by_host: bool,
    /// The last few moves of the auto camera, oldest first.
    pub moves: Vec<&'static str>,
    pub ai: crate::ai::AiState,
}

/// More than somebody does who only stands there.
pub fn much(pace: &[f32; 3]) -> bool { pace[0].abs() > 0.15 || pace[1].abs() > 0.15 || pace[2].abs() > 20.0 }

/// What the person asked for.
#[derive(Clone, Default)]
pub struct Wishes {
    pub picked: Option<String>,
    pub window: bool,
    pub style: Style,
    /// Rises with every press of the stop button of the auto camera.
    pub halt: u32,
    /// "Is your camera flying around?"
    pub flies: Option<bool>,
    /// The host's try-out of `pose_glide`, until the program closes.
    pub glide: Option<f64>,
    /// Mark the middle of the crowd.
    pub mark: bool,
    /// AI cameraman switched on (after its own notice).
    pub ai: crate::ai::Who,
    /// Who takes over when the host's AI is gone. Has its own notice; nobody at every start.
    pub backup: crate::ai::Who,
    /// Ask the server to be let in; withdraw or leave.
    pub join: bool,
    pub leave: bool,
}

pub struct Shared {
    pub args: Args,
    pub settings: Mutex<Settings>,
    pub st: Mutex<State>,
    pub wish: Mutex<Wishes>,
    pub frames: Mutex<VecDeque<Arc<Frame>>>,
    pub sound: Mutex<Timeline>,
    pub photos: Mutex<VecDeque<(Vec<u8>, String)>>,
    /// The AI's latest suggestion and when it came.
    pub plan: Mutex<Option<(crate::cameraman::Plan, i64)>>,
    /// Orders of the host by hand, see `Order`.
    pub orders: Mutex<VecDeque<Order>>,
    /// What the lamp next to the clock should say aloud, also while the window is out of sight.
    pub tell: Mutex<VecDeque<&'static str>>,
    /// The person has already said that the program may close.
    pub bye: AtomicBool,
    pub vr: AtomicU32,
    /// Pictures and sound from before this moment may leave this PC; 0: none. Moved on only by `arrive`, many times a second.
    clear: AtomicI64,
    /// For the tray icon, to bring the window up.
    pub ctx: std::sync::OnceLock<eframe::egui::Context>,
    file: Option<String>,
    pub want: AtomicBool,
    pub consent: AtomicBool,
    pub stop: AtomicBool,
}

impl State {
    /// The person walks or turns right now. False when their avatar does not tell.
    pub fn walks(&self, t: i64) -> bool { self.busy_at != 0 && t - self.busy_at < SECOND * 3 / 10 || much(&self.pace) && t - self.pace_at < SECOND }

    /// Whether a picture of this place may leave. None: wait until it is known where we are.
    pub fn may(&self) -> Option<bool> {
        match self.place { Place::Unsure => None, Place::Blind => Some(self.anyway), Place::Here(k) => Some(self.anyway || !k.private()) }
    }

    /// What the server says about us. `good`: it really gets our picture at the moment.
    pub fn hear(&mut self, tally: Tally, good: bool) {
        if good && tally != Tally::Next { self.old_next = false; }
        let tally = if self.old_next && tally == Tally::Next { Tally::Ready } else { tally };
        if tally != self.tally { crate::logln!("tally {tally:?}"); }
        self.tally = tally;
    }

    /// The video line broke and is not up again. Connecting anew is not yet being there.
    pub fn broken(&self) -> bool { matches!(self.sending, Sending::Retry { .. }) || self.dark_at != 0 && self.sending == Sending::Starting }

    /// Keeps the times the big sign needs. Called many times a second by the lamp next to the clock.
    pub fn track(&mut self, wants: bool, t: i64) {
        let on = wants && self.may() == Some(true);
        let dark = on && (self.shut || t - self.pic_at > 3 * SECOND || self.broken());
        if dark && self.dark_at == 0 { self.dark_at = t; }
        if !dark && self.dark_at != 0 { self.dark_was = (t, t - self.dark_at); self.dark_at = 0; }
        if self.stopped || wants && (dark || self.may() != Some(true)) { self.old_next = true; }
        let live = on && self.tally == Tally::Live;
        if live && self.live_at == 0 { (self.live_at, self.off_air) = (t, None); }
        if !live && self.live_at != 0 {
            let long = |since: i64| since >= 15 * SECOND;
            let why = self.dark_at != 0 && long(t - self.dark_at) || t - self.dark_was.0 < 10 * SECOND && long(self.dark_was.1);
            (self.live_at, self.off_air) = (0, on.then_some((t, why)));
        }
        if !on { self.off_air = None; }
    }

    /// Two blocked views in a row: viewers get the card instead of a wall, until a view is clear again.
    pub fn holding(&self) -> bool { self.cam_active && self.blocked >= 2 }

    /// Somebody (the AI, or the check for an empty picture) looked at the shot that began at `shot`.
    pub fn judge(&mut self, shot: i64, blocked: bool) {
        if !self.cam_active || shot == 0 { return; }
        if !blocked { self.blocked = 0; return; }
        self.blocked += 1;
        if self.shot_at == shot { self.cut = true; }
    }
}

impl Shared {
    pub fn new(args: Args, settings: Settings) -> Arc<Shared> {
        let s = Shared {
            args, settings: Mutex::new(settings), st: Default::default(), wish: Default::default(), frames: Default::default(), sound: Default::default(),
            ctx: Default::default(), file: crate::config::server_file(),
            photos: Default::default(), plan: Default::default(), orders: Default::default(), tell: Default::default(), bye: false.into(), vr: AtomicU32::new(0), clear: AtomicI64::new(0), want: false.into(), consent: false.into(), stop: false.into(),
        };
        s.st().db = -90.0;
        Arc::new(s)
    }
    pub fn st(&self) -> MutexGuard<'_, State> { self.st.lock().unwrap_or_else(|e| e.into_inner()) }
    pub fn wish(&self) -> MutexGuard<'_, Wishes> { self.wish.lock().unwrap_or_else(|e| e.into_inner()) }
    pub fn settings(&self) -> MutexGuard<'_, Settings> { self.settings.lock().unwrap_or_else(|e| e.into_inner()) }
    pub fn sound(&self) -> MutexGuard<'_, Timeline> { self.sound.lock().unwrap_or_else(|e| e.into_inner()) }
    pub fn frames(&self) -> MutexGuard<'_, VecDeque<Arc<Frame>>> { self.frames.lock().unwrap_or_else(|e| e.into_inner()) }
    pub fn stopping(&self) -> bool { self.stop.load(Ordering::Relaxed) }
    pub fn vr_pid(&self) -> Option<u32> { match self.vr.load(Ordering::Relaxed) { 0 => None, p => Some(p) } }
    /// The person wants to send. Whether anything may leave right now is `sends`.
    pub fn wants(&self) -> bool { self.want.load(Ordering::Relaxed) && self.consent.load(Ordering::Relaxed) }
    pub fn sends(&self) -> bool { self.wants() && self.clear.load(Ordering::Relaxed) != 0 }
    /// Whether what was seen and heard at this moment may leave. A little later than the clock of the log, because copying a picture takes a moment.
    pub fn may_leave(&self, t: i64) -> bool { self.wants() && t + crate::clock::SECOND / 50 <= self.clear.load(Ordering::Relaxed) }

    /// What the name plate says: what the person typed, or what VRChat's log says about the last open instance. A private one is never named.
    pub fn instance(&self) -> String {
        { let g = self.settings(); let n = crate::config::name(&g.instance, 40); if g.typed && !n.is_empty() { return n; } }
        let st = self.st();
        if st.anyway && matches!(st.place, Place::Here(k) if k.private()) { "Private instance".into() } else { st.plate.clone() }
    }

    /// Begins to send, or asks first if this place is private. There is no other way to begin. Without a picture it opens the camera and begins when there is one.
    pub fn start(&self) {
        if !self.consent.load(Ordering::Relaxed) { return; }
        {
            let mut st = self.st();
            match st.may() {
                None => return,
                Some(false) => { st.card = if st.place == Place::Blind { Card::Blind } else { Card::Sure }; return; }
                Some(true) => {}
            }
            st.notice.clear();
            (st.opening, st.unopened, st.card) = (0, 0, Card::None);
            if self.latest(3).is_none() {
                if st.osc_on { st.opening = now(); } else { st.unopened = now(); }
                return;
            }
            (st.stopped, st.in_at) = (false, 0);
            self.want.store(true, Ordering::Relaxed);
        }
        self.film();
    }

    /// The program films, if that is what the person chose and the camera can be moved at all.
    pub fn film(&self) {
        let style = self.settings().style;
        let stuck = { let mut st = self.st(); st.by_host = false; st.way == Way::Stuck };
        let mut w = self.wish();
        if w.style == Style::Off && !stuck { w.style = style; }
    }

    /// After START, while the camera is not out: begins as soon as there is a picture, gives up after a minute.
    pub fn opened(&self) {
        let at = self.st().opening;
        if at == 0 { return; }
        if self.latest(1).is_some() { self.start(); }
        else if now() - at > 60 * SECOND { crate::logln!("the camera did not come out"); let mut st = self.st(); (st.opening, st.unopened) = (0, now()); }
    }

    /// An order of the host, only while the person sends and lets the program film.
    pub fn order(&self, o: Order) {
        if !self.sends() || self.settings().style == Style::Off { return; }
        crate::logln!("the host orders: {o:?}");
        self.orders.lock().unwrap_or_else(|e| e.into_inner()).push_back(o);
    }

    pub fn say(&self, what: &'static str) { self.tell.lock().unwrap_or_else(|e| e.into_inner()).push_back(what); }

    /// The person said yes for the place they were asked about. If they have moved on meanwhile, it means nothing.
    pub fn anyway(&self, visit: u32) {
        {
            let mut st = self.st();
            st.card = Card::None;
            if st.visit != visit { return; }
            st.anyway = true;
        }
        crate::logln!("sends from here although it may be private: the person said yes");
        self.start();
    }

    /// What the log says about where we are. `read`: everything it said before this moment is known. Called many times a second: when these
    /// calls stop, or the place is not known or private, nothing more leaves. A private place ends the sending, it does not only pause it.
    pub fn arrive(&self, place: Place, visit: u32, read: Option<i64>) {
        {
            let mut st = self.st();
            if visit != st.visit { st.anyway = false; if st.card != Card::Stopped { st.card = Card::None; } }
            if place != st.place { crate::logln!("place: {}", match place { Place::Unsure => "not known", Place::Blind => "the log says nothing", Place::Here(k) if k.private() => "private", _ => "not private" }); }
            (st.place, st.visit) = (place, visit);
            let may = st.may();
            if may != Some(true) { self.clear.store(0, Ordering::Relaxed); st.opening = 0; } else if let Some(t) = read { self.clear.store(t, Ordering::Relaxed); }
            if may == Some(true) && st.card != Card::None { st.card = Card::None; }
            if may != Some(false) || !self.want.swap(false, Ordering::Relaxed) { return; }
            (st.stopped, st.card) = (true, Card::Stopped);
            st.notice.clear();
        }
        crate::logln!("stopped by itself");
        self.photos.lock().unwrap_or_else(|e| e.into_inner()).clear();
        self.still();
    }
    /// The camera stops. In a private place VRChat gets no more messages from this moment on, else only what brings the camera home: see `last` in oscio.rs.
    pub fn still(&self) { let mut w = self.wish(); w.style = Style::Off; w.halt += 1; }
    /// Stops sending. A reason is shown to the person.
    pub fn halt(&self, why: &str) {
        let was = self.want.swap(false, Ordering::Relaxed);
        if was { self.still(); }
        let mut st = self.st();
        (st.stopped, st.card, st.opening) = (false, Card::None, 0);
        if was || !why.is_empty() { st.notice = why.into(); }
    }

    /// Where the server is: the command line, what was typed in, server.txt next to the program, or what this program was built for.
    pub fn server(&self) -> String {
        if !self.args.server.is_empty() { return self.args.server.clone(); }
        crate::config::server_address(&self.settings().server).or_else(|| self.file.clone()).or_else(crate::config::built_in).unwrap_or_default()
    }
    pub fn save(&self) {
        let g = self.settings().clone();
        if let Err(e) = g.save(&self.args) { crate::logln!("settings not saved: {e}"); }
    }

    /// The newest picture, unless it is older than `max_age` seconds.
    pub fn latest(&self, max_age: i64) -> Option<Arc<Frame>> {
        self.frames().back().filter(|f| crate::clock::now() - f.t < max_age * crate::clock::SECOND).cloned()
    }

    /// The newest picture that may leave this PC. Everything but the video itself goes out through here.
    pub fn leaving(&self, max_age: i64) -> Option<Arc<Frame>> {
        self.frames().iter().rev().find(|f| self.may_leave(f.t)).filter(|f| crate::clock::now() - f.t < max_age * crate::clock::SECOND).cloned()
    }

    /// Queues the current picture as a postcard. Only while sending: that is when everybody has been told.
    pub fn take_photo(&self, asked_by_director: bool) {
        if asked_by_director && !self.settings().photos { return; }
        let note = if !self.sends() { "Photos work while you are sending." }
        else if let Some(f) = self.leaving(2) {
            let caption = self.instance();
            let mut q = self.photos.lock().unwrap_or_else(|e| e.into_inner());
            if q.len() < 4 {
                q.push_back((f.nv12.clone(), caption));
                if asked_by_director { "The host took a photo." } else { "Photo on its way to the host." }
            } else { "Wait a moment, photos are still being sent." }
        } else { "There is no picture to photograph." };
        self.st().photo_note = Some((note.into(), crate::clock::now()));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::place::Kind;

    const OPEN: Place = Place::Here(Kind::FriendsPlus);
    const PRIVATE: Place = Place::Here(Kind::InvitePlus);

    /// Agreed to the first page, with a picture a second old and one of right now.
    fn program() -> Arc<Shared> {
        let s = Shared::new(Args::default(), Settings::default());
        s.consent.store(true, Ordering::Relaxed);
        for t in [now() - SECOND, now()] { s.frames().push_back(Arc::new(Frame { t, nv12: vec![] })); }
        s
    }
    fn at(s: &Shared, p: Place, visit: u32) { s.arrive(p, visit, Some(now() + SECOND)); }
    /// (sends, wants, card)
    fn is(s: &Shared) -> (bool, bool, Card) { (s.sends(), s.wants(), s.st().card) }

    #[test]
    fn a_private_instance_stops_the_camera() {
        let s = program();
        s.start();
        assert!(!s.wants(), "nothing is known about the place yet");
        at(&s, OPEN, 1);
        s.start();
        assert_eq!(is(&s), (true, true, Card::None));
        assert!(s.leaving(2).is_some());
        s.wish().style = Style::Party;
        s.photos.lock().unwrap().push_back((vec![], String::new()));
        at(&s, PRIVATE, 2);
        assert_eq!(is(&s), (false, false, Card::Stopped));
        assert!(s.leaving(9).is_none() && s.photos.lock().unwrap().is_empty() && s.wish().style == Style::Off && s.st().stopped);
        s.take_photo(true);
        assert!(s.photos.lock().unwrap().is_empty());
        // Nothing but the person starts it again.
        for _ in 0..9 { at(&s, PRIVATE, 2); }
        assert!(!s.wants());
        // Back: it is offered, not done.
        at(&s, Place::Unsure, 2);
        at(&s, OPEN, 3);
        assert_eq!(is(&s), (false, false, Card::None));
        assert!(s.st().stopped);
        s.start();
        assert!(s.sends() && !s.st().stopped);
    }

    #[test]
    fn start_opens_the_camera_first() {
        let s = program();
        s.frames().clear();
        s.start();
        assert_eq!((is(&s), s.st().opening), ((false, false, Card::None), 0), "nothing is known about the place yet");
        at(&s, OPEN, 1);
        s.start();
        assert!(!s.wants() && s.st().opening == 0 && s.st().unopened != 0, "no OSC: only said");
        s.st().osc_on = true;
        s.start();
        assert!(!s.wants() && s.st().opening != 0);
        s.opened();
        assert!(!s.wants(), "still no picture");
        s.frames().push_back(Arc::new(Frame { t: now(), nv12: vec![] }));
        s.opened();
        assert!(s.wants() && s.st().opening == 0);
        // Whatever stops it also ends the waiting for the camera.
        for stop in [|s: &Shared| s.halt(""), |s: &Shared| at(s, PRIVATE, 2)] {
            s.halt("");
            at(&s, OPEN, 1);
            s.frames().clear();
            s.start();
            assert!(s.st().opening != 0);
            stop(&s);
            s.frames().push_back(Arc::new(Frame { t: now(), nv12: vec![] }));
            s.opened();
            assert!(!s.wants());
        }
        // Too late: the person presses again.
        at(&s, OPEN, 3);
        s.frames().clear();
        s.st().opening = now() - 61 * SECOND;
        s.opened();
        assert!(!s.wants() && s.st().opening == 0 && s.st().unopened != 0);
    }

    #[test]
    fn orders_only_while_the_program_films() {
        let s = program();
        let n = |s: &Shared| s.orders.lock().unwrap().len();
        s.order(Order::Go);
        at(&s, OPEN, 1);
        s.order(Order::Go);
        assert_eq!(n(&s), 0, "nothing is sent");
        s.start();
        s.settings().style = Style::Off;
        s.order(Order::Go);
        assert_eq!(n(&s), 0, "the person holds the camera");
        s.settings().style = Style::Gentle;
        s.order(Order::Go);
        assert_eq!(n(&s), 1);
    }

    #[test]
    fn stopping_reaches_the_camera() {
        let s = program();
        at(&s, OPEN, 1);
        for (i, stop) in [|s: &Shared| s.halt(""), |s: &Shared| at(s, PRIVATE, 2)].into_iter().enumerate() {
            s.start();
            let was = s.wish().halt;
            stop(&s);
            let w = s.wish();
            assert!(w.halt == was + 1 && w.style == Style::Off, "{i}");
        }
    }

    #[test]
    fn a_private_instance_is_never_named() {
        let s = program();
        s.settings().instance = "old name".into();
        assert_eq!(s.instance(), "", "a name from an earlier version does not count as typed");
        s.st().plate = "Some Bar #7".into();
        at(&s, OPEN, 1);
        assert_eq!(s.instance(), "Some Bar #7");
        at(&s, PRIVATE, 2);
        assert_eq!(s.instance(), "Some Bar #7", "nothing new is told");
        s.st().anyway = true;
        assert_eq!(s.instance(), "Private instance");
        s.settings().typed = true;
        assert_eq!(s.instance(), "old name");
    }

    #[test]
    fn an_old_next_counts_for_nothing() {
        let mut st = State { place: OPEN, sending: Sending::On, pic_at: SECOND, ..Default::default() };
        let says = |st: &mut State, x, good| { st.track(true, SECOND); st.hear(x, good); st.tally };
        assert_eq!((says(&mut st, Tally::Ready, true), says(&mut st, Tally::Next, true), says(&mut st, Tally::Live, true)), (Tally::Ready, Tally::Next, Tally::Live));
        // Into a private instance while on the screen by hand, and back: the server goes on saying "next", but only the host can do it.
        for away in [|st: &mut State| { st.stopped = true; st.track(false, SECOND); st.stopped = false; }, |st: &mut State| { st.sending = Sending::Retry { at: 0, why: String::new() }; st.track(true, SECOND); st.sending = Sending::On; }] {
            away(&mut st);
            assert_eq!(says(&mut st, Tally::Off, false), Tally::Off, "not yet there again");
            for _ in 0..5 { assert_eq!(says(&mut st, Tally::Next, true), Tally::Ready); }
            assert_eq!((says(&mut st, Tally::Live, true), says(&mut st, Tally::Next, true)), (Tally::Live, Tally::Next), "the host showed it: now its word counts again");
        }
    }

    #[test]
    fn times_for_the_sign() {
        let mut st = State { place: OPEN, tally: Tally::Live, sending: Sending::On, pic_at: 100 * SECOND, ..Default::default() };
        let at = |s: i64| s * SECOND;
        st.track(true, at(101));
        assert_eq!((st.live_at, st.dark_at), (at(101), 0));
        assert!({ let mut st = State { shut: true, ..st.clone() }; st.track(true, at(101)); st.dark_at != 0 }, "closed, though VRChat still shares a picture");
        st.track(true, at(104));
        assert_eq!(st.dark_at, at(104), "no picture for more than 3 s");
        st.tally = Tally::Ready;
        st.track(true, at(120));
        assert_eq!((st.live_at, st.off_air), (0, Some((at(120), true))));
        st.pic_at = at(121);
        st.track(true, at(121));
        assert_eq!((st.dark_at, st.dark_was), (0, (at(121), 17 * SECOND)));
        st.tally = Tally::Live;
        st.track(true, at(122));
        assert_eq!(st.off_air, None);
        st.tally = Tally::Off;
        st.dark_was = (0, 0);
        st.track(true, at(123));
        assert_eq!(st.off_air, Some((at(123), false)));
        st.pic_at = at(200);
        for (sending, dark) in [(Sending::Starting, false), (Sending::Retry { at: 0, why: String::new() }, true), (Sending::Starting, true), (Sending::On, false)] { st.sending = sending; st.track(true, at(200)); assert_eq!(st.dark_at != 0, dark, "{:?}", st.sending); }
        st.track(false, at(124));
        assert_eq!(st.off_air, None, "the person stopped it: nothing to explain");
    }

    #[test]
    fn send_anyway_holds_for_one_visit() {
        let s = program();
        at(&s, PRIVATE, 7);
        s.start();
        assert_eq!(is(&s), (false, false, Card::Sure), "START in a private instance asks");
        s.anyway(6);
        assert_eq!(is(&s), (false, false, Card::None), "a yes for another instance is worth nothing");
        s.start();
        s.anyway(7);
        assert_eq!(is(&s), (false, true, Card::None), "from the next look at the log on");
        at(&s, PRIVATE, 7);
        assert!(s.sends());
        s.halt("");
        s.start();
        at(&s, PRIVATE, 7);
        assert!(s.sends(), "asked once for this visit");
        at(&s, PRIVATE, 8);
        assert_eq!(is(&s), (false, false, Card::Stopped), "the next one asks again, also the same instance joined again");
        s.start();
        at(&s, OPEN, 9);
        assert_eq!(is(&s), (false, false, Card::None), "the question is gone with the instance");
        at(&s, Place::Here(Kind::Unknown), 10);
        s.start();
        assert_eq!(s.st().card, Card::Sure);
    }

    #[test]
    fn between_two_instances() {
        let s = program();
        at(&s, OPEN, 1);
        s.start();
        at(&s, Place::Unsure, 1);
        assert_eq!(is(&s), (false, true, Card::None), "waits");
        assert!(s.leaving(9).is_none());
        at(&s, Place::Here(Kind::Public), 2);
        assert!(s.sends(), "and goes on where it may");
        at(&s, Place::Unsure, 2);
        at(&s, PRIVATE, 3);
        assert_eq!(is(&s), (false, false, Card::Stopped));
    }

    #[test]
    fn without_a_log_the_person_decides() {
        let s = program();
        at(&s, Place::Blind, 1);
        s.start();
        assert_eq!(is(&s), (false, false, Card::Blind));
        s.anyway(1);
        at(&s, Place::Blind, 1);
        assert!(s.sends());
        at(&s, PRIVATE, 2);
        assert_eq!(is(&s), (false, false, Card::Stopped), "as soon as there is a log it counts");
        at(&s, OPEN, 3);
        s.start();
        at(&s, Place::Blind, 4);
        assert_eq!(is(&s), (false, false, Card::Stopped), "lost on the way");
    }

    #[test]
    fn only_what_the_log_has_covered() {
        let s = program();
        let t = now();
        s.arrive(OPEN, 1, Some(t - SECOND / 2));
        s.start();
        assert!(s.leaving(9).unwrap().t < t - SECOND / 2, "the newest picture is younger than the last look at the log");
        assert!(!s.may_leave(t) && !s.may_leave(t - SECOND / 2) && s.may_leave(t - SECOND * 52 / 100));
        s.arrive(OPEN, 1, None);
        assert!(!s.may_leave(t), "half a line: nothing new is let out");
        s.arrive(OPEN, 1, Some(t + SECOND));
        assert!(s.may_leave(t));
    }
}
