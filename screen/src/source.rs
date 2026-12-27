//! The station: a child process writing PCM, restarted when it ends or stalls, and a player that never runs dry audibly.

use crate::consts::{RATE, SAMPLES};
use std::collections::VecDeque;
use std::io::Read;
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

const TARGET: f64 = 3.0; // seconds we like to have in hand
const CAP: usize = 14 * RATE; // sample pairs; a full buffer makes the child wait
const STALL: Duration = Duration::from_secs(15);
const FADE: usize = RATE * 30 / 1000;

/// Sound that lasts so long, with no longer pause than this, proves that the station is back.
const PROOF: Duration = Duration::from_secs(10);
const PAUSE: Duration = Duration::from_secs(2);
/// Seconds between two tries: the first, the most while an outage is young, the most later, and how long it is young.
const FIRST: u64 = 2;
const SOON: u64 = 8;
const LATER: u64 = 20;
const YOUNG: Duration = Duration::from_secs(600);

/// Hears whether a connection brings steady sound. Goes by the clock, not by the amount: a station sends a burst first.
#[derive(Default)]
struct Steady {
    since: Option<Instant>,
    last: Option<Instant>,
    /// The latest moment of steady sound.
    proved: Option<Instant>,
}

impl Steady {
    fn hear(&mut self, now: Instant, loud: bool) {
        if !loud {
            return;
        }
        if self.last.is_none_or(|l| now - l > PAUSE) {
            self.since = Some(now);
        }
        self.last = Some(now);
        if self.since.is_some_and(|s| now - s >= PROOF) {
            self.proved = Some(now);
        }
    }
}

/// How long to wait before the next try. Only steady sound starts it over.
struct Retry {
    /// Beginning of the outage.
    since: Instant,
    wait: u64,
}

impl Retry {
    fn new(now: Instant) -> Retry {
        Retry { since: now, wait: FIRST }
    }

    /// A connection has ended; `proved` is its latest moment of steady sound.
    fn next(&mut self, now: Instant, proved: Option<Instant>) -> u64 {
        if let Some(p) = proved {
            *self = Retry::new(p);
        }
        let wait = self.wait.min(if now - self.since < YOUNG { SOON } else { LATER });
        self.wait = (wait * 2).min(LATER);
        wait
    }
}

/// Children we must not leave behind.
static CHILDREN: Mutex<Vec<u32>> = Mutex::new(Vec::new());

/// Starts `sh -c cmd`. It dies with the calling thread on Linux, and `stop_children` ends its whole group.
pub fn shell(cmd: &str, setup: impl FnOnce(&mut Command)) -> std::io::Result<Child> {
    let mut c = Command::new("sh");
    c.arg("-c").arg(cmd).stdin(Stdio::null()).stdout(Stdio::piped());
    setup(&mut c);
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        c.process_group(0);
        // SAFETY: prctl is async-signal-safe.
        unsafe {
            c.pre_exec(|| {
                #[cfg(target_os = "linux")]
                libc::prctl(libc::PR_SET_PDEATHSIG, libc::SIGKILL);
                Ok(())
            });
        }
    }
    let child = c.spawn()?;
    CHILDREN.lock().unwrap().push(child.id());
    Ok(child)
}

/// Kills a child and everything it started, and reaps it.
pub fn end(child: &mut Child) {
    #[cfg(unix)]
    // SAFETY: plain system call on a group we created.
    unsafe {
        libc::kill(-(child.id() as i32), libc::SIGKILL);
    }
    let _ = child.kill();
    let _ = child.wait();
    CHILDREN.lock().unwrap().retain(|p| *p != child.id());
}

pub fn stop_children() {
    for _pid in CHILDREN.lock().map(|mut v| std::mem::take(&mut *v)).unwrap_or_default() {
        #[cfg(unix)]
        // SAFETY: as above.
        unsafe {
            libc::kill(-(_pid as i32), libc::SIGKILL);
        }
        #[cfg(windows)]
        let _ = Command::new("taskkill").args(["/F", "/T", "/PID", &_pid.to_string()]).stdout(Stdio::null()).stderr(Stdio::null()).status();
    }
}

#[derive(Default)]
struct Ring {
    pairs: VecDeque<[i16; 2]>,
    /// Pairs that ever arrived, to see how fast they come.
    total: u64,
    last: Option<Instant>,
}

#[derive(Clone)]
pub struct Station {
    ring: Arc<(Mutex<Ring>, Condvar)>,
    live: bool,
    pub restarts: Arc<AtomicU32>,
}

