//! A stand-in for VRChat, for tests only: a window, a Spout sender under a fake name, a very quiet tone, and an OSC peer.
//! A white flash and a short tone happen together every 2 s, so the finished video shows how well picture and sound agree.
use platform_camera::clock::{SECOND, now, sleep_until};
use platform_camera::osc::{Val, decode, encode};
use std::io::Write;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Direct3D11::*;
use windows::Win32::Graphics::Dxgi::Common::*;
use windows::Win32::Graphics::Dxgi::{IDXGIKeyedMutex, IDXGIResource};
use windows::Win32::System::Memory::*;
use windows::Win32::System::Threading::*;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::{HSTRING, Interface, w};

/// We are in a private instance (--rooms): from the moment VRChat's log says so, the picture is red and the tone is 3 kHz without a pause.
static PRIVATE: AtomicBool = AtomicBool::new(false);
/// The camera is low or looks down: the picture is blue, somebody's feet. Only with --low, where the person's own camera hangs like that.
static FEET: AtomicBool = AtomicBool::new(false);
static LOCK: AtomicBool = AtomicBool::new(false);
static SMOOTH: AtomicBool = AtomicBool::new(true);

/// --rooms "0:~hidden(usr_1),9.5:~private(usr_1)" --room-log FILE: joins these instances at these seconds, as VRChat's log would tell it.
fn rooms(list: &str, file: &str, t0: i64) {
    let mut f = std::fs::File::options().create(true).append(true).open(file).unwrap();
    for (n, (at, tags)) in list.split(',').filter_map(|x| x.split_once(':')).enumerate() {
        sleep_until(t0 + (at.parse::<f64>().unwrap() * SECOND as f64) as i64);
        PRIVATE.store(false, Ordering::SeqCst);
        f.write_all(format!("2026.12.31 20:00:00 Debug      -  [Behaviour] Joining wrld_11111111-2222-3333-4444-555555555555:{n}{tags}~region(us)\r\n\r\n").as_bytes()).unwrap();
        PRIVATE.store(tags.contains("~private"), Ordering::SeqCst);
    }
}

struct Opt { mixed: bool, sender: String, osc_in: u16, osc_out: u16, keyed: bool, w: u32, h: u32, fmt: u32, vanish: f64, back: f64, resize_at: f64, grab_at: f64, exit_at: f64, image: Option<String>, log: Option<String>, amp: f32, mute: bool, /** A person without VRC+: every /dolly/ message is ignored, /usercamera/Pose is obeyed. And: not even that. */ no_plus: bool, no_pose: bool, /** From here to there the player walks and says so, as an avatar does: 22-28. */ walks: Vec<Vec<f64>>, /** The zoom does not obey either. */ no_zoom: bool, /** The status page knows no place, as the real one does before the camera has moved. */ zeros: bool, /** A closed camera opens by /usercamera/Mode. The real one is said not to. */ opens: bool, /** The player takes the camera out so many seconds after the program first asked for it: a photo camera, without Spout. */ takes: f64, /** The player closes it: its picture is still shared, and nothing it is told counts. */ close: f64, /** The player takes the camera in the hand. */ hand: f64, query: bool, no_osc: bool, sound: Option<String>, still: bool, flood: bool, closed: bool, deaf: u32, wall: Vec<f64>, /** From here on the player walks 4 m and turns by 50 degrees within 3 s. */ walk: f64, /** The player is suddenly 60 m away. */ far: f64,
    /** The person's camera hangs low and looks down. */ low: bool, /** The player dances all the time: within about 1 m and 40 degrees, times this. */ dance: f64, /** From here on the player walks 25 m within 10 s. */ away: f64,
    /** VRChat does not say where the camera is again after a path. */ quiet: bool, /** After a path the camera stays where it is instead of going back to where it was hung. Both were seen in the real game. */ stays: bool,
    /** So long the dolly holds the last point of the last path before it says that it is over (measured: 2 to 3 s). */ tail: f64, /** A message of more bytes is ignored without a word, and Play plays the old reel again, or nothing (measured: 3 501 worked, 4 558 did not). */ most: usize,
    /// So long an import takes to load. Played sooner, only a part is there (measured).
    load: f64, /** The import with this number never arrives. */ lose: usize,
    /** From second 15 on the world is full, and an import takes so long. */ load_later: f64,
    /** What is there of an import that was played too soon is played (measured at first). Else VRChat takes the play back 50 ms later (measured in a full world). */ part: bool,
    /** Every path takes so many times its Duration (measured: 1.01 to 1.03). */ late: f64, /** The camera that was closed is taken out again, somewhere else. */ reopen: f64, /** As VRChat's limit might work: true: a point longer than 60 s counts as 60 s. Else it is an error here. */ clamp: bool, /** From second 20 on somebody stops every path 5 s after it began. */ stopper: bool, /** The camera is locked from the start (as on a desktop). */ locked: bool, /** VRChat itself locks it when a path plays. */ locks: bool, /** The player turns by 90 degrees with the stick, and the path that runs is carried along (measured in VR). */ turn: f64 }

