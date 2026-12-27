//! Cameras from the group: child processes that write picture and sound, buffered and kept in step.

use crate::consts::{self as k, SAMPLES};
use crate::data::Feed;
use crate::gfx::Sprite;
use crate::yuv;
use std::collections::VecDeque;
use radio_echo::{EchoCanceller, Phase, LATENCY};
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

const HOLD: u64 = 9; // frames in hand: 300 ms
const LEAD: u64 = 24; // more than this waiting means we fell behind
const KEEP: usize = 36;
const KEEP_SOUND: usize = 90; // sound may come well before its picture
const FIRST: Duration = Duration::from_secs(20); // the source looks at the stream twice before it decodes
const QUIET: Duration = Duration::from_secs(5);

pub type Size = (i32, i32);

fn bytes(s: Size) -> usize {
    yuv::size(s.0 as usize, s.1 as usize)
}

/// Cuts a picture to the shape of a tile, like live_source.sh: from the middle, moved by `pan` percent, then scaled.
pub fn cut(p: &Sprite, size: Size, pan: i32) -> Vec<u8> {
    let (w, h) = ((p.h * size.0 / size.1).min(p.w), (p.w * size.1 / size.0).min(p.h));
    let at = |spare: i32| (spare / 2 + spare * pan.clamp(-100, 100) / 200) / 2 * 2;
    let c = p.crop(crate::gfx::Rect::new(at(p.w - w), at(p.h - h), w, h));
    let px = if (w, h) == size { c.px } else { crate::gfx::resize(&c.px, w, h, size.0, size.1) };
    let mut y = vec![0; bytes(size)];
    yuv::from_rgb(&px, size.0 as usize, size.1 as usize, 0, size.1 as usize, &mut y);
    y
}

/// The last minute of what we broadcast, for the echo cancellers. They read it on their own threads.
#[derive(Default)]
pub struct Broadcast(Mutex<(VecDeque<[i16; 2]>, u64)>);

const PAST: usize = 50 * k::RATE;

fn pairs(b: &[u8]) -> impl Iterator<Item = [i16; 2]> + '_ {
    b.chunks_exact(4).map(|b| [i16::from_le_bytes([b[0], b[1]]), i16::from_le_bytes([b[2], b[3]])])
}

impl Broadcast {
    pub fn push(&self, sound: &[u8]) {
        let mut g = self.0.lock().unwrap();
        g.0.extend(pairs(sound));
        let over = g.0.len().saturating_sub(PAST);
        g.0.drain(..over);
        g.1 += sound.len() as u64 / 4;
    }

    /// Copies what is new since `at`, silence for what is already forgotten.
    fn since(&self, at: &mut u64, out: &mut Vec<f32>) {
        let g = self.0.lock().unwrap();
        let first = g.1 - g.0.len() as u64;
        out.clear();
        out.resize((first.saturating_sub(*at)).min(PAST as u64) as usize * 2, 0.0);
        let skip = at.saturating_sub(first) as usize;
        out.extend(g.0.range(skip..).flat_map(|p| p.map(|v| v as f32 / 32768.0)));
        *at = g.1;
    }
}

/// Takes our own broadcast out of what an instance sends back, so that the radio is not heard twice.
struct Ear {
    past: Arc<Broadcast>,
    at: u64,
    heard: Vec<f32>,
    echo: EchoCanceller,
    skip: usize,
}

impl Ear {
    fn new(past: Arc<Broadcast>) -> Ear {
        Ear { past, at: 0, heard: Vec::new(), echo: EchoCanceller::new(k::RATE as u32), skip: LATENCY }
    }

    /// The feed starts again: its delay is unknown, and the first output is the canceller's own latency.
    fn connect(&mut self) {
        self.echo.restart();
        self.skip = LATENCY;
        let mut blank = vec![0.0; LATENCY * 2];
        self.echo.process(&mut blank); // nothing of the last run may come out
    }

