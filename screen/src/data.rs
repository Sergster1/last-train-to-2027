//! What the Python side tells us: files in the run folder, polled off the drawing thread.

use crate::gfx::{premul, rgb, resize, Px};
use serde_json::Value;
use std::path::{Path, PathBuf};
use std::sync::mpsc::Sender;
use std::time::{Duration, SystemTime};

#[derive(Clone, Default, Debug, PartialEq)]
pub struct Now {
    pub title: String,
    pub artist: String,
    pub dj: String,
    pub start: f64,
    pub end: f64,
    pub listeners: i64,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Post {
    pub id: i64,
    pub vrg: bool,
    pub no: i64,
    pub text: String,
    /// An older post shown again because the thread is quiet: it crosses, and counts for nothing.
    pub repeat: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Feed {
    pub feed: String,
    pub caption: String,
    /// -100..100: which part stays when the picture is cut to its tile.
    pub pan: i32,
}

/// What run/live.json asks for.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Cast {
    /// Up to four; the first is the main room, the only one heard.
    pub feeds: Vec<Feed>,
    /// A feed to point out, and a number that changes each time.
    pub focus: Option<(String, i64)>,
}

pub struct Photo {
    pub id: i64,
    pub caption: String,
    /// CARD_W x CARD_H, opaque.
    pub px: Vec<Px>,
}

pub const CARD_W: i32 = 480;
pub const CARD_H: i32 = 270;

#[derive(Clone, Copy, Default, Debug, PartialEq)]
pub struct Flags {
    pub no_posts: bool,
    pub no_vrg: bool,
    pub no_a: bool,
    pub no_sounds: bool,
}

/// The text of run/lead: seconds from 0 to 20.
pub fn parse_lead(s: &str) -> Option<f64> {
    s.trim().parse().ok().filter(|v| (0.0..=20.0).contains(v))
}

/// run/live_sound: when the sound of a live window is heard.
#[derive(Clone, Copy, PartialEq, Debug, Default)]
pub enum Hear {
    #[default]
    Midnight,
    On,
    Off,
}

impl Hear {
    pub fn parse(s: &str) -> Hear {
        match s.trim() {
            "on" => Hear::On,
            "off" => Hear::Off,
            _ => Hear::Midnight,
        }
    }
}

pub enum Event {
    Now(Now),
    Post(Post),
    Live(Cast),
    /// At most this many cameras, for rehearsals.
    WallMax(usize),
    LiveGain(f32),
    Photo(Photo),
    Flags(Flags),
    LiveSound(Hear),
    /// run/lead, or None for the default.
    Lead(Option<f64>),
    Scene(crate::scenes::Input),
}

fn text(v: &Value) -> String {
    v.as_str().map(|s| s.chars().take(600).collect()).unwrap_or_default()
}

fn num(v: &Value) -> f64 {
    v.as_f64().filter(|n| n.is_finite()).unwrap_or(0.0)
}

pub fn parse_now(v: &Value) -> Now {
    Now {
        title: text(&v["title"]),
        artist: text(&v["artist"]),
        dj: text(&v["dj"]),
        start: num(&v["start"]),
        end: num(&v["end"]),
        listeners: num(&v["listeners"]) as i64,
    }
}

pub fn parse_post(v: &Value) -> Option<Post> {
    if v["wish"] == true {
        return None; // becomes a lantern (lanterns.rs)
    }
    let vrg = match v["board"].as_str()? {
        "vrg" => true,
        "a" => false,
        _ => return None,
    };
    Some(Post { id: v["id"].as_i64()?, vrg, no: v["no"].as_i64().unwrap_or(0), text: text(&v["text"]), repeat: v["repeat"] == true })
}

/// Only what our own server writes: letters, then an optional number. Nothing a shell could mistake for a command.
pub fn valid_feed(s: &str) -> bool {
    let (name, no) = s.split_once('/').unwrap_or((s, "0"));
    !name.is_empty() && s.len() <= 64 && name.bytes().all(|b| b.is_ascii_lowercase()) && !no.is_empty() && no.bytes().all(|b| b.is_ascii_digit())
}

fn parse_feed(v: &Value) -> Option<Feed> {
    let feed = v["feed"].as_str().filter(|f| valid_feed(f))?;
    Some(Feed { feed: feed.into(), caption: text(&v["caption"]), pan: num(&v["pan"]).clamp(-100.0, 100.0) as i32 })
}

pub fn parse_live(v: &Value) -> Cast {
    let Some(first) = parse_feed(v) else { return Cast::default() };
    let mut feeds = vec![first];
    for f in v["wall"].as_array().into_iter().flatten().filter_map(parse_feed) {
        if let Some(g) = feeds.iter_mut().find(|g| g.feed == f.feed) {
            g.pan = if g.pan == 0 { f.pan } else { g.pan };
        } else if feeds.len() < 4 {
            feeds.push(f);
        }
    }
    let focus = v["focus"]["feed"].as_str().map(|f| (f.to_string(), v["focus"]["n"].as_i64().unwrap_or(0)));
    Cast { feeds, focus }
}

/// Reads a PNG of at most 1280x720 and crops it to 16:9 at the size of a postcard.
pub fn read_photo(path: &Path) -> Result<Vec<Px>, String> {
    let err = |e: &dyn std::fmt::Display| format!("{}: {e}", path.display());
    let file = std::fs::File::open(path).map_err(|e| err(&e))?;
    let (w, h, px) = decode_png(file).map_err(|e| err(&e))?;
    if w > 1280 || h > 720 || w < 16 || h < 16 {
        return Err(err(&format!("{w}x{h} is not a usable size")));
    }
    let (cw, ch) = if w * 9 > h * 16 { (h * 16 / 9, h) } else { (w, w * 9 / 16) };
    let (x0, y0) = ((w - cw) / 2, (h - ch) / 2);
    let mut cut = Vec::with_capacity((cw * ch) as usize);
    for y in y0..y0 + ch {
        cut.extend(px[(y * w + x0) as usize..(y * w + x0 + cw) as usize].iter().map(|p| crate::gfx::over1(rgb(0x10142b), *p)));
    }
    Ok(resize(&cut, cw, ch, CARD_W, CARD_H))
}

/// Any PNG as premultiplied pixels.
pub fn decode_png(r: impl std::io::Read) -> Result<(i32, i32, Vec<Px>), String> {
    let mut d = png::Decoder::new_with_limits(std::io::BufReader::new(Unseek::new(r)?), png::Limits { bytes: 64 << 20 });
    d.set_transformations(png::Transformations::normalize_to_color8() | png::Transformations::ALPHA);
    let mut r = d.read_info().map_err(|e| e.to_string())?;
    let (w, h) = (r.info().width as usize, r.info().height as usize);
    if w == 0 || h == 0 || w * h > 4096 * 2048 {
        return Err(format!("{w}x{h} is too large"));
    }
    let mut buf = vec![0; r.output_buffer_size().ok_or("too large")?];
    let info = r.next_frame(&mut buf).map_err(|e| e.to_string())?;
    let n = info.color_type.samples();
    let px = buf[..info.buffer_size()]
        .chunks_exact(n)
        .map(|c| {
            let (r, g, b, a) = if n == 4 { (c[0], c[1], c[2], c[3]) } else { (c[0], c[0], c[0], c[1]) };
            premul(rgb((r as u32) << 16 | (g as u32) << 8 | b as u32), a as u32)
        })
        .collect::<Vec<_>>();
    if px.len() != w * h {
        return Err("unexpected layout".into());
    }
    Ok((w as i32, h as i32, px))
}

/// The decoder wants to seek; give it the whole file.
struct Unseek;
impl Unseek {
    fn new(mut r: impl std::io::Read) -> Result<std::io::Cursor<Vec<u8>>, String> {
        let mut v = Vec::new();
        r.read_to_end(&mut v).map_err(|e| e.to_string())?;
        Ok(std::io::Cursor::new(v))
    }
}

/// Remembers a file's stamp and hands out its text when it changed.
struct Watched {
    path: PathBuf,
    stamp: Option<(SystemTime, u64)>,
}

impl Watched {
    fn new(dir: &Path, name: &str) -> Watched {
        Watched { path: dir.join(name), stamp: None }
    }

