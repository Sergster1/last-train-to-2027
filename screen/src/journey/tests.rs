use super::*;
use crate::schedule::tests::stops;

/// The pictures: next to the program while it is being built, in nye/assets once connected.
fn assets() -> PathBuf {
    let own = Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/assets"));
    if own.join("layers/land_sea_far.png").exists() { own.into() } else { concat!(env!("CARGO_MANIFEST_DIR"), "/../assets").into() }
}

fn journey(dir: &Path) -> Journey {
    let mut j = Journey::load(dir, &stops(), &mut crate::text::tests::font()).unwrap();
    j.patient = true;
    j
}

fn q4(v: f64) -> i64 {
    (v * 4.0).round() as i64
}

#[test]
fn the_train_runs_evenly_brakes_stands_and_leaves() {
    let s = stops();
    let l = Line::new(&s);
    let hour = 3600.0 * k::FPS;
    // From two hours before the first stop to two hours after the last, every frame.
    let (from, to) = (l.zero - (2.0 * hour) as i64, l.zero + (27.0 * hour) as i64);
    let mut last = l.travel(l.seconds(from - 1));
    let mut near = 0;
    for f in from..to {
        let t = l.seconds(f);
        while near + 1 < s.len() && t > l.at[near] + CRUISE {
            near += 1;
        }
        let a = t - l.at[near];
        let m = l.travel(t);
        let d = m - last;
        assert!(d >= 0.0, "backwards at {t}");
        assert!(d <= 1.0 / k::FPS + 1e-9, "jump of {d} at {t}");
        let standing = a > STAND + 0.04 && a <= START;
        let moving = a < STAND - 0.5 || a > START + 0.5;
        assert!(!standing || d == 0.0, "moves in the station at {a}");
        assert!(!moving || d > 0.0, "stands at {a} of {}", s[near].name);
        if a <= BRAKE || a > CRUISE + 0.04 {
            // Full speed: every layer by the same whole number of quarter pixels in every frame.
            for (speed, step) in [(FAR, 1), (MID, 2), (SUBURB, 3), (k::BRIDGE.1, 8), (k::TRAIN.1, 16)] {
                assert_eq!(q4(speed * m) - q4(speed * last), step, "{speed} px/s at {t}");
            }
        }
        last = m;
    }
}

#[test]
fn speed_has_no_corners() {
    let s = stops();
    let l = Line::new(&s);
    for at in &l.at {
        let speed = |t: f64| (l.travel(t + 0.05) - l.travel(t - 0.05)) / 0.1;
        let mut t = at - 100.0;
        while t < at + 130.0 {
            assert!((speed(t + 0.1) - speed(t)).abs() < 0.012, "at {}", t - at);
            t += 0.1;
        }
    }
    // The table of DESIGN4: 26 seconds of travel to brake, 10 to leave.
    let (t, m) = (l.at[9], l.stop[9]);
    assert!((m - l.travel(t - 60.0) - 26.0).abs() < 1e-6 && (l.travel(t + 95.0) - m - 10.0).abs() < 1e-6);
    assert!((l.travel(t - 180.0) - (m - 146.0)).abs() < 1e-6);
}

#[test]
fn a_restart_and_a_trembling_clock_land_in_the_same_place() {
    let s = stops();
    let j = |t: f64, n: u64, j: &mut Journey| {
        j.offset = j.offset.filter(|o| (t * k::FPS - n as f64 - *o as f64).abs() <= 0.75).or(Some((t * k::FPS - n as f64).round() as i64));
        j.quarters(n, t)
    };
    let (mut a, mut b) = (journey(&assets().join("layers")), journey(&assets().join("layers")));
    let mut r = 1u32;
    let mut last = 0;
    let at = s[8].at - 200.0;
    for n in 0..12000u64 {
        r = r.wrapping_mul(1664525).wrapping_add(1013904223);
        let t = at + n as f64 / k::FPS + (r >> 16) as f64 / 65536.0 * 0.004;
        let q = j(t, n, &mut a);
        b.offset = None;
        assert!((q - j(t, 5, &mut b)).abs() <= 16, "a restart may differ by one frame");
        let d = q - last;
        assert!(n == 0 || (0..=16).contains(&d), "{d} quarter pixels at {n}");
        if n > 0 && n < 4000 {
            assert_eq!(d, 16);
        }
        last = q;
        // Earlier frames are asked for with their own time.
        assert_eq!(a.quarters(n, t), a.quarters(n, t - 0.2));
    }
}

