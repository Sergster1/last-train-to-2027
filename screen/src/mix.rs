//! Loudness, our own sounds, and the sum. The music itself is never changed: when nothing of ours plays, its samples
//! pass bit for bit.

use crate::consts::{self as k, RATE, SAMPLES};
use crate::data::Hear;
use std::collections::VecDeque;
use std::path::Path;

pub fn db(x: f32) -> f32 {
    20.0 * x.max(1e-9).log10()
}

pub fn gain(db: f32) -> f32 {
    10f32.powf(db / 20.0)
}

/// Second-order high-pass.
#[derive(Clone, Default)]
pub struct HighPass {
    c: [f32; 5],
    z: [f32; 2],
}

impl HighPass {
    pub fn new(hz: f32) -> HighPass {
        let w = std::f32::consts::TAU * hz / RATE as f32;
        let (s, c) = w.sin_cos();
        let a = s * std::f32::consts::FRAC_1_SQRT_2;
        let n = 1.0 + a;
        HighPass { c: [(1.0 + c) / 2.0 / n, -(1.0 + c) / n, (1.0 + c) / 2.0 / n, -2.0 * c / n, (1.0 - a) / n], z: [0.0; 2] }
    }

    #[inline]
    pub fn step(&mut self, x: f32) -> f32 {
        let y = self.c[0] * x + self.z[0];
        self.z[0] = self.c[1] * x - self.c[3] * y + self.z[1];
        self.z[1] = self.c[2] * x - self.c[4] * y;
        y
    }
}

const QUIET: f32 = -55.0; // dBFS; below this it is silence, not music

/// Loudness as the contract defines it: RMS above 100 Hz over 3 s, ignoring silence.
pub struct Meter {
    hp: [HighPass; 2],
    blocks: VecDeque<f32>, // mean square per frame
    keep: usize,
}

impl Meter {
    pub fn new(seconds: f32, hz: f32) -> Meter {
        Meter { hp: [HighPass::new(hz), HighPass::new(hz)], blocks: VecDeque::new(), keep: (seconds * 30.0) as usize }
    }

    pub fn feed(&mut self, stereo: &[f32]) {
        let mut sum = 0.0;
        for s in stereo.chunks_exact(2) {
            let (l, r) = (self.hp[0].step(s[0]), self.hp[1].step(s[1]));
            sum += l * l + r * r;
        }
        self.blocks.push_back(sum / stereo.len().max(1) as f32);
        while self.blocks.len() > self.keep {
            self.blocks.pop_front();
        }
    }

    /// dBFS over the last `seconds`, or None when that is all silence.
    pub fn loudness(&self, seconds: f32) -> Option<f32> {
        let floor = gain(QUIET).powi(2);
        let n = (seconds * 30.0) as usize;
        let (mut sum, mut count) = (0.0, 0);
        for v in self.blocks.iter().rev().take(n).filter(|v| **v > floor) {
            sum += v;
            count += 1;
        }
        // A few leftover blocks of a fade are not music either.
        (count * 6 > self.blocks.len().min(n)).then(|| 10.0 * (sum / count as f32).log10())
    }
}

/// How far below the music each family sits, in dB.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Kind {
    Bell,
    Voice,
    Latch,
    Thump,
    Crackle,
}

impl Kind {
    fn below(self) -> f32 {
        match self {
            Kind::Bell => 10.2,
            Kind::Voice => 10.5, // rings on top of the bell
            Kind::Latch => 14.0,
            Kind::Thump => 13.0,
            Kind::Crackle => 17.0,
        }
    }
}

/// Everything of ours together stays this far below the music.
pub const BUS_BELOW: f32 = 10.1; // the limit is 9; the hold needs a moment to act
/// Level of the bell when the station is silent.
pub const ALONE: f32 = -34.0;

struct Sound {
    name: String,
    data: Vec<f32>,
    loud: f32, // dBFS of its loudest 300 ms above 100 Hz, at full level
}

