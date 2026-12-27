//! Wall-clock pacing. The frame period may stretch by a fraction of a percent; the UTC of each frame stays true.

use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

const PERIOD: f64 = 1.0 / crate::consts::FPS;

pub fn unix() -> f64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0.0, |d| d.as_secs_f64())
}

pub struct Pacer {
    due: Instant,
    /// UTC of the frame that is due.
    pub t: f64,
}

impl Pacer {
    pub fn new() -> Pacer {
        Pacer { due: Instant::now(), t: unix() }
    }

    /// Seconds we are behind the clock.
    pub fn late(&self) -> f64 {
        Instant::now().saturating_duration_since(self.due).as_secs_f64()
    }

    /// Waits for the next frame. `nudge` stretches the period, by at most 0.2 %.
    pub fn wait(&mut self, nudge: f64) {
        let period = PERIOD * (1.0 + nudge.clamp(-0.002, 0.002));
        self.due += Duration::from_secs_f64(period);
        let now = Instant::now();
        match self.due.checked_duration_since(now) {
            Some(d) => std::thread::sleep(d),
            // Behind: hurry without sleeping, so picture and sound catch up. After a long pause, start afresh.
            None if now - self.due > Duration::from_secs(4) => {
                eprintln!("clock: {:.1} s behind, starting afresh", (now - self.due).as_secs_f32());
                self.due = now;
            }
            None => {}
        }
        // Real time at `due`, followed gently so that small corrections of the system clock cannot be seen.
        let now = Instant::now();
        let real = unix() + if self.due > now { (self.due - now).as_secs_f64() } else { -(now - self.due).as_secs_f64() };
        self.t += period;
        let err = real - self.t;
        self.t += if err.abs() > 0.5 { err } else { err.clamp(-0.002, 0.002) };
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn thirty_frames_take_a_second() {
        let mut p = Pacer::new();
        let start = Instant::now();
        (0..30).for_each(|_| p.wait(0.0));
        assert!((start.elapsed().as_secs_f64() - 1.0).abs() < 0.08);
        assert!((p.t - unix()).abs() < 0.08);
    }
}
