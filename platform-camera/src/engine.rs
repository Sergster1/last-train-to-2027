//! Starts the threads; keeps an eye on VRChat; sends pictures and sound, both cut from the same clock.
use crate::clock::{SECOND, now, sleep_until};
use crate::encode::{self, Encoder, Target};
use crate::shared::{Frame, Sending, Server, Shared};
use crate::{RATE, ai, eye, gpu, logln, logx, net, oscio, passengers, picture, procs, sound, tray};
use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::thread::{Builder, JoinHandle};
use std::time::Duration;
use windows::Win32::System::Threading::{GetCurrentThread, SetThreadPriority, THREAD_PRIORITY_HIGHEST};

/// Pictures and sound leave this long after they happened, so both have surely arrived by then.
const DELAY: i64 = SECOND * 15 / 100;
/// A picture this old is replaced by the "back in a moment" card.
const STALE: i64 = 3 * SECOND;

pub fn start(s: &Arc<Shared>) -> Vec<JoinHandle<()>> {
    let go = |name: &str, f: fn(Arc<Shared>)| {
        let s = s.clone();
        Builder::new().name(name.into()).spawn(move || {
            // A thread that dies of a bug is started again; the panic is in the log.
            while !s.stopping() {
                if std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| f(s.clone()))).is_ok() { break; }
                std::thread::sleep(Duration::from_secs(1));
            }
        }).expect("thread")
    };
    vec![go("watch", watch), go("picture", picture::run), go("sound", sound::run), go("send", send), go("net", net::run), go("count", passengers::run), go("upload", net::uploads), go("osc", oscio::run), go("ai", ai::run), go("app", crate::link::run), go("eye", eye::run), go("tray", tray::run)]
}

fn watch(s: Arc<Shared>) {
    while !s.stopping() {
        let old = s.vr.load(Ordering::Relaxed);
        if old == 0 || !procs::alive(old) {
            let new = procs::find(&s.args.vrchat_exe).unwrap_or(0);
            if new != old {
                logln!("VRChat {}", if new == 0 { "is closed" } else { "is running" });
                s.vr.store(new, Ordering::Relaxed);
                // A new start may be a different, private place. The person decides again.
                if old != 0 { s.halt("VRChat closed, so I stopped sending. When you are back in your instance, press the button again."); }
            }
        }
        std::thread::sleep(Duration::from_millis(500));
    }
}

fn slate() -> Arc<Frame> {
    let img = image::load_from_memory(include_bytes!("../assets/slate.png")).expect("slate").to_rgb8();
    Arc::new(Frame { t: 0, nv12: gpu::nv12_from_rgb(img.as_raw()) })
}

fn pcm(x: &[[f32; 2]]) -> Vec<u8> {
    x.iter().flatten().flat_map(|v| ((v.clamp(-1.0, 1.0) * 32767.0) as i16).to_le_bytes()).collect()
}

fn send(s: Arc<Shared>) {
    unsafe { let _ = SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_HIGHEST); }
    let ffmpeg = s.args.ffmpeg_path();
    let slate = slate();
    let mut enc: Option<&'static str> = None;
    let mut wait = 1;
    while !s.stopping() {
        if enc.is_none() && (s.st().encoder_error.is_empty() || s.wants()) {
            match encode::probe(&ffmpeg, s.args.test.encoder.as_deref()) {
                Ok(e) => { enc = Some(e); let mut st = s.st(); st.encoder = e.into(); st.encoder_error.clear(); }
                Err(e) => { logln!("{e}"); s.st().encoder_error = e.clone(); s.halt(&e); }
            }
        }
        if !s.sends() {
            s.st().sending = Sending::Off;
            wait = 1;
            std::thread::sleep(Duration::from_millis(50));
            continue;
        }
        let Some(e) = enc else { continue };
        s.st().sending = Sending::Starting;
        let t0 = now();
        let end = once(&s, &ffmpeg, e, &slate);
        { let mut st = s.st(); st.sent_fps = 0.0; st.kbps = 0; }
        let Err(why) = end else { continue };
        if now() - t0 > 30 * SECOND { wait = 1; }
        let why = if why == "REFUSED" { wait = wait.max(5); "the server does not accept this camera for video".to_string() } else { logx::clean(&why) };
        logln!("sending stopped: {why}; again in {wait} s");
        let at = now() + wait * SECOND;
        s.st().sending = Sending::Retry { at, why };
        while now() < at && s.sends() && !s.stopping() { std::thread::sleep(Duration::from_millis(50)); }
        wait = (wait * 2).min(15);
    }
}

