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
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::mpsc::{Receiver, SyncSender, TrySendError, sync_channel};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use windows::Win32::Foundation::HANDLE;
use windows::Win32::Storage::FileSystem::{FILE_FLAG_FIRST_PIPE_INSTANCE, PIPE_ACCESS_OUTBOUND};
use windows::Win32::System::JobObjects::*;
use windows::Win32::System::Pipes::*;
use windows::core::HSTRING;

const NO_WINDOW: u32 = 0x0800_0000;
const QUEUE: usize = 60; // 2 s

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
        "h264_amf" => &["-usage", "lowlatency", "-quality", "balanced", "-rc", "cbr", "-header_insertion_mode", "idr", "-profile:v", "high"],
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
    video: Option<SyncSender<Arc<Frame>>>,
    audio: Option<SyncSender<Vec<u8>>>,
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
        let (vt, vr): (_, Receiver<Arc<Frame>>) = sync_channel(QUEUE);
        let mut stdin = child.stdin.take().unwrap();
        std::thread::spawn(move || { for f in vr { if stdin.write_all(&f.nv12).is_err() { break; } } });
        let (at, ar): (_, Receiver<Vec<u8>>) = sync_channel(QUEUE);
        std::thread::spawn(move || {
            let mut out = out;
            unsafe { let _ = ConnectNamedPipe(HANDLE(out.as_raw_handle()), None); }
            for b in ar { if out.write_all(&b).is_err() { break; } }
        });
        Ok(Encoder { child, _job: job, video: Some(vt), audio: Some(at), pipe, relay, words, counted: (0, Instant::now()) })
    }

    /// One picture and the sound that belongs to it. Never waits. Err: the encoder or the line is stuck or gone.
    pub fn push(&mut self, f: Arc<Frame>, sound: Vec<u8>) -> Result<(), String> {
        if let Ok(Some(_)) = self.child.try_wait() { return Err(self.why("the video encoder stopped")); }
        let v = self.video.as_ref().unwrap().try_send(f);
        let a = self.audio.as_ref().unwrap().try_send(sound);
        match (v, a) {
            (Ok(()), Ok(())) => Ok(()),
            (Err(TrySendError::Full(_)), _) | (_, Err(TrySendError::Full(_))) => Err(self.why("the internet connection is too slow or stuck")),
            _ => Err(self.why("the video encoder stopped")),
        }
    }

    pub fn check(&self) -> Result<(), String> {
        match self.relay.as_ref().map(|r| r.line()) {
            Some(Line::Refused) => Err("REFUSED".into()),
            Some(Line::Down(e)) => Err(e),
            _ => Ok(()),
        }
    }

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
    /// Stops at once: nothing that is still waiting in here gets sent.
    fn drop(&mut self) {
        self.relay = None;
        let _ = self.child.kill();
        let _ = self.child.wait();
        self.video = None;
        self.audio = None;
        // If ffmpeg never opened the sound pipe, its thread still waits for someone: be that someone.
        let _ = std::fs::OpenOptions::new().read(true).open(&self.pipe);
    }
}
