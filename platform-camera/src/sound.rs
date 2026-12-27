//! Sound of the game only (process loopback), laid out on the same clock as the pictures.
use crate::clock::{SECOND, now};
use crate::shared::Shared;
use crate::{RATE, logln, music::Music};
use std::collections::VecDeque;
use std::sync::Arc;
use wasapi::*;

const GAP: f64 = 1440.0; // 30 ms: more than this is a hole or a jump, less is clock drift

/// Samples placed by time stamp, not by counting: sample `k` belongs to clock time `k / 48000` s.
#[derive(Default)]
pub struct Timeline { buf: VecDeque<[f32; 2]>, start: i64, drift: f64 }

impl Timeline {
    fn end(&self) -> i64 { self.start + self.buf.len() as i64 }

    /// `t`: clock time (100 ns) of the first sample.
    pub fn put(&mut self, t: i64, x: &[[f32; 2]]) {
        if x.is_empty() { return; }
        let pos = t as f64 * RATE as f64 / SECOND as f64;
        let err = pos - self.end() as f64;
        if self.buf.is_empty() || err.abs() > 2.0 * RATE as f64 {
            self.buf.clear();
            self.start = pos.round() as i64;
            self.drift = 0.0;
            self.buf.extend(x);
        } else if err > GAP {
            self.buf.extend(std::iter::repeat_n([0.0; 2], err as usize));
            self.drift = 0.0;
            self.buf.extend(x);
        } else if err < -GAP {
            self.drift = 0.0;
            self.buf.extend(&x[((-err) as usize).min(x.len())..]);
        } else {
            // The sound device's clock and ours differ a little: stretch by at most 0.2 %, which nobody hears.
            self.drift += (err - self.drift) * 0.05;
            let max = (x.len() as f64 * 0.002).max(1.0);
            let fix = if self.drift.abs() < 24.0 { 0 } else { (self.drift * 0.05).clamp(-max, max).round() as i64 };
            let n = (x.len() as i64 + fix).max(1) as usize;
            if n == x.len() || x.len() < 32 { self.buf.extend(x); } else {
                let k = (x.len() - 1) as f64 / (n - 1) as f64;
                for i in 0..n {
                    let p = i as f64 * k;
                    let (a, f) = ((p as usize).min(x.len() - 2), p.fract() as f32);
                    let (l, r) = (x[a], x[a + 1]);
                    self.buf.push_back(if p as usize >= x.len() - 1 { r } else { [l[0] + (r[0] - l[0]) * f, l[1] + (r[1] - l[1]) * f] });
                }
                self.drift -= fix as f64;
            }
        }
        let over = self.buf.len().saturating_sub(2 * RATE as usize);
        self.buf.drain(..over);
        self.start += over as i64;
    }

    /// Exactly `n` samples starting at sample number `from`; silence where nothing arrived. Does not consume.
    pub fn read(&self, from: i64, n: usize) -> Vec<[f32; 2]> {
        (0..n as i64).map(|i| usize::try_from(from + i - self.start).ok().and_then(|k| self.buf.get(k)).copied().unwrap_or([0.0; 2])).collect()
    }
}

pub fn db(rms: f32) -> f32 { (20.0 * rms.max(1e-6).log10()).max(-90.0) }

pub fn run(s: Arc<Shared>) {
    let _ = initialize_mta();
    while !s.stopping() {
        // Nothing is listened to unless the person switched sound on.
        let wanted = s.settings().sound; // on its own line: the lock must not live as long as the capture
        if let (Some(pid), true) = (s.vr_pid(), wanted) {
            let r = capture(&s, pid);
            let mut st = s.st();
            st.sound_open = false;
            st.db = -90.0;
            st.music = false;
            if let Err(e) = r {
                let e = e.to_string();
                if st.sound_error != e { logln!("sound: {e}"); }
                st.sound_error = e;
            }
        }
        std::thread::sleep(std::time::Duration::from_millis(500));
    }
}