fn main() {
    let a: Vec<String> = std::env::args().collect();
    let get = |k: &str| a.iter().position(|x| x == k).and_then(|i| a.get(i + 1)).cloned();
    let num = |k: &str, d: f64| get(k).and_then(|v| v.parse().ok()).unwrap_or(d);
    let has = |k: &str| a.iter().any(|x| x == k);
    let o = Arc::new(Opt { mixed: has("--mixed"),
        sender: get("--sender").unwrap_or("FAKE-PlatformCamera-Test".into()), osc_in: num("--osc-in", 19000.0) as u16, osc_out: num("--osc-out", 19001.0) as u16, keyed: has("--keyed"),
        w: num("--w", 1920.0) as u32, h: num("--h", 1080.0) as u32, fmt: num("--fmt", 87.0) as u32, vanish: num("--vanish-at", 1e9), back: num("--back-at", 1e9), resize_at: num("--resize-at", 1e9),
        grab_at: num("--grab-at", 1e9), exit_at: num("--exit-at", 1e9), image: get("--image"), log: get("--log"), amp: num("--amp", 0.002) as f32, mute: has("--mute"), no_plus: has("--no-plus"), no_pose: has("--no-pose"), no_zoom: has("--no-zoom"), walks: get("--walks").map(|v| v.split(',').map(|w| w.split('-').filter_map(|x| x.parse().ok()).collect()).collect()).unwrap_or_default(), zeros: has("--zeros"), opens: has("--opens"), takes: num("--take-out-after", 1e9), close: num("--close-at", 1e9), reopen: num("--open-again", 1e9), hand: num("--hand-at", 1e9), query: has("--query"), no_osc: has("--no-osc"), sound: get("--sound"), still: has("--still"),
        flood: has("--flood"), closed: has("--camera-closed"), deaf: num("--deaf", 0.0) as u32, walk: num("--walk-at", 1e9), far: num("--far-at", 1e9),
        low: has("--low"), dance: num("--dance", 0.0), away: num("--away-at", 1e9), quiet: has("--quiet"), stays: has("--stays"), tail: num("--tail", 2.0), most: num("--most", 4096.0) as usize, load: num("--load", 0.2), lose: num("--lose", 0.0) as usize, load_later: num("--load-later", 0.0), part: has("--part"), late: num("--late", 1.01), stopper: has("--stopper"), clamp: has("--clamp"), locked: has("--locked"), locks: has("--locks"), turn: num("--turn-at", 1e9),
        wall: get("--wall").map(|v| v.split('-').filter_map(|x| x.parse().ok()).collect()).unwrap_or_default(),
    });
    assert!(![9000, 9001].contains(&o.osc_in) && ![9000, 9001].contains(&o.osc_out) && o.sender.starts_with("FAKE"));
    let t0 = now();
    if let (Some(l), Some(f)) = (get("--rooms"), get("--room-log")) { std::thread::spawn(move || rooms(&l, &f, t0)); }
    // With --camera-closed the sender appears only when the camera is out, in Mode 2 and with Streaming on.
    let open = Arc::new(AtomicBool::new(!o.closed));
    if !o.no_osc { let (q, m) = (o.clone(), open.clone()); std::thread::spawn(move || osc(&q, t0, &m)); }
    { let q = o.clone(); std::thread::spawn(move || if let Err(e) = tone(&q) { eprintln!("tone: {e}"); }); }
    if !has("--no-window") { std::thread::spawn(window); }
    let secs = || (now() - t0) as f64 / SECOND as f64;
    let mut size = (o.w, o.h);
    while secs() < o.exit_at {
        if !open.load(Ordering::Relaxed) || (secs() >= o.vanish && secs() < o.back) { std::thread::sleep(std::time::Duration::from_millis(50)); continue; }
        let mut until = o.exit_at;
        for x in [o.vanish, o.resize_at] { if secs() < x { until = until.min(x); } }
        if secs() >= o.resize_at { size = (1000, 1000); }
        unsafe { spout(&o, t0, size, &|| secs() < until).expect("spout"); }
    }
}

unsafe fn map(name: &str, len: u32) -> (HANDLE, *mut u8) {
    unsafe {
        let m = CreateFileMappingW(INVALID_HANDLE_VALUE, None, PAGE_READWRITE, 0, len, &HSTRING::from(name)).unwrap();
        let v = MapViewOfFile(m, FILE_MAP_ALL_ACCESS, 0, 0, 0);
        (m, v.Value as *mut u8)
    }
}

