//! The backup player: when the station sends nothing or only silence, our own music takes its place until the station is back.
//! It writes run/backup.json, from which lost.rs shows "Signal lost" and the song.
//!
//! The render thread only looks at the loudness of every frame and, during an outage, takes samples from a ring. Three other
//! threads do the slow work: the desk (files in run/, all the time, four looks a second), and during an outage the scout,
//! which measures the next song from end to end, and the deck, which decodes the present one.

use crate::consts::{smooth, FPS, RATE, SAMPLES};
use crate::mix::{db, gain, HighPass};
use crate::source::{end, shell};
use crate::tune::{self, Tune};
use serde_json::{json, Value};
use std::collections::{HashMap, HashSet, VecDeque};
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdout};
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering::Relaxed};
use std::sync::mpsc::{channel, sync_channel, Receiver, RecvTimeoutError, Sender};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant, SystemTime};

const fn frames(seconds: u32) -> u32 {
    seconds * FPS as u32
}

/// Below this a frame is silence, dBFS.
const SILENCE: f32 = -60.0;
/// So long the station may be silent, and so long it must play to have the air back.
const PATIENCE: u32 = frames(20);
const PROOF: u32 = frames(10);
/// After so much silence we look for music already.
const PREPARE: u32 = frames(8);
/// A pause of the station that does not count as a new outage while it is proving itself.
const PAUSE: u32 = frames(2);
const TEST: u32 = frames(30);
const FADE_IN: f64 = 2.0;
const FADE_OUT: f64 = 3.0;

/// How loud we take the station to be until we have heard it, by this file's measure.
const LEVEL: f32 = -18.5;
/// Our own tune stays below that: it is there so that nobody thinks the stream is dead.
const TUNE_BELOW: f32 = 4.0;
const CEILING: f32 = -1.0;

/// Pairs decoded ahead, and the least a song must have.
const AHEAD: usize = 12 * RATE;
const SHORTEST: usize = 5 * RATE;
/// More of a song than this is not measured.
const LONGEST: usize = 20 * 60 * RATE;
/// Short fades that hide the ends of songs.
const EDGE: usize = RATE / 100;
/// A decoder that keeps us waiting so long is ended.
const STUCK: Duration = Duration::from_secs(if cfg!(test) { 2 } else { 10 });
const KINDS: [&str; 6] = ["mp3", "ogg", "oga", "opus", "wav", "flac"];

// ---------------------------------------------------------------------------------------------------------------- the ear

/// Decides from single frames whether the station is there.
#[derive(Default)]
struct Ear {
    /// Frames in which nothing arrived. Only a station that has proved itself makes us forget them, so one that
    /// comes and goes every few seconds counts as lost too.
    missing: u32,
    /// Frames of silence that did arrive, in one piece. Music may be quiet; the next sound makes us forget them.
    hush: u32,
    sound: u32,
}

impl Ear {
    fn hear(&mut self, sent: bool, music: &[f32]) {
        let loud = sent && music.iter().map(|x| x * x).sum::<f32>() > gain(SILENCE).powi(2) * music.len() as f32;
        if loud {
            self.hush = 0;
            self.sound = self.sound.saturating_add(1);
            if self.sound >= PROOF {
                self.missing = 0;
            }
        } else if sent {
            self.hush = self.hush.saturating_add(1);
            if self.hush > PAUSE {
                self.sound = 0;
            }
        } else {
            self.missing = self.missing.saturating_add(1);
            self.sound = 0;
        }
    }

    fn quiet(&self) -> u32 {
        self.missing.saturating_add(self.hush)
    }
}

// ------------------------------------------------------------------------------------------------------- the render thread

#[derive(Clone, Copy, PartialEq, Debug)]
enum Air {
    Station,
    Lost,
    /// Played by hand, with the frames still to go.
    Test(u32),
}

/// What to call the music on the screen. Both empty: our own tune.
#[derive(Clone, Default, PartialEq, Debug)]
struct Song {
    title: String,
    artist: String,
    /// Name of the file, empty for our own tune.
    file: String,
}

enum Say {
    On { song: Song, level: f32, test: bool },
    /// A song has begun, also when the sign has gone already.
    Aired(String),
    Off(f32),
    /// The deck is gone, and what it had chosen but not played counts as unplayed.
    Stopped,
}

#[derive(Default)]
struct Switches {
    off: AtomicBool,
    test: AtomicBool,
    songs: AtomicUsize,
}

/// Belongs to the render thread and never waits there.
pub struct Backup {
    desk: Option<Desk>,
    ear: Ear,
    air: Air,
    /// How far our music is in: 0 the station alone, 1 ours alone.
    at: f64,
    /// The station went away again before our music had quite gone.
    relapse: bool,
    test: bool,
    deck: Option<Deck>,
    song: Song,
    /// The station's usual loudness, over its last minute of music.
    level: f32,
    heard: u32,
    buf: Vec<f32>,
}

/// The render thread's end of the line to the desk.
struct Desk {
    say: Sender<Say>,
    switches: Arc<Switches>,
    shop: Arc<Shop>,
}

impl Backup {
    /// Does nothing at all: offline renders and tests.
    pub fn none() -> Backup {
        Backup {
            desk: None,
            ear: Ear::default(),
            air: Air::Station,
            at: 0.0,
            relapse: false,
            test: false,
            deck: None,
            song: Song::default(),
            level: LEVEL,
            heard: 0,
            buf: vec![0.0; SAMPLES * 2],
        }
    }

    /// `run` is the folder of the live data, `music` the one with the songs. Call it before anybody reads backup.json:
    /// what an earlier run left there is taken down first.
    pub fn open(run: &Path, music: PathBuf) -> Backup {
        Backup::with(run, music, "ffmpeg")
    }

    fn with(run: &Path, music: PathBuf, ffmpeg: &str) -> Backup {
        let mut b = Backup::none();
        let old: Value = std::fs::read(run.join("backup.json")).ok().and_then(|s| serde_json::from_slice(&s).ok()).unwrap_or_default();
        if let Some(l) = old["level"].as_f64().filter(|l| (-50.0..0.0).contains(l)) {
            b.level = l as f32;
        }
        if old["on"] == true && old["test"] != true {
            // We were started again in the middle of an outage: five seconds are enough to see that it goes on.
            b.ear.missing = PATIENCE - frames(5);
        }
        let played = old["played"].as_array().into_iter().flatten().filter_map(|v| v.as_str().map(String::from)).collect();
        let shop = Arc::new(Shop { dir: music, ffmpeg: ffmpeg.into(), memory: Mutex::new(Memory { played, ..Memory::default() }) });
        let switches = Arc::new(Switches::default());
        let paper = Paper { path: run.join("backup.json"), run: run.into(), shop: shop.clone(), switches: switches.clone() };
        paper.look();
        paper.write(None, b.level, false);
        let (say, rx) = channel();
        let desk = std::thread::Builder::new().name("backup desk".into()).spawn(move || paper.keep(rx));
        match desk {
            Ok(_) => b.desk = Some(Desk { say, switches, shop }),
            Err(e) => eprintln!("backup: {e}"),
        }
        b
    }