    /// None: unchanged. Some(""): gone or unreadable.
    fn changed(&mut self) -> Option<String> {
        let stamp = std::fs::metadata(&self.path).ok().map(|m| (m.modified().unwrap_or(SystemTime::UNIX_EPOCH), m.len()));
        if stamp == self.stamp {
            return None;
        }
        self.stamp = stamp;
        if stamp.is_some_and(|s| s.1 > 4 << 20) {
            return Some(String::new());
        }
        Some(std::fs::read(&self.path).map(|b| String::from_utf8_lossy(&b).into_owned()).unwrap_or_default())
    }
}

pub struct Reader {
    dir: PathBuf,
    now: Watched,
    posts: Watched,
    live: Watched,
    gain: Watched,
    hear: Watched,
    lead: Watched,
    photos: Watched,
    scenes: crate::scenes::Inbox,
    flags: Option<Flags>,
    last_post: Option<i64>,
    last_photo: Option<i64>,
}

impl Reader {
    pub fn new(dir: &Path) -> Reader {
        let w = |n| Watched::new(dir, n);
        Reader {
            dir: dir.into(),
            now: w("now.json"),
            posts: w("posts.jsonl"),
            live: w("live.json"),
            gain: w("live_gain"),
            hear: w("live_sound"),
            lead: w("lead"),
            photos: w("photos.jsonl"),
            scenes: crate::scenes::Inbox::new(dir),
            flags: None,
            last_post: None,
            last_photo: None,
        }
    }

