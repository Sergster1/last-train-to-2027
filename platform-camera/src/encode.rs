//! ffmpeg as a child process: pictures through its standard input, sound through a named pipe, RTSP out.
use crate::relay::{Line, Relay};
use crate::shared::Frame;
use crate::{H, RATE, W, logln, logx};
use std::fs::File;
use std::io::{BufRead, BufReader, Write};
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use std::os::windows::process::CommandExt;
use std::path::Path;
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicUsize, Ordering};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use windows::Win32::Foundation::HANDLE;
use windows::Win32::Storage::FileSystem::{FILE_FLAG_FIRST_PIPE_INSTANCE, PIPE_ACCESS_OUTBOUND};
use windows::Win32::System::JobObjects::*;
use windows::Win32::System::Pipes::*;
use windows::core::HSTRING;

const NO_WINDOW: u32 = 0x0800_0000;
const QUEUE: usize = 60; // 2 s
/// So long after the server said yes, what piled up before that may still be on its way.
const CATCH_UP: Duration = Duration::from_secs(2);

/// So long ffmpeg may take to end by itself.
const END: Duration = Duration::from_secs(2);

/// Why a picture did not go into the queue.
#[derive(Debug, PartialEq)]
enum Stop { Stuck, Gone }

/// The pictures and the sound that wait for ffmpeg, always in pairs, at most `QUEUE` of them.
/// Until the server takes our picture ffmpeg reads nothing more, and that can take some seconds: then new pairs are left out, and nobody calls it a fault.
/// Afterwards a full queue means that nothing has moved for 2 s: that is a stall.
struct Queue { video: Sender<Arc<Frame>>, audio: Sender<Vec<u8>>, waiting: Arc<[AtomicUsize; 2]>, up: Option<Instant>, left_out: u32,
    /// Nothing that still waits is wanted any more.
    over: Arc<AtomicBool> }

/// ffmpeg's end of one of the two.
struct Tail<T> { from: Receiver<T>, waiting: Arc<[AtomicUsize; 2]>, i: usize, over: Arc<AtomicBool> }

impl<T> Tail<T> {
    fn next(&self) -> Option<T> {
        let x = self.from.recv().ok().filter(|_| !self.over.load(Ordering::SeqCst))?;
        self.waiting[self.i].fetch_sub(1, Ordering::Relaxed);
        Some(x)
    }
}

impl Queue {
    fn new() -> (Queue, Tail<Arc<Frame>>, Tail<Vec<u8>>) {
        let ((video, v), (audio, a)) = (channel(), channel());
        let waiting: Arc<[AtomicUsize; 2]> = Default::default();
        let over: Arc<AtomicBool> = Default::default();
        (Queue { video, audio, waiting: waiting.clone(), up: None, left_out: 0, over: over.clone() }, Tail { from: v, waiting: waiting.clone(), i: 0, over: over.clone() }, Tail { from: a, waiting, i: 1, over })
    }

    /// `up`: the server takes our picture.
    fn push(&mut self, f: Arc<Frame>, sound: Vec<u8>, up: bool, now: Instant) -> Result<(), Stop> {
        if up && self.up.is_none() { self.up = Some(now); }
        if self.waiting.iter().any(|w| w.load(Ordering::Relaxed) >= QUEUE) {
            if self.up.is_some_and(|t| now - t >= CATCH_UP) { return Err(Stop::Stuck); }
            // The picture goes with its sound, or the two would drift apart.
            self.left_out += 1;
            return Ok(());
        }
        for w in self.waiting.iter() { w.fetch_add(1, Ordering::Relaxed); }
        self.video.send(f).map_err(|_| Stop::Gone)?;
        self.audio.send(sound).map_err(|_| Stop::Gone)
    }
}

/// Windows ends everything in this job when our handle to it goes away, however we die.
pub struct Job(OwnedHandle);

impl Job {
    pub fn new() -> windows::core::Result<Job> {
        unsafe {
            let h = CreateJobObjectW(None, None)?;
            let j = Job(OwnedHandle::from_raw_handle(h.0));
            let mut i = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
            i.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
            SetInformationJobObject(h, JobObjectExtendedLimitInformation, &raw const i as *const _, size_of_val(&i) as u32)?;
            Ok(j)
        }
    }
    pub fn add(&self, c: &Child) -> windows::core::Result<()> {
        unsafe { AssignProcessToJobObject(HANDLE(self.0.as_raw_handle()), HANDLE(c.as_raw_handle())) }
    }
}

pub const ENCODERS: [&str; 4] = ["h264_nvenc", "h264_amf", "h264_qsv", "libx264"];

