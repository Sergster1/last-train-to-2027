//! Our own quiet music for when the backup folder is empty: 64 bars, 3 minutes 33 seconds, then from the start without a seam.
//! Everything is made here from sine waves, so nobody else holds rights to it.

use crate::consts::RATE;
use std::collections::VecDeque;

/// Samples of an eighth at 72 beats a minute, and of a bar.
const EIGHTH: usize = RATE * 60 / 72 / 2;
const BAR: usize = EIGHTH * 8;
pub const PHRASE: usize = BAR * 8;
pub const LENGTH: usize = PHRASE * 8;
/// Loudness as backup.rs measures it, and the highest peak. A test keeps both true.
pub const LOUD: f32 = -23.5;
pub const PEAK: f32 = 0.45;

/// Bass and four notes above it, as MIDI numbers.
type Chord = (u8, [u8; 4]);
const F: Chord = (41, [57, 60, 64, 67]);
const F_A: Chord = (45, [53, 57, 60, 67]);
const AM: Chord = (45, [55, 60, 64, 67]);
const DM: Chord = (38, [53, 57, 60, 62]);
const BB: Chord = (46, [53, 57, 62, 65]);
const GM: Chord = (43, [55, 58, 62, 65]);
const CS: Chord = (48, [58, 62, 65, 67]);
const C: Chord = (48, [55, 60, 62, 64]);

const VERSE: [Chord; 8] = [F, AM, BB, CS, F, AM, BB, CS];
const HIGH: [Chord; 8] = [DM, BB, F_A, C, DM, BB, GM, CS];
const REST: [Chord; 8] = [GM, CS, F, DM, GM, CS, F_A, BB];
const HOME: [Chord; 8] = [BB, C, AM, DM, GM, CS, F, CS];

/// Bar, eighth, note, length in eighths.
type Line = &'static [(u8, u8, u8, u8)];
const SONG: Line = &[
    (0, 0, 69, 3), (0, 3, 72, 1), (0, 4, 67, 4), (1, 0, 64, 2), (1, 2, 67, 2), (1, 4, 69, 4), (2, 0, 74, 3), (2, 3, 72, 1), (2, 4, 69, 2),
    (2, 6, 65, 2), (3, 0, 67, 6), (4, 0, 69, 3), (4, 3, 72, 1), (4, 4, 79, 4), (5, 0, 76, 2), (5, 2, 72, 2), (5, 4, 69, 4), (6, 0, 74, 2),
    (6, 2, 72, 2), (6, 4, 69, 2), (6, 6, 67, 2), (7, 0, 65, 4), (7, 4, 67, 4),
];
const LIFT: Line = &[
    (0, 0, 77, 4), (0, 4, 76, 2), (0, 6, 72, 2), (1, 0, 74, 6), (2, 0, 72, 3), (2, 3, 74, 1), (2, 4, 69, 4), (3, 0, 67, 6), (4, 0, 69, 2),
    (4, 2, 72, 2), (4, 4, 77, 4), (5, 0, 74, 4), (5, 4, 72, 4), (6, 0, 70, 3), (6, 3, 69, 1), (6, 4, 67, 4), (7, 0, 67, 2), (7, 2, 65, 2),
    (7, 4, 67, 4),
];
const LAST: Line = &[(0, 0, 74, 4), (0, 4, 72, 4), (1, 0, 76, 6), (2, 0, 72, 4), (2, 4, 69, 4), (3, 0, 65, 6), (4, 0, 70, 4), (4, 4, 69, 4), (5, 0, 67, 6), (6, 0, 69, 8)];

