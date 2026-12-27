//! Draws the R/a/dio screen, mixes our sounds under the station, and hands raw picture and sound to ffmpeg.
//! The contract is in nye/ENGINE.md, the look in nye/design/DESIGN.md.

mod backup;
mod cards;
mod clock;
mod consts;
mod data;
mod gfx;
mod journey;
mod lanterns;
mod live;
mod load;
mod lost;
mod mix;
mod output;
mod panel;
mod photocall;
mod posts;
mod scene;
mod scenes;
mod schedule;
mod show;
mod signals;
mod source;
mod text;
mod tune;
mod wall;
mod window;
mod yuv;

use backup::Backup;
use consts as k;
use data::{Event, Reader, Script};
use gfx::Frame;
use mix::{Door, Leveler, Mixer, Place};
use output::{quit, Pipe};
use scene::{Scene, Tick, STAGES};
use signals::Signals;
use source::{Player, Station};
use window::{Sources, Window};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::time::Instant;

const USAGE: &str = "radio-screen --assets DIR [--run DIR] --video-out PATH --audio-out PATH
  live:    --source CMD [--lead SECONDS] [--clock-offset SECONDS] [--live-source TEMPLATE | --live-test] [--backup DIR]
  offline: --offline --pcm FILE --at ISO_UTC --seconds N [--script FILE] [--png DIR --png-every SECONDS]
  bench:   --bench SECONDS [--pcm FILE] [--only PART_OF_A_NAME]";

struct Args(HashMap<String, String>);

impl Args {
    fn parse() -> Args {
        let mut m = HashMap::new();
        let mut it = std::env::args().skip(1).peekable();
        while let Some(a) = it.next() {
            let Some(name) = a.strip_prefix("--") else {
                eprintln!("unexpected argument {a:?}\n{USAGE}");
                std::process::exit(2);
            };
            if ["offline", "live-test", "help", "version"].contains(&name) {
                m.insert(name.to_string(), String::new());
            } else if ["assets", "backup", "run", "video-out", "audio-out", "source", "lead", "clock-offset", "live-source", "pcm", "at", "seconds", "script",
                "png", "png-every", "bench", "only"].contains(&name)
            {
                m.insert(name.to_string(), it.next().unwrap_or_default());
            } else {
                eprintln!("unknown option {a}\n{USAGE}");
                std::process::exit(2);
            }
        }
        Args(m)
    }
    fn get(&self, n: &str) -> Option<&str> {
        self.0.get(n).map(String::as_str)
    }
    fn has(&self, n: &str) -> bool {
        self.0.contains_key(n)
    }
    fn path(&self, n: &str) -> Option<PathBuf> {
        self.get(n).map(PathBuf::from)
    }
    fn num(&self, n: &str, default: f64) -> Result<f64, String> {
        self.get(n).map_or(Ok(default), |v| v.parse().map_err(|_| format!("--{n}: not a number: {v}")))
    }
}

/// Everything that makes one frame of picture and sound.
struct Engine {
    scene: Scene,
    sig: Signals,
    mixer: Mixer,
    leveler: Leveler,
    door: Door,
    /// Whether the sound of a live window was let through in the last frame.
    heard: bool,
    room: Vec<f32>,
    player: Player,
    backup: Backup,
    frame: Frame,
    /// The whole picture as YUV; only what changed is converted again.
    yuv: Vec<u8>,
    music: Vec<f32>,
    n: u64,
    cost: [f64; 2], // sound, whole frame
    worst: f64,
    faults: u32,
}

const PANEL: usize = 500; // rows below only change with the board

impl Engine {
    fn new(assets: &Path, station: Station) -> Result<Engine, String> {
        let mut mixer = Mixer::new();
        mixer.load(&assets.join("sounds"));
        Ok(Engine {
            scene: Scene::new(assets)?,
            sig: Signals::new(),
            mixer,
            leveler: Leveler::new(),
            door: Door::default(),
            heard: false,
            room: vec![0.0; k::SAMPLES * 2],
            player: Player::new(station),
            backup: Backup::none(),
            frame: Frame::new(k::W, k::H),
            yuv: vec![0; yuv::size(k::W as usize, k::H as usize)],
            music: vec![0.0; k::SAMPLES * 2],
            n: 0,
            cost: [0.0; 2],
            worst: 0.0,
            faults: 0,
        })
    }

