//! Reads the log that VRChat itself writes on this PC, because only VRChat knows where we are and who comes and goes. Two things are taken from it:
//! what kind of instance this is, so that the camera stops by itself in a private one (place.rs), and how many people are in it.
//! Only the number leaves this file, and a scrambled code of the instance. Names and user ids are read, turned into a random-looking number for
//! this one evening, and forgotten with the line they stood in. For the name plate also the world's name and the instance's number, never of a private one. The lines are handled as bytes: a panic can then never quote one.
use crate::clock::now;
use crate::config::name;
use crate::join::sign;
use crate::place::{Kind, Place};
use crate::shared::{Aboard, Shared, State};
use crate::{logln, procs};
use serde_json::{Value, json};
use std::collections::HashSet;
use std::fs::File;
use std::hash::{BuildHasher, RandomState};
use std::io::Read;
use std::os::windows::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, SystemTime};

/// What the server takes, and more than an instance holds.
pub const MOST: usize = 100;
/// No line we care for is longer.
const LINE: usize = 4096;
/// Seconds after VRChat's start. If there is no log by then, or nothing about an instance in it, its logging is probably switched off.
const NO_FILE: u64 = 20;
const SILENT: u64 = 120;
/// Between two looks at the log while a picture is sent. Pictures wait longer than this before they leave (engine.rs), so none can overtake the log.
const LOOK: Duration = Duration::from_millis(30);

/// What the log has told so far. Fed with whatever was added, also half lines.
pub struct Log {
    /// The radio's address: only while something from there was opened in this instance do its people count.
    host: String,
    /// Off: only the lines about the instance are read, nothing about people.
    people: bool,
    /// The full instance id, as long as we are in it. Never shown, logged or sent.
    room: String,
    /// The world's name. VRChat says it before the id (`Entering Room`) and after it (`Joining or Creating Room`).
    world: String,
    coming: String,
    here: HashSet<u64>,
    ours: bool,
    /// How many instances were joined since VRChat started.
    joins: u32,
    hash: RandomState,
    half: Vec<u8>,
}

impl Log {
    pub fn new(host: &str, people: bool) -> Log { Log { host: host.into(), people, room: String::new(), world: String::new(), coming: String::new(), here: HashSet::new(), ours: false, joins: 0, hash: RandomState::new(), half: vec![] } }

    pub fn feed(&mut self, new: &[u8]) {
        for part in new.split_inclusive(|b| *b == b'\n') {
            // Of a line that is too long the rest is dropped: it is none of ours.
            if self.half.len() <= LINE { self.half.extend_from_slice(&part[..part.len().min(LINE + 1)]); }
            if part.ends_with(b"\n") {
                let mut l = std::mem::take(&mut self.half);
                if l.len() <= LINE { self.line(l.trim_ascii_end()); }
                l.fill(0);
                l.clear();
                self.half = l;
            }
        }
    }

    fn line(&mut self, l: &[u8]) {
        let Some(l) = body(l) else { return };
        if let Some(x) = l.strip_prefix(b"[Behaviour] ") {
            if !self.people && x.starts_with(b"OnPlayer") {}
            else if let Some(who) = x.strip_prefix(b"OnPlayerJoined ") { if self.here.len() < 10 * MOST { self.here.insert(self.hash.hash_one(person(who))); } }
            else if let Some(who) = x.strip_prefix(b"OnPlayerLeft ") { self.here.remove(&self.hash.hash_one(person(who))); }
            else if x == b"OnLeftRoom" { self.leave(); }
            else if let Some(world) = x.strip_prefix(b"Entering Room: ").or(x.strip_prefix(b"Joining or Creating Room: ")) {
                *(if self.room.is_empty() { &mut self.coming } else { &mut self.world }) = String::from_utf8_lossy(world).into_owned();
            }
            else if let Some(id) = x.strip_prefix(b"Joining ").filter(|id| id.starts_with(b"wrld_")) {
                self.leave();
                self.joins += 1;
                self.room = String::from_utf8_lossy(id).into_owned();
                self.world = std::mem::take(&mut self.coming);
            }
        } else if !self.people {
        } else if let Some(url) = [&b"[Video Playback] Attempting to resolve URL '"[..], b"[Video Playback] Resolving URL '", b"[AVProVideo] Opening "].iter().find_map(|p| l.strip_prefix(*p)) {
            self.ours |= !self.room.is_empty() && host(url).is_some_and(|h| h.eq_ignore_ascii_case(self.host.as_bytes()));
        }
    }

