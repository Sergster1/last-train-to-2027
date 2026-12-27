//! What the threads and the window know about each other.
use crate::cameraman::{Pose, Style};
use crate::config::{Args, Settings};
use crate::join::Join;
use crate::sound::Timeline;
use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};

pub struct Frame { pub t: i64, pub nv12: Vec<u8> }

#[derive(Clone, Copy, PartialEq, Debug, Default)]
pub enum Tally { #[default] Off, Ready, Next, Live }

#[derive(Clone, PartialEq, Debug, Default)]
pub enum Server { /** No address known. */ #[default] Nowhere, /** Not accepted yet. */ Outside, Trying, Ok, BadTicket, SwitchedOff, Away(String) }

#[derive(Clone, PartialEq, Debug, Default)]
pub enum Sending { #[default] Off, Starting, On, Retry { at: i64, why: String } }

#[derive(Clone, PartialEq, Debug, Default)]
pub enum Source { #[default] None, Spout(String), Window }

#[derive(Clone, PartialEq, Debug, Default)]
pub enum ReadBack { #[default] None, Port, Query, Taken }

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
    /// For the tray icon, to bring the window up.
    pub ctx: std::sync::OnceLock<eframe::egui::Context>,
    file: Option<String>,
    pub want: AtomicBool,
    pub consent: AtomicBool,
    pub stop: AtomicBool,
}

impl State {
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
            photos: Default::default(), plan: Default::default(), vr: AtomicU32::new(0), want: false.into(), consent: false.into(), stop: false.into(),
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
    pub fn wants(&self) -> bool { self.want.load(Ordering::Relaxed) && self.consent.load(Ordering::Relaxed) }

    pub fn start(&self) {
        if self.consent.load(Ordering::Relaxed) {
            self.st().notice.clear();
            self.want.store(true, Ordering::Relaxed);
            let style = self.settings().style;
            let mut w = self.wish();
            if w.style == Style::Off { w.style = style; }
        }
    }
    /// Stops sending. A reason is shown to the person.
    pub fn halt(&self, why: &str) {
        let was = self.want.swap(false, Ordering::Relaxed);
        // Nobody watches any more: the camera goes back to the person.
        if was { self.wish().style = Style::Off; }
        if was || !why.is_empty() { self.st().notice = why.into(); }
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

    /// Queues the current picture as a postcard. Only while sending: that is when everybody has been told.
    pub fn take_photo(&self, asked_by_director: bool) {
        if asked_by_director && !self.settings().photos { return; }
        let note = if !self.wants() { "Photos work while you are sending." }
        else if let Some(f) = self.latest(2) {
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
