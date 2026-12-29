//! Picture thread: 30 times a second takes the sender's (or window's) picture, converts it and keeps the last few with their times.
use crate::clock::{SECOND, now, sleep_until};
use crate::gpu::Gpu;
use crate::shared::{Frame, Shared, Source};
use crate::{logln, procs, spout, wgc};
use std::sync::Arc;

pub const KEEP: usize = 12;

enum Input { None, Spout(spout::Receiver), Window(wgc::WindowCapture) }

pub fn run(s: Arc<Shared>) {
    let _ = wasapi::initialize_mta(); // Windows Graphics Capture wants COM on this thread
    let mut gpu: Option<Gpu> = None;
    let mut input = Input::None;
    let (mut next, mut look_again) = (now(), 0i64);
    let mut last_sum = 0u64;
    let mut changes = std::collections::VecDeque::new();
    let mut spare: Vec<u8> = Vec::new();
    while !s.stopping() {
        next += SECOND / 30;
        if now() - next > SECOND / 2 { next = now(); }
        sleep_until(next);
        if now() >= look_again {
            look_again = now() + SECOND / 2;
            choose(&s, &mut input, &mut gpu);
        }
        let t = now();
        if let Some(g) = gpu.as_mut() {
            let got = match &mut input {
                Input::None => Ok((false, None)),
                Input::Spout(r) => r.grab(g).map(|b| (b, None)),
                Input::Window(w) => w.grab(g).map(|b| (b, w.crop())),
            };
            match got {
                Ok((true, crop)) => g.convert(t, crop),
                Ok(_) => {}
                Err(e) => { fail(&s, &mut input, &e); g.forget(); }
            }
            loop {
                match g.fetch(&mut spare) {
                    Ok(Some(ft)) => {
                        // The camera is closed: VRChat still shares its picture, we do not take it.
                        if s.st().shut && matches!(input, Input::Spout(_)) { continue; }
                        let sum = spare.iter().step_by(1009).fold(0u64, |a, &b| a.wrapping_mul(31).wrapping_add(b as u64));
                        if sum != last_sum { changes.push_back(ft); }
                        while changes.front().is_some_and(|&c| c < ft - SECOND) { changes.pop_front(); }
                        {
                            let mut st = s.st();
                            st.pic_at = ft;
                            if sum != last_sum { st.pic_changed = ft; }
                            st.pic_fps = changes.len() as f32;
                        }
                        last_sum = sum;
                        let mut q = s.frames();
                        q.push_back(Arc::new(Frame { t: ft, nv12: std::mem::take(&mut spare) }));
                        // Reuse the memory of the frame that drops out.
                        if q.len() > KEEP { if let Some(Ok(f)) = q.pop_front().map(Arc::try_unwrap) { spare = f.nv12; } }
                    }
                    Ok(None) => break,
                    Err(e) => {
                        logln!("graphics device lost: {}", e.message());
                        input = Input::None;
                        gpu = None;
                        break;
                    }
                }
            }
        }
    }
}

fn fail(s: &Shared, input: &mut Input, e: &str) {
    *input = Input::None;
    let mut st = s.st();
    if st.pic_error != e { logln!("picture: {e}"); }
    st.pic_error = e.into();
    st.source = Source::None;
}

fn choose(s: &Shared, input: &mut Input, gpu: &mut Option<Gpu>) {
    let w = s.wish().clone();
    let all = spout::list();
    let vr = s.vr_pid();
    if s.st().senders != all { logln!("programs that share a picture: {}", if all.is_empty() { "none".into() } else { all.join(", ") }); }
    s.st().senders = all.clone();

    // Is what we have still good?
    let want = if w.window { None } else { spout::choose(&all, s.args.sender.as_deref(), w.picked.as_deref()) };
    let keep = vr.is_some() && match input {
        Input::None => false,
        Input::Spout(r) => !w.window && want.as_deref() == Some(&r.name) && r.current(),
        Input::Window(c) => w.window && !c.gone(),
    };
    if keep { return; }
    if !matches!(input, Input::None) { logln!("picture source ended or changed"); }
    *input = Input::None;

    let r: Result<Source, String> = if vr.is_none() {
        Err("VRChat is not running".into())
    } else if w.window {
        (|| {
            let win = procs::main_window(vr.unwrap()).ok_or("VRChat's window was not found")?;
            if gpu.is_none() { *gpu = Some(Gpu::new(None).map_err(|e| e.message())?); }
            *input = Input::Window(wgc::WindowCapture::open(win, gpu.as_ref().unwrap()).map_err(|e| e.message())?);
            Ok(Source::Window)
        })()
    } else if let Some(n) = &want {
        spout::Receiver::open(n, gpu).map(|r| {
            s.st().pic_size = r.size();
            *input = Input::Spout(r);
            Source::Spout(n.clone())
        })
    } else { Err(String::new()) };
    let mut st = s.st();
    match r {
        Ok(src) => { logln!("picture source: {src:?} {:?}", st.pic_size); st.source = src; st.pic_error.clear(); }
        Err(e) => { if st.pic_error != e && !e.is_empty() { logln!("picture: {e}"); } st.source = Source::None; st.pic_error = e; }
    }
}