pub fn loudest(data: &[f32], seconds: f32) -> f32 {
    let mut hp = HighPass::new(100.0);
    let n = ((seconds * RATE as f32) as usize).max(1);
    // A sound shorter than the window has silence after it.
    let mut sq: Vec<f32> = data.iter().map(|x| hp.step(*x).powi(2)).collect();
    sq.resize(sq.len().max(n), 0.0);
    let mut sum: f64 = sq.iter().take(n).map(|v| *v as f64).sum();
    let mut best = sum;
    for i in n..sq.len() {
        sum += sq[i] as f64 - sq[i - n] as f64;
        best = best.max(sum);
    }
    db(((best / n as f64) as f32).sqrt())
}

struct Voice {
    sound: usize,
    pos: isize, // negative: starts later in this frame
    kind: Kind,
    trim: f32, // extra gain of this strike, 1 = the family's level
    level: f32, // dB it was set to, follows down
    gain: f32,
}

pub struct Mixer {
    sounds: Vec<Sound>,
    voices: Vec<Voice>,
    pub meter: Meter,
    muted: bool,
    /// Mean squares of our own sum, one per 49 samples over 300 ms, for the bus limit.
    window: VecDeque<f32>,
    bus_hp: HighPass,
    bus_gain: f32,
    pub bus: Vec<f32>,
}

const STEP: usize = 49; // 30 steps per frame
const STEPS: usize = RATE * 300 / 1000 / STEP;

impl Mixer {
    pub fn new() -> Mixer {
        Mixer {
            sounds: Vec::new(),
            voices: Vec::new(),
            meter: Meter::new(3.0, 100.0),
            muted: false,
            window: VecDeque::from(vec![0.0; STEPS]),
            bus_hp: HighPass::new(100.0),
            bus_gain: 1.0,
            bus: vec![0.0; SAMPLES],
        }
    }

    /// Loads every WAV of a folder. Broken files are reported and skipped.
    pub fn load(&mut self, dir: &Path) {
        let Ok(list) = std::fs::read_dir(dir) else {
            return eprintln!("no sounds in {}", dir.display());
        };
        let mut paths: Vec<_> = list.flatten().map(|e| e.path()).filter(|p| p.extension().is_some_and(|e| e == "wav")).collect();
        paths.sort();
        for p in paths {
            match std::fs::read(&p).map_err(|e| e.to_string()).and_then(|b| read_wav(&b)) {
                Ok(data) => self.add(&p.file_stem().unwrap_or_default().to_string_lossy(), data),
                Err(e) => eprintln!("{}: {e}", p.display()),
            }
        }
    }

    pub fn add(&mut self, name: &str, data: Vec<f32>) {
        let loud = loudest(&data, 0.3);
        self.sounds.push(Sound { name: name.into(), data, loud });
    }

    pub fn mute(&mut self, on: bool) {
        self.muted = on;
    }

    /// Starts a sound `delay` samples into the coming frame. Unknown names are ignored.
    pub fn play(&mut self, name: &str, kind: Kind, trim: f32, delay: usize) {
        if let Some(i) = self.sounds.iter().position(|s| s.name == name) {
            if self.voices.len() < 32 {
                let level = self.target(kind);
                self.voices.push(Voice { sound: i, pos: -(delay as isize), kind, trim, level, gain: gain(level - self.sounds[i].loud) });
            }
        }
    }

    /// Where a family belongs right now, in dBFS.
    fn target(&self, kind: Kind) -> f32 {
        match self.meter.loudness(3.0) {
            Some(l) => l - kind.below(),
            None => ALONE + Kind::Bell.below() - kind.below(),
        }
    }

    /// The same for music that just became quieter.
    fn target_now(&self, kind: Kind) -> f32 {
        match (self.meter.loudness(1.0), self.meter.loudness(3.0)) {
            (Some(l), Some(m)) => l.min(m) - kind.below(),
            (Some(l), None) => l - kind.below(),
            _ => self.target(kind),
        }
    }

    pub fn playing(&self) -> bool {
        !self.voices.is_empty()
    }