    /// `NAME #NUMBER` for the name plate, 40 characters at most with the number kept. Of the id only its number, and only if it is one. Empty for a private place.
    pub fn plate(&self) -> String {
        if self.kind().is_none_or(Kind::private) || self.world.trim().is_empty() { return String::new(); }
        let number = self.room.split_once(':').map_or("", |x| x.1.split('~').next().unwrap_or(""));
        let tail = if (1..=8).contains(&number.len()) && number.bytes().all(|b| b.is_ascii_digit()) { format!(" #{number}") } else { String::new() };
        name(&self.world, 40 - tail.len()) + &tail
    }

    fn leave(&mut self) { self.world.clear(); self.room.clear(); self.here.clear(); self.ours = false; }

    /// None while we are between two instances, or before the first.
    pub fn kind(&self) -> Option<Kind> { (!self.room.is_empty()).then(|| Kind::of(&self.room)) }

    /// The people here, once our radio was opened in this instance.
    pub fn aboard(&self) -> Option<u32> { (self.ours && !self.room.is_empty()).then(|| self.here.len().min(MOST) as u32) }
}

/// `2026.12.31 20:15:00 Debug      -  [Behaviour] ...` without what stands before the first bracket. None if it does not begin exactly like this.
fn body(l: &[u8]) -> Option<&[u8]> {
    let (date, l) = l.split_at_checked(20)?;
    let right = date.iter().zip(b"0000.00.00 00:00:00 ").all(|(a, b)| if *b == b'0' { a.is_ascii_digit() } else { a == b });
    let level = l.iter().take_while(|b| b.is_ascii_alphabetic()).count();
    let l = l[level..].trim_ascii_start().strip_prefix(b"-  ")?;
    (right && level > 0).then_some(l)
}

/// Who a join or leave is about: the user id at the very end of the line, because a name may hold anything. All of the text if there is none.
fn person(text: &[u8]) -> &[u8] {
    let id = text.len().checked_sub(43).and_then(|at| text[at..].strip_prefix(b" (usr_")).and_then(|x| x.strip_suffix(b")"));
    id.filter(|x| x.iter().all(|b| b.is_ascii_hexdigit() || *b == b'-')).unwrap_or(text)
}

/// The host of `scheme://host:port/...`.
fn host(url: &[u8]) -> Option<&[u8]> {
    let at = url.windows(3).position(|w| w == b"://").filter(|at| url[..*at].iter().all(u8::is_ascii_alphanumeric))? + 3;
    let h = url[at..].split(|b| b"/\\?#' ".contains(b)).next()?;
    h.rsplit(|b| *b == b'@').next()?.split(|b| *b == b':').next()
}

/// The scrambled instance: two programs in one instance send the same, and nobody can read from it which one it is.
pub fn ride(key: &str, room: &str) -> Option<String> { sign(key, room).map(|s| s[..16].into()) }

/// Adds the number to a beat. Nothing if the server does not count or we do not know yet, null if there is no number.
pub fn tell(st: &State, on: bool, beat: &mut Value) {
    let Some((key, _)) = &st.radio else { return };
    match (st.aboard, ride(key, &st.room)) {
        (Aboard::Unknown, _) if on => {}
        (Aboard::Here(n), Some(r)) if on => { beat["aboard"] = json!(n); beat["ride"] = json!(r); }
        _ => beat["aboard"] = Value::Null,
    }
}

/// The log of a VRChat that is running: the first one made after it started (both in Windows' 100 ns). One that started later has its own.
fn log_of(dir: &Path, started: u64) -> Option<PathBuf> {
    let logs = std::fs::read_dir(dir).ok()?.flatten().filter(|e| { let n = e.file_name(); let n = n.to_string_lossy(); n.starts_with("output_log") && n.ends_with(".txt") });
    logs.filter_map(|e| Some((e.metadata().ok()?.creation_time(), e.path()))).filter(|x| x.0 >= started).min().map(|x| x.1)
}

/// Seconds since then.
fn age(started: u64) -> u64 { SystemTime::now().duration_since(SystemTime::UNIX_EPOCH).map_or(0, |t| t.as_secs() + 11_644_473_600).saturating_sub(started / 10_000_000) }

/// Of several running games the strictest answer counts: nobody knows for sure which one the camera belongs to.
fn strictest(places: &[Place]) -> Place {
    let first = |f: fn(&Place) -> bool| places.iter().copied().find(f);
    first(|p| matches!(p, Place::Here(k) if k.private())).or(first(|p| *p == Place::Unsure)).or(first(|p| *p == Place::Blind)).or(places.first().copied()).unwrap_or_default()
}