    pub fn poll(&mut self, out: &mut dyn FnMut(Event)) {
        let flag = |n: &str| self.dir.join(n).exists();
        let flags = Flags { no_posts: flag("comments_off"), no_vrg: flag("vrg_off"), no_a: flag("a_off"), no_sounds: flag("sounds_off") };
        if self.flags != Some(flags) {
            self.flags = Some(flags);
            out(Event::Flags(flags));
        }
        if let Some(s) = self.now.changed() {
            if let Ok(v) = serde_json::from_str::<Value>(&s) {
                out(Event::Now(parse_now(&v)));
            }
        }
        if let Some(s) = self.live.changed() {
            out(Event::Live(serde_json::from_str::<Value>(&s).map(|v| parse_live(&v)).unwrap_or_default()));
        }
        if let Some(s) = self.gain.changed() {
            out(Event::LiveGain(s.trim().parse::<f32>().ok().filter(|g| g.is_finite()).unwrap_or(0.0).clamp(-20.0, 12.0)));
        }
        if let Some(s) = self.lead.changed() {
            out(Event::Lead(parse_lead(&s)));
        }
        if let Some(s) = self.hear.changed() {
            out(Event::LiveSound(Hear::parse(&s)));
        }
        self.scenes.poll(&mut |i| out(Event::Scene(i)));
        let lines = |s: &str| s.lines().filter_map(|l| serde_json::from_str::<Value>(l).ok()).collect::<Vec<_>>();
        if let Some(s) = self.posts.changed() {
            let all: Vec<Post> = lines(&s).iter().filter_map(parse_post).collect();
            let top = all.iter().map(|p| p.id).max().unwrap_or(-1);
            // What was there before we started has been seen.
            let seen = self.last_post.unwrap_or(top);
            self.last_post = Some(seen.max(top));
            all.into_iter().filter(|p| p.id > seen).for_each(|p| out(Event::Post(p)));
        } else if self.last_post.is_none() {
            self.last_post = Some(-1);
        }
        if let Some(s) = self.photos.changed() {
            let all = lines(&s);
            let id = |v: &Value| v["id"].as_i64();
            let top = all.iter().filter_map(id).max().unwrap_or(-1);
            let seen = self.last_photo.unwrap_or(top);
            self.last_photo = Some(seen.max(top));
            for v in all.iter().filter(|v| id(v).is_some_and(|i| i > seen)) {
                let name = v["file"].as_str().unwrap_or("");
                let plain = name.strip_prefix("photos/").is_some_and(|n| {
                    !n.starts_with('.') && n.ends_with(".png") && n.bytes().all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b))
                });
                match if plain { read_photo(&self.dir.join(name)) } else { Err(format!("photo name refused: {name:?}")) } {
                    Ok(px) => {
                        let id = id(v).unwrap();
                        if let Some(p) = crate::photocall::read(&self.dir.join(name), id, v) {
                            out(Event::Scene(crate::scenes::Input::Print(p))); // before the photo itself
                        }
                        out(Event::Photo(Photo { id, caption: text(&v["caption"]), px }))
                    }
                    Err(e) => eprintln!("{e}"),
                }
            }
        } else if self.last_photo.is_none() {
            self.last_photo = Some(-1);
        }
    }

    pub fn spawn(mut self, tx: Sender<Event>) {
        std::thread::Builder::new()
            .name("reader".into())
            .spawn(move || loop {
                let mut open = true;
                self.poll(&mut |e| open &= tx.send(e).is_ok());
                if !open {
                    return;
                }
                std::thread::sleep(Duration::from_millis(250));
            })
            .unwrap();
    }
}