    /// Our music is on the air instead of the station's.
    pub fn on(&self) -> bool {
        self.air != Air::Station
    }

    /// One frame. `music` is what the station gave, `sent` whether it gave anything, `loudness` that of its last seconds.
    /// As long as the station plays, `music` is not touched.
    pub fn frame(&mut self, music: &mut [f32], sent: bool, loudness: Option<f32>) {
        let Some(desk) = &self.desk else { return };
        self.ear.hear(sent, music);
        if self.at == 0.0 && self.ear.sound > frames(3) {
            if let Some(l) = loudness {
                self.heard = (self.heard + 1).min(frames(60));
                self.level += (l - self.level) / self.heard as f32;
            }
        }
        let off = desk.switches.off.load(Relaxed);
        if desk.switches.test.swap(false, Relaxed) {
            if off || self.on() {
                eprintln!("backup: no test, {}", if off { "it is switched off" } else { "the music is already playing" });
            } else {
                self.test = true;
            }
        }
        self.test &= !off;

        let quiet = self.ear.quiet();
        let wanted = self.on() || self.at > 0.0 || !off && (self.test || quiet >= PREPARE);
        if wanted && self.deck.is_none() {
            self.deck = Deck::start(desk.shop.clone(), self.level);
        } else if !wanted && self.deck.take().is_some() {
            let _ = desk.say.send(Say::Stopped);
        }

        let before = self.air;
        self.air = match before {
            _ if off => Air::Station,
            Air::Lost if self.ear.sound >= PROOF => Air::Station,
            Air::Test(1) if quiet < PATIENCE => Air::Station,
            Air::Test(1) => Air::Lost,
            Air::Test(n) => Air::Test(n - 1),
            Air::Station if self.at > 0.0 && self.relapse && !sent => Air::Lost,
            Air::Station if quiet >= PATIENCE && self.ready() => Air::Lost,
            Air::Station if self.test && self.ready() => Air::Test(TEST),
            as_before => as_before,
        };
        if self.air != Air::Station {
            self.test = false;
            self.relapse = self.air == Air::Lost;
        }
        if !self.on() && before != Air::Station {
            let _ = desk.say.send(Say::Off(self.level));
        }

        let from = self.at;
        self.at = (from + if self.on() { 1.0 / (FADE_IN * FPS) } else { -1.0 / (FADE_OUT * FPS) }).clamp(0.0, 1.0);
        if from == 0.0 && self.at == 0.0 {
            return;
        }
        let mut news = self.on() && (before == Air::Station || matches!(before, Air::Test(_)) && self.air == Air::Lost);
        if let Some(d) = &mut self.deck {
            if let Some(s) = d.take(&mut self.buf) {
                let _ = desk.say.send(Say::Aired(s.file.clone()));
                news |= self.on();
                self.song = s;
            }
        } else {
            self.buf.fill(0.0);
        }
        if news {
            let _ = desk.say.send(Say::On { song: self.song.clone(), level: self.level, test: matches!(self.air, Air::Test(_)) });
        }
        // The two parts always add up to one, so the sum cannot be louder than the louder of them.
        let (a, b) = (smooth(from), smooth(self.at));
        for (i, (m, o)) in music.chunks_exact_mut(2).zip(self.buf.chunks_exact(2)).enumerate() {
            let g = a + (b - a) * (i + 1) as f32 / SAMPLES as f32;
            m[0] = m[0] * (1.0 - g) + o[0] * g;
            m[1] = m[1] * (1.0 - g) + o[1] * g;
        }
    }

    fn ready(&self) -> bool {
        self.deck.as_ref().is_some_and(|d| d.seconds() > 2.0)
    }

    /// For status.json.
    pub fn status(&self) -> Value {
        let Some(desk) = &self.desk else { return json!({"state": "none"}) };
        let state = match self.air {
            Air::Lost => "playing",
            Air::Test(_) => "test",
            Air::Station if self.at > 0.0 => "fading out",
            Air::Station if desk.switches.off.load(Relaxed) => "switched off",
            Air::Station if self.deck.is_some() => "getting ready",
            Air::Station => "waiting",
        };
        let song = match (self.on(), self.song.file.as_str()) {
            (false, _) => None,
            (true, "") => Some("our own tune"),
            (true, f) => Some(f),
        };
        json!({"state": state, "song": song, "songs": desk.switches.songs.load(Relaxed),
            "station_quiet": self.ear.quiet() / FPS as u32, "station_level": (self.level as f64 * 10.0).round() / 10.0})
    }
}

// ------------------------------------------------------------------------------------------------------------- the desk

/// Which songs were played, which could not be, and how loud they are.
#[derive(Default)]
struct Memory {
    /// Every name once, until all have had their turn.
    played: Vec<String>,
    /// Taken by the deck, not heard yet, and whether `played` counts it already (not one from the round before).
    chosen: Vec<(String, bool)>,
    bad: HashSet<Stamp>,
    known: HashMap<Stamp, Found>,
}

/// A file as it was when we looked at it.
type Stamp = (String, u64, Option<SystemTime>);

struct Shop {
    dir: PathBuf,
    ffmpeg: String,
    memory: Mutex<Memory>,
}

impl Memory {
    fn heard(&self) -> Vec<&String> {
        self.played.iter().filter(|n| !self.chosen.iter().any(|c| c.1 && c.0 == **n)).collect()
    }

    fn forget(&mut self, name: &str) {
        self.played.retain(|n| n != name);
        self.chosen.retain(|c| c.0 != name);
    }
}