    /// Cleans a piece of sound. The output lines up with the input but ends LATENCY samples earlier.
    fn clean(&mut self, x: &mut Vec<f32>) {
        self.past.since(&mut self.at, &mut self.heard);
        self.echo.push_reference(&self.heard);
        self.echo.process(x);
        let n = self.skip.min(x.len() / 2);
        self.skip -= n;
        x.drain(..n * 2);
    }

    fn hearing(&self) -> Hearing {
        let s = self.echo.state();
        let locked = s.phase == Phase::Locked;
        Hearing { phase: format!("{:?}", s.phase), turned: s.gain_db, removed: if locked { s.reduction_db.max(0.0) } else { 0.0 }, echo: s.echo_db, delay_ms: s.delay_ms, confidence: s.confidence }
    }
}

/// What the canceller is doing. `turned`: its own gain while it is not sure, in dB; `removed`: how much it takes out.
#[derive(Clone, Default, Debug)]
pub struct Hearing {
    pub phase: String,
    pub turned: f32,
    pub removed: f32,
    /// How loud our radio is in the feed, against the whole feed, in dB.
    pub echo: f32,
    pub delay_ms: f32,
    pub confidence: f32,
}

/// What arrived, counted from the start of the current run of the source.
#[derive(Default)]
struct Buf {
    run: u32,
    video: VecDeque<(u64, Vec<u8>)>,
    frames: u64,
    audio: VecDeque<[i16; 2]>,
    /// Index of the first pair in `audio`.
    audio_at: u64,
    spare: Vec<Vec<u8>>,
    hearing: Hearing,
    began: Option<Instant>,
    last: Option<Instant>,
}

#[cfg_attr(not(unix), allow(dead_code))] // only the Linux build has cameras
impl Buf {
    fn restart(&mut self) {
        *self = Buf { run: self.run + 1, began: Some(Instant::now()), ..Default::default() };
    }

    fn push_video(&mut self, f: Vec<u8>) {
        self.video.push_back((self.frames, f));
        self.frames += 1;
        self.last = Some(Instant::now());
        if self.video.len() > KEEP {
            let old = self.video.pop_front().unwrap().1;
            self.spare.push(old);
        }
    }

    fn push_audio(&mut self, p: impl Iterator<Item = [i16; 2]>) {
        self.audio.extend(p);
        let over = self.audio.len().saturating_sub(KEEP_SOUND * SAMPLES);
        self.audio.drain(..over);
        self.audio_at += over as u64;
    }

    fn audio_end(&self) -> u64 {
        (self.audio_at + self.audio.len() as u64) / SAMPLES as u64
    }
}

#[derive(Default)]
struct Shared {
    buf: Mutex<Buf>,
    stop: AtomicBool,
    /// Its sound is wanted: only then is our radio taken out of it.
    heard: AtomicBool,
    pid: AtomicU32,
}

enum Source {
    Child(Arc<Shared>),
    Test { base: Vec<u8>, tint: i32, kind: String, n: u64, noise: u32, low: [f32; 2] },
}

pub struct Input {
    pub feed: String,
    /// Size of the pictures, that of its tile.
    pub size: Size,
    source: Source,
    run: u32,
    head: Head,
    /// The picture to show.
    pub picture: Vec<u8>,
    /// Frames since the last new picture, and new pictures in a row.
    pub age: u32,
    pub good: u32,
    pub hearing: Hearing,
}

impl Input {
    fn new(feed: &Feed, size: Size, source: Source) -> Input {
        Input { feed: feed.feed.clone(), size, source, run: 0, head: Head::default(), picture: Vec::new(), age: 9999, good: 0, hearing: Hearing::default() }
    }

    /// Starts the operator's command for a feed.
    pub fn command(feed: &Feed, size: Size, template: &str, past: Arc<Broadcast>) -> Input {
        let cmd = [("{feed}", feed.feed.clone()), ("{w}", size.0.to_string()), ("{h}", size.1.to_string()), ("{pan}", feed.pan.to_string())]
            .iter()
            .fold(template.to_string(), |s, (from, to)| s.replace(from, to));
        let shared = Arc::new(Shared::default());
        let s = shared.clone();
        let _ = std::thread::Builder::new().name("live".into()).spawn(move || run(&cmd, size, &s, past));
        Input::new(feed, size, Source::Child(shared))
    }

