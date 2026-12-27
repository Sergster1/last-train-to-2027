//! The 37 midnights and the state the screen is in at any instant. Pure functions of time.

use crate::consts as k;

#[derive(Clone, Debug)]
pub struct Stop {
    pub at: f64, // unix seconds
    pub name: String,
    pub also: Vec<String>,
    pub big: bool,
    pub scene: String,
    pub note: Option<String>,
}

impl Stop {
    /// How long the arrival stays on the board.
    pub fn hold(&self) -> f64 {
        if self.big { k::HOLD_BIG } else { k::HOLD_SMALL }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Phase {
    Ordinary,
    Between,
    Final60,
    Arrival,
    Sunrise,
}

#[derive(Clone, Copy, Debug)]
pub struct Moment {
    pub phase: Phase,
    /// Index of the next stop, or of the current one on arrival.
    pub focus: usize,
    /// Seconds until the focused midnight, negative after it.
    pub to_go: f64,
    pub big: bool,
}

impl Moment {
    pub fn arrived(&self) -> bool {
        matches!(self.phase, Phase::Arrival | Phase::Sunrise)
    }
}

/// "2026-12-31T10:00:00Z", seconds optional or fractional.
pub fn parse_utc(s: &str) -> Option<f64> {
    let s = s.trim().trim_end_matches('Z');
    let (d, t) = s.split_once(['T', ' '])?;
    let mut d = d.split('-').map(|v| v.parse::<i64>().ok());
    let (y, m, day) = (d.next()??, d.next()??, d.next()??);
    let mut t = t.split(':').map(|v| v.parse::<f64>().ok());
    let (h, min, sec) = (t.next()??, t.next()??, t.next().unwrap_or(Some(0.0))?);
    if !(1..=12).contains(&m) || !(1..=31).contains(&day) {
        return None;
    }
    // Days from civil (Howard Hinnant).
    let y = if m <= 2 { y - 1 } else { y };
    let era = y.div_euclid(400);
    let yoe = y.rem_euclid(400);
    let doy = (153 * ((m + 9) % 12) + 2) / 5 + day - 1;
    let days = era * 146_097 + yoe * 365 + yoe / 4 - yoe / 100 + doy - 719_468;
    Some(days as f64 * 86400.0 + h * 3600.0 + min * 60.0 + sec)
}

pub fn parse_stops(json: &str) -> Result<Vec<Stop>, String> {
    let v: serde_json::Value = serde_json::from_str(json).map_err(|e| e.to_string())?;
    let mut out = Vec::new();
    for s in v.as_array().ok_or("stops.json is not a list")? {
        let text = |key: &str| s[key].as_str().map(str::to_string);
        out.push(Stop {
            at: text("utc").and_then(|t| parse_utc(&t)).ok_or_else(|| format!("bad time in {s}"))?,
            name: text("name").ok_or("a stop has no name")?,
            also: s["also"].as_array().map(|a| a.iter().filter_map(|n| n.as_str().map(str::to_string)).collect()).unwrap_or_default(),
            big: s["big"].as_bool().unwrap_or(false),
            scene: text("scene").unwrap_or_else(|| "coast".into()),
            note: text("note"),
        });
    }
    if out.is_empty() || out.windows(2).any(|w| w[1].at <= w[0].at) {
        return Err("stops must be in order of time".into());
    }
    Ok(out)
}

/// The hour before the first midnight belongs to the trip already. One second less, so that the sign goes on with 59:59.
const DEPARTURE: f64 = 3599.0;

pub fn moment(stops: &[Stop], t: f64) -> Moment {
    let last = stops.len() - 1;
    let at = |phase, focus: usize| Moment { phase, focus, to_go: stops[focus].at - t, big: stops[focus].big };
    if t < stops[0].at - DEPARTURE || t >= stops[last].at + k::SUNRISE_END {
        return at(Phase::Ordinary, if t < stops[0].at { 0 } else { last });
    }
    // The first stop whose sign has not been released yet.
    match stops.iter().position(|s| t < s.at + s.hold()) {
        None => at(Phase::Sunrise, last),
        Some(i) if t >= stops[i].at => at(Phase::Arrival, i),
        Some(i) if t >= stops[i].at - k::PRE_ROLL => at(Phase::Final60, i),
        Some(i) => at(Phase::Between, i),
    }
}

/// Whether the sound of a live window belongs to this instant, and how many dB closer than usual it comes.
pub fn hearing(stops: &[Stop], t: f64) -> (bool, f32) {
    let near = |s: &&Stop| (s.big || !k::HEAR_BIG_ONLY) && t >= s.at - k::HEAR_LEAD && t < s.at + k::HEAR_TAIL;
    match stops.iter().find(near) {
        None => (false, 0.0),
        Some(s) => {
            let d = t - s.at;
            (true, k::COUNT_UP * k::smooth((d - k::COUNT.0) / 1.0) * (1.0 - k::smooth((d - k::COUNT.1) / 3.0)))
        }
    }
}

/// The last ten seconds before any midnight, and the time a change of layout takes before them.
pub fn hush(stops: &[Stop], t: f64) -> bool {
    stops.iter().any(|s| t > s.at - 13.0 && t < s.at + 1.0)
}

/// How near a midnight is, for deciding how much the server can carry.
pub fn when(stops: &[Stop], t: f64) -> crate::load::When {
    use crate::load::When;
    let near = |from: f64, to: f64| stops.iter().any(|s| t >= s.at + from && t < s.at + to);
    match () {
        _ if near(-60.0, 70.0) => When::Midnight,
        _ if near(-150.0, 0.0) => When::Soon,
        _ => When::Usual,
    }
}

/// One frame of changing the lead: slowly enough that the clocks do not visibly run wrong, and only in an ordinary stretch,
/// far from every countdown, bell and arrival. `t` is show time.
pub fn slew(lead: f64, want: f64, stops: &[Stop], t: f64) -> f64 {
    if stops.iter().any(|s| t > s.at - k::LEAD_CLEAR.0 && t < s.at + k::LEAD_CLEAR.1) {
        return lead;
    }
    let step = k::LEAD_SLEW / k::FPS;
    lead + (want - lead).clamp(-step, step)
}

#[cfg(test)]
pub mod tests {
    use super::*;

    pub fn stops() -> Vec<Stop> {
        parse_stops(&std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/../assets/stops.json")).unwrap()).unwrap()
    }

    #[test]
    fn times() {
        assert_eq!(parse_utc("1970-01-01T00:00:00Z"), Some(0.0));
        assert_eq!(parse_utc("2026-12-31T10:00:00Z"), Some(1_798_711_200.0));
        assert_eq!(parse_utc("2027-01-01T00:00:00Z"), Some(1_798_761_600.0));
        assert_eq!(parse_utc("2024-03-01T00:00:01.5Z"), Some(1_709_251_201.5));
        for bad in ["", "x", "2026-13-01T00:00:00Z", "2026-12-31", "2026-12-31Tab:00"] {
            assert_eq!(parse_utc(bad), None);
        }
    }

    #[test]
    fn every_stop_goes_through_its_states() {
        let s = stops();
        assert_eq!(s.len(), 37);
        assert_eq!(s.iter().filter(|s| s.big).count(), 10);
        for (i, stop) in s.iter().enumerate() {
            let hold = if stop.big { 72.0 } else { 40.0 };
            for (dt, phase, focus) in [
                (-60.5, Phase::Between, i),
                (-59.9, Phase::Final60, i),
                (-0.01, Phase::Final60, i),
                (0.0, Phase::Arrival, i),
                (hold - 0.01, Phase::Arrival, i),
                (hold, if i == 36 { Phase::Sunrise } else { Phase::Between }, (i + 1).min(36)),
            ] {
                let m = moment(&s, stop.at + dt);
                assert_eq!((m.phase, m.focus), (phase, focus), "{} {dt}", stop.name);
                assert!((m.to_go - (s[m.focus].at - stop.at - dt)).abs() < 1e-6);
            }
        }
    }

    #[test]
    fn quarter_and_half_hours_are_there() {
        let s = stops();
        for (name, h, m) in [
            ("Chatham Islands", 10, 15), ("Adelaide", 13, 30), ("Darwin", 14, 30), ("Eucla", 15, 15), ("Yangon", 17, 30), ("Kathmandu", 18, 15),
            ("Mumbai", 18, 30), ("Kabul", 19, 30), ("Tehran", 20, 30), ("St. John's", 27, 30), ("Marquesas", 33, 30),
        ] {
            let stop = s.iter().find(|s| s.name == name).unwrap();
            assert_eq!(stop.at, parse_utc("2026-12-31T00:00:00Z").unwrap() + h as f64 * 3600.0 + m as f64 * 60.0, "{name}");
        }
    }

    #[test]
    fn before_and_after_the_run() {
        let s = stops();
        for t in [0.0, s[0].at - 86400.0, s[36].at + 160.0, s[36].at + 1e7] {
            assert_eq!(moment(&s, t).phase, Phase::Ordinary);
        }
        assert_eq!(moment(&s, s[36].at + 159.9).phase, Phase::Sunrise);
    }

    #[test]
    fn a_camera_is_heard_around_big_midnights_only() {
        let all = stops();
        let ny = all.iter().find(|s| s.scene == "nyc").unwrap().at;
        let on = |t: f64| hearing(&all, t).0;
        assert!(!on(ny - 61.0) && !on(ny - 60.01) && on(ny - 60.0) && on(ny) && on(ny + 44.9) && !on(ny + 45.0) && !on(ny + 49.5));
        assert_eq!(all.iter().filter(|s| on(s.at)).count(), 10);
        assert!(all.iter().filter(|s| !s.big).all(|s| !on(s.at) && !on(s.at - 30.0)));
        // Closer when the crowd's own countdown and cheer arrive, not while our bell and its answer ring.
        let up = |d: f64| hearing(&all, ny + d).1;
        assert_eq!((up(-30.0), up(-2.0), up(0.0), up(4.0), up(7.0), up(15.0), up(20.0)), (0.0, 0.0, 0.0, 0.0, 3.0, 3.0, 0.0));
        // Two big midnights half an hour apart are two separate windows.
        let mut two: Vec<Stop> = stops().into_iter().filter(|s| s.big).take(2).collect();
        two[1].at = two[0].at + 1800.0;
        let on = |d: f64| hearing(&two, two[0].at + d).0;
        assert!(on(44.0) && !on(46.0) && !on(900.0) && !on(1739.0) && on(1741.0) && on(1844.0) && !on(1846.0));
    }

    #[test]
    fn a_new_lead_waits_for_an_ordinary_stretch() {
        let all = stops();
        let first = all[0].at;
        let (mut lead, mut real) = (2.0, first - 100.0 - 2.0);
        let mut last = real + lead;
        for _ in 0..30 * 330 {
            real += 1.0 / 30.0;
            let was = lead;
            lead = slew(lead, 7.0, &all, real + lead);
            let t = real + lead;
            assert!(t > last && t - last < 0.04, "show time runs on without a jump");
            if t > first - 94.0 && t < first + 94.0 {
                assert_eq!(lead, was);
            }
            last = t;
        }
        assert_eq!(lead, 7.0);
    }
}
