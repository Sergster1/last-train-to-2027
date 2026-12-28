//! What the threads and the window know about each other.
use crate::cameraman::{Pose, Style};
use crate::config::{Args, Settings};
use crate::join::Join;
use crate::place::Place;
use crate::sound::Timeline;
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
    /// The server makes its own previews most of the time.
    pub no_preview: bool,
    /// The host lets this camera use their AI at the moment.
    pub host_ai: bool,
    pub hello: Option<Hello>,
    /// For counting passengers: the server's key to scramble instances with, and the address of its radio.
    pub radio: Option<(String, String)>,
    pub aboard: Aboard,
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
    pub tally: Tally,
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
    pub zoom: Option<f32>,
    pub smooth: Option<bool>,
    pub exposure: Option<f32>,
    pub fly_speed: Option<f32>,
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
    pub aim: f32,
    pub cam_active: bool,
    pub cam_note: String,
    /// The last few moves of the auto camera, oldest first.
    pub moves: Vec<&'static str>,
    pub ai: crate::ai::AiState,
}

/// What the person asked for.
#[derive(Clone, Default)]
pub struct Wishes {
    pub picked: Option<String>,
    pub window: bool,
    pub style: Style,
    /// Rises with every press of the stop button of the auto camera.
    pub halt: u32,
    pub open_camera: bool,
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
    /// Whether a picture of this place may leave. None: wait until it is known where we are.
    pub fn may(&self) -> Option<bool> {
        match self.place { Place::Unsure => None, Place::Blind => Some(self.anyway), Place::Here(k) => Some(self.anyway || !k.private()) }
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
            photos: Default::default(), plan: Default::default(), vr: AtomicU32::new(0), clear: AtomicI64::new(0), want: false.into(), consent: false.into(), stop: false.into(),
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

    /// Begins to send, or asks first if this place is private. There is no other way to begin.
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
            (st.card, st.stopped) = (Card::None, false);
            self.want.store(true, Ordering::Relaxed);
        }
        let style = self.settings().style;
        let mut w = self.wish();
        if w.style == Style::Off { w.style = style; }
    }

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
            if may != Some(true) { self.clear.store(0, Ordering::Relaxed); } else if let Some(t) = read { self.clear.store(t, Ordering::Relaxed); }
            if may == Some(true) && st.card != Card::None { st.card = Card::None; }
            if may != Some(false) || !self.want.swap(false, Ordering::Relaxed) { return; }
            (st.stopped, st.card) = (true, Card::Stopped);
            st.notice.clear();
        }
        crate::logln!("stopped by itself");
        self.photos.lock().unwrap_or_else(|e| e.into_inner()).clear();
        self.wish().style = Style::Off;
    }
    /// Stops sending. A reason is shown to the person.
    pub fn halt(&self, why: &str) {
        let was = self.want.swap(false, Ordering::Relaxed);
        // Nobody watches any more: the camera goes back to the person.
        if was { self.wish().style = Style::Off; }
        let mut st = self.st();
        (st.stopped, st.card) = (false, Card::None);
        if was || !why.is_empty() { st.notice = why.into(); }
    }

    /// Where the server is: the command line, server.txt next to the program, or what was typed in.
    pub fn server(&self) -> String {
        if !self.args.server.is_empty() { return self.args.server.clone(); }
        self.file.clone().or_else(|| crate::config::server_address(&self.settings().server)).unwrap_or_default()
    }
    pub fn server_is_given(&self) -> bool { !self.args.server.is_empty() || self.file.is_some() }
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
            let caption = crate::config::name(&self.settings().instance, 40);
            let mut q = self.photos.lock().unwrap_or_else(|e| e.into_inner());
            if q.len() < 4 {
                q.push_back((f.nv12.clone(), caption));
                if asked_by_director { "The director took a photo." } else { "Photo on its way to the director." }
            } else { "Wait a moment, photos are still being sent." }
        } else { "There is no picture to photograph." };
        self.st().photo_note = Some((note.into(), crate::clock::now()));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::clock::{SECOND, now};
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