    /// A moving stand-in made from one picture. "drop/1" loses its picture for a while, "gone/1" for good.
    pub fn test(feed: &Feed, size: Size, rooms: &[Sprite]) -> Input {
        let no = feed.feed.split_once('/').and_then(|f| f.1.parse::<i32>().ok()).unwrap_or(0);
        let kind = feed.feed.split('/').next().unwrap_or("").to_string();
        let room = &rooms[if rooms.len() > 1 && no > 0 { 1 + (no as usize - 1) % (rooms.len() - 1) } else { 0 }];
        let base = cut(room, size, feed.pan);
        Input::new(feed, size, Source::Test { base, tint: if rooms.len() > 1 { 0 } else { no % 5 * 22 }, kind, n: 0, noise: 7, low: [0.0; 2] })
    }

    /// One frame: updates the picture, writes SAMPLES stereo pairs of sound.
    pub fn tick(&mut self, sound: &mut [f32]) {
        sound.fill(0.0);
        let new = match &mut self.source {
            Source::Test { base, tint, kind, n, noise, low } => {
                *n += 1;
                let lost = match kind.as_str() {
                    "drop" => (300..480).contains(n),
                    "gone" => *n >= 300,
                    "never" => true,
                    _ => false,
                };
                if lost || *n < 10 {
                    false
                } else {
                    test_picture(base, self.size, *tint, *n, &mut self.picture);
                    test_sound(*n, noise, low, sound);
                    true
                }
            }
            Source::Child(shared) => {
                let mut b = shared.buf.lock().unwrap();
                let limit = if b.frames == 0 { FIRST } else { QUIET };
                if b.last.or(b.began).is_some_and(|t| t.elapsed() > limit) {
                    b.began = None;
                    b.last = None;
                    eprintln!("live {}: no picture, restarting the source", self.feed);
                    kill(shared.pid.load(Ordering::SeqCst));
                }
                if b.run != self.run {
                    (self.run, self.head) = (b.run, Head { last: self.head.last, ..Default::default() });
                }
                self.hearing.clone_from(&b.hearing);
                take(&mut b, &mut self.head, &mut self.picture, sound)
            }
        };
        self.age = if new { 0 } else { self.age.saturating_add(1) };
        self.good = if new { self.good.saturating_add(1) } else if self.age > 6 { 0 } else { self.good };
    }

    pub fn ready(&self) -> bool {
        self.good >= 15 && self.picture.len() == bytes(self.size)
    }

    /// Whether anybody is to hear it.
    pub fn listen(&self, on: bool) {
        if let Source::Child(s) = &self.source {
            s.heard.store(on, Ordering::Relaxed);
        }
    }

    /// The echo canceller knows its way, or had ten seconds to find it.
    pub fn settled(&self) -> bool {
        self.good >= 300 || self.hearing.phase == "Locked" || matches!(self.source, Source::Test { .. })
    }
}

impl Drop for Input {
    fn drop(&mut self) {
        if let Source::Child(s) = &self.source {
            s.stop.store(true, Ordering::SeqCst);
            kill(s.pid.load(Ordering::SeqCst));
        }
    }
}

/// Where we are in a source.
#[derive(Default)]
struct Head {
    at: Option<u64>,
    /// Complete frames there were a moment ago, and for how long none has come.
    both: u64,
    stuck: u32,
    /// The least we had in hand lately, over how many frames.
    least: u64,
    over: u32,
    last: [f32; 2],
    fade: f32,
}