#[test]
fn lands_follow_each_other_without_gap_or_cut() {
    let s = stops();
    let l = Line::new(&s);
    for strip in [&l.far, &l.mid] {
        assert_eq!(strip.night[0].key, "sea");
        // From three days before to three days after.
        let runs: Vec<Run> = strip.seen((-3.0 * 86400.0 * strip.speed) as i64, (4.0 * 86400.0 * strip.speed) as i64).collect();
        for w in runs.windows(2) {
            assert!(w[0].next == w[1].from && w[0].until <= w[1].from && w[1].from - w[0].until < PART, "{w:?}");
            assert!((w[0].from - w[0].origin) % PART == 0 && (w[0].until - w[0].origin) % PART == 0, "{w:?} is cut");
            assert!(w[0].key != w[1].key, "{w:?}");
        }
        assert!(runs.iter().any(|r| *r == strip.night[7]));
        // Before the train brakes, the new land fills the window.
        for i in 0..s.len() {
            for t in [l.at[i] - 60.0, l.at[i], l.at[i] + 95.0] {
                assert_eq!(seen(strip, l.travel(t)), [LANDS[i]], "{} at {}", s[i].name, t - l.at[i]);
            }
        }
    }
    // Every change begins well after the train has left and is over well before it brakes.
    for i in 1..s.len() {
        assert!(l.at[i] - l.at[i - 1] >= 900.0);
    }
}

/// The lands in the window after `m` seconds of travel.
fn seen(strip: &Strip, m: f64) -> Vec<&'static str> {
    let at = (strip.speed * m).floor() as i64;
    strip.seen(at - (k::W - k::SHADE.0) as i64, at).map(|r| r.key).collect()
}

#[test]
fn the_practice_trip_shows_every_land_and_makes_room_for_the_night() {
    let s = stops();
    let l = Line::new(&s);
    // Every land of the night, once.
    let (mut night, mut tour) = (LANDS.to_vec(), TOUR.map(|t| t.0).to_vec());
    night.sort();
    night.dedup();
    tour.sort();
    assert_eq!(tour, night);
    // It ends more than an hour before the first midnight, in the open sea, and nothing of it is left then.
    assert!(l.tour.0 <= -TOUR_END && l.tour.0 > -TOUR_END - 64.0, "{:?}", l.tour);
    for t in -3646..-40 {
        let m = l.travel(t as f64);
        assert!(l.tour(m).is_none() && l.ice(m) == 0.0);
        assert_eq!((seen(&l.far, m), seen(&l.mid, m)), (vec!["sea"], vec!["sea"]), "{t}");
    }
    // It begins again only when the sun of the last stop has set, and its last landmark has gone.
    let end = l.at[36] + k::SUNRISE_END;
    assert!(l.tour(l.travel(end - 0.1)).is_none() && l.tour(l.travel(end + 65.0)).is_some());
    assert_eq!(seen(&l.mid, l.travel(end - 0.1)), ["morning"]);
    assert!(l.tour.1 - l.stop[36] > HANDOVER);
    // Every landmark is seen whole, in its own land and in no other, on both sides of the night.
    for edge in [l.tour.0 - 34.0 * TOUR_LAND, l.tour.0 - 17.0 * TOUR_LAND, l.tour.1, l.tour.1 + 17.0 * TOUR_LAND] {
        for (i, (land, scene, _)) in TOUR.iter().enumerate() {
            for a in 140..=384 {
                let m = edge + i as f64 * TOUR_LAND + a as f64 - 0.01;
                let (n, since) = l.tour(m).unwrap();
                assert!(n == i && (since - a as f64 + 0.01).abs() < 1e-6);
                if a < 320 {
                    assert_eq!((seen(&l.far, m), seen(&l.mid, m)), (vec![*land], vec![*land]), "{a}");
                }
            }
            assert!(assets().join(format!("layers/land_place_{scene}.png")).exists());
        }
    }
    for big in [true, false] {
        // From outside the window on the right to outside on the left, never back, and without a step anybody could see.
        let at = |s: f64| Geo { x: Geo::passing((300.0 - s).max(0.0), big).x - slid(300.0 - s), ..Geo::passing((300.0 - s).max(0.0), big) };
        assert!(at(0.0).x >= k::W as f64 && at(320.0).x + PLACE_WIDE as f64 <= k::SHADE.0 as f64);
        let mut speed = 0.0;
        for n in 1..(320.0 * k::FPS) as i64 {
            let (a, b) = (at((n - 1) as f64 / k::FPS), at(n as f64 / k::FPS));
            let v = (a.x + a.w / 2.0 - b.x - b.w / 2.0) * k::FPS;
            assert!(v >= -1e-6 && v <= LEAVE + 1e-6 && (v - speed).abs() < 0.12, "{n}: {speed} {v}");
            speed = v;
        }
        for n in 0..(TOUR_GROW * TOUR_SIZES) as i64 {
            let (a, b) = (Geo::passing(n as f64 / TOUR_SIZES, big), Geo::passing((n + 1) as f64 / TOUR_SIZES, big));
            for d in [a.x - b.x, a.y - b.y, a.x + a.w - b.x - b.w, a.y + a.h - b.y - b.h] {
                assert!(d.abs() < 0.5, "{n}: {d}");
            }
        }
    }
}