pub fn friendly(e: &str) -> &'static str {
    match e { "h264_nvenc" => "NVIDIA", "h264_amf" => "AMD", "h264_qsv" => "Intel", "libx264" => "processor", _ => "" }
}

fn options(enc: &str) -> &'static [&'static str] {
    match enc {
        "h264_nvenc" => &["-preset", "p4", "-tune", "ll", "-rc", "cbr", "-forced-idr", "1", "-no-scenecut", "1", "-profile:v", "high"],
        "h264_amf" => &["-usage", "lowlatency", "-quality", "balanced", "-rc", "cbr", "-header_insertion_mode", "idr", "-forced_idr", "1", "-force_key_frames", "expr:gte(t,n_forced)", "-profile:v", "high"],
        "h264_qsv" => &["-preset", "veryfast", "-look_ahead", "0", "-async_depth", "1", "-idr_interval", "0", "-profile:v", "high"],
        _ => &["-preset", "veryfast", "-tune", "zerolatency", "-sc_threshold", "0", "-threads", "4", "-profile:v", "high"],
    }
}

fn video_args(enc: &str, kbps: u32) -> Vec<String> {
    let k = format!("{kbps}k");
    let mut v: Vec<String> = ["-c:v", enc].map(String::from).into();
    v.extend(options(enc).iter().map(|s| s.to_string()));
    v.extend(["-b:v", &k, "-maxrate", &k, "-bufsize", &k, "-bf", "0", "-g", "30", "-keyint_min", "30"].map(String::from));
    v
}

/// First encoder that really makes pictures on this PC.
pub fn probe(ffmpeg: &Path, only: Option<&str>) -> Result<&'static str, String> {
    if !ffmpeg.is_file() { return Err("ffmpeg.exe is missing. Unzip the whole folder first, then start the program from there.".into()); }
    let job = Job::new().map_err(|e| e.message())?;
    for e in ENCODERS.iter().filter(|e| only.is_none_or(|o| o == **e)) {
        let c = Command::new(ffmpeg).args(["-hide_banner", "-loglevel", "error", "-nostdin", "-f", "lavfi", "-i", "testsrc2=s=1280x720:r=30", "-frames:v", "20", "-pix_fmt", "nv12"])
            .args(video_args(e, 3000)).args(["-f", "null", "-"]).creation_flags(NO_WINDOW).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).spawn();
        let mut c = match c { Ok(c) => c, Err(e) => return Err(format!("ffmpeg.exe does not start: {e}")) };
        let _ = job.add(&c);
        let t = Instant::now();
        let ok = loop {
            match c.try_wait() {
                Ok(Some(s)) => break s.success(),
                Ok(None) if t.elapsed() < Duration::from_secs(20) => std::thread::sleep(Duration::from_millis(30)),
                _ => { let _ = c.kill(); let _ = c.wait(); break false; }
            }
        };
        logln!("encoder {e}: {} ({} ms)", if ok { "works" } else { "not on this PC" }, t.elapsed().as_millis());
        if ok { return Ok(e); }
    }
    Err("no working video encoder was found on this PC".into())
}

pub struct Encoder {
    child: Child,
    _job: Job,
    queue: Option<Queue>,
    pipe: String,
    relay: Option<Relay>,
    words: Arc<Mutex<Vec<String>>>,
    counted: (u64, Instant),
}

pub struct Target<'a> { pub rtsp: &'a str, pub user: &'a str, pub key: &'a str, pub kbps: u32, pub direct: bool }