/// Moves the playhead by one frame and takes what belongs to it. Returns whether there is a new picture.
fn take(b: &mut Buf, h: &mut Head, picture: &mut Vec<u8>, sound: &mut [f32]) -> bool {
    let has_sound = !b.audio.is_empty() || b.audio_at > 0;
    // A frame is played when picture and sound have both arrived. How far one of them runs ahead does not matter: sound
    // is often half a second earlier than the picture it belongs to.
    let both = if has_sound { b.frames.min(b.audio_end()) } else { b.frames };
    let newest = b.frames.max(if has_sound { b.audio_end() } else { 0 });
    h.stuck = if both == h.both { h.stuck + 1 } else { 0 };
    h.both = both;
    let p = match h.at {
        None if b.frames > 0 && (both >= HOLD || b.frames >= 2 * HOLD) => both.max(b.frames.saturating_sub(LEAD)).saturating_sub(HOLD),
        None => return false,
        Some(p) => {
            let hand = both.saturating_sub(p);
            h.least = h.least.min(hand);
            h.over += 1;
            // Little by little we may fall behind; then one frame is left out, which nobody notices.
            let trim = h.over >= 90 && h.least > HOLD + 3;
            if h.over >= 90 {
                (h.least, h.over) = (u64::MAX, 0);
            }
            if hand > LEAD {
                both - HOLD
            } else if hand > 0 {
                p + 1 + trim as u64
            } else if h.stuck >= 15 && newest > p + HOLD {
                p + 1 // one of the two has stopped: go on with the other
            } else {
                p
            }
        }
    };
    let before = h.at;
    let moved = before != Some(p);
    h.at = Some(p);
    let mut new = false;
    while b.video.front().is_some_and(|v| v.0 < p) || (moved && b.video.front().is_some_and(|v| v.0 == p)) {
        let old = std::mem::replace(picture, b.video.pop_front().unwrap().1);
        if !old.is_empty() && b.spare.len() < 4 {
            b.spare.push(old);
        }
        new = true;
    }
    // Where the sound of a frame begins in what we hold, if it is all there.
    let find = |n: u64| {
        let i = (n * SAMPLES as u64).checked_sub(b.audio_at)? as usize;
        (i + SAMPLES <= b.audio.len()).then_some(i)
    };
    let have = if moved { find(p) } else { None };
    // After a jump the sound that would have come next fades over into the sound of the new place.
    let next = before.filter(|q| p > q + 1).and_then(|q| find(q + 1)).filter(|_| have.is_some());
    for (i, o) in sound.chunks_exact_mut(2).enumerate() {
        if let Some(at) = have {
            h.fade = (h.fade + 1.0 / 600.0).min(1.0);
            let mut s = b.audio[at + i].map(|v| v as f32 / 32768.0);
            if let Some(n) = next {
                let g = i as f32 / SAMPLES as f32;
                let old = b.audio[n + i];
                s = [0, 1].map(|c| s[c] * g + old[c] as f32 / 32768.0 * (1.0 - g));
            }
            h.last = s.map(|v| v * h.fade);
        } else {
            // Nothing there: let the last sample sink to zero instead of cutting it.
            h.last = h.last.map(|v| v * 0.985);
            h.fade = 0.0;
        }
        o.copy_from_slice(&h.last);
    }
    if moved {
        let done = ((p + 1) * SAMPLES as u64).saturating_sub(b.audio_at).min(b.audio.len() as u64);
        b.audio.drain(..done as usize);
        b.audio_at += done;
    }
    new
}

#[cfg(unix)]
fn kill(pid: u32) {
    if pid > 1 {
        // SAFETY: a plain system call on a process group we created.
        unsafe {
            libc::kill(-(pid as i32), libc::SIGKILL);
        }
    }
}

#[cfg(not(unix))]
fn kill(_: u32) {}