    fn event(&mut self, e: Event, t: f64, real: f64) {
        if let Event::Flags(f) = &e {
            self.mixer.mute(f.no_sounds);
        }
        if let Event::LiveSound(h) = &e {
            self.door.hear = *h;
        }
        let tick = Tick { t, real, n: self.n, silent: false };
        self.scene.event(e, &tick);
    }

    /// Renders the frame for UTC `t`. `audio` receives exactly SAMPLES stereo samples, the picture ends up in `yuv`.
    fn render(&mut self, t: f64, real: f64, audio: &mut Vec<u8>) {
        let start = Instant::now();
        let sent = self.player.pull(&mut self.music);
        self.backup.frame(&mut self.music, sent, self.mixer.meter.loudness(3.0));
        self.sig.feed(&self.music);
        self.mixer.meter.feed(&self.music);
        let shift = self.scene.window.gain_shift;
        let hearing = self.scene.window.hearing();
        let (now, closer) = schedule::hearing(&self.scene.stops, t);
        let (room, open) = self.scene.window.step(!schedule::hush(&self.scene.stops, t), self.heard);
        self.room.copy_from_slice(room);
        // A frozen picture loses its sound within a fifth of a second.
        let fresh = 1.0 - ((self.scene.window.age() as f32 - 15.0) / 6.0).clamp(0.0, 1.0);
        let open = open * fresh * self.door.step(now);
        self.heard = open > 0.0;
        let music = self.mixer.meter.loudness(3.0);
        self.leveler.frame(&mut self.room, Place { music, shift, closer, open, turned: hearing.turned, removed: hearing.removed });
        let sound = start.elapsed().as_secs_f64();

        let tick = Tick { t, real, n: self.n, silent: self.player.silent > 75 && !self.backup.on() };
        // A fault in the drawing must not end the broadcast: keep the last picture and go on.
        let drawn = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| self.scene.draw(&mut self.frame, &tick, &self.sig, &mut self.mixer)));
        let changed = drawn.unwrap_or_else(|_| {
            self.faults += 1;
            self.frame.unclip();
            true
        });
        let c = Instant::now();
        let (w, h) = (k::W as usize, k::H as usize);
        yuv::from_rgb(&self.frame.px, w, h, 0, if changed || self.n == 0 { h } else { PANEL }, &mut self.yuv);
        self.scene.cost[STAGES.len() - 1] += c.elapsed().as_secs_f64();

        let c = Instant::now();
        self.mixer.frame(&self.music, &self.room, audio);
        self.cost[0] += sound + c.elapsed().as_secs_f64();
        let all = start.elapsed().as_secs_f64();
        self.cost[1] += all;
        self.worst = self.worst.max(all);
        self.n += 1;
    }
}

/// Where cameras come from: the operator's command, or a moving test picture.
fn sources(a: &Args, assets: &Path, past: &std::sync::Arc<live::Broadcast>) -> Result<Sources, String> {
    if a.has("live-test") {
        let rooms = ["club", "room0", "room1", "room2", "room3"].map(|n| scene::load_png(&assets.join(format!("layers/{n}.png"))));
        return Ok(Sources::Test(std::sync::Arc::new(rooms.into_iter().collect::<Result<_, _>>()?)));
    }
    Ok(a.get("live-source").filter(|s| !s.is_empty()).map_or(Sources::None, |s| Sources::Command(s.into(), past.clone())))
}

fn read_pcm(path: &Path) -> Result<Vec<[i16; 2]>, String> {
    let b = std::fs::read(path).map_err(|e| format!("{}: {e}", path.display()))?;
    Ok(b.chunks_exact(4).map(|c| [i16::from_le_bytes([c[0], c[1]]), i16::from_le_bytes([c[2], c[3]])]).collect())
}