    /// Mixes one frame. `music` was already fed to the meter. `live` is stereo and may be empty. Writes s16le to `out`.
    pub fn frame(&mut self, music: &[f32], live: &[f32], out: &mut Vec<u8>) {
        self.bus.fill(0.0);
        if !self.voices.is_empty() {
            for i in 0..self.voices.len() {
                let now = self.target_now(self.voices[i].kind);
                let v = &mut self.voices[i];
                let s = &self.sounds[v.sound];
                v.level += (now.min(v.level) - v.level) * (1.0 - (-1.0f32 / 30.0).exp());
                let to = gain(v.level - s.loud);
                for (n, b) in self.bus.iter_mut().enumerate() {
                    let p = v.pos + n as isize;
                    if p >= 0 && (p as usize) < s.data.len() {
                        let g = v.gain + (to - v.gain) * n as f32 / SAMPLES as f32;
                        *b += s.data[p as usize] * g * v.trim;
                    }
                }
                v.gain = to;
                v.pos += SAMPLES as isize;
            }
            let sounds = &self.sounds;
            self.voices.retain(|v| v.pos < sounds[v.sound].data.len() as isize);
        }
        self.hold_bus();
        if self.muted {
            self.bus.fill(0.0);
        }
        out.clear();
        for (n, m) in music.chunks_exact(2).enumerate() {
            for c in 0..2 {
                let add = self.bus[n] + live.get(n * 2 + c).copied().unwrap_or(0.0);
                let y = if add == 0.0 { m[c] } else { join(m[c], add) };
                let v = (y * 32768.0).round().clamp(-32768.0, 32767.0) as i16;
                out.extend_from_slice(&v.to_le_bytes());
            }
        }
    }

    /// Keeps our sum BUS_BELOW under the music, also when several sounds overlap.
    fn hold_bus(&mut self) {
        let limit = self.meter.loudness(3.0).map_or(ALONE + 1.0, |l| l - BUS_BELOW);
        let limit = gain(limit).powi(2);
        for chunk in self.bus.chunks_exact_mut(STEP) {
            let e: f32 = chunk.iter().map(|x| self.bus_hp.step(*x).powi(2)).sum::<f32>() / STEP as f32;
            self.window.pop_front();
            self.window.push_back(e);
            let ms = self.window.iter().sum::<f32>() / STEPS as f32;
            let want = if ms > limit { (limit / ms).sqrt() } else { 1.0 };
            let before = self.bus_gain;
            self.bus_gain += (want - before) * if want < before { 0.35 } else { 0.01 };
            for (i, x) in chunk.iter_mut().enumerate() {
                *x *= before + (self.bus_gain - before) * i as f32 / STEP as f32;
            }
        }
    }
}

/// Opens and closes the sound of the live window. Fades 2 s in and 4 s out, exactly silent when closed.
#[derive(Default)]
pub struct Door {
    pub hear: Hear,
    at: f32,
}

impl Door {
    /// One frame. `now` is whether the hour asks for sound. Returns 0..=1.
    pub fn step(&mut self, now: bool) -> f32 {
        let open = match self.hear {
            Hear::Midnight => now,
            Hear::On => true,
            Hear::Off => false,
        };
        let step = if open { 1.0 / (k::HEAR_IN * k::FPS) } else { -1.0 / (k::HEAR_OUT * k::FPS) } as f32;
        self.at = (self.at + step).clamp(0.0, 1.0);
        k::smooth(self.at as f64)
    }
}

/// The sound of an instance: brought to a steady level under the music, silent when the instance is.
/// Runs all the time, heard or not, so that it knows the room when the sound opens.
pub struct Leveler {
    hp: [HighPass; 2],
    short: Meter,
    /// How loud people in this room are when they speak up: rises with them and sinks slowly, very slowly
    /// while nobody hears it.
    room: Option<f32>,
    db: f32,
    gate: f32,
    gain: f32,
}

/// What the level control needs to know about a frame.
#[derive(Clone, Copy, Default)]
pub struct Place {
    /// Loudness of the music, None when the station is silent.
    pub music: Option<f32>,
    /// The operator's shift, in dB.
    pub shift: f32,
    /// How many dB closer to the music than usual.
    pub closer: f32,
    /// How far the window and its sound are open, 0..=1. At 0 the output is exactly silent.
    pub open: f32,
    /// What the echo canceller has turned the feed down by on purpose, and how much of it was our own radio.
    /// Neither may be brought back up here.
    pub turned: f32,
    pub removed: f32,
}