/// One connection, until the person stops (Ok) or something breaks (Err).
fn once(s: &Shared, ffmpeg: &std::path::Path, enc: &str, slate: &Arc<Frame>) -> Result<(), String> {
    let Some(h) = s.st().hello.clone() else { return Err("the server has not answered yet".into()) };
    let Some(t) = s.settings().me.ticket() else { return Err("the director has not accepted you yet".into()) };
    logln!("sending starts with {enc}");
    let mut e = Encoder::start(ffmpeg, enc, &Target { rtsp: &h.rtsp, user: &h.user, key: &t.key, kbps: h.kbps, direct: s.args.direct_rtsp })?;
    let offset = s.settings().sound_offset_ms as i64 * RATE / 1000;
    let base = now();
    let (mut n, mut up_at) = (0i64, None);
    let (mut last, mut frozen): (Option<Arc<Frame>>, Option<Arc<Frame>>) = (None, None);
    let (mut late, mut mark) = (0u32, (now(), 0i64));
    while s.sends() && !s.stopping() {
        // Frame n shows the moment `media`, and the 1600 samples with it are of the same moment.
        let media = base + n * SECOND / crate::FPS;
        sleep_until(media + DELAY);
        let behind = now() - media - DELAY;
        if behind > SECOND { return Err("this PC was busy or asleep".into()); }
        if behind > SECOND / 30 { late += 1; }
        let (card, hold) = { let st = s.st(); (st.holding(), st.hold) };
        if hold == 0 { frozen = None; }
        let f = s.frames().iter().rev().find(|f| f.t <= media).cloned().filter(|f| media - f.t < STALE).filter(|_| !card);
        // Not known yet whether we were still in the same instance then: the last picture stays, with silence.
        let known = s.may_leave(media);
        // A new shot is still being checked: the last picture stays, for three seconds at most.
        let f = if !known { last.clone().filter(|f| !card && media - f.t < STALE) } else if hold != 0 && hold <= media {
            if frozen.is_none() { frozen = last.clone(); }
            frozen.clone().filter(|_| !card && media - hold < STALE)
        } else { last = f.clone(); f };
        let f = f.unwrap_or_else(|| slate.clone());
        let first = (base as i128 * RATE as i128 / SECOND as i128) as i64 + n * RATE / crate::FPS - offset;
        let n0 = (RATE / crate::FPS) as usize;
        let snd = if known && s.settings().sound { s.sound().read(first, n0) } else { vec![[0.0; 2]; n0] };
        e.push(f, pcm(&snd))?;
        n += 1;
        if n % crate::FPS == 0 {
            e.check()?;
            let t = now();
            let mut st = s.st();
            st.sent_fps = (n - mark.1) as f32 / ((t - mark.0) as f32 / SECOND as f32);
            st.kbps = e.kbps();
            mark = (t, n);
        }
        if up_at.is_none() {
            if e.up() { up_at = Some(n); s.st().sending = Sending::On; logln!("the server takes our picture after {:.1} s; {} left out", (now() - base) as f32 / SECOND as f32, e.left_out()); }
            else if n > 25 * crate::FPS { return Err("the server did not take the picture in time".into()); }
        }
        if n % (300 * crate::FPS) == 0 { logln!("sent {n} frames, {late} late"); }
    }
    logln!("stopped after {n} frames, {late} late");
    Ok(())
}

/// Everything needed for the big button to make sense.
pub fn ready(s: &Shared) -> bool { s.st().server == Server::Ok && s.vr_pid().is_some() }
