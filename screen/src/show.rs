//! What happens at a midnight: shells, streamers and the sounds that belong to them, on one clock.

use crate::consts as k;
use crate::gfx::{Frame, Px, Rect, Sprite};
use crate::mix::{Kind, Mixer};
use crate::schedule::Stop;

struct Shell {
    at: f64,
    x: f32,
    y: f32,
    r: f32,
    n: u32,
    c: Px,
    seed: u32,
}

struct Streamer {
    at: f64,
    x: f32,
    y: f32,
    seed: u32,
}

type Form = (f32, f32, f32, u32, Px);
const P: Form = (873.0, 209.0, 109.0, 26, k::MELON);
const Q: Form = (1160.0, 193.0, 94.0, 25, k::MINT);
const R: Form = (1014.0, 184.0, 80.0, 20, k::SHELL);
const S: Form = (792.0, 323.0, 52.0, 14, k::CREAM);
const T: Form = (868.0, 221.0, 65.0, 16, k::CREAM);
/// Shells at the edges of a live picture.
const EDGE: [Form; 2] = [(20.0, 213.0, 122.0, 24, k::CREAM), (1260.0, 213.0, 122.0, 24, k::CREAM)];

#[derive(Default)]
pub struct Show {
    /// Everything before this instant has been triggered.
    horizon: f64,
    shells: Vec<Shell>,
    edge: Vec<Shell>,
    streamers: Vec<Streamer>,
    cues: Vec<(f64, String, Kind, f32)>,
    last_shot: f64,
    turn: usize,
    count: u32,
}

/// Small, fast, good enough: decides the look of a shell from its seed.
fn noise(seed: u32, i: u32) -> f32 {
    let mut h = seed.wrapping_mul(0x9e37_79b1) ^ i.wrapping_mul(0x85eb_ca77);
    h = (h ^ (h >> 15)).wrapping_mul(0x2c1b_3c6d);
    h = (h ^ (h >> 12)).wrapping_mul(0x297a_2d39);
    (h ^ (h >> 15)) as f32 / u32::MAX as f32
}

impl Show {
    /// Triggers everything between the last frame and the end of this one.
    pub fn step(&mut self, t: f64, stops: &[Stop], hit: bool, bass: f32, mixer: &mut Mixer) {
        let end = t + 1.0 / k::FPS;
        if self.horizon < t - 1.0 || self.horizon > t + 1.0 {
            // Start, or the clock jumped: what has passed stays silent.
            self.horizon = t;
            self.cues.clear();
        }
        let from = self.horizon;
        self.horizon = end.max(from);
        let due = |at: f64| at >= from && at < end;

        if let Some((i, s)) = stops.iter().enumerate().find(|(_, s)| t > s.at - 5.0 && t < s.at + 76.0) {
            let seed = i as u32 * 1000;
            for d in [3.0, 2.0, 1.0] {
                if due(s.at - d) {
                    self.cue(s.at - d, "latch", Kind::Latch, 1.0);
                }
            }
            if due(s.at) {
                self.cue(s.at, "bell", Kind::Bell, 1.0);
                if s.big {
                    self.cue(s.at + 0.65, &format!("voice_{}", s.scene), Kind::Voice, 1.0);
                }
            }
            if s.big {
                for (v, d) in k::VOLLEYS.iter().enumerate() {
                    if due(s.at + d) {
                        for (n, form) in [P, Q, R, S].iter().enumerate() {
                            self.shells.push(shell(s.at + d, form, 1.0, seed + v as u32 * 10 + n as u32));
                        }
                        for (n, form) in EDGE.iter().enumerate() {
                            self.edge.push(shell(s.at + d, form, 1.0, seed + v as u32 * 10 + n as u32));
                        }
                        self.boom(s.at + d, 1.0);
                        self.last_shot = s.at + d;
                    }
                }
                let age = t - s.at;
                let gap = k::VOLLEYS.windows(2).any(|w| age >= w[0] + 3.0 && age <= w[1] - 3.0);
                let since = t - self.last_shot;
                if gap && ((hit && since >= 1.5) || since >= 3.0) {
                    let scale = 0.85 + 0.3 * bass;
                    self.count += 1;
                    self.shells.push(shell(t, &[P, Q, S, R][self.turn % 4], scale, seed + 100 + self.count));
                    self.edge.push(shell(t, &EDGE[self.turn % 2], scale, seed + 100 + self.count));
                    self.boom(t, 0.6);
                    self.turn += 1;
                    self.last_shot = t;
                }
                for j in 0..=22 {
                    let at = s.at + j as f64 * 3.0;
                    if due(at) {
                        for (n, c) in k::STREAMERS.iter().enumerate() {
                            // Not all five at once, and never twice from the same point.
                            let q = seed + 300 + j * 5 + n as u32;
                            let late = if j == 0 { 0.0 } else { noise(q, 90) as f64 * 1.2 };
                            let (dx, dy) = (noise(q, 91) * 60.0 - 30.0, noise(q, 92) * 40.0 - 20.0);
                            self.streamers.push(Streamer { at: at + late, x: c.0 + dx, y: c.1 + dy, seed: q });
                        }
                    }
                }
            } else {
                let times: &[f64] = if s.note.is_some() { &[0.0, 18.0] } else { &[0.0, 8.0, 18.0, 28.0] };
                for (n, d) in times.iter().enumerate() {
                    if due(s.at + d) {
                        let form = if s.note.is_some() { T } else { [T, Q, P, T][n] };
                        self.shells.push(shell(s.at + d, &form, 1.0, seed + n as u32));
                        self.edge.push(shell(s.at + d, &EDGE[n % 2], 0.8, seed + n as u32));
                    }
                }
            }
        }

        self.shells.retain(|s| t - s.at < k::SHELL_LIFE);
        self.edge.retain(|s| t - s.at < k::SHELL_LIFE);
        self.streamers.retain(|s| t - s.at < k::STREAMER_LIFE);
        let mut i = 0;
        while i < self.cues.len() {
            if self.cues[i].0 < end {
                let (at, name, kind, trim) = self.cues.swap_remove(i);
                mixer.play(&name, kind, trim, ((at - t).max(0.0) * k::RATE as f64) as usize);
            } else {
                i += 1;
            }
        }
    }

