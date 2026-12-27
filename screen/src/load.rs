//! Watches how busy the server is, on a thread of its own, and says how many cameras it can carry.

use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::Arc;

/// Cores the whole broadcast (we, the encoder, the decoders) may use, and how full the machine may be. The rest of the
/// server's three cores belongs to the relay for the viewers.
const CORES: f32 = 1.8;
const FULL: f32 = 0.93;
/// What a midnight costs more than the minutes before it.
const FIREWORKS: f32 = 0.15;
/// A camera in a tile costs about this much of what it costs in the full window.
const TILE: f32 = 0.85;
/// Seconds between two looks, looks in a row that count, and looks after which one more camera is tried again.
#[cfg(target_os = "linux")]
const EVERY: u64 = 2;
const BAD: u32 = 4;
const REST: u32 = 8;
const CALM: u32 = 300;

/// How near a midnight is. Before it we make room in time, during it only an emergency changes anything.
#[derive(Clone, Copy, PartialEq, Debug, Default)]
pub enum When {
    #[default]
    Usual,
    Soon,
    Midnight,
}

/// One look at the server.
#[derive(Clone, Copy, Default)]
pub struct Look {
    /// Cores the broadcast uses, and those of them that go into decoding cameras.
    pub cores: f32,
    pub decoding: f32,
    /// How busy the machine is, 0 to 1.
    pub full: f32,
    /// Frames that came late since the last look.
    pub late: u32,
    /// Cameras on the wall (0 or 1 without a wall), and cameras being decoded.
    pub shown: usize,
    pub running: usize,
    pub when: When,
}

/// Decides from one look at a time.
pub struct Judge {
    max: usize,
    bad: u32,
    calm: u32,
    rest: u32,
    /// Grows each time another camera proved too much.
    patience: u32,
    /// Cost of one camera in a tile, as far as we know.
    each: f32,
    usual: f32,
}

impl Judge {
    pub fn new() -> Judge {
        Judge { max: 4, bad: 0, calm: 0, rest: 0, patience: CALM, each: 0.0, usual: 0.0 }
    }

    /// Returns how many cameras there may be, never fewer than two.
    pub fn look(&mut self, l: Look) -> usize {
        let limit = if l.when == When::Soon { CORES - FIREWORKS } else { CORES };
        let late = l.late >= 6 || l.full > FULL;
        let bad = late || (l.cores > limit && l.when != When::Midnight);
        self.rest = self.rest.saturating_sub(1);
        // Starting and stopping cameras costs for a moment; only what lasts counts. Late frames are not waited for long.
        self.bad = if bad && self.rest == 0 { self.bad + 1 + late as u32 } else { 0 };
        self.usual += (l.cores - self.usual) * if self.usual == 0.0 { 1.0 } else { 0.25 };
        if l.running > 0 && l.decoding > 0.02 && self.rest == 0 {
            let one = l.decoding / l.running as f32 * if l.shown < 2 { TILE } else { 1.0 };
            self.each += (one - self.each) * if self.each == 0.0 { 1.0 } else { 0.25 };
        }
        // Without a wall nobody sees the number change: it says how many cameras would fit, fireworks included.
        if l.shown < 2 && self.each > 0.0 {
            if l.running == 1 && !bad {
                let without = self.usual - self.each / TILE;
                let room = (CORES - FIREWORKS - without) / self.each;
                self.max = (room.max(0.0) as usize).clamp(2, 4);
            }
            self.calm = 0;
            return self.max;
        }
        let one_more = self.usual + self.each < CORES - FIREWORKS && l.full < 0.8;
        self.calm = if !bad && one_more && l.when == When::Usual { self.calm + 1 } else { 0 };
        if self.bad >= BAD && l.shown > 2 {
            self.max = l.shown.min(self.max) - 1;
            (self.bad, self.rest, self.calm) = (0, REST, 0);
            self.max = self.max.max(2);
            self.patience = (self.patience * 2).min(CALM * 8);
        } else if self.calm >= self.patience && self.max < 4 {
            self.max += 1;
            (self.calm, self.rest) = (0, REST);
        }
        self.max
    }
}

#[derive(Default)]
pub struct Load {
    /// How many cameras are allowed; 0 until the first look.
    max: AtomicU32,
    /// Hundredths of a core the broadcast uses, those for decoding, and hundredths of the machine in use.
    cores: AtomicU32,
    decoding: AtomicU32,
    full: AtomicU32,
    late: AtomicU32,
    /// Cameras on the wall, cameras decoded and how near midnight is, in one number.
    scene: AtomicU32,
}

impl Load {
    pub fn start() -> Arc<Load> {
        let l = Arc::new(Load::default());
        #[cfg(target_os = "linux")]
        {
            let l = l.clone();
            let _ = std::thread::Builder::new().name("load".into()).spawn(move || watch(&l));
        }
        l
    }