unsafe fn spout(o: &Opt, t0: i64, (w, h): (u32, u32), go: &dyn Fn() -> bool) -> windows::core::Result<()> {
    unsafe {
        let g = platform_camera::gpu::Gpu::new(None)?;
        let base: Vec<u8> = match &o.image {
            Some(p) => image::open(p).expect("image").resize_exact(w, h, image::imageops::FilterType::Triangle).to_rgb8().pixels().flat_map(|p| [p[2], p[1], p[0], 255]).collect(),
            None => (0..w * h).flat_map(|i| { let (x, y) = (i % w, i / w); [(60 + x * 120 / w) as u8, (40 + y * 80 / h) as u8, if (x / 80 + y / 80) % 2 == 0 { 60 } else { 90 }, 255] }).collect(),
        };
        let base: Vec<u8> = if o.fmt == 28 { base.chunks_exact(4).flat_map(|p| [p[2], p[1], p[0], p[3]]).collect() } else { base };
        let mut d = D3D11_TEXTURE2D_DESC { Width: w, Height: h, MipLevels: 1, ArraySize: 1, Format: DXGI_FORMAT(if o.fmt == 28 { 28 } else { 87 }), SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 }, BindFlags: (D3D11_BIND_SHADER_RESOURCE.0 | D3D11_BIND_RENDER_TARGET.0) as u32, ..Default::default() };
        let normal = platform_camera::gpu::texture(&g.dev, &d)?;
        let flash = platform_camera::gpu::texture(&g.dev, &d)?;
        g.ctx.UpdateSubresource(&normal, 0, None, base.as_ptr() as *const _, w * 4, 0);
        g.ctx.UpdateSubresource(&flash, 0, None, vec![255u8; (w * h * 4) as usize].as_ptr() as *const _, w * 4, 0);
        // Bricks: full of edges, and still a wall.
        let wall: Vec<u8> = (0..w * h).flat_map(|i| { let (x, y) = (i % w, i / w); let x = x + y / 60 % 2 * 60; let v = if y % 60 < 5 || x % 120 < 5 { 40 } else { 58 + ((x / 120 * 7 + y / 60 * 13) % 9) as u8 }; [v - 12, v - 6, v + 12, 255] }).collect();
        let red = platform_camera::gpu::texture(&g.dev, &d)?;
        g.ctx.UpdateSubresource(&red, 0, None, base.chunks_exact(4).flat_map(|p| [p[0] / 3, p[1] / 3, 255, 255]).collect::<Vec<u8>>().as_ptr() as *const _, w * 4, 0);
        let blue = platform_camera::gpu::texture(&g.dev, &d)?;
        g.ctx.UpdateSubresource(&blue, 0, None, base.chunks_exact(4).flat_map(|p| [255, p[1] / 3, p[2] / 3, 255]).collect::<Vec<u8>>().as_ptr() as *const _, w * 4, 0);
        let plain = platform_camera::gpu::texture(&g.dev, &d)?;
        g.ctx.UpdateSubresource(&plain, 0, None, wall.as_ptr() as *const _, w * 4, 0);
        d.MiscFlags = if o.keyed { D3D11_RESOURCE_MISC_SHARED_KEYEDMUTEX.0 } else { D3D11_RESOURCE_MISC_SHARED.0 } as u32;
        let shared = platform_camera::gpu::texture(&g.dev, &d)?;
        let handle = shared.cast::<IDXGIResource>()?.GetSharedHandle()?;
        let km: Option<IDXGIKeyedMutex> = if o.keyed { shared.cast().ok() } else { None };
        let mx = CreateMutexW(None, false, &HSTRING::from(format!("{}_SpoutAccessMutex", o.sender)))?;

        // Our entry in the name table goes into a free slot; other entries are not touched. After being killed our old entry is
        // still there as long as any other program has the table open, so it is used again: the table has only 64 places.
        let (names_h, names) = map("SpoutSenderNames", 256 * 64);
        let table = std::slice::from_raw_parts_mut(names, 256 * 64);
        let ours = |i: &usize| table[i * 256..].starts_with(o.sender.as_bytes()) && table[i * 256 + o.sender.len()] == 0;
        let slot = (0..64).find(ours).or_else(|| (0..64).find(|i| table[i * 256] == 0)).unwrap() * 256;
        table[slot..slot + 256].fill(0);
        table[slot..slot + o.sender.len()].copy_from_slice(o.sender.as_bytes());
        let (info_h, info) = map(&o.sender, 280);
        let fields = [handle.0 as usize as u32, w, h, d.Format.0 as u32, 0];
        std::ptr::copy_nonoverlapping(fields.as_ptr() as *const u8, info, 20);

        let mut next = now();
        let mut n = 0u32;
        while go() {
            next += SECOND / 60;
            sleep_until(next);
            let t = now();
            let lit = !o.still && t % (2 * SECOND) < SECOND / 10;
            let locked = match &km { Some(k) => k.AcquireSync(0, 100).is_ok(), None => WaitForSingleObject(mx, 100) == WAIT_OBJECT_0 };
            if locked {
                let walled = o.wall.len() == 2 && (t - t0) as f64 / SECOND as f64 > o.wall[0] && ((t - t0) as f64 / SECOND as f64) < o.wall[1];
                let pan = if o.still { (t / (2 * SECOND) % 2 * 4) as u32 } else { ((n as i32 % 320 - 160).abs() / 2) as u32 };
                let (private, feet) = (PRIVATE.load(Ordering::SeqCst), FEET.load(Ordering::SeqCst));
                if private || feet || !walled && !lit { g.ctx.CopySubresourceRegion(&shared, 0, 0, 0, 0, if private { &red } else if feet { &blue } else { &normal }, 0, Some(&D3D11_BOX { left: pan, top: 0, front: 0, right: w, bottom: h, back: 1 })); }
                else { g.ctx.CopyResource(&shared, if walled { &plain } else { &flash }); }
                let x = if o.still { 0 } else { n * 6 % (w - 60) };
                if o.still { g.ctx.Flush(); match &km { Some(k) => { let _ = k.ReleaseSync(0); } None => { let _ = ReleaseMutex(mx); } } n += 1; continue; }
                let c = vec![if lit { 0u8 } else { 200 }; 60 * 24 * 4];
                g.ctx.UpdateSubresource(&shared, 0, Some(&D3D11_BOX { left: x, top: h - 30, front: 0, right: x + 60, bottom: h - 6, back: 1 }), c.as_ptr() as *const _, 240, 0);
                g.ctx.Flush();
                match &km { Some(k) => { let _ = k.ReleaseSync(0); } None => { let _ = ReleaseMutex(mx); } }
            }
            n += 1;
        }
        table[slot..slot + 256].fill(0);
        for (v, m) in [(names, names_h), (info, info_h)] { let _ = UnmapViewOfFile(MEMORY_MAPPED_VIEW_ADDRESS { Value: v as *mut _ }); let _ = CloseHandle(m); }
        let _ = CloseHandle(mx);
        Ok(())
    }
}