/// Keeps one source running until its Input is dropped. Picture on descriptor 3, sound on stdout.
#[cfg(unix)]
fn run(cmd: &str, size: Size, s: &Arc<Shared>, past: Arc<Broadcast>) {
    use std::io::Read;
    use std::os::fd::FromRawFd;
    use std::os::unix::process::CommandExt;
    let mut wait = 1;
    let ear = Arc::new(Mutex::new(Ear::new(past)));
    while !s.stop.load(Ordering::SeqCst) {
        let mut fds = [0; 2];
        // SAFETY: fds has room for two descriptors; both are owned from here on.
        let (rd, wr) = unsafe {
            if libc::pipe2(fds.as_mut_ptr(), libc::O_CLOEXEC) != 0 {
                eprintln!("live: no pipe");
                return;
            }
            libc::fcntl(fds[0], libc::F_SETPIPE_SZ, 1 << 20);
            (std::fs::File::from_raw_fd(fds[0]), std::os::fd::OwnedFd::from_raw_fd(fds[1]))
        };
        let w = fds[1];
        s.buf.lock().unwrap().restart();
        let began = Instant::now();
        let child = crate::source::shell(cmd, |c| {
            // SAFETY: dup2 and fcntl are async-signal-safe.
            unsafe {
                c.pre_exec(move || {
                    if w == 3 {
                        libc::fcntl(3, libc::F_SETFD, 0);
                    } else if libc::dup2(w, 3) < 0 {
                        return Err(std::io::Error::last_os_error());
                    }
                    Ok(())
                });
            }
        });
        drop(wr);
        match child {
            Err(e) => eprintln!("live: cannot start: {e}"),
            Ok(mut child) => {
                s.pid.store(child.id(), Ordering::SeqCst);
                if s.stop.load(Ordering::SeqCst) {
                    kill(child.id());
                }
                let mut out = child.stdout.take().unwrap();
                let (shared, ear) = (s.clone(), ear.clone());
                let audio = std::thread::spawn(move || {
                    let mut ear = ear.lock().unwrap_or_else(|e| e.into_inner());
                    let mut on = false;
                    let (mut buf, mut have, mut x) = ([0u8; 8192], 0, Vec::new());
                    while let Ok(n @ 1..) = out.read(&mut buf[have..]) {
                        have += n;
                        let whole = have / 4 * 4;
                        x.clear();
                        x.extend(pairs(&buf[..whole]).flat_map(|p| p.map(|v| v as f32 / 32768.0)));
                        // Not while holding the buffer: finding the delay can take 50 ms.
                        let want = shared.heard.load(Ordering::Relaxed);
                        if want && !on {
                            ear.connect();
                        } else if on && !want {
                            x.splice(0..0, std::iter::repeat_n(0.0, (LATENCY - ear.skip) * 2)); // what it still holds
                        }
                        on = want;
                        if on {
                            ear.clean(&mut x);
                        } else {
                            x.fill(0.0);
                        }
                        let hearing = if on { ear.hearing() } else { Hearing::default() };
                        let mut b = shared.buf.lock().unwrap();
                        b.push_audio(x.chunks_exact(2).map(|p| [p[0], p[1]].map(|v| (v * 32768.0) as i16)));
                        b.hearing = hearing;
                        drop(b);
                        buf.copy_within(whole..have, 0);
                        have -= whole;
                    }
                });
                let mut rd = rd;
                let size = bytes(size);
                loop {
                    let mut f = s.buf.lock().unwrap().spare.pop().unwrap_or_default();
                    f.resize(size, 0);
                    if rd.read_exact(&mut f).is_err() {
                        break;
                    }
                    s.buf.lock().unwrap().push_video(f);
                }
                s.pid.store(0, Ordering::SeqCst);
                crate::source::end(&mut child);
                let _ = audio.join();
            }
        }
        if began.elapsed() > Duration::from_secs(20) {
            wait = 1;
        }
        // Sleep in small steps, so a camera that is no longer wanted goes away soon.
        for _ in 0..wait * 10 {
            if s.stop.load(Ordering::SeqCst) {
                return;
            }
            std::thread::sleep(Duration::from_millis(100));
        }
        wait = (wait * 2).min(15);
    }
}

#[cfg(not(unix))]
fn run(_: &str, _: Size, _: &Arc<Shared>, _: Arc<Broadcast>) {
    eprintln!("live: camera commands only run on the server; use --live-test here");
}