    /// Every frame.
    pub fn note(&self, shown: usize, running: usize, when: When, late: bool) {
        self.scene.store((shown | running << 8 | (when as usize) << 16) as u32, Ordering::Relaxed);
        self.late.fetch_add(late as u32, Ordering::Relaxed);
    }

    pub fn max(&self) -> usize {
        match self.max.load(Ordering::Relaxed) {
            0 => 4,
            n => n as usize,
        }
    }

    /// Cores of the broadcast, those for decoding cameras, and share of the machine in use.
    pub fn now(&self) -> [f64; 3] {
        [&self.cores, &self.decoding, &self.full].map(|v| v.load(Ordering::Relaxed) as f64 / 100.0)
    }
}

/// Clock ticks used by every process, and its parent, from the lines of /proc/PID/stat.
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
fn parse(stat: &str) -> Option<(u32, u32, u64)> {
    let (head, tail) = stat.rsplit_once(')')?; // the name may contain anything
    let f: Vec<&str> = tail.split_whitespace().collect();
    let ticks = |i: usize| f.get(i)?.parse::<u64>().ok();
    Some((head.split_once(' ')?.0.parse().ok()?, f.get(1)?.parse().ok()?, ticks(11)? + ticks(12)?))
}

/// The processes below `root`, itself included.
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
fn family(all: &[(u32, u32, u64)], root: u32) -> Vec<(u32, u64)> {
    let mut found: Vec<(u32, u64)> = all.iter().filter(|p| p.0 == root).map(|p| (p.0, p.2)).collect();
    let mut i = 0;
    while i < found.len() {
        let parent = found[i].0;
        for p in all.iter().filter(|p| p.1 == parent && p.0 != parent) {
            if !found.iter().any(|f| f.0 == p.0) {
                found.push((p.0, p.2));
            }
        }
        i += 1;
    }
    found
}