impl Shop {
    fn memory(&self) -> std::sync::MutexGuard<'_, Memory> {
        lock(&self.memory)
    }

    fn list(&self) -> Vec<Stamp> {
        let Ok(dir) = std::fs::read_dir(&self.dir) else { return Vec::new() };
        let mut all: Vec<Stamp> = dir
            .flatten()
            .filter_map(|e| {
                // A name we could not write down could not be played by that name either.
                let name = e.file_name().into_string().ok()?;
                let kind = Path::new(&name).extension()?.to_str()?.to_ascii_lowercase();
                let m = std::fs::metadata(e.path()).ok()?;
                (!name.starts_with('.') && KINDS.contains(&kind.as_str()) && m.is_file()).then(|| (name, m.len(), m.modified().ok()))
            })
            .collect();
        all.sort();
        all
    }

    /// A song that has not had its turn, and takes note of it.
    fn choose(&self, random: &mut u64) -> Option<Stamp> {
        let all = self.list();
        let mut m = self.memory();
        let good: Vec<&Stamp> = all.iter().filter(|s| !m.bad.contains(s)).collect();
        let mut free: Vec<&Stamp> = good.iter().copied().filter(|s| !m.played.contains(&s.0)).collect();
        if free.is_empty() {
            // Everybody has had a turn: from the start, but not with the one just heard.
            let last = m.played.last().cloned();
            m.played.clear();
            m.chosen.iter_mut().for_each(|c| c.1 = false);
            let other = |s: &&Stamp| Some(&s.0) != last.as_ref();
            free = good.iter().copied().filter(|s| other(s) && !m.chosen.iter().any(|c| c.0 == s.0)).collect();
            if free.is_empty() {
                free = good.iter().copied().filter(other).collect();
            }
            if free.is_empty() {
                free = good;
            }
        }
        *random ^= *random << 13;
        *random ^= *random >> 7;
        *random ^= *random << 17;
        let pick = free.get((*random % free.len().max(1) as u64) as usize).copied()?.clone();
        m.played.push(pick.0.clone());
        m.chosen.push((pick.0.clone(), true));
        Some(pick)
    }
}

/// Keeps the files in run/.
struct Paper {
    path: PathBuf,
    run: PathBuf,
    shop: Arc<Shop>,
    switches: Arc<Switches>,
}

impl Paper {
    fn look(&self) {
        self.switches.off.store(self.run.join("backup_off").exists(), Relaxed);
        let test = self.run.join("backup_test");
        // Only once: one that cannot be removed would play for ever.
        if test.exists() && std::fs::remove_file(&test).is_ok() {
            self.switches.test.store(true, Relaxed);
        }
    }

    fn write(&self, song: Option<&Song>, level: f32, test: bool) {
        let mut v = json!({"on": song.is_some(), "level": (level as f64 * 100.0).round() / 100.0, "played": self.shop.memory().heard()});
        if let Some(s) = song {
            v["title"] = json!(s.title);
            v["artist"] = json!(s.artist);
            v["file"] = json!(s.file);
            v["test"] = json!(test);
        }
        let tmp = self.path.with_extension("tmp");
        if let Err(e) = std::fs::write(&tmp, v.to_string()).and_then(|_| std::fs::rename(&tmp, &self.path)) {
            eprintln!("{}: {e}", self.path.display());
        }
    }

    fn keep(self, rx: Receiver<Say>) {
        let mut counted: Option<Instant> = None;
        loop {
            match rx.recv_timeout(Duration::from_millis(250)) {
                Ok(Say::On { song, level, test }) => {
                    let what = if song.file.is_empty() { "our own tune" } else { &song.file };
                    eprintln!("backup: {} {what}", if test { "test with" } else { "playing" });
                    self.write(Some(&song), level, test);
                }
                Ok(Say::Aired(name)) => {
                    let mut m = self.shop.memory();
                    if let Some(i) = m.chosen.iter().position(|c| c.0 == name) {
                        m.chosen.remove(i);
                    }
                }
                Ok(Say::Off(level)) => {
                    eprintln!("backup: back to the station");
                    self.write(None, level, false);
                }
                Ok(Say::Stopped) => {
                    let mut m = self.shop.memory();
                    m.played = m.heard().into_iter().cloned().collect();
                    m.chosen.clear();
                    m.bad.clear(); // perhaps the fault was not theirs: another chance next time
                }
                Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) => return,
            }
            self.look();
            if counted.is_none_or(|t| t.elapsed().as_secs() >= 30) {
                counted = Some(Instant::now());
                self.switches.songs.store(self.shop.list().len(), Relaxed);
            }
        }
    }
}

// ------------------------------------------------------------------------------------------------------------- the deck

#[derive(Default)]
struct Ring {
    pairs: VecDeque<[f32; 2]>,
    /// Pairs that ever went in and out.
    fed: u64,
    taken: u64,
    /// Where songs begin.
    marks: VecDeque<(u64, Song)>,
}

/// A panic elsewhere must not become one of the render thread.
fn lock<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

type Line = Arc<(Mutex<Ring>, Condvar)>;

/// Music being made ready, from the start of an outage to its end.
struct Deck {
    line: Line,
    stop: Arc<AtomicBool>,
    /// Pairs of the fade after a gap that are done.
    fade: usize,
    dry: bool,
}

impl Drop for Deck {
    fn drop(&mut self) {
        self.stop.store(true, Relaxed);
        self.line.1.notify_all();
    }
}

impl Deck {
    fn start(shop: Arc<Shop>, level: f32) -> Option<Deck> {
        let d = Deck { line: Line::default(), stop: Arc::default(), fade: EDGE, dry: false };
        let (tx, rx) = sync_channel(0);
        let seed = std::time::UNIX_EPOCH.elapsed().map_or(1, |d| d.as_nanos() as u64) | 1;
        let (s, stop) = (shop.clone(), d.stop.clone());
        let scout = move || {
            let mut random = seed;
            while !stop.load(Relaxed) {
                if tx.send(scout(&s, &mut random, &stop)).is_err() {
                    return;
                }
            }
        };
        let w = Worker { shop, level, line: d.line.clone(), stop: d.stop.clone() };
        let spawn = |name: &str, f: Box<dyn FnOnce() + Send>| std::thread::Builder::new().name(name.into()).spawn(f);
        if let Err(e) = spawn("backup scout", Box::new(scout)).and_then(|_| spawn("backup deck", Box::new(move || w.work(rx)))) {
            eprintln!("backup: {e}");
            return None;
        }
        Some(d)
    }

    fn seconds(&self) -> f64 {
        lock(&self.line.0).pairs.len() as f64 / RATE as f64
    }