    fn cue(&mut self, at: f64, name: &str, kind: Kind, trim: f32) {
        self.cues.push((at, name.into(), kind, trim));
    }

    /// The distant thump and crackle of a volley, a little after its light.
    fn boom(&mut self, at: f64, trim: f32) {
        let q = (at * 1000.0) as i64 as u32;
        self.cue(at + 0.24, &format!("thump_{}", q % 3), Kind::Thump, trim);
        self.cue(at + 0.39, &format!("crackle_{}", q % 6), Kind::Crackle, trim);
    }

    pub fn draw_shells(&self, f: &mut Frame, t: f64, halo: &Sprite) {
        self.shells.iter().for_each(|s| s.draw(f, t, halo, 1.0));
    }

    pub fn draw_edges(&self, f: &mut Frame, t: f64, halo: &Sprite) {
        self.edge.iter().for_each(|s| s.draw(f, t, halo, 1.25));
    }

    /// `keep_out` stays free of streamers; they fade towards it instead of being cut.
    pub fn draw_streamers(&self, f: &mut Frame, t: f64, keep_out: Rect) {
        for s in &self.streamers {
            let a = (t - s.at) as f32;
            if a <= 0.0 {
                continue;
            }
            let u = 1.0 - (1.0 - (a / 1.3).min(1.0)).powi(3);
            let out = (a / 0.1).min(1.0) * (1.0 - ((a - 1.8) / 0.9).clamp(0.0, 1.0));
            for j in 0..20u32 {
                let (sin, cos) = ((j as f32 + noise(s.seed, 50) + noise(s.seed, j) * 0.5) * std::f32::consts::TAU / 20.0).sin_cos();
                let r = 104.0 * (0.7 + 0.45 * noise(s.seed, j + 20)) * u;
                let (x, y) = (s.x + cos * r, s.y + sin * r + 40.0 * a * (a - 1.0).max(-0.3));
                let dx = (keep_out.x0 as f32 - x).max(x - keep_out.x1 as f32);
                let dy = (keep_out.y0 as f32 - y).max(y - keep_out.y1 as f32);
                let clear = ((dx.max(dy) - 8.0) / 26.0).clamp(0.0, 1.0);
                // Paper turning in the air.
                let turn = noise(s.seed, j + 40) * 6.3 + a * (2.0 + 2.0 * noise(s.seed, j + 60));
                let (ts, tc) = turn.sin_cos();
                let c = [k::MELON, k::MINT, k::CREAM][j as usize % 3];
                f.stroke((x - tc * 5.5, y - ts * 5.5), (x + tc * 5.5, y + ts * 5.5), 5.0, c, out * clear);
            }
        }
    }
}