fn window() {
    unsafe {
        unsafe extern "system" fn p(h: HWND, m: u32, w: WPARAM, l: LPARAM) -> LRESULT { unsafe { if m == WM_TIMER { let _ = windows::Win32::Graphics::Gdi::InvalidateRect(Some(h), None, true); } DefWindowProcW(h, m, w, l) } }
        use windows::Win32::Graphics::Gdi::*;
        let c = WNDCLASSW { lpfnWndProc: Some(p), lpszClassName: w!("FakeVRChat"), hbrBackground: CreateSolidBrush(COLORREF(0x0040A0F0)), ..Default::default() };
        RegisterClassW(&c);
        // Shown behind everything, without taking the focus from anybody.
        let h = CreateWindowExW(WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW, w!("FakeVRChat"), w!("Fake VRChat (test)"), WS_OVERLAPPEDWINDOW, 40, 40, 816, 489, None, None, None, None).unwrap();
        let _ = SetWindowPos(h, Some(HWND_BOTTOM), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_SHOWWINDOW);
        SetTimer(Some(h), 1, 30, None); // the real game draws all the time
        let mut m = MSG::default();
        while GetMessageW(&mut m, None, 0, 0).as_bool() { DispatchMessageW(&m); }
    }
}

fn tone(o: &Opt) -> Result<(), wasapi::WasapiError> {
    use wasapi::*;
    let _ = initialize_mta();
    // FAKE_DEVICE: a part of the name of a sound output that nobody hears, such as "Steam Streaming Speakers". A recording of the program gets the tone all the same.
    // A wrong name means no sound at all, never the loudspeakers.
    let all = DeviceEnumerator::new()?;
    let dev = match std::env::var("FAKE_DEVICE") {
        Err(_) => all.get_default_device(Direction::Render)?,
        Ok(part) => {
            let c = all.get_device_collection(Direction::Render)?;
            let Some(d) = (0..c.get_nbr_devices()?).filter_map(|i| c.get_device_at_index(i).ok()).find(|d| d.get_friendlyname().is_ok_and(|n| n.contains(&part))) else { eprintln!("no sound output {part}"); return Ok(()) };
            d
        }
    };
    let mut c = dev.get_iaudioclient()?;
    let f = WaveFormat::new(32, 32, SampleType::Float, 48000, 2, None);
    c.initialize_client(&f, Direction::Render, StreamMode::EventsShared { autoconvert: true, buffer_duration_hns: 400_000 }, None)?;
    // Windows remembers this per program, so it is always set.
    unsafe { use windows::Win32::Media::Audio::ISimpleAudioVolume; if let Ok(v) = c.as_iaudioclient().GetService::<ISimpleAudioVolume>() { let _ = v.SetMute(o.mute, std::ptr::null()); } }
    let ev = c.set_get_eventhandle()?;
    let r = c.get_audiorenderclient()?;
    let clock = c.get_audioclock()?;
    let freq = clock.get_frequency()? as f64;
    let size = c.get_buffer_size()? as usize;
    let file: Vec<f32> = o.sound.as_ref().map(|p| std::fs::read(p).unwrap().chunks_exact(4).map(|b| f32::from_le_bytes([b[0], b[1], b[2], b[3]])).collect()).unwrap_or_default();
    let mut written = 0u64;
    let mut started = false;
    let mut t0 = now();
    loop {
        let n = c.get_available_space_in_frames()? as usize;
        // The moment the sound card plays a sample, or (--mixed) the moment Windows mixes it, which is what a recording of the program gets.
        if o.mixed {
            let seen = now() - ((written as i64 - (size - n) as i64) as f64 / 48000.0 * SECOND as f64) as i64;
            t0 = if started { t0 + (seen - t0) / 50 } else { seen };
        }
        else if started { if let Ok((p, q)) = clock.get_position() { if q != 0 { t0 = q as i64 - (p as f64 / freq * SECOND as f64) as i64; } } }
        let mut b = Vec::with_capacity(n * 8);
        for i in 0..n as u64 {
            let k = written + i;
            let v = if PRIVATE.load(Ordering::SeqCst) { (k as f64 / 16.0 * std::f64::consts::TAU).sin() as f32 * o.amp } else if !file.is_empty() { file[k as usize % file.len()] * o.amp } else {
                let t = t0 + (k as f64 / 48000.0 * SECOND as f64) as i64;
                let q = t.rem_euclid(2 * SECOND);
                if started && q < SECOND / 10 { (k as f64 / 48.0 * std::f64::consts::TAU).sin() as f32 * o.amp } else { 0.0 }
            };
            for _ in 0..2 { b.extend(v.to_le_bytes()); }
        }
        if n > 0 { r.write_to_device(&b, None)?; written += n as u64; }
        if !started { c.start_stream()?; started = true; }
        let _ = ev.wait_for_event(200);
    }
}

type P = [f32; 7]; // x y z pitch yaw roll zoom

/// Where the player stands and which way they face.
fn player(o: &Opt, t: f64) -> [f32; 3] {
    let k = ((t - o.walk) / 3.0).clamp(0.0, 1.0) as f32;
    let far = if t > o.far { 60.0 } else { 0.0 };
    let away = ((t - o.away) / 10.0).clamp(0.0, 1.0) as f32 * 25.0;
    let sway = |a: f64, b: f64| ((0.7 * (a * t).sin() + 0.3 * (b * t + 1.0).sin()) * o.dance) as f32;
    [5.0 + 4.0 * k + far + 0.5 * sway(1.7, 4.1), 2.0 + far - away + 0.5 * sway(2.3, 3.7), 30.0 + 50.0 * k + 20.0 * sway(1.9, 4.7)]
}

fn at_feet(p: &[f32; 6]) -> bool { p[1] < 1.0 || (30.0..150.0).contains(&p[3]) }