/// Offline: a file of timed events, one JSON object per line, for example
/// {"t":5,"post":{"board":"vrg","no":77,"text":"hi"}}, also "now", "live", "photo":{"file","caption"}, "flags":["comments_off"],
/// "music":false, "live_gain":-3.
pub struct Script {
    lines: std::collections::VecDeque<(f64, Value)>,
    id: i64,
    wishes: Vec<crate::lanterns::Raw>,
}

impl Script {
    pub fn load(path: &Path) -> Result<Script, String> {
        let s = std::fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))?;
        let mut lines = Vec::new();
        for l in s.lines().filter(|l| !l.trim().is_empty()) {
            let v: Value = serde_json::from_str(l).map_err(|e| format!("{l}: {e}"))?;
            lines.push((num(&v["t"]), v));
        }
        lines.sort_by(|a, b| a.0.total_cmp(&b.0));
        Ok(Script { lines: lines.into(), id: 0, wishes: Vec::new() })
    }

    /// Events due at `t` seconds; returns the last "music" switch among them.
    pub fn due(&mut self, t: f64, out: &mut dyn FnMut(Event)) -> Option<bool> {
        let mut music = None;
        while self.lines.front().is_some_and(|l| l.0 <= t) {
            let v = self.lines.pop_front().unwrap().1;
            self.id += 1;
            if v["now"].is_object() {
                out(Event::Now(parse_now(&v["now"])));
            }
            if v["post"].is_object() {
                let mut p = v["post"].clone();
                p["id"] = self.id.into();
                parse_post(&p).into_iter().for_each(|p| out(Event::Post(p)));
            }
            if let Some(n) = v["wall_max"].as_u64() {
                out(Event::WallMax(n as usize));
            }
            if let Some(l) = v.get("live") {
                out(Event::Live(parse_live(l))); // null closes the window
            }
            if v["photo"].is_object() {
                let path = Path::new(v["photo"]["file"].as_str().unwrap_or(""));
                if let Some(p) = crate::photocall::read(path, self.id, &v["photo"]) {
                    out(Event::Scene(crate::scenes::Input::Print(p)));
                }
                match read_photo(path) {
                    Ok(px) => out(Event::Photo(Photo { id: self.id, caption: text(&v["photo"]["caption"]), px })),
                    Err(e) => eprintln!("{e}"),
                }
            }
            crate::scenes::script(&v, &mut self.wishes, &mut |i| out(Event::Scene(i)));
            if let Some(f) = v["flags"].as_array() {
                let on = |n: &str| f.iter().any(|x| x == n);
                out(Event::Flags(Flags { no_posts: on("comments_off"), no_vrg: on("vrg_off"), no_a: on("a_off"), no_sounds: on("sounds_off") }));
            }
            if let Some(h) = v["live_sound"].as_str() {
                out(Event::LiveSound(Hear::parse(h)));
            }
            if v["live_gain"].is_number() {
                out(Event::LiveGain(num(&v["live_gain"]) as f32));
            }
            music = v["music"].as_bool().or(music);
        }
        music
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dir(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("radio-screen-test-{name}-{}", std::process::id()));
        let _ = std::fs::create_dir_all(d.join("photos"));
        d
    }

    fn posts(r: &mut Reader) -> Vec<i64> {
        let mut ids = Vec::new();
        r.poll(&mut |e| {
            if let Event::Post(p) = e {
                ids.push(p.id)
            }
        });
        ids
    }

    #[test]
    fn only_new_posts_are_shown_once() {
        let d = dir("posts");
        let f = d.join("posts.jsonl");
        let line = |i: i64| format!("{{\"id\":{i},\"board\":\"a\",\"no\":{i},\"text\":\"x\"}}\n");
        std::fs::write(&f, line(1) + &line(2)).unwrap();
        let mut r = Reader::new(&d);
        assert!(posts(&mut r).is_empty());
        std::fs::write(&f, line(1) + &line(2) + &line(3) + "{\"id\":4,\"boa").unwrap(); // half-written end
        assert_eq!(posts(&mut r), [3]);
        assert!(posts(&mut r).is_empty());
        std::fs::write(&f, line(3) + &line(4) + "nonsense\n[]\n{\"id\":9,\"board\":\"g\"}\n").unwrap();
        assert_eq!(posts(&mut r), [4]);
        std::fs::remove_file(&f).unwrap();
        assert!(posts(&mut r).is_empty());
    }

    #[test]
    fn odd_metadata_is_harmless() {
        for s in ["{}", "[]", "null", "{\"title\":5,\"listeners\":\"x\",\"start\":null}", "{\"start\":1e999}"] {
            if let Ok(v) = serde_json::from_str::<Value>(s) {
                assert_eq!(parse_now(&v), Now::default());
            }
        }
    }

    #[test]
    fn feeds_cannot_carry_commands() {
        for ok in ["obs", "cam/3", "cam/12"] {
            assert!(valid_feed(ok));
        }
        for bad in ["", "Cam", "cam/", "cam/3;ls", "cam 3", "../x", "cam/3/4", "/3", "$(x)", "cam\n", "cam/３"] {
            assert!(!valid_feed(bad), "{bad:?}");
        }
    }

    #[test]
    fn photo_names_and_contents_are_checked() {
        let d = dir("photos");
        std::fs::write(d.join("photos/bad.png"), b"not a png").unwrap();
        std::fs::write(d.join("photos.jsonl"), "").unwrap();
        let mut r = Reader::new(&d);
        r.poll(&mut |_| {});
        std::fs::write(
            d.join("photos.jsonl"),
            "{\"id\":1,\"file\":\"photos/bad.png\"}\n{\"id\":2,\"file\":\"../secret.png\"}\n{\"id\":3,\"file\":\"photos/none.png\"}\n{\"id\":4}\n",
        )
        .unwrap();
        let mut n = 0;
        r.poll(&mut |e| n += matches!(e, Event::Photo(_)) as i32);
        assert_eq!(n, 0);
    }

    #[test]
    fn leads() {
        assert_eq!((parse_lead("5.7\n"), parse_lead("0"), parse_lead(" 20 ")), (Some(5.7), Some(0.0), Some(20.0)));
        assert!(["", "-1", "21", "NaN", "inf", "five"].iter().all(|s| parse_lead(s).is_none()));
    }

    #[test]
    fn walls() {
        let one = parse_live(&serde_json::json!({"feed": "obs", "caption": "Roof", "since": 5}));
        assert_eq!((one.feeds.len(), one.feeds[0].caption.as_str(), one.focus), (1, "Roof", None));
        for nothing in ["{}", "null", "[]", r#"{"wall":[{"feed":"obs"}]}"#, r#"{"feed":"x;y"}"#] {
            assert_eq!(parse_live(&serde_json::from_str(nothing).unwrap()), Cast::default());
        }
        let w = parse_live(&serde_json::json!({"feed": "cam/3", "caption": "A", "wall": [{"feed": "cam/3", "pan": -20}, {"feed": "bad feed"},
            {"feed": "cam/5", "caption": "B", "pan": 900}, {"feed": "cam/5"}, 7, {"feed": "obs"}, {"feed": "cam/20"}, {"feed": "cam/8"}],
            "focus": {"feed": "cam/5", "n": 7}}));
        assert_eq!(w.feeds.iter().map(|f| f.feed.as_str()).collect::<Vec<_>>(), ["cam/3", "cam/5", "obs", "cam/20"]);
        assert_eq!((w.feeds[0].pan, w.feeds[1].pan, w.focus), (-20, 100, Some(("cam/5".into(), 7))));
    }
}

#[cfg(test)]
impl Feed {
    pub fn new(feed: &str) -> Feed {
        Feed { feed: feed.into(), caption: feed.to_uppercase(), pan: 0 }
    }
}