/// The practice trip is the same picture again after every round, days before the night and days after it.
#[test]
fn the_practice_trip_has_no_seam() {
    let s = stops();
    let round = TOUR.len() as f64 * TOUR_LAND;
    let mut j = journey(&assets().join("layers"));
    let draw = |j: &mut Journey, t: f64| {
        let tick = Tick { t, real: t, n: 0, silent: false };
        let mut f = Frame::new(k::W, k::H);
        f.px.fill(k::PEACH);
        f.set_clip(Rect::new(0, 0, k::W, k::PLINTH_Y));
        j.offset = None;
        j.step(&tick);
        j.behind(&mut f, &tick, &s, k::PLINTH_Y);
        f.px
    };
    let (before, after) = (s[0].at + j.line.tour.0, s[36].at + j.line.tour.1 - j.line.stop[36] + 85.0);
    for a in [2.0, 30.0, 290.0, 305.0, 1000.0, 2222.2, 6520.0] {
        for (now, then) in [(before - 2.0 * round + a, before - 40.0 * round + a), (before - round + a, before - 2.0 * round + a), (after + round + a, after + 40.0 * round + a)] {
            let same = draw(&mut j, now) == draw(&mut j, then);
            assert!(same, "{a}");
        }
    }
}

#[test]
fn liberty_stands_beside_new_york_at_midnight() {
    let s = stops();
    let l = Line::new(&s);
    let i = s.iter().position(|s| s.scene == "nyc").unwrap();
    let run = l.mid.night.iter().find(|r| r.key == "east").unwrap();
    let x = k::W as i64 + run.origin - (MID * l.stop[i]) as i64 + 68;
    assert_eq!((x - 890).rem_euclid(TILE), 0);
    assert!(run.from < (MID * l.stop[i]) as i64 - 390);
    let mut copies = (0..40).map(|n| x + n * TILE);
    assert!(copies.any(|x| x == 890), "{x}");
}