/// Repeats a clip for `seconds`, crossfading the seam.
fn looped(clip: &[[i16; 2]], seconds: f64) -> Vec<[i16; 2]> {
    let want = ((seconds + 2.0) * k::RATE as f64) as usize;
    let fade = (k::RATE / 5).min(clip.len() / 4);
    let mut out = clip.to_vec();
    while out.len() < want && fade > 0 {
        let at = out.len() - fade;
        for i in 0..fade {
            let g = i as f32 / fade as f32;
            for c in 0..2 {
                out[at + i][c] = (out[at + i][c] as f32 * (1.0 - g) + clip[i][c] as f32 * g) as i16;
            }
        }
        out.extend_from_slice(&clip[fade..]);
    }
    out
}

fn write_png(path: &Path, f: &Frame) -> Result<(), String> {
    let file = std::fs::File::create(path).map_err(|e| format!("{}: {e}", path.display()))?;
    let mut e = png::Encoder::new(std::io::BufWriter::new(file), f.w as u32, f.h as u32);
    e.set_color(png::ColorType::Rgb);
    e.set_depth(png::BitDepth::Eight);
    let rgb: Vec<u8> = f.px.iter().flat_map(|p| [*p as u8, (*p >> 8) as u8, (*p >> 16) as u8]).collect();
    e.write_header().and_then(|mut w| w.write_image_data(&rgb)).map_err(|e| e.to_string())
}

fn offline(a: &Args, assets: &Path) -> Result<(), String> {
    let seconds = a.num("seconds", 10.0)?;
    let at = a.get("at").and_then(schedule::parse_utc).ok_or("--offline needs --at, for example 2026-12-31T14:58:45Z")?;
    let pcm = match a.path("pcm") {
        Some(p) => looped(&read_pcm(&p)?, seconds),
        None => vec![[0; 2]; ((seconds + 2.0) * k::RATE as f64) as usize],
    };
    let mut e = Engine::new(assets, Station::fixed(pcm))?;
    let past = Default::default();
    e.scene.window = Window::new(sources(a, assets, &past)?);
    e.scene.journey.patient = true;
    let mut script = a.path("script").map(|p| Script::load(&p)).transpose()?;
    let open = |name, label| a.path(name).map(|p| Pipe::open(&p, label, 8)).transpose();
    let (video, audio) = (open("video-out", "video")?, open("audio-out", "audio")?);
    let png = a.path("png");
    if let Some(d) = &png {
        std::fs::create_dir_all(d).map_err(|e| e.to_string())?;
    }
    let every = (a.num("png-every", 1.0)? * k::FPS).round().max(1.0) as u64;
    let mut silence = false;
    for n in 0..(seconds * k::FPS).round() as u64 {
        let t = at + n as f64 / k::FPS;
        if let Some(s) = &mut script {
            let mut events = Vec::new();
            if let Some(on) = s.due(n as f64 / k::FPS, &mut |e| events.push(e)) {
                silence = !on;
            }
            events.into_iter().for_each(|ev| e.event(ev, t, t));
        }
        e.player.mute = silence;
        let mut sound = audio.as_ref().map(Pipe::buffer).unwrap_or_default();
        e.render(t, t, &mut sound);
        if let Some(d) = &png {
            if n % every == 0 {
                write_png(&d.join(format!("{:06.2}.png", n as f64 / k::FPS)), &e.frame)?;
            }
        }
        if let Some(p) = &audio {
            p.send(sound);
        }
        if let Some(p) = &video {
            let mut b = p.buffer();
            b.clear();
            b.extend_from_slice(&e.yuv);
            p.send(b);
        }
    }
    video.into_iter().chain(audio).for_each(Pipe::close);
    if e.faults > 0 {
        return Err(format!("{} frames could not be drawn", e.faults));
    }
    Ok(())
}