fn capture(s: &Shared, pid: u32) -> Result<(), WasapiError> {
    let f = WaveFormat::new(32, 32, SampleType::Float, RATE as usize, 2, None);
    let mut c = AudioClient::new_application_loopback_client(pid, true)?;
    c.initialize_client(&f, Direction::Capture, StreamMode::EventsShared { autoconvert: true, buffer_duration_hns: 200_000 }, None)?;
    let ev = c.set_get_eventhandle()?;
    let cap = c.get_audiocaptureclient()?;
    c.start_stream()?;
    logln!("sound capture open");
    { let mut st = s.st(); st.sound_open = true; st.sound_error.clear(); }
    let mut raw = vec![0u8; 48000 * 8];
    let mut music = Music::new();
    let (mut sum, mut cnt) = (0f64, 0usize);
    let mut stamped = None;
    let (mut youngest, mut told) = (i64::MAX, now());
    while !s.stopping() && s.vr_pid() == Some(pid) && s.settings().sound {
        let _ = ev.wait_for_event(20);
        while cap.get_next_packet_size()?.unwrap_or(0) > 0 {
            let (n, info) = cap.read_from_device(&mut raw)?;
            if n == 0 { break; }
            let x: Vec<[f32; 2]> = raw[..n as usize * 8].chunks_exact(8).map(|b| {
                let g = |i: usize| { let v = f32::from_le_bytes([b[i], b[i + 1], b[i + 2], b[i + 3]]); if v.is_finite() { v } else { 0.0 } };
                [g(0), g(4)]
            }).collect();
            // Time stamps come from the same counter as ours; if one makes no sense, use the time of arrival.
            let len = n as i64 * SECOND / RATE;
            let (ts, t) = (info.timestamp as i64, now());
            let good = ts > t - SECOND && ts < t + SECOND / 10;
            if stamped != Some(good) { stamped = Some(good); logln!("sound time stamps {} (age {:.1} ms)", if good { "in use" } else { "unusable, using arrival times" }, (t - ts) as f64 / 1e4); }
            // For the log: a slow change here would mean that the stamps leave the real time.
            youngest = youngest.min(t - ts);
            if t - told > 60 * SECOND { logln!("sound stamps are {:.1} ms old", youngest as f64 / 1e4); (youngest, told) = (i64::MAX, t); }
            s.sound().put(if good { ts } else { t - len }, &x);
            music.feed(&x);
            for v in &x { sum += (v[0] * v[0] + v[1] * v[1]) as f64 / 2.0; }
            cnt += x.len();
            if cnt >= 4800 {
                let d = db((sum / cnt as f64).sqrt() as f32);
                let mut st = s.st();
                st.db = if d > st.db { d } else { (st.db - 2.5).max(d) };
                if d > -70.0 { st.sound_at = t; }
                if st.music != music.warning() { logln!("music heard: {}", music.warning()); }
                st.music = music.warning();
                (sum, cnt) = (0.0, 0);
            }
        }
    }
    c.stop_stream()
}

#[cfg(test)]
mod tests {
    use super::*;
    fn at(k: i64) -> i64 { k * SECOND / RATE }

    /// A sound card running 100 ppm fast, one hour: the sound must stay within a few ms of the clock.
    #[test]
    fn drift_is_absorbed() {
        for ppm in [100.0, -100.0, 400.0] {
            let mut t = Timeline::default();
            let n = 480;
            let mut worst = 0f64;
            for p in 0..360_000i64 {
                let real = (p * n) as f64 * (1.0 + ppm / 1e6); // where the clock says this packet begins
                t.put((real * SECOND as f64 / RATE as f64) as i64 + SECOND, &[[0.1; 2]; 480]);
                if p > 100 { worst = worst.max((t.end() as f64 - RATE as f64 - real - n as f64).abs()); }
            }
            assert!(worst < 240.0, "{ppm} ppm: off by {worst} samples");
        }
    }
    #[test]
    fn holes_become_silence_and_time_stays_right() {
        let mut t = Timeline::default();
        t.put(at(48000), &[[1.0; 2]; 480]);
        t.put(at(48000 + 480 + 9600), &[[0.5; 2]; 480]); // 200 ms missing
        let r = t.read(48000, 480 + 9600 + 480);
        assert_eq!((r[0][0], r[479][0], r[480][0], r[480 + 9500][0], r[480 + 9600 + 200][0]), (1.0, 1.0, 0.0, 0.0, 0.5));
        assert_eq!(t.read(0, 10), vec![[0.0; 2]; 10]);
        t.put(at(48000 * 30), &[[0.7; 2]; 480]); // after a long pause it starts afresh
        assert_eq!(t.read(48000 * 30, 1)[0][0], 0.7);
        t.put(at(48000 * 30 - 4000), &[[0.9; 2]; 480]); // time going backwards does no harm
        t.put(at(48000 * 30 + 480), &[]);
    }
    #[test]
    fn memory_is_bounded() {
        let mut t = Timeline::default();
        for p in 0..3000 { t.put(at(p * 480), &[[0.0; 2]; 480]); }
        assert!(t.buf.len() <= 2 * RATE as usize);
    }
}