#[test]
fn landmarks_grow_as_designed() {
    let s = stops();
    let l = Line::new(&s);
    let i = s.iter().position(|s| s.scene == "nyc").unwrap();
    let geo = |i: usize, t: f64| {
        let (j, q) = l.ahead(l.travel(l.at[i] + t));
        assert_eq!(i, j);
        l.approach(i, q.max(0.0))
    };
    for (t, h, x, bottom) in [(-2400.0, 86.0, 1253.0, 393.0), (-720.0, 169.0, 1144.0, 418.0), (-600.0, 170.0, 1143.0, 419.0), (-180.0, 280.0, 1076.0, 454.0), (0.0, 300.0, 1070.0, 460.0)] {
        let g = geo(i, t);
        assert!((g.h - h).abs() < 1.0 && (g.x + g.w / 2.0 - x).abs() < 1.5 && (g.y + g.h - bottom).abs() < 1.0, "{t}: {g:?}");
    }
    assert_eq!(geo(i, 0.0), Geo { x: 860.0, y: 160.0, w: 420.0, h: 300.0 });
    // Quarter of an hour: Eucla after Tokyo.
    assert!((geo(9, -600.0).h - 116.0).abs() < 1.0 && (geo(9, 0.0).h - 212.0).abs() < 1e-6);
    // No step anybody could see, over the whole journey, and outside the picture when they come and go.
    for i in 0..s.len() {
        let leg = if i > 0 { l.stop[i] - l.stop[i - 1] - HANDOVER } else { 3600.0 };
        assert!(l.approach(i, leg).x >= k::W as f64);
        let mut last = l.approach(i, 0.0);
        for n in 1..(leg * SIZES) as i64 {
            let g = l.approach(i, n as f64 / SIZES);
            for (a, b) in [(g.x, last.x), (g.y, last.y), (g.x + g.w, last.x + last.w), (g.y + g.h, last.y + last.h)] {
                assert!((a - b).abs() < 0.5, "{} {n}: {g:?} {last:?}", s[i].name);
            }
            last = g;
        }
        assert!(1280.0 - LEAVE * HANDOVER < 0.0);
    }
}

#[test]
fn a_landmark_at_full_size_is_the_picture_itself() {
    let s = load_png(&assets().join("layers/place_nyc.png")).unwrap();
    let (p, x, y) = fit(&s.px, s.w, s.h, &Geo { x: 860.0, y: 160.0, w: 420.0, h: 300.0 });
    assert_eq!((p.w, p.h, x, y), (420, 300, 860, 160));
    assert!(p.px == s.px);
    // A flat picture keeps its colour and is soft only at its edges.
    let c = rgb(0x336699);
    let (p, x, y) = fit(&vec![c; 420 * 300], 420, 300, &Geo { x: 1000.3, y: 200.6, w: 120.0, h: 85.7 });
    assert_eq!((x, y), (1000, 200));
    assert_eq!(p.px[(p.w * 40 + 60) as usize], c);
    assert!(p.px.iter().all(|v| v & 255 <= v >> 24));
}

#[test]
fn tower_clocks_reach_twelve_at_midnight() {
    assert_eq!([900.0, 60.0, 0.0, -70.0].map(minutes_to), [5.0, 5.0, 0.0, 0.0]);
    assert!(minutes_to(30.0) > 1.0 && minutes_to(30.0) < 4.0);
}

#[test]
fn every_sign_can_be_read_and_every_stop_has_its_landmark() {
    let mut ty = crate::text::tests::font();
    for s in stops() {
        let p = sign(&mut ty, sign_name(&s.name));
        assert!(p.w >= 208 && p.w <= 384 && p.h == 49, "{} {}", s.name, p.w);
        // Nothing is cut: a cream margin all around the letters.
        for y in 4..45 {
            for x in (8..16).chain(p.w - 16..p.w - 8) {
                assert_eq!(p.px[(y * p.w + x) as usize], k::CREAM, "{}", s.name);
            }
        }
        assert!(assets().join(format!("layers/place_{}.png", landmark(&s))).exists());
        assert!(!s.big || landmark(&s) == s.scene);
    }
}