fn shell(at: f64, form: &Form, scale: f32, seed: u32) -> Shell {
    Shell { at, x: form.0, y: form.1, r: form.2 * scale, n: form.3, c: form.4, seed }
}

impl Shell {
    fn draw(&self, f: &mut Frame, t: f64, halo: &Sprite, weight: f32) {
        let a = (t - self.at) as f32;
        if a < 0.0 {
            return;
        }
        let u = 1.0 - (1.0 - a.min(1.0)).powi(3);
        let alpha = crate::consts::smooth(a as f64 / 0.12) * (1.0 - crate::consts::smooth((a as f64 - 1.1) / 1.7));
        let glow = 1.0 - crate::consts::smooth((a as f64 - 1.0) / 0.6);
        f.sprite_op(halo, self.x as i32 - halo.w / 2, self.y as i32 - halo.h / 2, glow * crate::consts::smooth(a as f64 / 0.12));
        for j in 0..self.n {
            let (sin, cos) = (j as f32 * std::f32::consts::TAU / self.n as f32).sin_cos();
            let r = self.r * (0.76 + 0.24 * noise(self.seed, j));
            let at = |k: f32| (self.x + r * k * u * cos, self.y + r * k * u * sin + 14.0 * a * a * k * k);
            f.stroke(at(0.46), at(0.81), 4.0 * weight, self.c, alpha);
            let (p, q) = (at(0.94), at(1.11));
            f.disc(p.0, p.1, 3.4 * weight, k::CREAM, alpha);
            f.disc(q.0, q.1, 3.4 * weight, self.c, alpha);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::schedule::tests::stops;

    /// Runs the show over a stretch of time and lists the sounds it asked for.
    fn heard(from: f64, to: f64) -> Vec<(f64, String)> {
        let (mut show, mut m, stops) = (Show::default(), Mixer::new(), stops());
        let mut out = Vec::new();
        let mut t = from;
        while t < to {
            show.step(t, &stops, false, 0.5, &mut m);
            show.cues.iter().for_each(|c| {
                if !out.iter().any(|(a, n): &(f64, String)| *a == c.0 && *n == c.1) {
                    out.push((c.0, c.1.clone()))
                }
            });
            t += 1.0 / 30.0;
        }
        out
    }

    #[test]
    fn latches_bells_and_voices_ring_once_at_the_right_time() {
        // Cues that are due at once never stay in the list, so look a frame earlier through a mixer with sounds.
        let stops = stops();
        for (i, big) in [(8usize, true), (9, false)] {
            let m0 = stops[i].at;
            let (mut show, mut m) = (Show::default(), Mixer::new());
            for n in ["latch", "bell", "voice_tokyo"] {
                m.add(n, vec![0.5; 100]);
            }
            let mut n = 0;
            let mut t = m0 - 10.0;
            let (mut out, silence) = (Vec::new(), vec![0.0; k::SAMPLES * 2]);
            while t < m0 + 80.0 {
                show.step(t, &stops, false, 0.0, &mut m);
                n += m.playing() as i32;
                m.frame(&silence, &[], &mut out);
                t += 1.0 / 30.0 + 0.00003;
            }
            assert!(!m.playing());
            assert_eq!(n, if big { 5 } else { 4 }, "{}", stops[i].name);
        }
    }

    #[test]
    fn starting_after_midnight_stays_quiet() {
        let s = stops();
        assert!(heard(s[9].at + 0.5, s[9].at + 60.0).is_empty());
    }

    #[test]
    fn big_stops_boom_many_times_small_ones_never() {
        let s = stops();
        assert!(heard(s[29].at - 1.0, s[29].at + 74.0).iter().filter(|c| c.1.starts_with("thump")).count() > 15);
        assert!(!heard(s[9].at - 1.0, s[9].at + 74.0).iter().any(|c| c.1.starts_with("thump")));
    }
}