/// A game that runs, and its log.
struct Game { pid: u32, started: u64, log: Option<Open> }

impl Game {
    fn place(&self) -> Place {
        match &self.log {
            Some(o) if o.log.joins > 0 => o.log.kind().map_or(Place::Unsure, Place::Here),
            Some(_) if age(self.started) > SILENT => Place::Blind,
            None if age(self.started) > NO_FILE => Place::Blind,
            _ => Place::Unsure,
        }
    }
}

/// A log that is being read.
struct Open { path: PathBuf, file: File, log: Log }

impl Open {
    fn new(path: PathBuf, host: &str, people: bool) -> Option<Open> { Some(Open { file: File::open(&path).ok()?, path, log: Log::new(host, people) }) }

    /// What was added since the last time. False if the file cannot be read any more.
    fn more(&mut self, buf: &mut [u8], s: &Shared) -> bool {
        while !s.stopping() {
            match self.file.read(buf) { Ok(0) => break, Ok(n) => { self.log.feed(&buf[..n]); buf[..n].fill(0); } Err(_) => return false }
        }
        true
    }
}

pub fn run(s: Arc<Shared>) {
    let dir = s.args.test.log.clone().unwrap_or_else(|| PathBuf::from(std::env::var_os("USERPROFILE").unwrap_or_default()).join(r"AppData\LocalLow\VRChat\VRChat"));
    let mut buf = vec![0u8; 65536];
    let mut games: Vec<Game> = vec![];
    let (mut looked, mut was, mut visit) = (i64::MIN, vec![], 0);
    while !s.stopping() {
        let (count, joined) = { let g = s.settings(); (g.passengers, g.me.joined()) };
        let host = s.st().radio.as_ref().map(|r| r.1.clone()).unwrap_or_default();
        let count = count && joined; // before that only the instance itself is read, for the name plate
        if let Some(pid) = s.vr_pid() {
            // Now and then: which games run, and where are their logs? Ours comes first.
            if now() > looked || games.first().is_none_or(|g| g.pid != pid) {
                looked = now() + 5 * crate::clock::SECOND;
                let mut old = std::mem::take(&mut games);
                for p in std::iter::once(pid).chain(procs::all(&s.args.vrchat_exe).into_iter().filter(|p| *p != pid)) {
                    games.push(old.iter().position(|g| g.pid == p).map(|i| old.swap_remove(i)).unwrap_or_else(|| Game { pid: p, started: procs::started(p), log: None }));
                }
                for g in games.iter_mut().filter(|g| g.log.is_none()) { g.log = log_of(&dir, g.started).and_then(|p| Open::new(p, &host, count)); }
            }
            // Counting was switched, or the radio has another address: from the beginning.
            for g in &mut games { if let Some(o) = g.log.take() { g.log = if o.log.people == count && o.log.host == host { Some(o) } else { Open::new(o.path, &host, count) }; } }
        } else { games.clear(); }
        let read = now();
        let mut whole = true;
        for g in &mut games {
            if g.log.as_mut().is_some_and(|o| !o.more(&mut buf, &s)) { g.log = None; looked = now() + crate::clock::SECOND; }
            whole &= g.log.as_ref().is_none_or(|o| o.log.half.is_empty());
        }
        let place = strictest(&games.iter().map(Game::place).collect::<Vec<_>>());
        let here: Vec<_> = games.iter().map(|g| g.log.as_ref().map(|o| (o.path.clone(), o.log.joins))).collect();
        if here != was {
            was = here;
            visit += 1;
            for l in games.iter().filter_map(|g| g.log.as_ref()).map(|o| &o.log).filter(|l| l.kind() == Some(Kind::Unknown)) { logln!("a kind of instance I do not know, so it counts as private: {}", Kind::odd(&l.room)); }
        }
        s.arrive(place, visit, whole.then_some(read));

        let log = games.first().and_then(|g| g.log.as_ref()).map(|o| &o.log);
        let aboard = match games.first().map(Game::place) {
            _ if !count || host.is_empty() => Aboard::Unknown,
            None => Aboard::Closed,
            Some(Place::Blind) => Aboard::NoLog,
            Some(_) if log.is_none_or(|l| l.joins == 0) => Aboard::Unknown,
            Some(_) => log.and_then(Log::aboard).map_or(Aboard::Elsewhere, Aboard::Here),
        };
        {
            let mut st = s.st();
            if std::mem::discriminant(&st.aboard) != std::mem::discriminant(&aboard) { logln!("passengers: {}", match aboard { Aboard::Unknown => "not known", Aboard::Closed => "VRChat is closed", Aboard::NoLog => "no log", Aboard::Elsewhere => "the radio is not open here", Aboard::Here(_) => "counting" }); }
            st.aboard = aboard;
            let room = log.map_or("", |l| &l.room);
            if st.room != room { st.room = room.into(); }
            if matches!(place, Place::Here(k) if !k.private()) { let plate = log.map(Log::plate).unwrap_or_default(); if st.plate != plate { st.plate = plate; } }
        }
        std::thread::sleep(if s.wants() { LOOK } else { 4 * LOOK });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::{Args, Settings};
    use crate::join::Identity;
    use std::io::Write;
    use std::sync::atomic::Ordering;
    use std::sync::Mutex;
    use std::time::Instant;

    const HOST: &str = "radio.example.org";
    const WORLD: &str = "wrld_11111111-2222-3333-4444-555555555555:48213~private(usr_99999999-aaaa-bbbb-cccc-dddddddddddd)~region(us)";

    fn id(n: u32) -> String { format!("usr_{n:08x}-0000-4000-8000-000000000000") }
    fn line(rest: &str) -> String { format!("2026.12.31 20:15:07 Debug      -  {rest}\r\n\r\n") }
    fn join(n: u32) -> String { line(&format!("[Behaviour] OnPlayerJoined Guest {n} ({})", id(n))) }
    fn leave(n: u32) -> String { line(&format!("[Behaviour] OnPlayerLeft Guest {n} ({})", id(n))) }
    fn enter(room: &str) -> String { line("[Behaviour] Joining or Creating Room: Some Bar") + &line(&format!("[Behaviour] Joining {room}")) }
    fn radio() -> String { line("[Video Playback] Attempting to resolve URL 'https://radio.example.org/radio/index.m3u8'") }
    fn log(parts: &[String]) -> Log { let mut l = Log::new(HOST, true); l.feed(parts.concat().as_bytes()); l }

    #[test]
    fn people_come_and_go() {
        let mut l = log(&[enter(WORLD), join(1), join(2), join(3)]);
        assert_eq!((l.aboard(), l.here.len()), (None, 3), "the radio does not play here yet");
        l.feed(radio().as_bytes());
        assert_eq!(l.aboard(), Some(3));
        l.feed((leave(2) + &leave(2) + &leave(9) + &join(3) + &line("[Behaviour] OnPlayerLeftRoom")).as_bytes());
        assert_eq!(l.aboard(), Some(2), "left twice, never here, joined twice");
        l.feed((join(2) + &line("[Video Playback] Attempting to resolve URL 'https://videos.example.com/x'")).as_bytes());
        assert_eq!(l.aboard(), Some(3), "another video does not take it away");
        l.feed((leave(1) + &leave(2) + &leave(3) + &line("[Behaviour] OnLeftRoom")).as_bytes());
        assert_eq!((l.aboard(), l.room.as_str(), l.joins, l.kind()), (None, "", 1, None));
        l.feed((enter("wrld_other:1~region(eu)") + &join(1)).as_bytes());
        assert_eq!(l.aboard(), None, "a new instance needs the radio again");
        l.feed((radio() + &enter(WORLD)).as_bytes());
        assert_eq!((l.aboard(), l.here.len()), (None, 0), "no OnLeftRoom after a lost connection");
        l.feed((0..150).map(join).collect::<String>().as_bytes());
        l.feed(radio().as_bytes());
        assert_eq!(l.aboard(), Some(100));
    }

    #[test]
    fn only_our_links() {
        for (good, x) in [
            (true, "[Video Playback] Attempting to resolve URL 'https://radio.example.org/radio/index.m3u8'"), (true, "[Video Playback] Resolving URL 'rtspt://radio.example.org/radio'"),
            (true, "[AVProVideo] Opening rtspt://radio.example.org:554/radio (offset 0) with API MediaFoundation"), (true, "[Video Playback] Resolving URL 'rtspt://RADIO.example.org/live'"),
            (false, "[Video Playback] Resolving URL 'https://evil.example/?x=https://radio.example.org/radio'"), (false, "[Video Playback] Resolving URL 'https://radio.example.org.evil.example/radio'"),
            (false, "[Video Playback] Resolving URL 'https://radio.example.org@evil.example/radio'"), (false, "[Video Playback] Resolving URL 'https://notradio.example.org/radio'"),
            (false, "[Video Playback] No URLs found https://radio.example.org/radio"), (false, "[Behaviour] Resolving URL 'https://radio.example.org/radio'"), (false, "[AVProVideo] Opening "), (false, "[AVProVideo] Opening ://"),
        ] { assert_eq!(log(&[enter(WORLD), join(1), line(x)]).aboard(), good.then_some(1), "{x}"); }
        assert_eq!(log(&[radio(), enter(WORLD), join(1)]).aboard(), None);
    }

    #[test]
    fn names_that_look_like_lines() {
        let who = |n: u32, name: &str| (line(&format!("[Behaviour] OnPlayerJoined {name} ({})", id(n))), line(&format!("[Behaviour] OnPlayerLeft {name} ({})", id(n))));
        let names = ["OnPlayerLeft Guest 1".to_string(), format!("x ({})", id(1)), "[Behaviour] OnLeftRoom".into(), line(&format!("[Behaviour] OnPlayerLeft Guest 1 ({})", id(1))).trim().into(), format!("Joining {WORLD}"), "(usr_".into(), "夜 ]) \u{202e}".into(), String::new()];
        let mut l = log(&[enter(WORLD), radio(), join(1)]);
        for (i, n) in names.iter().enumerate() { l.feed(who(50 + i as u32, n).0.as_bytes()); assert_eq!(l.aboard(), Some(2 + i as u32), "{n}"); }
        for n in 0..names.len() { l.feed(who(50 + n as u32, "renamed").1.as_bytes()); }
        assert_eq!(l.aboard(), Some(1), "the id counts, not the name");
        // Without an id all of the text is the person.
        l.feed((line("[Behaviour] OnPlayerJoined Mina") + &line("[Behaviour] OnPlayerJoined Mina 2") + &line("[Behaviour] OnPlayerLeft Mina")).as_bytes());
        assert_eq!(l.aboard(), Some(2));
        // Only the exact form of a line, from its beginning.
        for x in ["[Behaviour] OnPlayerJoined A (usr_1)\r\n", "x 2026.12.31 20:15:07 Debug      -  [Behaviour] OnPlayerJoined A\r\n", "2026.12.31 20:15:07 Debug      -  x [Behaviour] OnPlayerJoined A\r\n", "2026.12.31 20:15 Debug      -  [Behaviour] OnPlayerJoined A\r\n",
            "2026.12.31 20:15:07 Debug      -  [Udon] [Behaviour] OnPlayerJoined A\r\n", "2026.12.31 20:15:07  -  [Behaviour] OnPlayerJoined A\r\n", "2026.12.31 20:15:07 Debug      -  [Behaviour]  OnLeftRoom\r\n", "\r\n", "2026.12.31 20:15:07 \r\n"] { l.feed(x.as_bytes()); assert_eq!(l.aboard(), Some(2), "{x}"); }
    }

    #[test]
    fn half_lines_and_rubbish() {
        let all = [enter(WORLD), radio(), join(1), who_is_that(), join(2), leave(1), join(3)].concat();
        for size in [1, 2, 7, 64, 1000] {
            let mut l = Log::new(HOST, true);
            for c in all.as_bytes().chunks(size) { l.feed(c); }
            assert_eq!(l.aboard(), Some(3), "{size}");
        }
        let mut l = log(&[enter(WORLD), radio()]);
        let j = join(7);
        l.feed(&j.as_bytes()[..j.len() - 6]);
        assert_eq!(l.aboard(), Some(0), "not before the line is complete");
        l.feed(&j.as_bytes()[j.len() - 6..]);
        assert_eq!(l.aboard(), Some(1));
        // A line without end takes no memory, and the next one is read again.
        for _ in 0..1000 { l.feed(&[b'x'; 5000]); }
        assert!(l.half.capacity() < 5 * LINE);
        l.feed(("\r\n".to_string() + &join(8)).as_bytes());
        assert_eq!(l.aboard(), Some(2));
        let mut x = 1u32;
        for n in 0..20_000 { x = x.wrapping_mul(1664525).wrapping_add(1013904223); let cut = (x >> 8) as usize % all.len(); let mut b = all.as_bytes()[cut..].to_vec(); let k = (x >> 16) as usize % b.len(); b[k] = x as u8; b.truncate(1 + n % 200); l.feed(&b); }
    }
    fn who_is_that() -> String { line("[Behaviour] OnPlayerJoined 夜 [x] (y)") }

    #[test]
    fn the_right_file() {
        let d = folder("files");
        for n in ["output_log_1.txt", "other.txt", "output_log_2.txt", "output_log_3.txt"] { std::fs::write(d.join(n), "").unwrap(); std::thread::sleep(Duration::from_millis(30)); }
        let made = |n: &str| std::fs::metadata(d.join(n)).unwrap().creation_time();
        // Two games run: each has the log that was made after its own start. A log from before says nothing about now.
        assert!(log_of(&d, made("other.txt")).unwrap().ends_with("output_log_2.txt"));
        assert!(log_of(&d, made("output_log_2.txt") + 1).unwrap().ends_with("output_log_3.txt"));
        assert!(log_of(&d, made("output_log_3.txt") + 1).is_none() && log_of(&d.join("none"), 0).is_none());
        assert!(age(procs::started(std::process::id())) < 3600 && age(0) > 1_000_000);
        let _ = std::fs::remove_dir_all(d);
    }

    #[test]
    fn where_we_are() {
        let mut l = log(&[line("[Behaviour] Joining or Creating Room: Some Bar")]);
        assert_eq!((l.kind(), l.joins), (None, 0));
        l.feed(enter(WORLD).as_bytes());
        assert_eq!((l.kind(), l.joins), (Some(Kind::Invite), 1));
        l.feed(line("[Behaviour] OnLeftRoom").as_bytes());
        assert_eq!((l.kind(), l.joins), (None, 1));
        l.feed((enter("wrld_a:1~hidden(usr_1)~region(us)") + &join(1)).as_bytes());
        assert_eq!((l.kind(), l.joins), (Some(Kind::FriendsPlus), 2));
        // The same instance once more is another visit. Nobody's name makes a visit.
        l.feed((enter("wrld_a:1~hidden(usr_1)~region(us)") + &line("[Behaviour] OnPlayerJoined Joining wrld_b:1") + &line("[Udon] Joining wrld_b:1") + &line("[Behaviour] Joining friend")).as_bytes());
        assert_eq!((l.kind(), l.joins), (Some(Kind::FriendsPlus), 3));
        // Without counting nothing is kept about people or videos.
        let mut l = Log::new(HOST, false);
        l.feed((enter(WORLD) + &join(1) + &radio()).as_bytes());
        assert!(l.kind() == Some(Kind::Invite) && l.here.is_empty() && !l.ours);
        let (open, private) = (Place::Here(Kind::Public), Place::Here(Kind::Invite));
        for (list, is) in [(vec![], Place::Unsure), (vec![open], open), (vec![open, private], private), (vec![Place::Unsure, private], private), (vec![open, Place::Unsure], Place::Unsure), (vec![open, Place::Blind], Place::Blind)] { assert_eq!(strictest(&list), is); }
    }

    #[test]
    fn the_name_plate() {
        let of = |world: &str, id: &str| log(&[line(&format!("[Behaviour] Entering Room: {world}")), line(&format!("[Behaviour] Joining {id}")), line(&format!("[Behaviour] Joining or Creating Room: {world}"))]).plate();
        assert_eq!(of("Some Bar", "wrld_a:48213~hidden(usr_1)~region(us)"), "Some Bar #48213");
        assert_eq!(of("Some Bar", "wrld_a:48213"), "Some Bar #48213");
        for (id, is) in [("wrld_a:48213~private(usr_1)~region(us)", ""), ("wrld_a:48213~private(usr_1)~canRequestInvite", ""), ("wrld_a:48213~new(usr_1)", ""), ("wrld_a:usr_1~region(us)", "Some Bar"), ("wrld_a:123456789", "Some Bar")] { assert_eq!(of("Some Bar", id), is, "{id}"); }
        let long = of(&"夜".repeat(60), "wrld_a:48213");
        assert!(long.chars().count() == 40 && long.ends_with(" #48213"));
        // The name of the instance before is never put to a new number, whatever comes first.
        let mut l = log(&[line("[Behaviour] Entering Room: One"), line("[Behaviour] Joining wrld_a:1")]);
        assert_eq!(l.plate(), "One #1");
        l.feed(line("[Behaviour] Joining wrld_b:2").as_bytes());
        assert_eq!(l.plate(), "");
        l.feed(line("[Behaviour] Joining or Creating Room: Two").as_bytes());
        assert_eq!(l.plate(), "Two #2");
        l.feed(line("[Behaviour] OnLeftRoom").as_bytes());
        assert_eq!(l.plate(), "");
    }

    #[test]
    fn what_a_beat_says() {
        let say = |aboard, on, radio: bool| { let mut b = json!({}); tell(&State { aboard, room: WORLD.into(), radio: radio.then(|| ("k".into(), HOST.into())), ..Default::default() }, on, &mut b); b };
        let r = ride("k", WORLD).unwrap();
        assert!(r.len() == 16 && r == ride("k", WORLD).unwrap() && r != ride("j", WORLD).unwrap() && r != ride("k", "wrld_x:1").unwrap());
        assert_eq!(say(Aboard::Here(32), true, true), json!({"aboard": 32, "ride": r}));
        for a in [Aboard::Closed, Aboard::NoLog, Aboard::Elsewhere] { assert_eq!(say(a, true, true), json!({"aboard": null})); }
        assert_eq!(say(Aboard::Unknown, true, true), json!({}), "still reading: the server keeps the last number");
        assert_eq!(say(Aboard::Here(32), false, true), json!({"aboard": null}), "switched off counts at once");
        assert_eq!(say(Aboard::Here(32), true, false), json!({}), "an older server is told nothing");
    }

    fn folder(name: &str) -> PathBuf { let d = std::env::temp_dir().join(format!("platcam-{name}-{}", std::process::id())); let _ = std::fs::remove_dir_all(&d); std::fs::create_dir_all(&d).unwrap(); d }

    /// A small server that writes down every byte it gets.
    fn listen(answer: String) -> (String, Arc<Mutex<Vec<u8>>>) {
        let (l, got) = (std::net::TcpListener::bind("127.0.0.1:0").unwrap(), Arc::new(Mutex::new(vec![])));
        let (at, g) = (format!("http://{}", l.local_addr().unwrap()), got.clone());
        std::thread::spawn(move || for c in l.incoming() {
            let Ok(mut c) = c else { continue };
            let _ = c.set_read_timeout(Some(Duration::from_millis(300)));
            let (mut b, mut x) = (vec![], [0u8; 4096]);
            while let Ok(n @ 1..) = c.read(&mut x) { b.extend_from_slice(&x[..n]); if b.ends_with(b"}") { break; } }
            g.lock().unwrap().extend_from_slice(&b);
            let _ = write!(c, "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{answer}", answer.len());
        });
        (at, got)
    }

    /// The parts of the program that read and send, with a log full of names. Nothing of it may turn up on the wire or in our own files.
    #[test]
    fn only_a_number_leaves() {
        let d = folder("wire");
        crate::logx::open(d.join("own").join("log.txt"));
        let start = |answer: &str| {
            let (server, got) = listen(answer.into());
            let args = Args { server, appdata: Some(d.join("own")), test: crate::config::TestArgs { log: Some(d.clone()), ..Default::default() }, ..Default::default() };
            let s = Shared::new(args, Settings { operator: "Host".into(), me: Identity { key: "ab12".repeat(16), n: 3, ..Default::default() }, ..Default::default() });
            s.vr.store(std::process::id(), Ordering::Relaxed); // this process stands for VRChat
            s.frames().push_back(Arc::new(crate::shared::Frame { t: now() + 1000 * crate::clock::SECOND, nv12: vec![] })); // and has its camera open
            for f in [run as fn(Arc<Shared>), crate::net::run] { let s = s.clone(); std::thread::spawn(move || f(s)); }
            (s, got)
        };
        let wait = |got: &Mutex<Vec<u8>>, what: &str| { let t = Instant::now(); while !String::from_utf8_lossy(&got.lock().unwrap()).contains(what) { assert!(t.elapsed() < Duration::from_secs(20), "never sent: {what}"); std::thread::sleep(Duration::from_millis(50)); } };
        let mut f = File::create(d.join("output_log_1.txt")).unwrap();
        f.write_all([enter(WORLD), radio(), join(1), join(2), line(&format!("[Behaviour] OnPlayerJoined Zaphod OnPlayerLeft ({})", id(3)))].concat().as_bytes()).unwrap();
        let hello = r#"{"n":3,"rtsp":"rtsp://127.0.0.1:1/cam/3","user":"cam3","passengers":{"key":"0123","host":"radio.example.org"}}"#;
        let ((s, got), (old, told_old)) = (start(hello), start(r#"{"n":3,"rtsp":"rtsp://127.0.0.1:1/cam/3","user":"cam3"}"#));
        wait(&got, r#""aboard":3"#);
        wait(&got, &ride("0123", WORLD).unwrap());
        f.write_all(join(4).as_bytes()).unwrap();
        wait(&got, r#""aboard":4"#);
        assert!(!String::from_utf8_lossy(&got.lock().unwrap()).contains("Some Bar"), "a private instance is not named");
        assert!(!String::from_utf8_lossy(&got.lock().unwrap()).contains("place"), "the kind of instance is told only while its picture is sent");
        // Sending from there anyway: the word for it, and nothing else. Then on to another one, and into a private one.
        s.consent.store(true, Ordering::Relaxed);
        s.start();
        let visit = s.st().visit;
        s.anyway(visit);
        wait(&got, r#""place":"invite""#);
        f.write_all([line("[Behaviour] OnLeftRoom"), enter("wrld_two:7~hidden(usr_x)"), join(1), radio()].concat().as_bytes()).unwrap();
        wait(&got, r#""place":"friends+""#);
        wait(&got, r#""aboard":1"#);
        wait(&got, r##""instance":"Some Bar #7""##);
        f.write_all(enter("wrld_two:7~private(usr_x)~canRequestInvite").as_bytes()).unwrap();
        let t = Instant::now();
        while s.wants() { assert!(t.elapsed() < Duration::from_secs(2)); std::thread::sleep(Duration::from_millis(5)); }
        assert!(t.elapsed() < Duration::from_millis(200), "{:?}", t.elapsed());
        got.lock().unwrap().extend_from_slice(b"STOPPED");
        std::thread::sleep(Duration::from_millis(2500));
        let told = String::from_utf8_lossy(&got.lock().unwrap()).into_owned();
        let told = &told[told.find("STOPPED").unwrap()..];
        assert!(told.contains(r#""pause":true"#) && !told.contains("place"), "{told}");
        s.settings().passengers = false;
        wait(&got, r#""aboard":null"#);
        wait(&told_old, "hello");
        std::thread::sleep(Duration::from_millis(300));
        assert!(matches!(&old.st().server, crate::shared::Server::Old(m) if m.contains("older than your program")));
        for s in [&s, &old] { s.stop.store(true, Ordering::Relaxed); }
        std::thread::sleep(Duration::from_millis(700));
        let old = String::from_utf8_lossy(&told_old.lock().unwrap()).into_owned();
        assert!(!old.contains("aboard") && !old.contains("ride"), "an older server is told nothing");
        let mut all = String::from_utf8_lossy(&got.lock().unwrap()).into_owned() + &old;
        let own: Vec<_> = std::fs::read_dir(d.join("own")).unwrap().flatten().collect();
        assert!(own.iter().any(|e| e.file_name() == "log.txt"));
        for e in own { all += &std::fs::read_to_string(e.path()).unwrap(); }
        assert!(all.contains("passengers: counting"));
        for secret in ["Guest", "Zaphod", "OnPlayer", "usr_", "wrld_", "48213", "private(", "region(", "hidden(", "~", "canRequest", "invite+", "Behaviour", "output_log"] { assert!(!all.contains(secret), "{secret} got out"); }
        let _ = std::fs::remove_dir_all(d);
    }

    /// Numbers only, from real logs:  PLATCAM_LOGS=folder PLATCAM_HOST=name cargo test --release -- --ignored --nocapture real_logs
    #[test]
    #[ignore]
    fn real_logs() {
        let mut files: Vec<_> = std::fs::read_dir(std::env::var("PLATCAM_LOGS").unwrap()).unwrap().flatten().map(|e| e.path()).filter(|p| p.to_string_lossy().contains("output_log")).collect();
        files.sort();
        for (i, p) in files.iter().enumerate() {
            let b = std::fs::read(p).unwrap();
            let t = Instant::now();
            let mut l = Log::new(&std::env::var("PLATCAM_HOST").unwrap(), true);
            for c in b.chunks(65536) { l.feed(c); }
            let took = t.elapsed();
            let (mut l, mut rooms, mut was) = (Log::new(&std::env::var("PLATCAM_HOST").unwrap(), true), vec![], String::new());
            for x in b.split_inclusive(|c| *c == b'\n') {
                l.feed(x);
                if l.room != was { was = l.room.clone(); if !was.is_empty() { rooms.push((0, 0, 0, Kind::of(&was).private())); } }
                if let Some(r) = rooms.last_mut() { r.0 += 1; r.1 = l.here.len().max(r.1); r.2 = l.aboard().unwrap_or(0).max(r.2); }
            }
            println!("log {}: {} bytes read in {took:?}; per instance (lines, most people, most counted, private): {rooms:?}; at the end {} people", i + 1, b.len(), l.here.len());
        }
    }
}
