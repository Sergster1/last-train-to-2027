//! run ref.f32 pre_seconds mic.f32 out.f32 trace.csv [key=value ...]   raw f32 stereo 44.1k
//! run --bench ref.f32 mic.f32 pre_seconds
use radio_echo::*;
use std::time::Instant;
fn load(p: &str) -> Vec<f32> { std::fs::read(p).unwrap().chunks_exact(4).map(|b| f32::from_le_bytes(b.try_into().unwrap())).collect() }
fn main() {
    let a: Vec<String> = std::env::args().skip(1).collect();
    if a[0] == "--bench" {
        let (r, m, pre) = (load(&a[1]), load(&a[2]), (a[3].parse::<f64>().unwrap() * 44100.0) as usize * 2);
        let mut e = EchoCanceller::new(44100); for c in r[..pre].chunks(1024) { e.push_reference(c); }
        let (t, mut worst, mut out) = (Instant::now(), 0.0f64, 0.0); let b = 1024;
        for (i, c) in m.chunks_exact(b).enumerate() { let s = Instant::now(); e.push_reference(&r[pre + i * b..pre + (i + 1) * b]); let mut x: Vec<f32> = c.to_vec(); e.process(&mut x); out += x[0]; worst = worst.max(s.elapsed().as_secs_f64()); }
        let s = t.elapsed().as_secs_f64(); let len = m.len() as f64 / 88200.0;
        println!("{:.1} s of sound in {:.3} s = {:.2} % of one core, worst 11.6 ms block {:.2} ms ({out:.1})", len, s, 100.0 * s / len, worst * 1e3); return;
    }
    let mut c = Config::default();
    for o in &a[5..] { let (k, v) = o.split_once('=').unwrap(); let f: f32 = v.parse().unwrap(); match k {
        "fallback" => c.fallback = f > 0.0, "suppress" => c.suppress = f > 0.0, "suppress_db" => c.suppress_db = f, _ => panic!("{k}") } }
    let (r, m, pre) = (load(&a[0]), load(&a[2]), (a[1].parse::<f64>().unwrap() * 44100.0) as usize * 2);
    let mut e = EchoCanceller::with_config(44100, c); for c in r[..pre].chunks(1024) { e.push_reference(c); }
    let (mut o, mut tr) = (Vec::with_capacity(m.len() * 4), String::from("t,phase,delay,conf,red,ppm,gain,echo_db\n")); let b = 882;
    for (i, c) in m.chunks(b).enumerate() {
        e.push_reference(&r[pre + i * b..pre + i * b + c.len()]); let mut x = c.to_vec(); e.process(&mut x); for v in x { o.extend_from_slice(&v.to_le_bytes()); }
        if i % 5 == 4 { let s = e.state(); tr += &format!("{:.2},{:?},{:.2},{:.3},{:.1},{:.0},{:.1},{:.1}\n", (i + 1) as f64 * 0.01, s.phase, s.delay_ms, s.confidence, s.reduction_db, s.drift_ppm, s.gain_db, s.echo_db); }
    }
    std::fs::write(&a[3], o).unwrap(); std::fs::write(&a[4], tr).unwrap();
}