#[test]
fn land_is_in_memory_two_minutes_ahead() {
    let s = stops();
    let mut j = journey(&assets().join("layers"));
    let mut most = 0;
    let mut missing: HashMap<&str, f64> = HashMap::new();
    let mut t = s[0].at - 12000.0;
    let mut n = 0;
    while t < s[36].at + 9000.0 {
        j.step(&Tick { t, real: t, n, silent: false });
        most = most.max(j.lands.len() + j.asked.len());
        // When each land comes to be seen, it must have been asked for two minutes before.
        let m = j.line.travel(t - s[0].at + 120.0);
        for strip in [&j.line.far, &j.line.mid] {
            for r in strip.seen((strip.speed * m) as i64, (strip.speed * m) as i64 + 1) {
                if !j.lands.contains_key(r.key) && !j.asked.contains(&r.key) {
                    missing.insert(r.key, t - s[0].at);
                }
            }
        }
        t += 10.0;
        n += 300;
    }
    assert!(missing.is_empty(), "{missing:?}");
    assert!(most <= 3, "{most} lands at once");
}

/// A folder with only the pictures the program had before, and one damaged file.
fn poor() -> PathBuf {
    let dir = std::env::temp_dir().join(format!("nye-journey-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    for f in std::fs::read_dir(assets().join("layers")).unwrap().flatten() {
        let name = f.file_name().into_string().unwrap();
        if !name.starts_with("land_") && name != "place_nyc.png" {
            std::fs::copy(f.path(), dir.join(&name)).unwrap();
        }
    }
    let b = std::fs::read(assets().join("layers/land_east_far.png")).unwrap();
    std::fs::write(dir.join("land_east_far.png"), &b[..b.len() / 2]).unwrap();
    std::fs::write(dir.join("land_ocean_far.png"), b"not a picture").unwrap();
    dir
}

#[test]
fn without_pictures_the_old_hills_stay() {
    let (s, dir) = (stops(), poor());
    let mut j = journey(&dir);
    let i = s.iter().position(|s| s.scene == "nyc").unwrap();
    for t in [s[i].at - 720.0, s[i].at, s[i - 1].at + 130.0] {
        let mut f = Frame::new(k::W, k::H);
        let before = f.px.clone();
        let tick = Tick { t, real: t, n: 0, silent: false };
        j.step(&tick);
        j.behind(&mut f, &tick, &s, k::PLINTH_Y);
        j.front(&mut f, &tick);
        let row = |y: i32| (y * k::W + 1000) as usize..(y * k::W + 1200) as usize;
        assert!(f.px[row(400)] != before[row(400)], "nothing was drawn");
    }
    assert!(j.lands.values().all(Option::is_none));
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn a_picture_that_is_late_does_not_stop_the_screen() {
    let s = stops();
    let mut j = journey(&assets().join("layers"));
    j.patient = false;
    j.fresh = false;
    // A worker that never answers.
    let (_keep, silent) = channel();
    j.done = silent;
    let t = s[8].at - 720.0;
    let tick = Tick { t, real: t, n: 0, silent: false };
    let start = std::time::Instant::now();
    let mut f = Frame::new(k::W, k::H);
    for n in 0..60 {
        let tick = Tick { t: t + n as f64 / k::FPS, n, ..tick };
        j.step(&tick);
        j.behind(&mut f, &tick, &s, k::PLINTH_Y);
        j.front(&mut f, &tick);
    }
    assert!(start.elapsed().as_secs_f64() < 2.0);
    assert_eq!(j.asked, ["japan"], "asked for once");
}

#[test]
fn the_platform_leaves_board_song_and_posts_alone() {
    let s = stops();
    let mut j = journey(&assets().join("layers"));
    for i in [14, 29] {
        for a in 0..200 {
            let t = s[i].at - 70.0 + a as f64;
            let mut f = Frame::new(k::W, k::H);
            f.px.fill(0xff12_3456);
            f.set_clip(Rect::new(0, 0, k::W, k::PLINTH_Y));
            let tick = Tick { t, real: t, n: 0, silent: false };
            j.step(&tick);
            j.front(&mut f, &tick);
            for (y, row) in f.px.chunks_exact(k::W as usize).enumerate() {
                let free = match y as i32 {
                    0..=347 | 499.. => k::W as usize,
                    348..=441 => 720,
                    _ => 0,
                };
                assert!(row[..free].iter().all(|p| *p == 0xff12_3456), "row {y} at {}", t - s[i].at);
            }
        }
    }
}

/// A camera is open from Fernando de Noronha to Sao Paulo, live, across a change of land.
#[test]
fn when_a_camera_closes_everything_is_in_its_place() {
    let s = stops();
    let (from, to) = (s[25].at - 300.0, s[26].at - 200.0);
    let draw = |j: &mut Journey, n: u64, f: &mut Frame| {
        let t = from + n as f64 / k::FPS;
        let tick = Tick { t, real: t, n, silent: false };
        j.step(&tick);
        f.px.fill(k::PEACH);
        f.set_clip(Rect::new(0, 0, k::W, k::PLINTH_Y));
        j.behind(f, &tick, &s, k::PLINTH_Y);
        j.front(f, &tick);
    };
    let (mut j, mut f) = (journey(&assets().join("layers")), Frame::new(k::W, k::H));
    j.patient = false;
    draw(&mut j, 0, &mut f);
    let last = ((to - from) * k::FPS) as u64;
    for n in 1..last {
        let t = from + n as f64 / k::FPS;
        j.step(&Tick { t, real: t, n, silent: false });
        if n % 1800 == 0 {
            std::thread::sleep(Duration::from_millis(50)); // a minute of the show, for the worker
        }
    }
    assert!(j.marks.len() <= 2, "no landmarks are made while nobody sees them");
    // The first frame behind the closed doors asks for the landmark; the picture is complete before they open.
    draw(&mut j, last, &mut f);
    std::thread::sleep(Duration::from_millis(60));
    draw(&mut j, last + 1, &mut f);
    let mut other = Frame::new(k::W, k::H);
    draw(&mut journey(&assets().join("layers")), last + 1, &mut other);
    assert!(f.px == other.px);
}

/// Frame by frame from the last minutes before a stop into the next land: no picture may differ from the one before much more than
/// its neighbours do. A jump, a flicker, a land or a landmark that is missing for a moment would all show.
#[test]
fn nothing_jumps_or_flickers() {
    let s = stops();
    let mut j = journey(&assets().join("layers"));
    // At last the end of the practice trip with its last landmark, and its beginning after the sunrise.
    for (i, from, to) in [(0, -3920.0, -3640.0), (36, 130.0, 610.0), (29, -185.0, -150.0), (29, -65.0, 130.0), (9, -65.0, 0.0), (9, 100.0, 300.0), (33, 100.0, 250.0)] {
        let (w, x0, x1) = (k::W as usize, 730, 1280);
        let mut last: Vec<Px> = Vec::new();
        let mut moved: Vec<f64> = Vec::new();
        for n in 0..((to - from) * k::FPS) as u64 {
            let t = s[i].at + from + n as f64 / k::FPS;
            let tick = Tick { t, real: t, n, silent: false };
            let mut f = Frame::new(k::W, k::H);
            f.px.fill(k::PEACH);
            f.set_clip(Rect::new(0, 0, k::W, k::PLINTH_Y));
            j.step(&tick);
            j.behind(&mut f, &tick, &s, k::PLINTH_Y);
            j.front(&mut f, &tick);
            f.px.truncate(w * 499);
            if !last.is_empty() {
                let d: u64 = (150..499).flat_map(|y| y * w + x0..y * w + x1).map(|p| (0..3).map(|c| ((f.px[p] >> (8 * c)) & 255).abs_diff((last[p] >> (8 * c)) & 255) as u64).sum::<u64>()).sum();
                moved.push(d as f64 / (349.0 * 550.0 * 3.0));
            }
            last = f.px;
        }
        for n in 8..moved.len() - 8 {
            let near = moved[n - 8..n].iter().chain(&moved[n + 1..n + 9]).fold(0.0f64, |a, b| a.max(*b));
            assert!(moved[n] < near * 1.35 + 0.35, "{} at {:.2} s: {:.2}, around it {near:.2}", s[i].name, from + n as f64 / k::FPS, moved[n]);
        }
    }
}
