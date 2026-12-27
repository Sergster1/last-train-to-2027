//! One clock for everything: QueryPerformanceCounter in 100 ns units, the same unit WASAPI stamps its packets with.
use std::sync::OnceLock;
use windows::Win32::System::Performance::{QueryPerformanceCounter, QueryPerformanceFrequency};

pub const SECOND: i64 = 10_000_000;

pub fn now() -> i64 {
    static FREQ: OnceLock<i64> = OnceLock::new();
    let f = *FREQ.get_or_init(|| {
        let mut f = 0;
        unsafe { let _ = QueryPerformanceFrequency(&mut f); }
        f.max(1)
    });
    let mut c = 0;
    unsafe { let _ = QueryPerformanceCounter(&mut c); }
    ((c as i128) * SECOND as i128 / f as i128) as i64
}

pub fn sleep_until(t: i64) {
    let d = t - now();
    if d > 0 {
        std::thread::sleep(std::time::Duration::from_nanos(d as u64 * 100));
    }
}