/// Instance sound sits this far below the music.
pub const LIVE_BELOW: f32 = 6.0;
const LIVE_ALONE: f32 = -28.0;
const BOOST: f32 = 12.0;
/// A tenth of a second may be this much louder than the level aimed at.
const BURST: f32 = 4.0;

impl Leveler {
    pub fn new() -> Leveler {
        let hp = || HighPass::new(120.0);
        Leveler { hp: [hp(), hp()], short: Meter::new(3.0, 100.0), room: None, db: 0.0, gate: 0.0, gain: 0.0 }
    }

    /// Filters and levels one frame in place.
    pub fn frame(&mut self, sound: &mut [f32], p: Place) {
        for s in sound.chunks_exact_mut(2) {
            s[0] = self.hp[0].step(s[0]);
            s[1] = self.hp[1].step(s[1]);
        }
        self.short.feed(sound);
        let quick = self.short.loudness(0.4).filter(|l| *l > -50.0);
        let aim = p.music.map_or(LIVE_ALONE, |m| m - LIVE_BELOW) + p.shift;
        if let (Some(l), Some(_)) = (self.short.loudness(3.0), quick) {
            let l = l - p.turned;
            let r = self.room.unwrap_or(l);
            // Not the quiet between the voices but the voices set the level; otherwise the next one would be a shout.
            let r = if l > r { r + (l - r) * 0.1 } else { (r - if p.open > 0.0 { 6.0 } else { 0.3 } / 1800.0).max(l) };
            self.room = Some(r);
            let want = (aim - r).min((BOOST - (p.removed - 6.0).max(0.0)).max(0.0));
            self.db += (want - self.db) * if want < self.db - 3.0 { 0.1 } else { 1.0 - (-1.0f32 / 90.0).exp() };
        }
        // A sudden shout is held within this very frame.
        let mut ramp = sound.len() as f32;
        if let Some(l) = self.short.loudness(0.034) {
            let over = l + self.db - (aim + BURST.min(5.0 - p.closer));
            if over > 0.0 {
                self.db -= over;
                ramp = 264.0;
            }
        }
        self.gate += (if quick.is_some() { 1.0 } else { 0.0 } - self.gate) * 0.2;
        let to = if p.open > 0.0 { gain(self.db + p.closer) * self.gate * p.open } else { 0.0 };
        for (i, s) in sound.iter_mut().enumerate() {
            *s *= self.gain + (to - self.gain) * (i as f32 / ramp).min(1.0);
        }
        self.gain = to;
    }
}

const CEIL: f32 = 0.891; // -1 dBFS

fn bend(x: f32) -> f32 {
    const KNEE: f32 = 0.7;
    let a = x.abs();
    if a <= KNEE { x } else { (KNEE + (CEIL - KNEE) * ((a - KNEE) / (CEIL - KNEE)).tanh()).copysign(x) }
}

/// Adds our sound to the music through a soft limiter that only ever bends what we added.
fn join(music: f32, add: f32) -> f32 {
    let y = music + bend(music + add) - bend(music);
    let top = CEIL.max(music.abs());
    y.clamp(-top, top)
}