/// Milliseconds per frame, split by stage, on this machine.
fn bench(a: &Args, assets: &Path) -> Result<(), String> {
    let seconds = a.num("bench", 20.0)?;
    let pcm = match a.path("pcm") {
        Some(p) => looped(&read_pcm(&p)?, seconds.max(200.0) + 1.0),
        None => {
            // Kicks and noise: something for every signal to do.
            let mut r = 1u32;
            (0..((seconds + 3.0) * k::RATE as f64) as usize)
                .map(|i| {
                    r = r.wrapping_mul(1664525).wrapping_add(1013904223);
                    let t = (i % 20000) as f32 / k::RATE as f32;
                    [(((t * 380.0).sin() * (-t * 12.0).exp() * 0.5 + (r >> 16) as f32 / 65536.0 * 0.1) * 20000.0) as i16; 2]
                })
                .collect()
        }
    };
    let test = assets.join("layers/room3.png").exists();
    let own = [("ordinary", "2026-12-28T20:00:00Z"), ("Tokyo midnight", "2026-12-31T14:59:59Z"), ("Tokyo with a camera", "2026-12-31T14:59:59Z"),
        ("Tokyo with 2 cameras", "2026-12-31T14:59:59Z"), ("Tokyo with 3 cameras", "2026-12-31T14:59:59Z"),
        ("Tokyo with 4 cameras", "2026-12-31T14:59:59Z"), ("ordinary with 4 cameras", "2026-12-31T14:30:00Z"),
        ("New York, braking", "2027-01-01T04:59:20Z"), ("New York midnight", "2027-01-01T04:59:59Z"), ("change of land", "2026-12-31T12:02:40Z"), ("Alaska", "2027-01-01T08:40:00Z")];
    for (name, at) in own.into_iter().chain(scenes::BENCH) {
        let camera = name.contains("camera");
        if camera && !test {
            continue;
        }
        let at = schedule::parse_utc(at).unwrap();
        let seconds = if name.ends_with("whole") { 200.0 } else { seconds };
        if a.get("only").is_some_and(|o| !name.contains(o)) {
            continue;
        }
        let frames = (seconds * k::FPS) as u64;
        // Three times the same, and of each frame the quickest: what other programs take is not ours.
        let mut times: Vec<f64> = Vec::new();
        let mut cost = [0.0; STAGES.len() + 1];
        for _ in 0..3 {
            let mut e = Engine::new(assets, Station::fixed(pcm.clone()))?;
            e.scene.journey.patient = true;
            let now = serde_json::json!({"title": "夜明けまで、あと一駅 One Stop Till Sunrise", "artist": "星野ひかり feat. Midnight Orchestra",
                "dj": "Claud", "start": at - 60.0, "end": at + 200.0, "listeners": 357});
            e.event(Event::Now(data::parse_now(&now)), at, at);
            for i in 0..40 {
                let text = "whoever brought the tiny train avatar please come back 年越しそば食べた？ ".repeat(2);
                e.event(Event::Post(data::Post { id: i, vrg: i % 2 == 0, no: 592_348_000 + i, text, repeat: false }), at, at);
            }
            if camera {
                e.scene.window = Window::new(sources(&Args(HashMap::from([("live-test".into(), String::new())])), assets, &Default::default())?);
                let wall: Vec<_> = (1..=name.split(" with ").nth(1).and_then(|w| w.split(' ').next()?.parse().ok()).unwrap_or(1)).map(|i| serde_json::json!({"feed": format!("cam/{i}"), "caption": "Rooftop 03"})).collect();
                e.event(Event::Live(data::parse_live(&serde_json::json!({"feed": "cam/1", "caption": "Rooftop 03", "wall": wall}))), at, at);
                for _ in 0..150 {
                    e.scene.window.step(true, false);
                }
            }
            scenes::demo(name, at).into_iter().for_each(|i| e.event(Event::Scene(i), at, at));
            let (mut sound, mut out) = (Vec::new(), Vec::new());
            for n in 0..frames {
                let before = e.cost[1];
                let t = at + n as f64 / k::FPS;
                e.render(t, t, &mut sound);
                out.clear();
                out.extend_from_slice(&e.yuv);
                let ms = (e.cost[1] - before) * 1000.0;
                match times.get_mut(n as usize) {
                    Some(t) => *t = f64::min(*t, ms),
                    None => times.push(ms),
                }
            }
            for (sum, c) in cost.iter_mut().zip(e.scene.cost.into_iter().chain([e.cost[0]])) {
                *sum += c / 3.0;
            }
        }
        // The very first frame makes everything the screen needs. That happens at a start of the program only.
        let first = std::mem::take(&mut times[0]);
        let mut slow: Vec<(usize, f64)> = times.iter().copied().enumerate().collect();
        slow.sort_by(|a, b| b.1.total_cmp(&a.1));
        let slow: Vec<String> = slow.iter().take(5).map(|(n, ms)| format!("{ms:.1} at {:.2}", *n as f64 / k::FPS)).collect();
        times.sort_by(f64::total_cmp);
        let ms = |v: f64| v * 1000.0 / frames as f64;
        let mean = times.iter().sum::<f64>() / frames as f64;
        println!(
            "{name}: {:.2} ms per frame (95% {:.2}, worst {:.2}) = {:.1}% of a core at 30 fps",
            mean, times[times.len() * 95 / 100], times[times.len() - 1], mean * 3.0
        );
        for (s, c) in STAGES.iter().chain([&"sound"]).zip(cost) {
            println!("  {s:<12} {:.3}", ms(c));
        }
        println!("  slowest      {} s; after a start {first:.1}", slow.join(", "));
    }
    Ok(())
}