fn test_picture(base: &[u8], size: Size, tint: i32, n: u64, out: &mut Vec<u8>) {
    let (w, h) = (size.0 as usize, size.1 as usize);
    out.resize(yuv::size(w, h), 0);
    let t = n as f32 / 30.0;
    let dx = ((t * 0.7).sin() * 14.0) as i32 * 2;
    let dy = ((t * 2.1).sin().abs() * 9.0) as i32 * 2;
    let mut plane = |at: usize, w: usize, h: usize, dx: i32, dy: i32, add: i32| {
        for y in 0..h {
            let sy = (y as i32 + dy).clamp(0, h as i32 - 1) as usize;
            let src = &base[at + sy * w..at + (sy + 1) * w];
            let dst = &mut out[at + y * w..at + (y + 1) * w];
            let d = dx.unsigned_abs() as usize;
            if dx >= 0 {
                dst[..w - d].copy_from_slice(&src[d..]);
                dst[w - d..].fill(src[w - 1]);
            } else {
                dst[d..].copy_from_slice(&src[..w - d]);
                dst[..d].fill(src[0]);
            }
            if add != 0 {
                dst.iter_mut().for_each(|v| *v = (*v as i32 + add).clamp(16, 240) as u8);
            }
        }
    };
    plane(0, w, h, dx, dy, 0);
    plane(w * h, w / 2, h / 2, dx / 2, dy / 2, -tint);
    plane(w * h * 5 / 4, w / 2, h / 2, dx / 2, dy / 2, tint / 2);
}