    /// The next frame, and the song when a new one begins in it.
    fn take(&mut self, out: &mut [f32]) -> Option<Song> {
        out.fill(0.0);
        let mut r = lock(&self.line.0);
        let have = r.pairs.len();
        if self.dry && have < RATE {
            return None;
        }
        let n = have.min(SAMPLES);
        for (o, p) in out.chunks_exact_mut(2).zip(r.pairs.drain(..n)) {
            let g = self.fade as f32 / EDGE as f32;
            self.fade = (self.fade + 1).min(EDGE);
            o.copy_from_slice(&p.map(|v| v * g));
        }
        r.taken += n as u64;
        self.dry = have < SAMPLES + EDGE;
        if self.dry {
            // The next frame would come up short: go out softly and wait for a second of music.
            let left = r.pairs.len();
            r.pairs.clear();
            r.taken += left as u64;
            for (i, o) in out[..n * 2].chunks_exact_mut(2).rev().take(EDGE).enumerate() {
                o.iter_mut().for_each(|v| *v *= i as f32 / EDGE as f32);
            }
            self.fade = 0;
        }
        let mut new = None;
        while r.marks.front().is_some_and(|m| m.0 < r.taken) {
            new = r.marks.pop_front().map(|m| m.1);
        }
        drop(r);
        self.line.1.notify_one();
        new
    }
}

/// A song that has been looked at.
struct Ready {
    path: PathBuf,
    song: Song,
    found: Found,
}

/// The next song that can be played, or None when there is none at the moment.
fn scout(shop: &Shop, random: &mut u64, stop: &AtomicBool) -> Option<Ready> {
    while !stop.load(Relaxed) {
        let stamp = shop.choose(random)?;
        let path = shop.dir.join(&stamp.0);
        let known = shop.memory().known.get(&stamp).copied();
        let found = known.or_else(|| listen(&shop.ffmpeg, &path, stop));
        if stop.load(Relaxed) {
            break;
        }
        let mut m = shop.memory();
        match found {
            Some(f) => {
                m.known.insert(stamp.clone(), f);
                drop(m);
                let song = name(&stamp.0, &tags(&shop.ffmpeg, &path));
                return Some(Ready { path, song, found: f });
            }
            None => {
                eprintln!("backup: cannot play {}", stamp.0);
                m.forget(&stamp.0);
                m.bad.insert(stamp);
            }
        }
    }
    None
}

struct Worker {
    shop: Arc<Shop>,
    level: f32,
    line: Line,
    stop: Arc<AtomicBool>,
}

impl Worker {
    fn work(self, rx: Receiver<Option<Ready>>) {
        let began = Instant::now();
        let mut tune: Option<Tune> = None;
        while !self.stop.load(Relaxed) {
            let next = rx.recv_timeout(Duration::from_millis(100));
            let left = lock(&self.line.0).pairs.len();
            match next {
                Ok(Some(r)) => {
                    if let Some(t) = tune.take() {
                        self.tune(t, &mut None, 2 * RATE, true);
                    }
                    self.play(&r);
                }
                // Not ready yet: wait while there is music in hand, at the start a few seconds.
                Err(RecvTimeoutError::Timeout) if left > 3 * RATE || tune.is_none() && left == 0 && began.elapsed().as_secs() < 6 => {}
                _ => {
                    let mut mark = tune.is_none().then(Song::default);
                    tune = self.tune(tune.unwrap_or_else(Tune::new), &mut mark, tune::PHRASE, false);
                }
            }
        }
    }

    /// Adds to the ring, waiting while it is full. False: the outage is over.
    fn feed(&self, pairs: &[[f32; 2]], mark: &mut Option<Song>) -> bool {
        for part in pairs.chunks(4096) {
            let mut r = lock(&self.line.0);
            while r.pairs.len() >= AHEAD && !self.stop.load(Relaxed) {
                r = self.line.1.wait_timeout(r, Duration::from_millis(200)).unwrap_or_else(|e| e.into_inner()).0;
            }
            if self.stop.load(Relaxed) {
                return false;
            }
            if let Some(s) = mark.take() {
                let at = r.fed;
                r.marks.push_back((at, s));
            }
            r.pairs.extend(part);
            r.fed += part.len() as u64;
        }
        true
    }

    /// Our own tune for a while. Returns it when it can go on.
    fn tune(&self, mut t: Tune, mark: &mut Option<Song>, pairs: usize, last: bool) -> Option<Tune> {
        let level = gain((self.level - TUNE_BELOW - tune::LOUD).min(CEILING - db(tune::PEAK)));
        let mut buf = vec![[0.0; 2]; SAMPLES];
        for done in (0..pairs).step_by(SAMPLES) {
            t.fill(&mut buf);
            for (i, p) in buf.iter_mut().enumerate() {
                let g = if last { level * (1.0 - (done + i) as f32 / pairs as f32) } else { level };
                *p = p.map(|v| v * g);
            }
            if !self.feed(&buf, mark) {
                return None;
            }
        }
        Some(t)
    }

    fn play(&self, r: &Ready) {
        let f = r.found;
        let level = gain((self.level - f.loud).min(CEILING - db(f.peak)));
        let mut mark = Some(r.song.clone());
        let mut at = 0;
        let whole = decode(&self.shop.ffmpeg, &r.path, |pairs| {
            let from = f.from.saturating_sub(at).min(pairs.len());
            let to = f.to.saturating_sub(at).min(pairs.len());
            for (i, p) in pairs[..to].iter_mut().enumerate().skip(from) {
                let n = at + i;
                let edge = (n - f.from + 1).min(f.to - n).min(EDGE) as f32 / EDGE as f32;
                *p = p.map(|v| v * level * edge);
            }
            at += pairs.len();
            (from >= to || self.feed(&pairs[from..to], &mut mark)) && at < f.to
        });
        if whole && at < f.to {
            // It ended before the end we know: soften what is still waiting.
            let mut r = lock(&self.line.0);
            for (i, p) in r.pairs.iter_mut().rev().take(EDGE).enumerate() {
                *p = p.map(|v| v * i as f32 / EDGE as f32);
            }
        }
    }
}

// ------------------------------------------------------------------------------------------------------------ the files

/// Where the sound of a song begins and ends, in pairs, how loud it is above 100 Hz without its quiet parts, and its peak.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Found {
    pub from: usize,
    pub to: usize,
    pub loud: f32,
    pub peak: f32,
}

struct Scale {
    hp: [HighPass; 2],
    blocks: Vec<f32>,
    ends: Option<(usize, usize)>,
    peak: f32,
    part: (f32, f32, usize),
    /// The first and the last sample of this block that can be heard.
    heard: Option<(usize, usize)>,
}

impl Scale {
    fn new() -> Scale {
        Scale { hp: [HighPass::new(100.0), HighPass::new(100.0)], blocks: Vec::new(), ends: None, peak: 0.0, part: (0.0, 0.0, 0), heard: None }
    }