/// Chords, melody, which notes of the chord ripple (4 = silence), and whether a music box doubles the melody.
const FORM: [(&[Chord; 8], Line, [u8; 8], bool); 8] = [
    (&VERSE, &[], [0, 1, 2, 3, 2, 1, 2, 1], false),
    (&VERSE, SONG, [0, 4, 2, 4, 3, 4, 1, 4], false),
    (&VERSE, SONG, [0, 1, 2, 3, 2, 1, 2, 1], true),
    (&HIGH, LIFT, [0, 2, 1, 3, 1, 2, 1, 2], false),
    (&REST, &[], [3, 2, 1, 0, 1, 2, 3, 2], false),
    (&VERSE, SONG, [0, 2, 3, 2, 1, 2, 3, 2], false),
    (&HIGH, LIFT, [0, 1, 2, 3, 2, 3, 1, 2], true),
    (&HOME, LAST, [0, 4, 1, 4, 2, 4, 3, 4], false),
];

struct Partial {
    z: [f32; 2],
    turn: [f32; 2],
    amp: f32,
    fall: f32,
}

struct Voice {
    parts: Vec<Partial>,
    age: usize,
    attack: usize,
    /// Where it starts to go, and how long that takes.
    until: usize,
    release: usize,
    side: [f32; 2],
}

pub struct Tune {
    at: usize,
    voices: Vec<Voice>,
    echo: VecDeque<[f32; 2]>,
    soft: [f32; 2],
}

impl Tune {
    pub fn new() -> Tune {
        Tune { at: 0, voices: Vec::new(), echo: VecDeque::from(vec![[0.0; 2]; EIGHTH * 3]), soft: [0.0; 2] }
    }

    /// `parts`: multiple of the pitch, level, seconds until it has fallen to a third (0: it stays).
    fn note(&mut self, midi: u8, parts: &[(f32, f32, f32)], attack: f32, seconds: f32, release: f32, pan: f32) {
        let hz = 440.0 * ((midi as f32 - 69.0) / 12.0).exp2();
        let n = |s: f32| (s * RATE as f32) as usize;
        let parts = parts.iter().map(|(m, amp, third)| {
            let (s, c) = (std::f32::consts::TAU * hz * m / RATE as f32).sin_cos();
            Partial { z: [1.0, 0.0], turn: [c, s], amp: *amp, fall: if *third > 0.0 { (-1.0 / (third * RATE as f32)).exp() } else { 1.0 } }
        });
        let a = (pan + 1.0) * std::f32::consts::FRAC_PI_4;
        self.voices.push(Voice { parts: parts.collect(), age: 0, attack: n(attack).max(1), until: n(seconds), release: n(release).max(1), side: [a.cos(), a.sin()] });
    }

    /// The notes that begin at this eighth.
    fn begin(&mut self, eighth: usize) {
        let (chords, line, ripple, bells) = FORM[eighth / 64];
        let (bar, step) = (eighth % 64 / 8, eighth % 8);
        let (bass, notes) = chords[bar];
        let beat = EIGHTH as f32 / RATE as f32;
        if step == 0 {
            self.note(bass, &[(1.0, 0.15, 2.4), (2.0, 0.035, 1.0), (3.0, 0.012, 0.5)], 0.012, beat * 7.0, 0.5, 0.0);
            for (i, n) in notes.iter().enumerate() {
                self.note(*n, &[(1.0, 0.030, 0.0), (1.003, 0.022, 0.0), (2.0, 0.007, 0.0)], 0.9, beat * 8.0, 1.3, i as f32 * 0.4 - 0.6);
            }
        }
        if let Some(n) = notes.get(ripple[step] as usize) {
            let loud = if step % 4 == 0 { 0.05 } else { 0.036 };
            self.note(n + 12, &[(1.0, loud, 0.55), (3.0, loud * 0.12, 0.12)], 0.006, 1.6, 0.2, if step % 2 == 0 { -0.45 } else { 0.45 });
        }
        for (_, _, n, long) in line.iter().filter(|l| (l.0 as usize, l.1 as usize) == (bar, step)) {
            self.note(*n, &[(1.0, 0.125, 1.3), (2.0, 0.03, 0.6), (4.0, 0.010, 0.15)], 0.008, beat * *long as f32, 0.35, 0.1);
            if bells {
                self.note(n + 12, &[(1.0, 0.026, 0.7), (2.76, 0.006, 0.1)], 0.003, 1.5, 0.2, -0.3);
            }
        }
    }