impl Encoder {
    pub fn start(ffmpeg: &Path, enc: &str, t: &Target) -> Result<Encoder, String> {
        let (relay, url) = if t.direct {
            let (h, p, path) = crate::relay::split(t.rtsp).ok_or("the server gave an odd video address")?;
            (None, format!("rtsp://{}:{}@{h}:{p}/{path}", t.user, t.key))
        } else {
            let r = Relay::start(t.rtsp, t.user, t.key).map_err(|e| e.to_string())?;
            let u = r.url.clone();
            (Some(r), u)
        };
        static COUNT: AtomicU32 = AtomicU32::new(0);
        let pipe = format!(r"\\.\pipe\PlatformCamera-{}-{}", std::process::id(), COUNT.fetch_add(1, Ordering::Relaxed));
        let h = unsafe { CreateNamedPipeW(&HSTRING::from(&pipe), PIPE_ACCESS_OUTBOUND | FILE_FLAG_FIRST_PIPE_INSTANCE, PIPE_TYPE_BYTE | PIPE_WAIT | PIPE_REJECT_REMOTE_CLIENTS, 1, 65536, 0, 0, None) };
        if h.is_invalid() { return Err("the sound pipe could not be made".into()); }
        let out = unsafe { File::from_raw_handle(h.0) };

        let size = format!("{W}x{H}");
        let rate = RATE.to_string();
        let mut a: Vec<String> = ["-hide_banner", "-loglevel", "warning", "-nostdin",
            "-thread_queue_size", "16", "-probesize", "32", "-analyzeduration", "0", "-f", "rawvideo", "-pix_fmt", "nv12", "-video_size", &size, "-framerate", "30",
            "-color_range", "tv", "-colorspace", "bt709", "-color_primaries", "bt709", "-color_trc", "bt709", "-i", "pipe:0",
            "-thread_queue_size", "64", "-probesize", "32", "-analyzeduration", "0", "-f", "s16le", "-ar", &rate, "-ch_layout", "stereo", "-i", &pipe,
            "-map", "0:v:0", "-map", "1:a:0"].map(String::from).into();
        a.extend(video_args(enc, t.kbps));
        a.extend(["-c:a", "aac", "-b:a", "128k", "-ar", &rate, "-ac", "2", "-f", "rtsp", "-rtsp_transport", "tcp", &url].map(String::from));

        let job = Job::new().map_err(|e| e.message())?;
        let mut child = Command::new(ffmpeg).args(&a).creation_flags(NO_WINDOW).stdin(Stdio::piped()).stdout(Stdio::null()).stderr(Stdio::piped()).spawn().map_err(|e| format!("ffmpeg.exe does not start: {e}"))?;
        if let Err(e) = job.add(&child) { let _ = child.kill(); return Err(e.message()); }

        let words = Arc::new(Mutex::new(Vec::new()));
        let (w2, err) = (words.clone(), child.stderr.take().unwrap());
        std::thread::spawn(move || {
            let mut n = 0;
            for l in BufReader::new(err).split(b'\n').map_while(Result::ok) {
                let l = logx::clean(String::from_utf8_lossy(&l).trim());
                if n < 200 && !l.is_empty() { logln!("ffmpeg: {l}"); n += 1; }
                let mut w = w2.lock().unwrap();
                w.push(l);
                if w.len() > 8 { w.remove(0); }
            }
        });
        let (queue, pictures, sounds) = Queue::new();
        let mut stdin = child.stdin.take().unwrap();
        std::thread::spawn(move || { while let Some(f) = pictures.next() { if stdin.write_all(&f.nv12).is_err() { break; } } });
        std::thread::spawn(move || {
            let mut out = out;
            unsafe { let _ = ConnectNamedPipe(HANDLE(out.as_raw_handle()), None); }
            while let Some(b) = sounds.next() { if out.write_all(&b).is_err() { break; } }
        });
        Ok(Encoder { child, _job: job, queue: Some(queue), pipe, relay, words, counted: (0, Instant::now()) })
    }

    /// One picture and the sound that belongs to it. Never waits. Err: the encoder or the line is stuck or gone.
    pub fn push(&mut self, f: Arc<Frame>, sound: Vec<u8>) -> Result<(), String> {
        if let Ok(Some(_)) = self.child.try_wait() { return Err(self.why("the video encoder stopped")); }
        let up = self.up();
        self.queue.as_mut().unwrap().push(f, sound, up, Instant::now()).map_err(|e| self.why(match e { Stop::Stuck => "the internet connection is too slow or stuck", Stop::Gone => "the video encoder stopped" }))
    }

    pub fn check(&self) -> Result<(), String> {
        match self.relay.as_ref().map(|r| r.line()) {
            Some(Line::Refused) => Err("REFUSED".into()),
            Some(Line::Down(e)) => Err(e),
            _ => Ok(()),
        }
    }

    /// Pictures that found no room while the connection came up.
    pub fn left_out(&self) -> u32 { self.queue.as_ref().map_or(0, |q| q.left_out) }

    pub fn up(&self) -> bool { self.relay.as_ref().is_none_or(|r| r.line() == Line::Up) }

    /// What went over the line since the last call.
    pub fn kbps(&mut self) -> u32 {
        let Some(r) = &self.relay else { return 0 };
        let (b, t) = (r.bytes.load(Ordering::Relaxed), Instant::now());
        let k = (b - self.counted.0) as f64 * 8.0 / 1000.0 / (t - self.counted.1).as_secs_f64().max(0.001);
        self.counted = (b, t);
        k as u32
    }