#[cfg(target_os = "linux")]
fn watch(l: &Load) {
    // Our parent starts us and the encoder. Started by hand we may have the shell or init above us: then only we count.
    // SAFETY: plain questions to the system.
    let (parent, hz) = unsafe { (libc::getppid() as u32, libc::sysconf(libc::_SC_CLK_TCK).max(1) as f32) };
    let name = std::fs::read_to_string(format!("/proc/{parent}/cmdline")).unwrap_or_default();
    let root = if name.contains("radio_stream") { parent } else { std::process::id() };
    let look = || {
        let all: Vec<_> = std::fs::read_dir("/proc")
            .into_iter()
            .flatten()
            .flatten()
            .filter(|e| e.file_name().to_string_lossy().bytes().all(|b| b.is_ascii_digit()))
            .filter_map(|e| parse(&std::fs::read_to_string(e.path().join("stat")).ok()?))
            .collect();
        let cpu: Vec<u64> = std::fs::read_to_string("/proc/stat")
            .unwrap_or_default()
            .lines()
            .next()
            .unwrap_or_default()
            .split_whitespace()
            .skip(1)
            .take(8)
            .filter_map(|v| v.parse().ok())
            .collect();
        let total: u64 = cpu.iter().sum();
        let idle = cpu.get(3).copied().unwrap_or(0) + cpu.get(4).copied().unwrap_or(0);
        let cameras: Vec<u32> = all
            .iter()
            .filter(|p| p.1 == std::process::id())
            .filter(|p| std::fs::read_to_string(format!("/proc/{}/cmdline", p.0)).is_ok_and(|c| c.contains("live_source")))
            .flat_map(|p| family(&all, p.0))
            .map(|p| p.0)
            .collect();
        (family(&all, root), total, idle, std::time::Instant::now(), cameras)
    };
    let mut judge = Judge::new();
    let mut last = look();
    loop {
        std::thread::sleep(std::time::Duration::from_secs(EVERY));
        let now = look();
        // Only processes that were there both times; one that has just begun counts from its start.
        let used = |of: &dyn Fn(u32) -> bool| -> f32 {
            let grown = |p: &(u32, u64)| p.1 - last.0.iter().find(|o| o.0 == p.0).map_or(0, |o| o.1.min(p.1));
            now.0.iter().filter(|p| of(p.0)).map(grown).sum::<u64>() as f32 / hz / (now.3 - last.3).as_secs_f32()
        };
        let (cores, decoding) = (used(&|_| true), used(&|p| now.4.contains(&p)));
        let total = now.1.saturating_sub(last.1).max(1);
        let full = 1.0 - now.2.saturating_sub(last.2) as f32 / total as f32;
        l.cores.store((cores * 100.0) as u32, Ordering::Relaxed);
        l.decoding.store((decoding * 100.0) as u32, Ordering::Relaxed);
        l.full.store((full * 100.0) as u32, Ordering::Relaxed);
        let before = l.max();
        let scene = l.scene.load(Ordering::Relaxed) as usize;
        let max = judge.look(Look {
            cores,
            decoding,
            full,
            late: l.late.swap(0, Ordering::Relaxed),
            shown: scene & 255,
            running: scene >> 8 & 255,
            when: [When::Usual, When::Soon, When::Midnight][(scene >> 16).min(2)],
        });
        if max != before {
            eprintln!("wall: {cores:.2} cores, {decoding:.2} for cameras, machine {:.0} % busy: at most {max} cameras", full * 100.0);
        }
        l.max.store(max as u32, Ordering::Relaxed);
        last = now;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A server where a camera costs `each` and everything else 0.6 cores.
    fn at(shown: usize, each: f32) -> Look {
        let decoding = each * shown as f32;
        Look { cores: 0.6 + decoding, decoding, full: 0.5, shown, running: shown, ..Look::default() }
    }

    #[test]
    fn steps_down_when_it_lasts_and_tries_again_much_later() {
        let mut j = Judge::new();
        assert!((0..3).all(|_| j.look(at(4, 0.35)) == 4), "a short peak is nothing");
        assert_eq!(j.look(at(4, 0.2)), 4);
        assert_eq!((0..4).map(|_| j.look(at(4, 0.35))).last(), Some(3));
        // The change itself costs; the next step waits for it. Three at 0.35 fit, a fourth would not.
        assert!((0..3000).all(|_| j.look(at(3, 0.35)) == 3));
        // The cameras became cheaper.
        let looks = (1..5000).find(|_| j.look(at(3, 0.15)) == 4).unwrap();
        assert!((550..700).contains(&looks), "{looks}");
        assert!((0..200).all(|_| j.look(Look { late: 60, ..at(2, 0.9) }) >= 2), "two always stay");
    }

    #[test]
    fn late_frames_and_a_full_machine_are_quicker() {
        for l in [Look { late: 7, ..at(4, 0.1) }, Look { full: 0.97, ..at(4, 0.1) }] {
            let mut j = Judge::new();
            assert_eq!((j.look(l), j.look(l)), (4, 3));
        }
    }

    #[test]
    fn knows_from_one_camera_how_many_would_fit() {
        for (each, fit) in [(0.15, 4), (0.3, 4), (0.4, 3), (0.6, 2), (1.0, 2)] {
            let mut j = Judge::new();
            assert_eq!((0..10).map(|_| j.look(at(1, each))).last(), Some(fit), "{each}");
        }
    }

    #[test]
    fn makes_room_before_midnight_and_keeps_still_during_it() {
        let mut j = Judge::new();
        let l = at(4, 0.28); // 1.72
        assert!((0..50).all(|_| j.look(l) == 4));
        assert_eq!((0..4).map(|_| j.look(Look { when: When::Soon, ..l })).last(), Some(3));
        let mut j = Judge::new();
        j.max = 3;
        j.patience = 1;
        assert!((0..100).all(|_| j.look(Look { when: When::Midnight, ..at(3, 0.1) }) == 3), "nobody comes back");
        assert!((0..100).all(|_| j.look(Look { when: When::Midnight, ..at(3, 0.45) }) == 3), "a little over is fine");
        assert_eq!((0..2).map(|_| j.look(Look { when: When::Midnight, late: 9, ..at(3, 0.45) })).last(), Some(2));
    }

    #[test]
    fn reads_the_process_list() {
        let line = |pid: u32, name: &str, parent: u32, u: u32| format!("{pid} ({name}) S {parent} 1 1 0 -1 4194560 1 0 0 0 {u} 5 0 0 20 0 1 0 1 1");
        let all: Vec<_> =
            [line(10, "python3", 1, 100), line(11, "radio (x) y", 10, 40), line(12, "bash", 11, 0), line(13, "ffmpeg", 12, 70), line(99, "nginx", 1, 900)]
                .iter()
                .filter_map(|l| parse(l))
                .collect();
        assert_eq!(all[1], (11, 10, 45));
        assert_eq!(family(&all, 10), [(10, 105), (11, 45), (12, 5), (13, 75)]);
        assert!(parse("junk").is_none() && parse("5 (x) S").is_none());
    }

    /// Runs on the server only: sees what a busy child costs.
    #[cfg(target_os = "linux")]
    #[test]
    fn watches_a_real_child() {
        // On a crowded machine the child may get too little time to be seen. A second try has to show the same as the first.
        let mut seen = Vec::new();
        for _ in 0..2 {
            let l = Load::start();
            let mut child = std::process::Command::new("sh").args(["-c", "while :; do :; done # live_source"]).spawn().unwrap();
            std::thread::sleep(std::time::Duration::from_secs(7));
            let _ = child.kill();
            let _ = child.wait();
            let [cores, decoding, full] = l.now();
            if cores >= decoding && decoding > 0.3 && full > 0.1 && full <= 1.0 {
                return;
            }
            seen.push([cores, decoding, full]);
        }
        panic!("cores, decoding, share of the machine: {seen:?}");
    }
}