fn live(a: &Args, assets: &Path) -> Result<(), String> {
    let cmd = a.get("source").ok_or("--source is missing")?;
    let run = a.path("run").ok_or("--run is missing")?;
    let (default, offset) = (a.num("lead", k::LEAD)?, a.num("clock-offset", 0.0)?);
    // At the start nothing is on the screen yet, so the file counts at once. Later changes creep in.
    let mut want = std::fs::read_to_string(run.join("lead")).ok().and_then(|s| data::parse_lead(&s)).unwrap_or(default);
    let mut lead = want;
    let mut e = Engine::new(assets, Station::start(cmd.into()))?;
    let past = std::sync::Arc::new(live::Broadcast::default());
    e.scene.window = Window::new(sources(a, assets, &past)?);
    e.scene.scenes.open(&run, offset);
    let video = Pipe::open(&a.path("video-out").ok_or("--video-out is missing")?, "video", 3)?;
    let audio = Pipe::open(&a.path("audio-out").ok_or("--audio-out is missing")?, "audio", 30)?;
    // Before the reader: it takes down what an earlier run has left in backup.json.
    e.backup = Backup::open(&run, a.path("backup").unwrap_or_else(|| run.join("../backup")));
    let (tx, rx) = std::sync::mpsc::channel();
    Reader::new(&run).spawn(tx);

    // The winner of the first post of 2027 stays the winner after a restart. Rehearsals do not count.
    let winner = run.join("first_2027.json");
    e.scene.posts.first_taken = offset == 0.0 && winner.exists();

    let cameras = a.get("live-source").is_some_and(|s| !s.is_empty());
    let load = load::Load::start();
    let started = Instant::now();
    let mut pacer = clock::Pacer::new();
    let (mut last_status, mut last_n, mut last_cost) = (Instant::now(), 0, 0.0);
    loop {
        pacer.wait(e.player.nudge());
        if stop_requested() {
            quit(0);
        }
        let real = pacer.t;
        lead = schedule::slew(lead, want, &e.scene.stops, real + lead + offset);
        let t = real + lead + offset;
        while let Ok(ev) = rx.try_recv() {
            if let Event::Lead(l) = &ev {
                want = l.unwrap_or(default);
            }
            e.event(ev, t, real + offset);
        }
        if let Some((id, no)) = e.scene.first_2027.take().filter(|_| offset == 0.0) {
            put(&winner, &serde_json::json!({"id": id, "no": no}).to_string());
        }
        {
            let w = &e.scene.window;
            load.note(w.tiles.len(), w.running(), schedule::when(&e.scene.stops, t), pacer.late() > 0.1);
        }
        e.scene.window.max = load.max();
        let mut sound = audio.buffer();
        e.render(t, real + offset, &mut sound);
        let mut b = video.buffer();
        b.clear();
        b.extend_from_slice(&e.yuv);
        if cameras {
            past.push(&sound);
        }
        audio.send(sound);
        video.send(b);

        if last_status.elapsed().as_secs() >= 5 {
            let (m, waiting) = e.scene.state(t);
            let stop = &e.scene.stops[m.focus];
            let (view, feeds, wall) = e.scene.window.status();
            let wall: Vec<_> = wall.into_iter().map(|(f, s)| serde_json::json!({"feed": f, "state": s})).collect();
            let [cores, decoding, busy] = load.now();
            let h = e.scene.window.hearing();
            let next = (m.to_go > 0.0).then(|| stop.name.as_str());
            let s = serde_json::json!({
                "uptime": started.elapsed().as_secs(), "frames": e.n,
                "expected_frames": (started.elapsed().as_secs_f64() * k::FPS) as u64,
                "ms_mean": round((e.cost[1] - last_cost) * 1000.0 / (e.n - last_n).max(1) as f64), "ms_worst": round(e.worst * 1000.0),
                "buffer_seconds": round(e.player.buffered()), "source_restarts": e.player.restarts(), "music": e.player.silent == 0, "backup": e.backup.status(),
                "queue": waiting, "window": view, "lead": round(lead), "lead_wanted": want, "live_sound": if e.heard { "open" } else { "closed" }, "feeds": feeds, "wall": wall, "wall_max": e.scene.window.max, "cores": cores, "cores_cameras": decoding, "machine_busy": busy,
                 "echo": h.phase, "echo_delay_ms": h.delay_ms.round(),
                "echo_removed_db": round(h.removed as f64), "echo_db": round(h.echo as f64), "echo_confidence": round(h.confidence as f64), "photos_waiting": e.scene.cards.waiting(), "scenes": e.scene.scenes.status(), "state": format!("{:?}", m.phase), "next_stop": next,
                "seconds_to_next": next.map(|_| m.to_go.round()), "drawing_faults": e.faults, "rehearsal": offset != 0.0,
            });
            put(&run.join("status.json"), &s.to_string());
            (last_status, last_n, last_cost) = (Instant::now(), e.n, e.cost[1]);
            e.worst = 0.0;
        }
    }
}