    fn feed(&mut self, pairs: &[[f32; 2]]) {
        for p in pairs {
            let (l, r) = (self.hp[0].step(p[0]), self.hp[1].step(p[1]));
            self.part.0 += l * l + r * r;
            self.part.1 += p[0] * p[0] + p[1] * p[1];
            let top = p[0].abs().max(p[1].abs());
            if top > gain(-50.0) {
                self.heard = Some((self.heard.map_or(self.part.2, |h| h.0), self.part.2 + 1));
            }
            self.part.2 += 1;
            self.peak = self.peak.max(top);
            if self.part.2 == SAMPLES {
                let n = self.blocks.len() * SAMPLES;
                if let Some(h) = self.heard.take().filter(|_| self.part.1 / (SAMPLES * 2) as f32 > gain(-50.0).powi(2)) {
                    self.ends = Some((self.ends.map_or(n + h.0, |e| e.0), n + h.1));
                }
                self.blocks.push(self.part.0 / (SAMPLES * 2) as f32);
                self.part = (0.0, 0.0, 0);
            }
        }
    }

    fn read(&self) -> Option<Found> {
        let (a, b) = self.ends?;
        let mean = |floor: f32| {
            let (sum, n) = self.blocks.iter().filter(|v| **v > floor).fold((0.0f64, 0), |s, v| (s.0 + *v as f64, s.1 + 1));
            (n > 0).then(|| (sum / n as f64) as f32)
        };
        let loud = mean(mean(gain(-55.0).powi(2))? * 0.1)?;
        Some(Found { from: a, to: b, loud: 10.0 * loud.log10(), peak: self.peak })
    }
}

#[cfg(test)]
pub fn measure(pairs: &[[f32; 2]]) -> Found {
    let mut s = Scale::new();
    s.feed(pairs);
    s.read().unwrap()
}

fn listen(ffmpeg: &str, path: &Path, stop: &AtomicBool) -> Option<Found> {
    let mut s = Scale::new();
    let mut n = 0;
    decode(ffmpeg, path, |p| {
        s.feed(p);
        n += p.len();
        n < LONGEST && !stop.load(Relaxed)
    });
    let mut f = s.read()?;
    if n >= LONGEST {
        f.to = usize::MAX; // longer than we looked
    }
    (f.to - f.from >= SHORTEST).then_some(f)
}

/// The output of a child process, which is ended when it keeps us waiting.
struct Pipe {
    child: Arc<Mutex<Option<Child>>>,
    out: ChildStdout,
    /// Milliseconds since `start` at which we began to wait, 0 when we do not.
    waiting: Arc<AtomicU64>,
    start: Instant,
}

impl Pipe {
    fn open(command: &str, ffmpeg: &str, path: &Path) -> Option<Pipe> {
        let child = shell(command, |c| {
            // Names go in as variables, so nothing in them is read as a command.
            c.env("BACKUP_FFMPEG", ffmpeg).env("BACKUP_FILE", path);
        });
        let mut child = child.map_err(|e| eprintln!("backup: {e}")).ok()?;
        let out = child.stdout.take()?;
        let p = Pipe { child: Arc::new(Mutex::new(Some(child))), out, waiting: Arc::default(), start: Instant::now() };
        let (child, waiting, start) = (Arc::downgrade(&p.child), p.waiting.clone(), p.start);
        std::thread::spawn(move || loop {
            std::thread::sleep(Duration::from_millis(500));
            let Some(child) = child.upgrade() else { return };
            let since = waiting.load(Relaxed);
            if since > 0 && start.elapsed().as_millis() as u64 > since + STUCK.as_millis() as u64 {
                if let Some(mut c) = lock(&child).take() {
                    eprintln!("backup: the decoder is stuck");
                    end(&mut c);
                }
                return;
            }
        });
        Some(p)
    }
}

impl Read for Pipe {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        self.waiting.store(self.start.elapsed().as_millis() as u64 + 1, Relaxed);
        let n = self.out.read(buf);
        self.waiting.store(0, Relaxed);
        n
    }
}

impl Drop for Pipe {
    fn drop(&mut self) {
        if let Some(mut c) = lock(&self.child).take() {
            end(&mut c);
        }
    }
}

const FFMPEG: &str = "\"$BACKUP_FFMPEG\" -hide_banner -nostdin -loglevel quiet -protocol_whitelist file,pipe -threads 1 -i \"file:$BACKUP_FILE\"";

/// Gives a file's samples piece by piece until `take` has enough. True when the file ended by itself.
fn decode(ffmpeg: &str, path: &Path, mut take: impl FnMut(&mut [[f32; 2]]) -> bool) -> bool {
    let command = format!("exec nice -n 5 {FFMPEG} -map 0:a:0 -vn -sn -dn -f s16le -ar {RATE} -ac 2 pipe:1");
    let Some(mut pipe) = Pipe::open(&command, ffmpeg, path) else { return true };
    let mut buf = [0u8; 32768];
    let mut have = 0;
    let mut pairs = Vec::new();
    loop {
        match pipe.read(&mut buf[have..]) {
            Ok(0) => return true,
            Ok(n) => have += n,
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
            Err(_) => return true,
        }
        let whole = have / 4 * 4;
        pairs.clear();
        pairs.extend(buf[..whole].chunks_exact(4).map(|b| [i16::from_le_bytes([b[0], b[1]]), i16::from_le_bytes([b[2], b[3]])].map(|v| v as f32 / 32768.0)));
        buf.copy_within(whole..have, 0);
        have -= whole;
        if !take(&mut pairs) {
            return false;
        }
    }
}

/// The tags of the file, then those of its sound (where OGG has them), as ffmpeg writes them down.
fn tags(ffmpeg: &str, path: &Path) -> String {
    let command = format!("{FFMPEG} -map_metadata 0 -f ffmetadata pipe:1; {FFMPEG} -map_metadata 0:s:a:0 -f ffmetadata pipe:1");
    let mut all = Vec::new();
    if let Some(p) = Pipe::open(&command, ffmpeg, path) {
        let _ = p.take(1 << 20).read_to_end(&mut all);
    }
    String::from_utf8_lossy(&all).into_owned()
}