impl Station {
    /// A station that already sent everything it ever will (offline renders, tests).
    pub fn fixed(pairs: Vec<[i16; 2]>) -> Station {
        let s = Station { ring: Default::default(), live: false, restarts: Default::default() };
        let mut r = s.ring.0.lock().unwrap();
        r.total = pairs.len() as u64;
        r.pairs = pairs.into();
        drop(r);
        s
    }

    pub fn start(cmd: String) -> Station {
        let s = Station { ring: Default::default(), live: true, restarts: Default::default() };
        let t = s.clone();
        std::thread::Builder::new().name("source".into()).spawn(move || t.keep_running(&cmd)).unwrap();
        s
    }

    fn keep_running(&self, cmd: &str) {
        let mut retry = Retry::new(Instant::now());
        loop {
            let began = Instant::now();
            let mut proved = None;
            match shell(cmd, |_| {}) {
                Ok(mut child) => {
                    let out = child.stdout.take().unwrap();
                    self.ring.0.lock().unwrap().last = Some(Instant::now());
                    let child = Arc::new(Mutex::new(Some(child)));
                    let done = Arc::new(());
                    self.watch(child.clone(), Arc::downgrade(&done));
                    proved = self.read(out);
                    drop(done);
                    // The next stream will not continue this one: round off the end.
                    let mut r = self.ring.0.lock().unwrap();
                    for (i, p) in r.pairs.iter_mut().rev().take(FADE).enumerate() {
                        *p = p.map(|v| (v as i32 * i as i32 / FADE as i32) as i16);
                    }
                    drop(r);
                    let ended = child.lock().unwrap().take();
                    if let Some(mut c) = ended {
                        end(&mut c);
                    }
                }
                Err(e) => eprintln!("source: cannot start: {e}"),
            }
            let wait = retry.next(Instant::now(), proved);
            eprintln!("source: ended after {:.0} s, again in {wait} s", began.elapsed().as_secs_f32());
            std::thread::sleep(Duration::from_secs(wait));
            self.restarts.fetch_add(1, Ordering::Relaxed);
        }
    }

    /// Ends a child that has sent nothing for a while although there is room.
    fn watch(&self, child: Arc<Mutex<Option<Child>>>, alive: std::sync::Weak<()>) {
        let ring = self.ring.clone();
        std::thread::spawn(move || {
            while alive.upgrade().is_some() {
                std::thread::sleep(Duration::from_millis(500));
                let quiet = {
                    let r = ring.0.lock().unwrap();
                    r.pairs.len() < CAP && r.last.is_some_and(|t| t.elapsed() > STALL)
                };
                if quiet && alive.upgrade().is_some() {
                    if let Some(mut c) = child.lock().unwrap().take() {
                        eprintln!("source: stalled");
                        end(&mut c);
                    }
                    return;
                }
            }
        });
    }

    /// Until the end of the stream. Returns the latest moment of steady sound, if there was any.
    fn read(&self, mut out: impl Read) -> Option<Instant> {
        let mut steady = Steady::default();
        let mut buf = [0u8; 16384];
        let (mut have, mut fresh) = (0, 0);
        loop {
            let n = match out.read(&mut buf[have..]) {
                Ok(0) => return steady.proved,
                Ok(n) => n,
                Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
                Err(_) => return steady.proved,
            };
            have += n;
            let whole = have / 4 * 4;
            // Above -60 dBFS, as in backup.rs.
            steady.hear(Instant::now(), buf[..whole].chunks_exact(2).any(|b| i16::from_le_bytes([b[0], b[1]]).unsigned_abs() > 32));
            let mut r = self.ring.0.lock().unwrap();
            while r.pairs.len() >= CAP {
                r = self.ring.1.wait_timeout(r, Duration::from_millis(200)).unwrap().0;
                r.last = Some(Instant::now());
            }
            r.pairs.extend(buf[..whole].chunks_exact(4).map(|b| {
                fresh = (fresh + 1).min(FADE);
                [i16::from_le_bytes([b[0], b[1]]), i16::from_le_bytes([b[2], b[3]])].map(|v| (v as i32 * fresh as i32 / FADE as i32) as i16)
            }));
            r.total += whole as u64 / 4;
            r.last = Some(Instant::now());
            drop(r);
            buf.copy_within(whole..have, 0);
            have -= whole;
        }
    }

    pub fn seconds(&self) -> f64 {
        self.ring.0.lock().unwrap().pairs.len() as f64 / RATE as f64
    }
}