/// What VRChat's documentation and wiki allow: 100 points in all, 50 for each path, two are enough (measured), 0.1 to 60 s for each. Gives the paths one after the other.
fn film(json: &[serde_json::Value]) -> Result<Vec<Vec<serde_json::Value>>, String> {
    let mut paths: std::collections::BTreeMap<i64, Vec<serde_json::Value>> = Default::default();
    for p in json { paths.entry(p["PathIndex"].as_i64().unwrap_or(0)).or_default().push(p.clone()); }
    if json.len() > 100 { return Err(format!("{} points", json.len())); }
    if let Some(p) = paths.values().find(|p| !(1..=50).contains(&p.len())) { return Err(format!("{} points in one path", p.len())); }
    if let Some(d) = json.iter().filter_map(|p| p["Duration"].as_f64()).find(|d| !(0.1..=60.0).contains(d)) { return Err(format!("a point of {d} s")); }
    Ok(paths.into_values().collect())
}

/// A path of four points or more is smooth: Catmull-Rom from the second to the last but one. With less it is a straight ride through all of them. The time of a point is that until the next one.
fn legs(path: &[(P, f64)]) -> std::ops::Range<usize> { if path.len() < 4 { 0..path.len() - 1 } else { 1..path.len() - 2 } }
fn lasts(path: &[(P, f64)]) -> f64 { path[legs(path)].iter().map(|p| p.1).sum() }
/// `t` seconds after it began. None: it is over.
fn along(path: &[(P, f64)], mut t: f64) -> Option<P> {
    let mut l = legs(path);
    let i = l.find(|i| { let on = t < path[*i].1; if !on { t -= path[*i].1; } on })?;
    let u = (t / path[i].1) as f32;
    Some(std::array::from_fn(|k| {
        if path.len() < 4 { return path[i].0[k] + (path[i + 1].0[k] - path[i].0[k]) * u; }
        let (a, b, c, d) = (path[i - 1].0[k], path[i].0[k], path[i + 1].0[k], path[i + 2].0[k]);
        0.5 * (2.0 * b + (c - a) * u + (2.0 * a - 5.0 * b + 4.0 * c - d) * u * u + (3.0 * b - 3.0 * c + d - a) * u * u * u)
    }))
}

/// Paths relative to the player are stretched by 1.063 in x and z, as measured on the real one.
fn world(p: &serde_json::Value, me: [f32; 3]) -> P {
    let f = |a: &str, b: &str| p[a][b].as_f64().expect("number") as f32;
    let (x, y, z) = (f("Position", "X"), f("Position", "Y"), f("Position", "Z"));
    let (pitch, yaw, zoom) = (f("Rotation", "X"), f("Rotation", "Y"), p["Zoom"].as_f64().expect("zoom") as f32);
    if p["IsLocal"] == false { return [x, y, z, pitch, yaw, 0.0, zoom]; }
    let (s, c) = me[2].to_radians().sin_cos();
    let (x, z) = (x * 1.063, z * 1.063);
    [me[0] + x * c + z * s, y, me[1] + z * c - x * s, pitch, yaw + me[2], 0.0, zoom]
}