/// 16-bit PCM WAV at 44100 Hz, mixed to mono.
pub fn read_wav(b: &[u8]) -> Result<Vec<f32>, String> {
    if b.len() < 12 || &b[..4] != b"RIFF" || &b[8..12] != b"WAVE" {
        return Err("not a WAV file".into());
    }
    let (mut at, mut channels) = (12, 0usize);
    while at + 8 <= b.len() {
        let len = u32::from_le_bytes(b[at + 4..at + 8].try_into().unwrap()) as usize;
        let body = &b[at + 8..(at + 8).saturating_add(len).min(b.len())];
        match &b[at..at + 4] {
            b"fmt " if body.len() >= 16 => {
                let u = |i: usize| u16::from_le_bytes([body[i], body[i + 1]]);
                if u(14) != 16 || u32::from_le_bytes(body[4..8].try_into().unwrap()) != RATE as u32 || !(1..=2).contains(&u(2)) {
                    return Err("needs 16 bit, 44100 Hz".into());
                }
                channels = u(2) as usize;
            }
            b"data" if channels > 0 => {
                return Ok(body
                    .chunks_exact(2 * channels)
                    .map(|f| f.chunks_exact(2).map(|s| i16::from_le_bytes([s[0], s[1]]) as f32).sum::<f32>() / 32768.0 / channels as f32)
                    .collect());
            }
            _ => {}
        }
        at = at.saturating_add(8 + len + len % 2);
    }
    Err("no sound data".into())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tone(hz: f32, level: f32, from: usize) -> Vec<f32> {
        (from..from + SAMPLES).flat_map(|i| [(std::f32::consts::TAU * hz * i as f32 / RATE as f32).sin() * level; 2]).collect()
    }

    fn mixer() -> Mixer {
        let mut m = Mixer::new();
        for name in ["bell", "voice"] {
            m.add(name, (0..RATE * 2).map(|i| (i as f32 * 0.08).sin() * (-(i as f32) / 30000.0).exp() * 0.9).collect());
        }
        m
    }

    fn run(m: &mut Mixer, frames: std::ops::Range<usize>, level: f32) -> (f32, Vec<i16>) {
        let (mut bus, mut all, mut out) = (Vec::new(), Vec::new(), Vec::new());
        for n in frames {
            let music = tone(500.0, level, n * SAMPLES);
            m.meter.feed(&music);
            m.frame(&music, &[], &mut out);
            bus.extend_from_slice(&m.bus);
            all.extend(out.chunks_exact(2).map(|b| i16::from_le_bytes([b[0], b[1]])));
        }
        (loudest(&bus, 0.3), all)
    }

    #[test]
    fn a_cue_sits_ten_db_below_any_music() {
        for level in [0.5, 0.1, 0.01] {
            let mut m = mixer();
            run(&mut m, 0..90, level);
            let music = m.meter.loudness(3.0).unwrap();
            m.play("bell", Kind::Bell, 1.0, 100);
            let (cue, _) = run(&mut m, 90..150, level);
            assert!((music - cue - 10.0).abs() < 0.5, "{music} {cue}");
        }
    }

    #[test]
    fn many_cues_together_stay_nine_db_below() {
        let mut m = mixer();
        run(&mut m, 0..90, 0.3);
        let music = m.meter.loudness(3.0).unwrap();
        for i in 0..6 {
            m.play(["bell", "voice"][i % 2], Kind::Bell, 1.0, i * 200);
        }
        let (cue, _) = run(&mut m, 90..150, 0.3);
        assert!(cue < music - 8.7, "{music} {cue}");
    }

    #[test]
    fn the_bell_still_rings_without_a_station() {
        let mut m = mixer();
        run(&mut m, 0..90, 0.0);
        m.play("bell", Kind::Bell, 1.0, 0);
        let (cue, _) = run(&mut m, 90..150, 0.0);
        assert!((cue - ALONE).abs() < 0.7, "{cue}");
    }

    #[test]
    fn cues_follow_the_music_down_and_never_up() {
        let mut m = mixer();
        run(&mut m, 0..90, 0.3);
        m.play("bell", Kind::Bell, 1.0, 0);
        run(&mut m, 90..100, 0.3);
        let before = m.voices[0].level;
        run(&mut m, 100..130, 0.03);
        let low = m.voices[0].level;
        assert!(low < before - 3.0);
        run(&mut m, 130..145, 0.9);
        assert!(m.voices[0].level <= low + 1e-3);
    }

    #[test]
    fn music_alone_is_untouched_and_the_sum_is_limited() {
        let mut m = mixer();
        let (_, out) = run(&mut m, 0..90, 0.97);
        for (n, v) in out.iter().enumerate().step_by(997) {
            let want = (std::f32::consts::TAU * 500.0 * (n / 2) as f32 / RATE as f32).sin() * 0.97;
            assert!((*v as f32 / 32768.0 - want).abs() < 1e-3);
        }
        for i in -100..=100 {
            for a in [-0.5, -0.1, 0.0, 0.1, 0.5] {
                let x = i as f32 / 100.0;
                let y = join(x, a);
                assert!(y.abs() <= CEIL.max(x.abs()) + 1e-6);
                assert!((y - x).abs() <= (a as f32).abs() + 1e-5);
            }
        }
    }

    const OPEN: Place = Place { music: Some(-15.0), shift: 0.0, closer: 0.0, open: 1.0, turned: 0.0, removed: 0.0 };

    #[test]
    fn instance_sound_settles_six_db_below() {
        for (music, room) in [(0.3, 0.8), (0.3, 0.05), (0.05, 0.5)] {
            let (mut m, mut l) = (Mixer::new(), Leveler::new());
            let mut sum = Meter::new(1.0, 100.0);
            for n in 0..600 {
                m.meter.feed(&tone(500.0, music, n * SAMPLES));
                let mut s = tone(700.0, room, n * SAMPLES);
                l.frame(&mut s, Place { music: m.meter.loudness(3.0), ..OPEN });
                sum.feed(&s);
            }
            let d = m.meter.loudness(3.0).unwrap() - sum.loudness(1.0).unwrap();
            assert!((d - 6.0).abs() < 0.7, "{music} {room}: {d}");
        }
        // Too quiet to be anything but noise: gated.
        let mut l = Leveler::new();
        let mut s = Vec::new();
        for n in 0..100 {
            s = tone(700.0, 0.001, n * SAMPLES);
            l.frame(&mut s, OPEN);
        }
        assert!(s.iter().all(|v| v.abs() < 1e-6));
    }

    #[test]
    fn the_first_voice_after_a_long_quiet_is_no_shout() {
        // Two people talked, then ten quiet minutes with a murmur, unheard; then the sound opens and someone calls out.
        for voice in [0.2, 0.6] {
            let mut l = Leveler::new();
            let mut n = 0;
            let mut say = |l: &mut Leveler, frames: usize, level: f32, open: f32| {
                let mut top = f32::MIN;
                for _ in 0..frames {
                    let mut s = tone(700.0, level, n * SAMPLES);
                    l.frame(&mut s, Place { open, ..OPEN });
                    assert!(open > 0.0 || n == 0 || s.iter().all(|v| *v == 0.0));
                    top = top.max(loudest(&s.iter().step_by(2).copied().collect::<Vec<_>>(), 0.03));
                    n += 1;
                }
                top
            };
            say(&mut l, 300, 0.2, 0.0);
            say(&mut l, 18000, 0.01, 0.0);
            say(&mut l, 30, 0.01, 1.0);
            let top = say(&mut l, 60, voice, 1.0);
            assert!(top < -15.0, "{voice}: {top} dBFS over music at -15");
        }
    }

    #[test]
    fn the_door_fades_and_is_exactly_shut() {
        let mut d = Door::default();
        assert_eq!(d.step(false), 0.0);
        let up: Vec<f32> = (0..70).map(|_| d.step(true)).collect();
        assert!(up[29] > 0.4 && up[29] < 0.6 && up[60] == 1.0 && up.windows(2).all(|w| w[1] - w[0] < 0.03 && w[1] >= w[0]));
        let down: Vec<f32> = (0..130).map(|_| d.step(false)).collect();
        assert!(down[59] > 0.4 && down[59] < 0.6 && down[118] > 0.0 && down[120..].iter().all(|v| *v == 0.0));
        d.hear = Hear::On;
        assert_eq!((0..70).map(|_| d.step(false)).last(), Some(1.0));
        d.hear = Hear::Off;
        assert_eq!((0..130).map(|_| d.step(true)).last(), Some(0.0));
    }

    #[test]
    fn broken_wavs_are_errors_not_crashes() {
        for b in [&b""[..], b"RIFFxxxxWAVE", b"RIFFxxxxWAVEfmt \xff\xff\xff\xff\x01", b"RIFFxxxxWAVEdata\x08\0\0\0aaaaaaaa"] {
            assert!(read_wav(b).is_err());
        }
    }
}