    fn why(&self, fallback: &str) -> String {
        if let Err(e) = self.check() { return e; }
        if self.relay.is_none() && self.words.lock().unwrap().iter().any(|l| l.contains("401")) { return "REFUSED".into(); }
        fallback.into()
    }
}

impl Drop for Encoder {
    /// Stops at once: nothing that is still waiting in here gets sent. Then ffmpeg may end by itself: killed in the middle of a picture it left the
    /// NVIDIA driver with an error in about every fourth stop.
    fn drop(&mut self) {
        let t = Instant::now();
        // Without the relay ffmpeg itself holds the line to the server: then only its end ends the sending.
        if let Some(r) = &self.relay { r.cut(); } else { let _ = self.child.kill(); }
        if let Some(q) = self.queue.take() { q.over.store(true, Ordering::SeqCst); } // no more pictures and no more sound: the end of its input
        while t.elapsed() < END && matches!(self.child.try_wait(), Ok(None)) { std::thread::sleep(Duration::from_millis(5)); }
        let own = !matches!(self.child.try_wait(), Ok(None));
        if !own { let _ = self.child.kill(); }
        let _ = self.child.wait();
        logln!("ffmpeg {} after {} ms", if own { "ended by itself" } else { "had to be ended" }, t.elapsed().as_millis());
        self.relay = None;
        // If ffmpeg never opened the sound pipe, its thread still waits for someone: be that someone.
        let _ = std::fs::OpenOptions::new().read(true).open(&self.pipe);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// What has been pushed with the number `n` arrives as a pair with the same number.
    struct Rig { q: Queue, v: Tail<Arc<Frame>>, a: Tail<Vec<u8>>, t: Instant, n: i64 }
    impl Rig {
        fn new() -> Rig { let (q, v, a) = Queue::new(); Rig { q, v, a, t: Instant::now(), n: 0 } }
        fn push(&mut self, up: bool) -> Result<(), Stop> {
            self.n += 1;
            self.t += Duration::from_micros(33_333);
            self.q.push(Arc::new(Frame { t: self.n, nv12: vec![] }), self.n.to_le_bytes().to_vec(), up, self.t)
        }
        fn take(&mut self) -> i64 {
            let (f, s) = (self.v.next().unwrap(), self.a.next().unwrap());
            assert_eq!(f.t.to_le_bytes().to_vec(), s, "picture and sound belong together");
            f.t
        }
        fn waiting(&self) -> usize { self.q.waiting[0].load(Ordering::Relaxed) }
        /// Pictures until the stall is noticed.
        fn stall(&mut self) -> usize { (1..1000).find(|_| self.push(true) == Err(Stop::Stuck)).unwrap() }
    }

    #[test]
    fn a_slow_start_is_no_fault() {
        let mut r = Rig::new();
        for _ in 0..20 * 30 { assert_eq!(r.push(false), Ok(())); }
        assert_eq!((r.waiting(), r.q.left_out), (QUEUE, 540), "no more memory than before");
        // The server says yes; ffmpeg works through the pile at three times the speed.
        for _ in 0..30 { assert_eq!(r.push(true), Ok(())); for _ in 0..3 { if r.waiting() > 0 { r.take(); } } }
        assert_eq!(r.waiting(), 0);
        r.push(true).unwrap();
        assert_eq!(r.take(), r.n, "from here on nothing is late");
    }

    #[test]
    fn sound_that_waits_alone_is_no_fault_either() {
        // ffmpeg opens the pictures first and the sound a little later.
        let mut r = Rig::new();
        for _ in 0..90 { r.push(false).unwrap(); if r.waiting() > 0 { let _ = r.v.next(); } }
        assert_eq!(r.q.left_out, 30);
    }

    #[test]
    fn a_stall_in_the_middle_is_found_after_two_seconds() {
        let mut r = Rig::new();
        for _ in 0..10 * 30 { r.push(true).unwrap(); r.take(); }
        assert_eq!(r.stall(), QUEUE + 1);
        assert_eq!(r.q.left_out, 0);
    }

    #[test]
    fn a_stall_right_after_a_slow_start_too() {
        let mut r = Rig::new();
        for _ in 0..5 * 30 { r.push(false).unwrap(); }
        let n = r.stall();
        assert!((60..=62).contains(&n), "{n}");
    }

    #[test]
    fn an_encoder_that_is_gone_is_said_at_once() {
        let mut r = Rig::new();
        r.push(true).unwrap();
        let Rig { mut q, v, a, t, .. } = r;
        drop((v, a));
        assert_eq!(q.push(Arc::new(Frame { t: 0, nv12: vec![] }), vec![], true, t), Err(Stop::Gone));
    }
}