fn osc(o: &Opt, t0: i64, open: &AtomicBool) {
    let s = std::net::UdpSocket::bind(("127.0.0.1", o.osc_in)).expect("osc port");
    // Not a read timeout: on Windows a message that arrives just then can be lost.
    s.set_nonblocking(true).unwrap();
    let mut log = o.log.as_ref().map(|p| std::fs::File::create(p).unwrap());
    let to = ("127.0.0.1", o.osc_out);
    // Where the person hung the camera.
    let mut hung = if o.low { [5.4f32, 0.7, 2.6, 62.0, 205.0, 356.4] } else { [7.0f32, 1.6, 6.0, 5.0, 200.0, 356.4] };
    let pose = Arc::new(std::sync::Mutex::new(hung));
    let mut shown = "";
    let mode = Arc::new(std::sync::atomic::AtomicI32::new(if o.closed { 0 } else { 2 }));
    let zoom = Arc::new(std::sync::Mutex::new(45.0f32));
    let page = Arc::new(std::sync::atomic::AtomicI32::new(if o.closed { 0 } else { 2 }));
    let fly = Arc::new(AtomicBool::new(false));
    let (mut stepped, mut walking) = (0.0f64, false);
    // Whether the place of the camera was ever told. And when it was last written.
    let (mut told, mut posed) = (!(o.zeros && !o.closed), -9.0f64);
    if o.query { let (p, m, z, f) = (pose.clone(), page.clone(), zoom.clone(), fly.clone()); let zeros = o.zeros; std::thread::spawn(move || query(p, m, z, f, zeros)); }
    let (mut asked, mut was_closed) = (f64::MAX, false);
    let is = |m: &std::sync::atomic::AtomicI32| m.load(Ordering::Relaxed);
    if o.flood { let port = o.osc_out; std::thread::spawn(move || flood(port)); }
    let secs = || (now() - t0) as f64 / SECOND as f64;
    let say = |a: &str, v: &[Val]| { let _ = s.send_to(&encode(a, v), to); };
    let (mut said, mut moved) = (o.zeros && !o.closed, false); // open since long ago: it does not say it again
    let mut b = vec![0u8; 65536];
    let mut loaded = 0.0f64;
    // The paths of the film, which one runs, and where the player was when it began.
    let (mut paths, mut nth, mut stood, mut began): (Vec<Vec<serde_json::Value>>, usize, [f32; 3], f64) = (Vec::new(), 0, [0.0; 3], 0.0);
    LOCK.store(o.locked, Ordering::Relaxed);
    let (mut dies, mut reopened) = (f64::MAX, false);
    let (mut told_pace, mut refused, mut imports) = (0.0f64, false, 0usize);
    let mut json: Vec<serde_json::Value> = Vec::new();
    let (mut playing, mut swallow, mut deaf): (Option<f64>, bool, u32) = (None, false, o.deaf);
    // The path is over: at once the camera is again where the person had hung it (measured).
    // VRChat says everything about a path twice, 10 to 40 ms apart (measured).
    let later = std::cell::RefCell::new(Vec::<(f64, bool)>::new());
    let off = || { say("/dolly/Play", &[Val::B(false)]); later.borrow_mut().push((secs() + 0.02, false)); };
    let fall = |hung: &[f32; 6]| { if o.stays { return; } if std::mem::replace(&mut *pose.lock().unwrap(), *hung) != *hung && !o.quiet { say("/usercamera/Pose", &hung.map(Val::F)); } };
    loop {
        // Which picture VRChat shows now.
        let picture = if o.low && at_feet(&pose.lock().unwrap()) { "feet" } else if playing.is_some() { "path" } else { "rest" };
        if picture != shown { shown = picture; FEET.store(picture == "feet", Ordering::SeqCst); if let Some(l) = &mut log { let _ = writeln!(l, "{:.3} (picture: {picture} {:?})", secs(), pose.lock().unwrap()); } }
        if !said && secs() > 2.0 && open.load(Ordering::Relaxed) {
            said = true;
            let p = *pose.lock().unwrap();
            for i in 0..40 { let mut q = p; q[1] -= (39 - i) as f32 * 0.01; say("/usercamera/Pose", &q.map(Val::F)); }
            for (a, v) in [("/usercamera/Zoom", Val::F(45.0)), ("/usercamera/SmoothMovement", Val::B(true)), ("/usercamera/Exposure", Val::F(0.5)), ("/avatar/eyeheight", Val::F(1.4))] { say(a, &[v]); }
        }
        let on = o.walks.iter().any(|w| secs() > w[0] && secs() < w[1]);
        if on && secs() - stepped > 0.03 || !on && walking { (stepped, walking) = (secs(), on); say("/avatar/parameters/VelocityZ", &[Val::F(if on { 1.5 + (stepped * 7.0).sin() as f32 * 0.3 } else { 0.0 })]); }
        // As every avatar tells it: metres a second to its own right and ahead, degrees a second.
        if (o.dance > 0.0 || o.away < 1e8) && secs() - told_pace > 0.04 {
            let (t, d) = (secs(), 0.02); told_pace = t;
            let (a, b) = (player(o, t - d), player(o, t)); let (x, z, (s1, c1)) = ((b[0] - a[0]) / d as f32, (b[1] - a[1]) / d as f32, b[2].to_radians().sin_cos());
            for (n, v) in [("VelocityX", x * c1 - z * s1), ("VelocityZ", x * s1 + z * c1), ("AngularY", (b[2] - a[2]) / d as f32)] { say(&format!("/avatar/parameters/{n}"), &[Val::F(v)]); }
        }
        // The hands of the player.
        if is(&mode) == 0 && !was_closed && secs() > asked + o.takes { mode.store(1, Ordering::Relaxed); page.store(1, Ordering::Relaxed); say("/usercamera/Mode", &[Val::I(1)]); if let Some(l) = &mut log { let _ = writeln!(l, "{:.3} (the player takes the camera out)", secs()); } }
        if was_closed && !reopened && secs() > o.reopen {
            reopened = true; mode.store(2, Ordering::Relaxed); page.store(2, Ordering::Relaxed); say("/usercamera/Mode", &[Val::I(2)]);
            hung[0] += 1.0; hung[1] += 0.2; *pose.lock().unwrap() = hung; say("/usercamera/Pose", &hung.map(Val::F));
            if let Some(l) = &mut log { let _ = writeln!(l, "{:.3} (the player takes the camera out again)", secs()); }
        }
        if !was_closed && secs() > o.close { was_closed = true; playing = None; mode.store(0, Ordering::Relaxed); page.store(0, Ordering::Relaxed); say("/usercamera/Mode", &[Val::I(0)]); if let Some(l) = &mut log { let _ = writeln!(l, "{:.3} (the player closes the camera)", secs()); } }
        if !moved && secs() > o.hand {
            (moved, told) = (true, true);
            for i in 0..30 { let q = { let mut p = pose.lock().unwrap(); p[0] += 0.02; hung = *p; *p }; if i > 0 { say("/usercamera/Pose", &q.map(Val::F)); } }
        }
        let due: Vec<bool> = { let mut l = later.borrow_mut(); let now = secs(); let d = l.iter().filter(|x| x.0 <= now).map(|x| x.1).collect(); l.retain(|x| x.0 > now); d };
        for b in due { say("/dolly/Play", &[Val::B(b)]); }
        if playing.is_some() && secs() > dies { playing = None; off(); fall(&hung); }
        if o.stopper && playing.is_some() && secs() > 20.0 && secs() > began + 5.0 { playing = None; if let Some(l) = &mut log { let _ = writeln!(l, "{:.3} (somebody stops the path)", secs()); } off(); fall(&hung); }
        if playing.is_some() && (secs() > o.grab_at && secs() < o.grab_at + 0.1) { playing = None; off(); fall(&hung); }
        if let Some(from) = playing.filter(|_| refused) { if secs() - from > o.tail { playing = None; off(); } }
        if let Some(from) = playing.filter(|_| !refused) {
            let of = |n: usize| -> Option<Vec<(P, f64)>> { paths.get(n).map(|p| p.iter().map(|p| (world(p, stood), p["Duration"].as_f64().unwrap() * o.late)).collect()) };
            let mut t = secs() - from;
            let mut q = along(&of(nth).unwrap(), t);
            let mut end = false;
            // Several paths run one after the other with a hard cut between them, each a frame or two longer than asked (measured: 3.03 and 6.04 s instead of 3 and 6).
            if q.is_none() {
                let old = of(nth).unwrap();
                q = Some(old[legs(&old).end].0);
                if t >= lasts(&old) + 0.02 {
                    nth += 1;
                    if of(nth).is_none() && t < lasts(&old) + o.tail { nth -= 1; } else if let Some(next) = of(nth) { t = 0.0; playing = Some(secs()); q = along(&next, t); if let Some(l) = &mut log { let _ = writeln!(l, "{:.3} (path {nth} of the import)", secs()); } } else { end = true; }
                }
            }
            let mut q = q.unwrap();
            // Turned with the stick: the rest of this play is carried around the player.
            if began < o.turn && secs() > o.turn { let (c, z) = (stood, 90f32.to_radians().sin_cos()); let (x, y) = (q[0] - c[0], q[2] - c[1]); q[0] = c[0] + x * z.1 + y * z.0; q[2] = c[1] + y * z.1 - x * z.0; q[4] += 90.0; }
            let p6 = [q[0], q[1], q[2], q[3], q[4], 0.0];
            let old = std::mem::replace(&mut *pose.lock().unwrap(), p6);
            if old != p6 { say("/usercamera/Pose", &p6.map(Val::F)); }
            if let Some(l) = &mut log { let _ = writeln!(l, "{:.3} cam {q:?}", secs()); }
            if end { playing = None; off(); fall(&hung); }
        }
        let mut got = s.recv_from(&mut b);
        for _ in 0..5 { if got.is_ok() { break; } std::thread::sleep(std::time::Duration::from_millis(2)); got = s.recv_from(&mut b); }
        let Ok((n, _)) = got else { continue };
        for (a, v) in decode(&b[..n]) {
            if let Some(l) = &mut log { let _ = writeln!(l, "{:.3} {a} {}", secs(), format!("{v:?}").chars().take(90).collect::<String>()); }
            // Closed: only --opens lets a program open it. Everything else is ignored, though the status page then says "Stream".
            if is(&mode) == 0 {
                if a == "/usercamera/Mode" && v.first() == Some(&Val::I(2)) { page.store(2, Ordering::Relaxed); asked = asked.min(secs()); if o.opens { mode.store(1, Ordering::Relaxed); } }
                if is(&mode) == 0 { continue; }
            }
            if a == "/usercamera/Mode" { if let Some(Val::I(m)) = v.first() { mode.store(*m, Ordering::Relaxed); page.store(*m, Ordering::Relaxed); } }
            // Without VRC+, as far as anybody knows: paths do nothing and nothing is said about them.
            if o.no_plus && a.starts_with("/dolly/") { continue; }
            if a == "/usercamera/Zoom" { if o.no_zoom { continue; } if let Some(z) = v.first().and_then(Val::f) { *zoom.lock().unwrap() = z; } }
            if a == "/usercamera/Pose" && (o.no_plus || o.no_pose) {
                let mut q: Vec<f32> = v.iter().filter_map(Val::f).collect();
                assert_eq!(q.len(), 6, "a pose has six numbers");
                // An ordinary camera stays within about 15 m of the player.
                let me = player(o, secs());
                let away = [q[0] - me[0], q[1], q[2] - me[1]];
                let d = away.iter().map(|x| x * x).sum::<f32>().sqrt();
                if d > 15.0 { if let Some(l) = &mut log { let _ = writeln!(l, "ERROR {d:.1} m away, held back at 15"); } for (i, m) in [me[0], 0.0, me[1]].into_iter().enumerate() { q[i] = m + away[i] * 15.0 / d; } }
                // Measured in the real game: this is flying, and the sticks steer the camera from now on.
                if !o.no_pose && !std::mem::replace(&mut told, true) { let p = *pose.lock().unwrap(); say("/usercamera/Pose", &p.map(Val::F)); } // now it says where it was
                posed = secs();
                if !o.no_pose && !fly.swap(true, Ordering::Relaxed) { say("/usercamera/Flying", &[Val::B(true)]); if let Some(l) = &mut log { let _ = writeln!(l, "{:.3} (the player cannot walk any more)", secs()); } }
                if !o.no_pose && open.load(Ordering::Relaxed) { pose.lock().unwrap().copy_from_slice(&q); let _ = s.send_to(&b[..n], to); }
                continue;
            }
            // Too soon after a place it does nothing (measured).
            if a == "/usercamera/Flying" && v.first() == Some(&Val::B(false)) && secs() - posed > 0.06 && fly.swap(false, Ordering::Relaxed) { if let Some(l) = &mut log { let _ = writeln!(l, "{:.3} (the player can walk again)", secs()); } }
            match (a.as_str(), v.first()) {
                ("/dolly/Import", Some(Val::S(j))) => {
                    imports += 1;
                    if imports == o.lose { if let Some(l) = &mut log { let _ = writeln!(l, "{:.3} (this import is lost)", secs()); } continue; }
                    if playing.is_some() { if let Some(l) = &mut log { let _ = writeln!(l, "ERROR import while playing"); } continue; }
                    if let Some(l) = &mut log { let _ = writeln!(l, "{:.3} (import: {} points, {} bytes, message {n}{})", secs(), j.matches("PathIndex").count(), j.len(), if n > o.most { ": ignored" } else { "" }); }
                    if n > o.most { refused = json.is_empty(); loaded = 0.0; continue; }
                    refused = false;
                    json = serde_json::from_str(j).expect("json");
                    if o.clamp { for p in &mut json { if p["Duration"].as_f64().is_some_and(|d| d > 60.0) { p["Duration"] = 60.0.into(); } } }
                    match film(&json) { Ok(f) => paths = f, Err(e) => { if let Some(l) = &mut log { let _ = writeln!(l, "ERROR import: {e}"); } json.clear(); } }
                    loaded = secs();
                }
                ("/dolly/Play", Some(Val::B(true))) => {
                    if deaf > 0 { deaf -= 1; continue; }
                    if std::mem::take(&mut swallow) || json.is_empty() && !refused { if let Some(l) = &mut log { let _ = writeln!(l, "ERROR play swallowed"); } continue; }
                    dies = f64::MAX;
                    let there = (((secs() - loaded) / (if o.load_later > 0.0 && secs() > 15.0 { o.load_later } else { o.load }) * json.len() as f64) as usize).clamp(1, json.len().max(1));
                    if there < json.len() {
                        if let Some(l) = &mut log { let _ = writeln!(l, "{:.3} (only {there} of {} points were loaded)", secs(), json.len()); }
                        if !o.part { dies = secs() + 0.05; }
                        // If only one point of a path is there, the camera stands on it.
                        let part = json[..there].to_vec();
                        paths = film(&part).unwrap_or_default();
                    }
                    (nth, stood, began) = (0, player(o, secs()), secs()); // around the player as they are now
                    playing = Some(secs());
                    say("/dolly/Play", &[Val::B(true)]);
                    later.borrow_mut().push((secs() + 0.02, true));
                    if o.locks { LOCK.store(true, Ordering::Relaxed); }
                    say("/usercamera/Exposure", &[Val::F(0.0)]);
                    say("/usercamera/FlySpeed", &[Val::F(15.0)]);
                }
                ("/dolly/Play", _) => { if playing.take().is_some() { off(); fall(&hung); } else { swallow = true; if let Some(l) = &mut log { let _ = writeln!(l, "ERROR stop while idle"); } } }
                ("/usercamera/SmoothMovement", Some(Val::B(x))) => { SMOOTH.store(*x, Ordering::Relaxed); let _ = s.send_to(&b[..n], to); }
                ("/usercamera/Lock", Some(Val::B(false))) => LOCK.store(false, Ordering::Relaxed),
                ("/usercamera/Lock", _) => if let Some(l) = &mut log { let _ = writeln!(l, "ERROR forbidden {a} true"); },
                ("/usercamera/Pose" | "/usercamera/Capture" | "/dolly/Export" | "/usercamera/Close", _) => if let Some(l) = &mut log { let _ = writeln!(l, "ERROR forbidden {a}"); },
                ("/usercamera/Streaming", Some(Val::B(true))) if is(&mode) == 2 => { open.store(true, Ordering::Relaxed); let _ = s.send_to(&b[..n], to); }
                _ => { let _ = s.send_to(&b[..n], to); }
            }
        }
    }
}