/// Something like a room full of people: soft noise that swells, with a few voices.
fn test_sound(n: u64, seed: &mut u32, low: &mut [f32; 2], out: &mut [f32]) {
    for (i, o) in out.chunks_exact_mut(2).enumerate() {
        let t = (n * SAMPLES as u64 + i as u64) as f64 / k::RATE as f64;
        let swell = 0.6 + 0.4 * (t * 0.9).sin() as f32;
        for (c, l) in low.iter_mut().enumerate() {
            *seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
            let white = (*seed >> 16) as f32 / 32768.0 - 1.0;
            *l += (white - *l) * 0.12;
            let voice = (std::f64::consts::TAU * (310.0 + 40.0 * c as f64) * t + (t * 9.0).sin() * 3.0).sin() as f32;
            o[c] = (*l * 0.5 + voice * 0.05 * (t * 5.3).sin().max(0.0) as f32) * swell * 0.4;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A frame of sound that carries its own number.
    fn tagged(n: u64) -> impl Iterator<Item = [i16; 2]> {
        (0..SAMPLES).map(move |_| [n as i16 * 100; 2])
    }

    struct Rig {
        b: Buf,
        h: Head,
        pic: Vec<u8>,
        out: Vec<f32>,
    }

    impl Rig {
        fn new() -> Rig {
            Rig { b: Buf::default(), h: Head::default(), pic: Vec::new(), out: vec![0.0; SAMPLES * 2] }
        }
        fn video(&mut self, n: u64) {
            self.b.push_video(vec![n as u8; 4]);
        }
        fn step(&mut self) -> bool {
            take(&mut self.b, &mut self.h, &mut self.pic, &mut self.out)
        }
        /// Number carried by the sound just played, if any.
        fn heard(&self) -> i32 {
            (self.out[SAMPLES * 2 - 1] * 327.68).round() as i32
        }
    }

    #[test]
    fn picture_and_sound_stay_in_step() {
        let mut r = Rig::new();
        for n in 0..200u64 {
            // Sound arrives in lumps of three frames and the picture jitters.
            if n % 3 == 0 {
                (n..n + 3).for_each(|m| r.b.push_audio(tagged(m)));
            }
            if n % 7 != 0 {
                r.video(r.b.frames);
            }
            if n % 7 == 1 && n > 7 {
                r.video(r.b.frames);
            }
            r.step();
            if n > 40 {
                assert!((r.heard() - r.pic[0] as i32).abs() <= 2, "frame {n}: sound {} picture {}", r.heard(), r.pic[0]);
            }
        }
        assert!(r.h.at.unwrap() > 180);
    }

    #[test]
    fn falling_behind_skips_ahead_and_stays_bounded() {
        let mut r = Rig::new();
        for n in 0..300u64 {
            r.video(n);
            r.b.push_audio(tagged(n % 300));
            if !(50..120).contains(&n) {
                r.step();
            }
            assert!(r.b.video.len() <= KEEP && r.b.audio.len() <= KEEP_SOUND * SAMPLES);
        }
        assert!(299 - r.h.at.unwrap() <= LEAD);
        assert!((r.heard() - r.h.at.unwrap() as i32).abs() <= 1);
    }

    #[test]
    fn sound_far_ahead_of_its_picture_is_no_reason_to_skip() {
        let mut r = Rig::new();
        (0..30).for_each(|n| r.b.push_audio(tagged(n)));
        let mut at = Vec::new();
        for n in 0..220u64 {
            r.b.push_audio(tagged(n + 30));
            r.video(n);
            r.step();
            at.extend(r.h.at);
            if n > 20 {
                assert_eq!((r.heard(), r.pic[0] as u64), (r.h.at.unwrap() as i32, r.h.at.unwrap()));
            }
        }
        assert!(at.windows(2).all(|w| w[1] == w[0] + 1), "no frame left out, none held");
    }

    #[test]
    fn a_slow_surplus_is_worked_off_without_a_click() {
        let mut r = Rig::new();
        let wave = |n: u64| (0..SAMPLES as u64).map(move |i| [(((n * SAMPLES as u64 + i) as f32 * 0.03).sin() * 8000.0) as i16; 2]);
        let (mut n, mut steps, mut last, mut worst) = (0, 0, 0.0f32, 0.0f32);
        for i in 0..1200 {
            // The camera sends 2 % too much.
            for _ in 0..1 + (i % 50 == 0) as u32 {
                r.b.push_audio(wave(n));
                r.video(n);
                n += 1;
            }
            let was = r.h.at;
            r.step();
            steps += was.is_some_and(|w| r.h.at.unwrap() > w + 2) as u32;
            for o in r.out.iter().step_by(2) {
                worst = worst.max((o - last).abs());
                last = *o;
            }
        }
        assert!(steps == 0 && n - r.h.at.unwrap() < LEAD, "{steps} jumps, {} behind", n - r.h.at.unwrap());
        assert!(worst < 0.01, "a click of {worst}");
    }

    #[test]
    fn a_camera_without_sound_still_plays() {
        let mut r = Rig::new();
        let mut new = 0;
        for n in 0..100 {
            r.video(n);
            new += r.step() as u32;
        }
        assert!(new > 75);
        assert!(r.out.iter().all(|v| *v == 0.0));
    }

    #[test]
    fn a_dead_picture_is_noticed() {
        let mut i = Input::test(&Feed::new("gone/1"), (636, 224), &[Sprite::new(8, 8, vec![crate::gfx::rgb(0x336699); 64])]);
        let mut s = vec![0.0; SAMPLES * 2];
        (0..60).for_each(|_| i.tick(&mut s));
        assert!(i.ready() && i.age == 0);
        (0..300).for_each(|_| i.tick(&mut s));
        assert!(!i.ready() && i.age > 30);
    }

    /// An instance plays our broadcast back 6.3 s later, quieter, while someone hums. The hum stays, in its place.
    #[test]
    fn the_radio_is_taken_out_of_the_instance() {
        let past = Arc::new(Broadcast::default());
        let mut ear = Ear::new(past.clone());
        let (mut seed, mut low) = (5u32, 0.0f32);
        // Music-like: noise bursts of changing strength.
        let song: Vec<f32> = (0..k::RATE * 75)
            .map(|i| {
                seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
                low += ((seed >> 16) as f32 / 32768.0 - 1.0 - low) * 0.3;
                let step = (i / 5000) as u32;
                low * 0.7 * ((step.wrapping_mul(2654435761) >> 24) as f32 / 255.0)
            })
            .collect();
        let hum = |i: usize| if (i / k::RATE).is_multiple_of(2) { 0.0 } else { (i as f32 * 0.0626).sin() * 0.1 };
        let delay = (k::RATE as f64 * 6.3) as usize;
        let (mut clean, start) = (Vec::new(), 50 * k::RATE / SAMPLES);
        for n in 0..75 * 30 {
            let r = n * SAMPLES..(n + 1) * SAMPLES;
            let b: Vec<u8> = song[r.clone()].iter().flat_map(|v| ((v * 32768.0) as i16).to_le_bytes().repeat(2)).collect();
            past.push(&b);
            if n == start {
                ear.connect(); // the camera comes on after 50 s of broadcast
            }
            if n >= start {
                let mut x: Vec<f32> = r.flat_map(|i| [song[i - delay] * 0.5 + hum(i); 2]).collect();
                ear.clean(&mut x);
                clean.extend(x.chunks_exact(2).map(|p| p[0]));
            }
        }
        assert_eq!(clean.len(), 25 * k::RATE - LATENCY);
        let h = ear.hearing();
        assert!(h.phase == "Locked" && (h.delay_ms - 6300.0).abs() < 60.0, "{h:?}");
        let rms = |f: &dyn Fn(usize) -> f32, odd: usize| {
            let v: Vec<f32> = (15 * k::RATE..24 * k::RATE).filter(|i| ((i + start * SAMPLES) / k::RATE) % 2 == odd).map(f).collect();
            (v.iter().map(|x| x * x).sum::<f32>() / v.len() as f32).sqrt()
        };
        let at = |i: usize| i + start * SAMPLES;
        let echo = rms(&|i| song[at(i) - delay] * 0.5, 0);
        let left = rms(&|i| clean[i], 0);
        assert!(left < echo * 0.35, "left {left} of {echo}");
        let error = rms(&|i| clean[i] - hum(at(i)), 1);
        assert!(error < 0.035, "the hum is off by {error}");
    }

    /// Runs on the server only: a real child on descriptor 3, that ends, comes back, and dies with its Input.
    #[cfg(unix)]
    #[test]
    fn a_real_child_feeds_restarts_and_is_killed() {
        let n = bytes((636, 224));
        let mark = std::env::temp_dir().join(format!("radio-screen-test-{}", std::process::id()));
        let m = mark.display();
        // Forty frames of picture and sound in real time, then the end. Notes its process id each time.
        let cmd = format!(
            "test {{feed}}:{{w}}:{{h}}:{{pan}} = cam/7:636:224:0 || exit 1; echo $$ >> {m}; i=0; while [ $i -lt 40 ]; do head -c {n} /dev/zero >&3; head -c 5880 /dev/zero; i=$((i+1)); sleep 0.03; done"
        );
        let mut i = Input::command(&Feed::new("cam/7"), (636, 224), &cmd, Default::default());
        let mut s = vec![0.0; SAMPLES * 2];
        let mut ready = 0;
        let start = Instant::now();
        while start.elapsed() < Duration::from_secs(5) {
            i.tick(&mut s);
            ready += i.ready() as u32;
            std::thread::sleep(Duration::from_millis(33));
        }
        drop(i);
        std::thread::sleep(Duration::from_millis(500));
        let pids = std::fs::read_to_string(&mark).unwrap();
        let _ = std::fs::remove_file(&mark);
        assert!(ready > 20, "ready for {ready} frames");
        assert!(pids.lines().count() >= 2, "runs: {pids:?}");
        for p in pids.lines() {
            // SAFETY: signal 0 only asks whether the process exists.
            assert!(unsafe { libc::kill(p.trim().parse().unwrap(), 0) } != 0, "process {p} is still there");
        }
    }
}