enum State {
    /// Collecting before we (re)start: frames waited since the first sample, and what had arrived in each of the
    /// last ten frames.
    Filling { frames: u32, seen: VecDeque<u64> },
    Playing,
}

/// Takes exactly one frame of audio at a time and hides every gap behind short fades.
pub struct Player {
    station: Station,
    state: State,
    fade_in: usize,
    fill: f64,
    /// Frames without music.
    pub silent: u32,
    /// Offline only: pretend the station sends nothing.
    pub mute: bool,
}

impl Player {
    pub fn new(station: Station) -> Player {
        Player { station, state: State::Filling { frames: 0, seen: VecDeque::new() }, fade_in: FADE, fill: TARGET, silent: 0, mute: false }
    }

    /// Fills `out` with SAMPLES stereo pairs in -1..1. Returns whether there was any music.
    pub fn pull(&mut self, out: &mut [f32]) -> bool {
        out.fill(0.0);
        if self.mute {
            self.silent = self.silent.saturating_add(1);
            self.fade_in = 0;
            return false;
        }
        let mut r = self.station.ring.0.lock().unwrap();
        let have = r.pairs.len();
        if let State::Filling { frames, seen } = &mut self.state {
            // The station sends a burst when we connect. Wait until it settles, then start with TARGET in hand.
            seen.push_back(r.total);
            let steady = seen.len() > 10 && r.total - seen.pop_front().unwrap() < 16 * SAMPLES as u64;
            *frames = if have > 0 { *frames + 1 } else { 0 };
            let want = (TARGET * RATE as f64) as usize;
            let ready = (!self.station.live && have >= SAMPLES + FADE)
                || (have >= want && steady) 
                || have >= want * 3
                || (*frames >= 180 && have >= RATE);
            if !ready {
                self.silent = self.silent.saturating_add(1);
                return false;
            }
            if self.station.live {
                r.pairs.drain(..have.saturating_sub(want));
            }
            self.state = State::Playing;
            self.fade_in = 0;
            self.fill = TARGET;
        }
        let have = r.pairs.len();
        let n = have.min(SAMPLES);
        for (o, p) in out.chunks_exact_mut(2).zip(r.pairs.drain(..n)) {
            o[0] = p[0] as f32 / 32768.0;
            o[1] = p[1] as f32 / 32768.0;
        }
        if have < SAMPLES + FADE {
            r.pairs.clear(); // at most 30 ms, and whatever comes next will not continue it
        }
        drop(r);
        self.station.ring.1.notify_one();
        if have < SAMPLES + FADE {
            // The next frame would come up short: fade what we have.
            let f = n.min(FADE);
            for i in 0..f {
                let g = (f - i) as f32 / (f + 1) as f32;
                out[(n - f + i) * 2] *= g;
                out[(n - f + i) * 2 + 1] *= g;
            }
            self.state = State::Filling { frames: 0, seen: VecDeque::new() };
        }
        if self.fade_in < FADE {
            for o in out.chunks_exact_mut(2).take(n) {
                let g = (self.fade_in as f32 / FADE as f32).min(1.0);
                o[0] *= g;
                o[1] *= g;
                self.fade_in += 1;
            }
        }
        self.fill += (have as f64 / RATE as f64 - self.fill) * 0.003;
        self.silent = 0;
        true
    }

    /// Fraction by which to stretch the frame period: negative when too much audio waits.
    pub fn nudge(&self) -> f64 {
        if !matches!(self.state, State::Playing) {
            return 0.0;
        }
        let err = TARGET - self.fill;
        (err.abs() - 0.4).max(0.0).min(1.0) * 0.002 * err.signum()
    }

    pub fn buffered(&self) -> f64 {
        self.station.seconds()
    }