    pub fn fill(&mut self, out: &mut [[f32; 2]]) {
        let mut done = 0;
        while done < out.len() {
            if self.at % EIGHTH == 0 {
                self.begin(self.at / EIGHTH);
            }
            let n = (EIGHTH - self.at % EIGHTH).min(out.len() - done);
            let part = &mut out[done..done + n];
            part.fill([0.0; 2]);
            for v in &mut self.voices {
                for o in part.iter_mut() {
                    let up = (v.age as f32 / v.attack as f32).min(1.0);
                    let down = 1.0 - (v.age.saturating_sub(v.until) as f32 / v.release as f32).min(1.0);
                    let mut y = 0.0;
                    for p in &mut v.parts {
                        y += p.z[1] * p.amp;
                        p.amp *= p.fall;
                        p.z = [p.z[0] * p.turn[0] - p.z[1] * p.turn[1], p.z[0] * p.turn[1] + p.z[1] * p.turn[0]];
                    }
                    y *= up * down * down;
                    o[0] += y * v.side[0];
                    o[1] += y * v.side[1];
                    v.age += 1;
                }
            }
            self.voices.retain(|v| v.age < v.until + v.release);
            for o in part.iter_mut() {
                let e = self.echo.pop_front().unwrap_or_default();
                for c in 0..2 {
                    self.soft[c] += (e[c] - self.soft[c]) * 0.35;
                }
                // The echo changes sides.
                let back = [o[0] * 0.30 + self.soft[1] * 0.34, o[1] * 0.30 + self.soft[0] * 0.34];
                self.echo.push_back(back);
                o[0] += self.soft[0];
                o[1] += self.soft[1];
            }
            done += n;
            self.at = (self.at + n) % LENGTH;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_is_long_soft_and_has_no_seam() {
        assert!(LENGTH >= 180 * RATE);
        let mut t = Tune::new();
        let mut x = vec![[0.0f32; 2]; LENGTH + PHRASE];
        // Odd pieces, as a caller may ask for them.
        x.chunks_mut(1470).for_each(|c| t.fill(c));
        let peak = x.iter().flatten().fold(0.0f32, |m, v| m.max(v.abs()));
        assert!(peak <= PEAK && peak > PEAK * 0.7, "peak {peak}");
        let m = crate::backup::measure(&x);
        assert!((m.loud - LOUD).abs() < 0.5, "{} dBFS", m.loud);
        // No jump anywhere, the seam included, and nowhere more than 50 ms of silence.
        let step = x.windows(2).map(|w| (w[1][0] - w[0][0]).abs()).fold(0.0, f32::max);
        assert!(step < 0.06, "jump of {step}");
        for (i, w) in x.chunks_exact(1470).enumerate() {
            let e = w.iter().map(|p| p[0] * p[0]).sum::<f32>() / 1470.0;
            assert!(e > 1e-6, "silent at {} s", i as f32 / 30.0);
        }
        // To listen to it: BACKUP_TUNE=tune.pcm cargo test it_is_long (44100 Hz, stereo, 32 bit float)
        if let Some(p) = std::env::var_os("BACKUP_TUNE") {
            std::fs::write(p, x[..LENGTH].iter().flatten().flat_map(|v| v.to_le_bytes()).collect::<Vec<u8>>()).unwrap();
        }
        // Eight different phrases.
        let shape = |p: usize| -> Vec<f32> { x[p * PHRASE..(p + 1) * PHRASE].chunks_exact(EIGHTH).map(|c| c.iter().map(|v| v[0] * v[0]).sum::<f32>()).collect() };
        let all: Vec<_> = (0..8).map(shape).collect();
        for a in 0..8 {
            for b in 0..a {
                let d: f32 = all[a].iter().zip(&all[b]).map(|(x, y)| (x - y).abs() / (x + y)).sum::<f32>() / 64.0;
                assert!(d > 0.02, "phrases {a} and {b} are too much alike: {d}");
            }
        }
    }
}
