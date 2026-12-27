//! Log file without secrets. Every line passes through `clean`, which removes the ticket key wherever it turns up.
use std::io::Write;
use std::path::PathBuf;
use std::sync::Mutex;

static SECRETS: Mutex<Vec<String>> = Mutex::new(Vec::new());
static FILE: Mutex<Option<PathBuf>> = Mutex::new(None);
const MAX: u64 = 1_000_000;

pub fn add_secret(s: &str) {
    if s.len() < 6 { return; }
    let mut v = SECRETS.lock().unwrap_or_else(|e| e.into_inner());
    if !v.iter().any(|x| x == s) { v.push(s.to_string()); }
}

pub fn clean(s: &str) -> String {
    let mut out = s.to_string();
    for k in SECRETS.lock().unwrap_or_else(|e| e.into_inner()).iter() {
        if out.contains(k.as_str()) { out = out.replace(k.as_str(), "[key]"); }
    }
    hide_key_shapes(&out)
}

/// Also hides anything that looks like a key (24 characters of A-Z2-9, or 64 of 0-9a-f), known to us or not.
fn hide_key_shapes(s: &str) -> String {
    let is = |c: char| c.is_ascii_alphanumeric();
    let upper = |r: &str| r.chars().all(|c| c.is_ascii_uppercase() || ('2'..='9').contains(&c));
    let hex = |r: &str| r.chars().all(|c| c.is_ascii_digit() || ('a'..='f').contains(&c));
    let mut out = String::with_capacity(s.len());
    let mut run = String::new();
    for c in s.chars().chain(std::iter::once('\0')) {
        if is(c) { run.push(c); continue; }
        if (run.len() >= 20 && upper(&run)) || (run.len() >= 32 && hex(&run)) { out.push_str("[key]"); } else { out.push_str(&run); }
        run.clear();
        if c != '\0' { out.push(c); }
    }
    out
}

pub fn open(path: PathBuf) {
    if let Some(d) = path.parent() { let _ = std::fs::create_dir_all(d); }
    *FILE.lock().unwrap_or_else(|e| e.into_inner()) = Some(path);
}

pub fn write(line: &str) {
    let line = clean(line);
    let g = FILE.lock().unwrap_or_else(|e| e.into_inner());
    let Some(p) = g.as_ref() else { return };
    if std::fs::metadata(p).map(|m| m.len() > MAX).unwrap_or(false) {
        let _ = std::fs::rename(p, p.with_extension("old.txt"));
    }
    let t = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0);
    if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(p) {
        let _ = writeln!(f, "{} {}", utc(t), line);
    }
}

pub fn utc(t: u64) -> String {
    let (d, s) = ((t / 86400) as i64, t % 86400);
    // civil date from days (Howard Hinnant)
    let z = d + 719468;
    let era = z.div_euclid(146097);
    let doe = z.rem_euclid(146097);
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + (m <= 2) as i64;
    format!("{y:04}-{m:02}-{day:02} {:02}:{:02}:{:02}Z", s / 3600, s / 60 % 60, s % 60)
}

/// Panics go to the log as well, cleaned like every other line.
pub fn catch_panics() {
    std::panic::set_hook(Box::new(|i| write(&format!("PANIC {i}"))));
}

#[macro_export]
macro_rules! logln { ($($a:tt)*) => { $crate::logx::write(&format!($($a)*)) } }

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn keys_never_survive() {
        add_secret("SECRETKEY22");
        assert!(!clean("rtsp://cam3:SECRETKEY22@x/").contains("SECRETKEY22"));
        assert_eq!(clean("ticket 3-ABCDEFGHJKLMNPQRSTUVWXYZ ok"), "ticket 3-[key] ok");
        assert_eq!(clean("H264 NVENC OPEN"), "H264 NVENC OPEN");
    }
    #[test]
    fn dates() { assert_eq!(utc(1798779600), "2027-01-01 05:00:00Z"); }
}