    pub fn restarts(&self) -> u32 {
        self.station.restarts.load(Ordering::Relaxed)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sine(n: usize) -> Vec<[i16; 2]> {
        (0..n).map(|i| [((i as f32 * 0.05).sin() * 20000.0) as i16; 2]).collect()
    }

    #[test]
    fn gaps_have_no_clicks() {
        let st = Station::fixed(sine(RATE * 4 + 777));
        let mut p = Player::new(st.clone());
        let mut all = Vec::new();
        let mut frame = vec![0.0; SAMPLES * 2];
        for i in 0..400 {
            if i == 200 {
                let mut r = st.ring.0.lock().unwrap();
                r.pairs.extend(sine(RATE * 4));
                r.total += RATE as u64 * 4;
            }
            p.pull(&mut frame);
            all.extend(frame.iter().step_by(2).copied());
        }
        assert_eq!(all.len(), 400 * SAMPLES);
        let step = all.windows(2).map(|w| (w[1] - w[0]).abs()).fold(0.0, f32::max);
        assert!(step < 0.035, "jump of {step}");
        assert!(all.iter().filter(|v| v.abs() > 0.01).count() > RATE * 7);
    }

    #[test]
    fn nudge_is_small_and_goes_the_right_way() {
        let mut p = Player::new(Station::fixed(sine(RATE)));
        p.state = State::Playing;
        for (fill, sign) in [(12.0, -1.0), (3.2, 0.0), (0.5, 1.0)] {
            p.fill = fill;
            let n = p.nudge();
            assert!(n.abs() <= 0.002 && n * sign >= 0.0 && (sign == 0.0) == (n == 0.0), "{fill} {n}");
        }
    }

    /// Tries against a station that ends each connection after `lasts` seconds, for so many seconds: the waits.
    fn tries(retry: &mut Retry, now: &mut Instant, lasts: f64, sound: bool, seconds: f64) -> Vec<u64> {
        let (end, mut waits) = (*now + Duration::from_secs_f64(seconds), Vec::new());
        while *now < end {
            let mut s = Steady::default();
            for i in 0..=(lasts * 10.0) as u64 {
                s.hear(*now + Duration::from_millis(i * 100), sound);
            }
            *now += Duration::from_secs_f64(lasts);
            waits.push(retry.next(*now, s.proved));
            *now += Duration::from_secs(*waits.last().unwrap());
        }
        waits
    }

    #[test]
    fn a_lost_station_is_tried_often_but_not_too_often() {
        let mut now = Instant::now();
        let mut r = Retry::new(now);
        // Refused at once, for the first ten minutes: never more than 8 s, never less than 2.
        let w = tries(&mut r, &mut now, 0.0, false, 595.0);
        assert_eq!(w[..4], [2, 4, 8, 8]);
        assert!(w[2..].iter().all(|w| *w == 8), "{w:?}");
        // Later at most 20.
        let w = tries(&mut r, &mut now, 0.0, false, 3600.0);
        assert!(w[2..].iter().all(|w| *w == 20), "{w:?}");
        // A station that plays 9 s and drops, or sends only silence for a minute, has not come back.
        assert!(tries(&mut r, &mut now, 9.0, true, 300.0).iter().all(|w| *w == 20));
        assert!(tries(&mut r, &mut now, 60.0, false, 300.0).iter().all(|w| *w == 20));
        // Ten seconds of sound start it over, and the ten minutes too.
        assert_eq!(tries(&mut r, &mut now, 10.5, true, 1.0), [2]);
        assert_eq!(tries(&mut r, &mut now, 0.5, true, 30.0), [4, 8, 8, 8]);
    }

    #[test]
    fn steady_sound_has_no_long_pause() {
        let t = Instant::now();
        let at = |s: f64| t + Duration::from_secs_f64(s);
        // A burst, however long its music, proves nothing.
        let mut s = Steady::default();
        (0..500).for_each(|i| s.hear(at(i as f64 * 0.001), true));
        assert!(s.proved.is_none());
        // 3 s of nothing after 8 s: it starts again.
        let mut s = Steady::default();
        (0..=80).chain(110..=190).for_each(|i| s.hear(at(i as f64 * 0.1), true));
        assert!(s.proved.is_none());
        // Silence that does arrive is a pause as well, but one of 1.5 s does no harm.
        let mut s = Steady::default();
        (0..=105).for_each(|i| s.hear(at(i as f64 * 0.1), !(40..55).contains(&i)));
        assert_eq!(s.proved, Some(at(10.5)));
    }

    #[test]
    fn a_source_that_dies_comes_back() {
        let st = Station::start("printf 'abcdefgh'; exit 1".into());
        // Two pairs from each connection, so four take a second one: after 2 s, or later when starting a program is slow.
        let began = Instant::now();
        while st.ring.0.lock().unwrap().total < 4 && began.elapsed().as_secs() < 20 {
            std::thread::sleep(Duration::from_millis(50));
        }
        assert!(st.restarts.load(Ordering::Relaxed) >= 1);
        assert!(began.elapsed().as_secs_f32() > 1.9, "never sooner than after two seconds");
        assert!(st.ring.0.lock().unwrap().total >= 4);
    }
}