/// Face tracking noise: about 2300 messages a second.
fn flood(port: u16) {
    let s = std::net::UdpSocket::bind("127.0.0.1:0").unwrap();
    let m = encode("/avatar/parameters/FT/v2/JawOpen", &[Val::F(0.5)]);
    let mut next = now();
    loop { next += SECOND / 100; sleep_until(next); for _ in 0..23 { let _ = s.send_to(&m, ("127.0.0.1", port)); } }
}

/// OSCQuery page with the pose, on any free port.
fn query(pose: Arc<std::sync::Mutex<[f32; 6]>>, mode: Arc<std::sync::atomic::AtomicI32>, zoom: Arc<std::sync::Mutex<f32>>, fly: Arc<AtomicBool>, zeros: bool) {
    use std::io::Read;
    let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    for mut c in l.incoming().flatten() {
        let mut b = [0u8; 2048];
        let n = c.read(&mut b).unwrap_or(0);
        let q = String::from_utf8_lossy(&b[..n]).into_owned();
        let body = if q.contains("/usercamera/Pose") { format!("{{\"FULL_PATH\":\"/usercamera/Pose\",\"TYPE\":\"ffffff\",\"VALUE\":[{:?}]}}", if zeros { [0.0; 6] } else { *pose.lock().unwrap() }) } else if q.contains("/usercamera/Mode") { format!("{{\"VALUE\":[{}]}}", mode.load(Ordering::Relaxed)) } else if q.contains("/usercamera/Flying") { format!("{{\"VALUE\":[{}]}}", fly.load(Ordering::Relaxed)) } else if q.contains("SmoothMovement") { format!("{{\"VALUE\":[{}]}}", SMOOTH.load(Ordering::Relaxed)) } else if q.contains("/usercamera/Lock") { format!("{{\"VALUE\":[{}]}}", LOCK.load(Ordering::Relaxed)) } else if q.contains("LookAtMe") { "{\"VALUE\":[true]}".into() } else if q.contains("eyeheight") { "{\"VALUE\":[1.4]}".into() } else if q.contains("Exposure") { "{\"VALUE\":[0.5]}".into() } else if zeros { "{\"VALUE\":[NaN]}".into() } else { format!("{{\"VALUE\":[{:?}]}}", zoom.lock().unwrap()) };
        let _ = write!(c, "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len());
    }
}