/// Title and artist from the tags, or from a name like "Artist - Title.mp3".
fn name(file: &str, tags: &str) -> Song {
    let tag = |key: &str| {
        let mut lines = tags.lines();
        while let Some(l) = lines.next() {
            let Some((k, v)) = l.split_once('=').filter(|(k, _)| k.eq_ignore_ascii_case(key)) else { continue };
            let _ = k;
            let mut v = v.to_string();
            // A backslash protects the next sign, at the end of a line the line break.
            while v.bytes().rev().take_while(|b| *b == b'\\').count() % 2 == 1 {
                v.pop();
                v.push(' ');
                v += lines.next().unwrap_or("");
            }
            let mut escaped = false;
            let v: String = v.chars().filter(|c| { escaped = *c == '\\' && !escaped; !escaped }).take(300).collect();
            if v.chars().any(|c| !c.is_whitespace() && !c.is_control()) {
                return Some(v.trim().to_string());
            }
        }
        None
    };
    let stem = file.rsplit_once('.').map_or(file, |s| s.0);
    let mut stem = if stem.contains(' ') { stem.to_string() } else { stem.replace('_', " ") };
    // "03. " or "03 - " in front is a number on an album.
    let digits = stem.bytes().take_while(u8::is_ascii_digit).count();
    if (1..=3).contains(&digits) {
        if let Some(rest) = [". ", " - ", "-"].iter().find_map(|s| stem[digits..].strip_prefix(s)).filter(|r| !r.trim().is_empty()) {
            stem = rest.to_string();
        }
    }
    let (artist, title) = stem.split_once(" - ").map_or(("", stem.as_str()), |(a, t)| (a.trim(), t.trim()));
    match tag("title") {
        Some(t) => Song { title: t, artist: tag("artist").unwrap_or_default(), file: file.into() },
        None => Song { title: title.into(), artist: tag("artist").unwrap_or_else(|| artist.into()), file: file.into() },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Folder(PathBuf);
    impl Folder {
        fn new(name: &str) -> Folder {
            let d = std::env::temp_dir().join(format!("radio-backup-{name}-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&d);
            std::fs::create_dir_all(d.join("run")).unwrap();
            std::fs::create_dir_all(d.join("backup")).unwrap();
            Folder(d)
        }
        fn run(&self) -> PathBuf {
            self.0.join("run")
        }
        fn open(&self, ffmpeg: &str) -> Backup {
            Backup::with(&self.run(), self.0.join("backup"), ffmpeg)
        }
        /// A song of `seconds`, with silence before and after it.
        fn song(&self, name: &str, hz: f32, seconds: f32, level: f32, still: f32) {
            let n = |s: f32| (s * RATE as f32) as usize;
            let mut b = Vec::new();
            for i in 0..n(seconds + 2.0 * still) {
                let on = (n(still)..n(still + seconds)).contains(&i);
                let v = if on { (i as f32 * hz * std::f32::consts::TAU / RATE as f32).cos() * level * 32767.0 } else { 0.0 } as i16;
                b.extend([v.to_le_bytes(), v.to_le_bytes()].concat());
            }
            std::fs::write(self.0.join("backup").join(name), wav(&b)).unwrap();
        }
        fn paper(&self) -> Value {
            serde_json::from_slice(&std::fs::read(self.run().join("backup.json")).unwrap()).unwrap()
        }
        /// Waits for the desk.
        fn until(&self, what: &str, f: impl Fn(&Value) -> bool) -> Value {
            for _ in 0..300 {
                let v = self.paper();
                if f(&v) {
                    return v;
                }
                std::thread::sleep(Duration::from_millis(50));
            }
            panic!("{what}: {}", self.paper());
        }
    }
    impl Drop for Folder {
        fn drop(&mut self) {
            // On Windows a file cannot go while a decoder still has it open.
            for _ in 0..30 {
                if std::fs::remove_dir_all(&self.0).is_ok() {
                    return;
                }
                std::thread::sleep(Duration::from_millis(100));
            }
        }
    }

    fn wav(data: &[u8]) -> Vec<u8> {
        let mut b = b"RIFF".to_vec();
        b.extend((36 + data.len() as u32).to_le_bytes());
        b.extend(b"WAVEfmt \x10\0\0\0\x01\0\x02\0");
        b.extend((RATE as u32).to_le_bytes());
        b.extend((RATE as u32 * 4).to_le_bytes());
        b.extend(b"\x04\0\x10\0data");
        b.extend((data.len() as u32).to_le_bytes());
        b.extend(data);
        b
    }

    /// A station made of tones, and all that goes out.
    struct Rig {
        b: Backup,
        n: usize,
        out: Vec<f32>,
        meter: crate::mix::Meter,
    }

    #[derive(Clone, Copy, PartialEq)]
    enum Is {
        Gone,
        Hush,
        Music,
    }

    impl Rig {
        fn new(b: Backup) -> Rig {
            Rig { b, n: 0, out: Vec::new(), meter: crate::mix::Meter::new(3.0, 100.0) }
        }
        /// Plays on, much faster than time, but gives the other threads theirs as soon as our music is wanted.
        fn go(&mut self, seconds: f64, is: Is) {
            for _ in 0..(seconds * FPS).round() as usize {
                let level = if is == Is::Music { 0.2 } else { 0.0 };
                let tone = |i: usize| (((self.n * SAMPLES + i) as f64 * 440.0 / RATE as f64).fract() * std::f64::consts::TAU).sin() as f32;
                let mut m: Vec<f32> = (0..SAMPLES).flat_map(|i| [tone(i) * level; 2]).collect();
                let (asked, before) = (m.clone(), self.b.at);
                self.b.frame(&mut m, is != Is::Gone, self.meter.loudness(3.0));
                if self.b.at == 0.0 && before == 0.0 {
                    assert!(m == asked, "the station's own sound was changed");
                }
                self.meter.feed(&m);
                self.out.extend(m.chunks_exact(2).map(|p| p[0]));
                self.n += 1;
                for _ in 0..2000 {
                    if self.b.deck.as_ref().is_none_or(|d| d.seconds() > 4.0) {
                        break;
                    }
                    std::thread::sleep(Duration::from_millis(5));
                }
            }
        }
        /// Seconds from the start of `from` that our output is silent, in one piece.
        fn gap(&self, from: f64) -> f64 {
            let x = &self.out[(from * RATE as f64) as usize..];
            let (mut run, mut worst) = (0, 0);
            for w in x.chunks_exact(44) {
                run = if w.iter().all(|v| v.abs() < 1e-3) { run + 1 } else { 0 };
                worst = worst.max(run);
            }
            worst as f64 / 1000.0
        }
        fn step(&self) -> f32 {
            self.out.windows(2).map(|w| (w[1] - w[0]).abs()).fold(0.0, f32::max)
        }
        fn time(&self) -> f64 {
            self.n as f64 / FPS
        }
    }

    #[test]
    fn the_station_dies_and_comes_back() {
        let d = Folder::new("dies");
        d.song("Somebody - First light.wav", 300.0, 40.0, 0.7, 1.5);
        d.song("02. Second.wav", 500.0, 40.0, 0.02, 1.5);
        let mut r = Rig::new(d.open("ffmpeg"));
        assert_eq!(d.paper()["on"], false);
        r.go(30.0, Is::Music);
        assert!(r.b.deck.is_none(), "it costs nothing while the station plays");
        r.go(19.9, Is::Gone);
        assert!(!r.b.on() && r.b.deck.is_some());
        r.go(0.2, Is::Gone);
        assert!(r.b.on());
        let on = d.until("sign", |v| v["on"] == true);
        assert!(["First light", "Second"].contains(&on["title"].as_str().unwrap()), "{on}");
        r.go(60.0, Is::Gone);
        // Both songs, one after the other without a hole, each as loud as the station was.
        d.until("next song", |v| v["title"] != on["title"] && v["title"] != "");
        assert!(r.gap(50.5) <= 0.05, "gap of {} s", r.gap(50.5));
        assert_eq!(r.b.song.artist.is_empty(), r.b.song.title == "Second");
        let level = |a: f64, b: f64| {
            let x: Vec<[f32; 2]> = r.out[(a * RATE as f64) as usize..(b * RATE as f64) as usize].iter().map(|v| [*v; 2]).collect();
            measure(&x).loud
        };
        let station = level(5.0, 25.0);
        for (a, b) in [(55.0, 85.0), (95.0, 108.0)] {
            assert!((level(a, b) - station).abs() < 1.0, "{} beside {station}", level(a, b));
        }
        // Back for nine seconds only: not yet. Then for good.
        r.go(9.0, Is::Music);
        r.go(1.0, Is::Gone);
        r.go(9.9, Is::Music);
        assert!(r.b.on());
        let before = r.time();
        r.go(0.2, Is::Music);
        assert!(!r.b.on());
        d.until("sign down", |v| v["on"] == false);
        r.go(3.2, Is::Music);
        assert!(r.b.at == 0.0);
        assert!(r.gap(before - 5.0) <= 0.01);
        assert!(r.step() < 0.08, "click of {}", r.step());
        assert!(r.out.iter().all(|v| v.abs() <= 0.9));
        r.go(1.0, Is::Music);
        assert!(r.b.deck.is_none());
    }

    #[test]
    fn quiet_music_is_left_alone_but_dead_air_is_not() {
        let d = Folder::new("quiet");
        let mut r = Rig::new(d.open("ffmpeg"));
        for _ in 0..4 {
            r.go(12.0, Is::Music);
            r.go(15.0, Is::Hush);
        }
        // Between two sounds of a very quiet piece as well.
        r.go(0.2, Is::Music);
        r.go(15.0, Is::Hush);
        assert!(!r.b.on() && !r.out.is_empty());
        r.go(5.1, Is::Hush);
        assert!(r.b.on(), "a station that sends silence is lost too");
        // A pause of a second between two songs does not make it start counting again.
        r.go(6.0, Is::Music);
        r.go(1.0, Is::Hush);
        r.go(4.1, Is::Music);
        assert!(!r.b.on());
    }

    #[test]
    fn a_station_that_flaps_is_lost_until_it_holds() {
        let d = Folder::new("flaps");
        let mut r = Rig::new(d.open("ffmpeg"));
        r.go(20.0, Is::Music);
        for _ in 0..7 {
            r.go(3.0, Is::Gone);
            r.go(4.0, Is::Music);
        }
        assert!(r.b.on(), "20 s are missing by now");
        let from = r.time() + 2.0;
        for _ in 0..20 {
            r.go(3.0, Is::Gone);
            r.go(4.0, Is::Music);
            assert!(r.b.on(), "no going back and forth");
        }
        assert!(r.gap(from) <= 0.05);
        // It proves itself and falls over again while we are fading out: straight back in.
        r.go(7.0, Is::Music);
        assert!(!r.b.on() && r.b.at > 0.0);
        r.go(0.1, Is::Gone);
        assert!(r.b.on());
        r.go(10.0, Is::Gone);
        assert!(r.gap(from) <= 0.05, "gap of {}", r.gap(from));
        assert!(r.step() < 0.09, "click of {}", r.step());
        // One short dropout in an hour is nobody's business.
        r.go(20.0, Is::Music);
        for _ in 0..30 {
            r.go(8.0, Is::Gone);
            r.go(12.0, Is::Music);
            assert!(!r.b.on());
        }
    }

    #[test]
    fn broken_empty_and_foreign_files_do_not_matter() {
        let d = Folder::new("broken");
        let put = |n: &str, b: &[u8]| std::fs::write(d.0.join("backup").join(n), b).unwrap();
        put("empty.mp3", b"");
        put("noise.mp3", &(0..60000u32).map(|i| (i.wrapping_mul(2654435761) >> 13) as u8).collect::<Vec<_>>());
        put("cut.flac", b"fLaC\0\0\0\x22");
        put("a list.wav", b"#EXTM3U\n#EXT-X-TARGETDURATION:9\nhttp://127.0.0.1:9/x.ts\n");
        put("notes.txt", b"hello");
        put(".hidden.wav", &wav(&[1; 4000]));
        put("silence.wav", &wav(&vec![0; RATE * 4 * 8]));
        std::fs::create_dir(d.0.join("backup/folder.mp3")).unwrap();
        let mut r = Rig::new(d.open("ffmpeg"));
        r.go(10.0, Is::Music);
        r.go(60.0, Is::Gone);
        assert!(r.b.on());
        assert_eq!(r.b.status()["song"], "our own tune");
        assert!(r.gap(31.0) <= 0.05);
        let v = d.until("sign", |v| v["on"] == true);
        assert_eq!((v["title"].as_str(), v["file"].as_str()), (Some(""), Some("")));
        // A good one arrives: after the phrase it takes over, without a hole.
        let name = "it's '$(good)' & `fine`; 100%.wav";
        d.song(name, 400.0, 30.0, 0.5, 0.5);
        let whole = std::fs::read(d.0.join("backup").join(name)).unwrap();
        put(name, &whole[..whole.len() * 2 / 3]); // half copied
        r.go(90.0, Is::Gone);
        d.until("good song", |v| v["title"].as_str().is_some_and(|t| t.starts_with("it's '$(good)' & `fine`; 100%")));
        assert!(r.gap(31.0) <= 0.05, "gap of {}", r.gap(31.0));
        assert!(r.step() < 0.09, "click of {}", r.step());
    }

    #[test]
    fn without_ffmpeg_or_a_folder_our_own_tune_plays() {
        for (n, ffmpeg) in [("noffmpeg", "no-such-program"), ("nofolder", "ffmpeg")] {
            let d = Folder::new(n);
            d.song("a.wav", 300.0, 10.0, 0.5, 0.0);
            if n == "nofolder" {
                std::fs::remove_dir_all(d.0.join("backup")).unwrap();
            }
            let mut r = Rig::new(d.open(ffmpeg));
            r.go(35.0, Is::Gone); // never a station at all
            assert!(r.b.on());
            assert_eq!(r.b.status()["song"], "our own tune");
            assert!(r.gap(21.0) <= 0.05);
        }
    }

    #[test]
    fn a_restart_in_an_outage_goes_on_soon_and_with_new_songs() {
        let d = Folder::new("restart");
        for i in 0..4 {
            d.song(&format!("song {i}.wav"), 300.0, 8.0, 0.1, 0.0);
        }
        let mut heard = Vec::new();
        for turn in 0..4 {
            let mut r = Rig::new(d.open("ffmpeg"));
            if turn == 0 {
                r.go(10.0, Is::Music);
                r.go(15.0, Is::Gone);
            }
            assert_eq!(d.paper()["on"], false, "the old sign is down at once");
            r.go(4.9, Is::Gone);
            assert!(!r.b.on());
            r.go(0.5, Is::Gone);
            assert!(r.b.on());
            let v = d.until("sign", |v| v["on"] == true);
            assert!((v["level"].as_f64().unwrap() + 17.0).abs() < 0.6, "{v}");
            heard.push(v["file"].as_str().unwrap().to_string());
            // The program is killed here: nothing is tidied up.
        }
        heard.sort();
        heard.dedup();
        assert_eq!(heard.len(), 4, "each song once: {heard:?}");
        // Started while the station plays again: nothing of ours.
        let mut r = Rig::new(d.open("ffmpeg"));
        r.go(2.0, Is::Gone);
        r.go(30.0, Is::Music);
        assert!(r.b.at == 0.0 && r.out.len() == 32 * RATE);
    }

    #[test]
    fn the_switch_and_the_test() {
        let d = Folder::new("switch");
        let mut r = Rig::new(d.open("ffmpeg"));
        let touch = |n: &str| std::fs::write(d.run().join(n), "").unwrap();
        let wait = || std::thread::sleep(Duration::from_millis(700));
        r.go(10.0, Is::Music);
        touch("backup_test");
        wait();
        assert!(!d.run().join("backup_test").exists());
        r.go(1.0, Is::Music);
        assert!(r.b.on());
        assert_eq!(r.b.status()["state"], "test");
        assert_eq!(d.until("sign", |v| v["on"] == true)["test"], true);
        r.go(28.9, Is::Music);
        assert!(r.b.on());
        r.go(0.3, Is::Music);
        assert!(!r.b.on());
        r.go(4.0, Is::Music);
        assert_eq!(r.b.status()["state"], "waiting");
        // Once is once.
        r.go(60.0, Is::Music);
        assert!(!r.b.on());
        // The station dies during a test: the test becomes the real thing.
        touch("backup_test");
        wait();
        r.go(1.0, Is::Music);
        r.go(40.0, Is::Gone);
        assert_eq!(r.b.status()["state"], "playing");
        assert_eq!(d.until("sign", |v| v["test"] == false)["on"], true);
        // Switched off: out within three seconds, and it stays out, with a test as well.
        touch("backup_off");
        wait();
        r.go(3.1, Is::Gone);
        assert!(r.b.at == 0.0);
        assert_eq!(r.b.status()["state"], "switched off");
        touch("backup_test");
        wait();
        r.go(60.0, Is::Gone);
        assert!(!r.b.on() && r.b.deck.is_none());
        std::fs::remove_file(d.run().join("backup_off")).unwrap();
        wait();
        r.go(2.0, Is::Gone);
        assert!(r.b.on());
    }

    #[test]
    fn a_decoder_that_hangs_is_ended() {
        let mut p = Pipe::open("exec sleep 12", "", Path::new("")).unwrap();
        let child = p.child.clone();
        let began = Instant::now();
        let read = std::thread::spawn(move || p.read(&mut [0; 16]).unwrap_or(0));
        while lock(&child).is_some() {
            assert!(began.elapsed().as_secs() < 9, "nobody ended it");
            std::thread::sleep(Duration::from_millis(50));
        }
        assert!(began.elapsed().as_secs() >= 1);
        // On Windows only the shell ends, not what it started, so there the read goes on.
        if cfg!(unix) {
            assert_eq!(read.join().unwrap(), 0);
            assert!(began.elapsed().as_secs() < 9);
        }
    }

    #[test]
    fn names_from_tags_and_files() {
        let n = |f: &str, t: &str| {
            let s = name(f, t);
            (s.title, s.artist)
        };
        let is = |a: &str, b: &str| (a.to_string(), b.to_string());
        assert_eq!(n("x.mp3", ";FFMETADATA1\ntitle=One \\= two\\\\\nARTIST=A\\;B\n"), is("One = two\\", "A;B"));
        assert_eq!(n("x.mp3", "title=first\\\nsecond\nartist= \n"), is("first second", ""));
        assert_eq!(n("Artist - Song - live.ogg", "title=\u{200b} \nalbum=q\n"), is("\u{200b}", ""));
        assert_eq!(n("Artist - Song - live.ogg", ""), is("Song - live", "Artist"));
        assert_eq!(n("03. Name_with_line.wav", ""), is("Name_with_line", ""));
        assert_eq!(n("07 - Artist - Song.wav", ""), is("Song", "Artist"));
        assert_eq!(n("99 Luftballons.flac", "artist=Nena"), is("99 Luftballons", "Nena"));
        assert_eq!(n("some_title.flac", ""), is("some title", ""));
        assert_eq!(n("12.mp3", "title="), is("12", ""));
        assert_eq!(n("日本語 - 曲.mp3", ""), is("曲", "日本語"));
        n("\\.mp3", "title=\\");
        n("", "=\ntitle");
    }

    #[test]
    fn every_song_has_its_turn_before_any_comes_again() {
        let d = Folder::new("turns");
        for i in 0..7 {
            d.song(&format!("{i}.wav"), 300.0, 0.1, 0.5, 0.0);
        }
        let shop = Shop { dir: d.0.join("backup"), ffmpeg: String::new(), memory: Mutex::default() };
        let mut random = 12345;
        let mut all = Vec::new();
        for _ in 0..70 {
            let s = shop.choose(&mut random).unwrap().0;
            let mut m = shop.memory();
            if m.chosen.len() > 2 {
                m.chosen.remove(0); // two are always waiting
            }
            all.push(s);
        }
        for round in all.chunks(7) {
            let mut r = round.to_vec();
            r.sort();
            r.dedup();
            assert_eq!(r.len(), 7);
        }
        assert!(all.windows(2).all(|w| w[0] != w[1]));
        assert!(all.chunks(7).any(|r| r != &all[..7]), "another order every time");
    }
}