fn round(v: f64) -> f64 {
    (v * 100.0).round() / 100.0
}

/// Atomic, like the files we read. A full disk is not worth dying for.
fn put(path: &Path, text: &str) {
    let tmp = path.with_extension("tmp");
    if let Err(e) = std::fs::write(&tmp, text).and_then(|_| std::fs::rename(&tmp, path)) {
        eprintln!("{}: {e}", path.display());
    }
}

static STOP: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

fn stop_requested() -> bool {
    STOP.load(std::sync::atomic::Ordering::Relaxed)
}

#[cfg(unix)]
fn tidy_process() {
    extern "C" fn on_signal(_: libc::c_int) {
        STOP.store(true, std::sync::atomic::Ordering::Relaxed);
    }
    // SAFETY: the handler only stores a flag; fcntl on closed descriptors just fails.
    unsafe {
        libc::signal(libc::SIGTERM, on_signal as extern "C" fn(libc::c_int) as libc::sighandler_t);
        libc::signal(libc::SIGINT, on_signal as extern "C" fn(libc::c_int) as libc::sighandler_t);
        // Our output pipes must not leak into the children we start.
        for fd in 3..256 {
            let flags = libc::fcntl(fd, libc::F_GETFD);
            if flags >= 0 {
                libc::fcntl(fd, libc::F_SETFD, flags | libc::FD_CLOEXEC);
            }
        }
    }
}

#[cfg(not(unix))]
fn tidy_process() {}

fn main() {
    tidy_process();
    let a = Args::parse();
    if a.has("version") {
        return println!("radio-screen {}", env!("CARGO_PKG_VERSION"));
    }
    let Some(assets) = a.path("assets").filter(|_| !a.has("help")) else {
        eprintln!("{USAGE}");
        std::process::exit(2);
    };
    let result = if a.has("bench") {
        bench(&a, &assets)
    } else if a.has("offline") {
        offline(&a, &assets)
    } else {
        live(&a, &assets)
    };
    if let Err(e) = result {
        eprintln!("radio-screen: {e}");
        quit(1);
    }
}
