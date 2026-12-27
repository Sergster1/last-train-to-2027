//! Draws the screen: sky, moon, places, train, type and board, from the clock, the music and the live data.

use crate::cards::{Cards, CLEAR};
use crate::consts::{self as k, smooth};
use crate::data::{Event, Flags, Now};
use crate::gfx::{lerp_row, mix, rgb, Frame, Px, Rect, Sprite};
use crate::mix::Mixer;
use crate::panel::{Board, Panel};
use crate::posts::Posts;
use crate::scenes::{self, Ground, Scenes};
use crate::schedule::{moment, Moment, Phase, Stop};
use crate::show::Show;
use crate::signals::Signals;
use crate::text::Type;
use crate::journey::Journey;
use crate::wall::Wall;
use crate::window::{Sources, View, Window};
use std::collections::HashMap;
use std::path::Path;
use std::time::Instant;

pub const STAGES: [&str; 7] = ["sky", "place", "train", "midnight", "type+posts", "board", "to yuv"];

struct Art {
    sky: [Sprite; 2],
    moon: [Vec<Sprite>; 2],
    glow: Sprite,
    veil: Sprite,
    cloud: Vec<Sprite>,
    /// Shifted right by quarters of a pixel, for braking.
    train: Vec<Sprite>,
    halo: Sprite,
    star: Sprite,
    ray: Sprite,
}

pub fn load_png(path: &Path) -> Result<Sprite, String> {
    let file = std::fs::File::open(path).map_err(|e| format!("{}: {e}", path.display()))?;
    let (w, h, px) = crate::data::decode_png(file).map_err(|e| format!("{}: {e}", path.display()))?;
    Ok(Sprite::new(w, h, px))
}

impl Art {
    fn load(dir: &Path) -> Result<Art, String> {
        let get = |n: &str| load_png(&dir.join(format!("{n}.png")));
        let moon = |n: &str| -> Result<Vec<Sprite>, String> {
            let m = get(n)?;
            Ok((0..4).map(|i| m.lowered(i as f32 / 4.0)).collect())
        };
        let mut star = Frame::canvas(7, 7);
        star.disc(3.5, 3.5, 2.5, k::LILAC, 1.0);
        let mut ray = Frame::canvas(17, 19);
        let c = |x: f32, y: f32| (x + 8.5, y + 9.5);
        ray.polygon(&[c(0., -8.5), c(2., -2.), c(7.5, 0.), c(2., 2.), c(0., 8.5), c(-2., 2.), c(-7.5, 0.), c(-2., -2.)], k::CREAM, 1.0);
        let mut veil = Frame::canvas(282, 282);
        veil.disc(141.0, 141.0, 140.5, k::VEIL, 126.0 / 255.0);
        // A soft ring of light around the moon, for the bass.
        let n = 440;
        let glow = (0..n * n).map(|i| {
            let d = (((i % n) as f32 - 219.5).powi(2) + ((i / n) as f32 - 219.5).powi(2)).sqrt();
            let v = (1.0 - (d - 138.0) / 80.0).clamp(0.0, 1.0);
            let v = if d < 138.0 { 0.0 } else { v * v };
            mix(rgb(0), rgb(0xd07858), v) & 0x00ff_ffff | ((v * 255.0) as u32) << 24
        });
        Ok(Art {
            sky: [get("night")?, get("dawn")?],
            moon: [moon("night_moon")?, moon("dawn_moon")?],
            glow: Sprite::new(n, n, glow.collect()),
            veil: veil.bake(),
            cloud: get("cloud")?.phases(8, false),
            train: get("train")?.phases(4, false),
            halo: get("halo")?,
            star: star.bake(),
            ray: ray.bake(),
        })
    }
}

pub struct Tick {
    /// UTC at which viewers see this frame, in seconds.
    pub t: f64,
    /// The plain clock, for the song's progress.
    pub real: f64,
    /// Counts frames, for movement that must not judder.
    pub n: u64,
    /// No music for a while.
    pub silent: bool,
}

pub struct Scene {
    pub ty: Type,
    pub stops: Vec<Stop>,
    pub posts: Posts,
    pub now: Now,
    art: Art,
    pub journey: Journey,
    show: Show,
    panel: Panel,
    pub window: Window,
    pub cards: Cards,
    pub scenes: Scenes,
    wall: Wall,
    /// Caption on a camera picture, drawn once.
    tag: Option<(String, Sprite)>,
    /// Bottom of the window; below it is the panel.
    floor: i32,
    brand: Sprite,
    meta: Option<Meta>,
    /// The song before, while it fades.
    old_meta: Option<Meta>,
    year: (Sprite, i32, i32),
    small_year: (Sprite, i32, i32),
    numerals: HashMap<(u32, u32), (Sprite, i32, i32)>,
    /// Frame count at which the last new track arrived.
    wave: Option<u64>,
    stripes: Vec<u64>,
    lost: f32,
    last_panel: f32,
    pub first_2027: Option<(i64, i64)>,
    pub cost: [f64; STAGES.len()],
}

/// The words on the left, drawn once per song: what stays, and the pages of the title.
struct Meta {
    fixed: Sprite,
    pages: Vec<Sprite>,
    since: u64,
}

impl Meta {
    fn draw(&self, f: &mut Frame, n: u64, opacity: f32) {
        f.sprite_op(&self.fixed, META.x0, META.y0, opacity);
        let t = (n - self.since) as f64 / k::FPS;
        let (page, into) = ((t / k::PAGE) as usize, t % k::PAGE);
        let count = self.pages.len();
        // One page leaves before the next comes: two texts on top of each other read as neither.
        let turn = if count > 1 { smooth(into / 0.25).max((t < k::PAGE) as u8 as f32) * (1.0 - smooth((into - (k::PAGE - 0.25)) / 0.25)) } else { 1.0 };
        f.sprite_op(&self.pages[page % count], META.x0, META.y0, opacity * turn);
    }
}

const META: Rect = Rect::new(40, 108, 690, 292);

impl Scene {
    pub fn new(assets: &Path) -> Result<Scene, String> {
        let stops = std::fs::read_to_string(assets.join("stops.json")).map_err(|e| format!("stops.json: {e}"))?;
        let stops = crate::schedule::parse_stops(&stops)?;
        let mut ty = Type::load(&assets.join("font.otf"))?;
        let year = ty.outlined(&[(0.0, k::YEAR.2, k::CREAM, "2027")], &[(k::OUTLINE, k::NAVY), (4, k::MELON)]);
        let small_year = ty.outlined(&[(0.0, 62.0, k::CREAM, "2027")], &[(k::OUTLINE, k::NAVY), (3, k::MELON)]);
        let mut brand = Frame::canvas(META.w(), 60);
        ty.draw(&mut brand, (k::BRAND.0 - META.x0) as f32, k::BRAND.1 - META.y0, k::BRAND.2, "R/a/dio", k::MELON);
        let brand = brand.bake();
        let scenes = Scenes::new(&mut ty, &stops);
        Ok(Scene {
            art: Art::load(&assets.join("layers"))?,
            journey: Journey::load(&assets.join("layers"), &stops, &mut ty)?,
            ty,
            stops,
            posts: Posts::default(),
            now: Now::default(),
            show: Show::default(),
            panel: Panel::default(),
            brand,
            meta: None,
            old_meta: None,
            year,
            numerals: HashMap::new(),
            window: Window::new(Sources::None),
            cards: Cards::default(),
            scenes,
            wall: Wall::default(),
            small_year,
            tag: None,
            floor: k::PLINTH_Y,
            wave: None,
            stripes: Vec::new(),
            lost: 0.0,
            last_panel: 0.0,
            first_2027: None,
            cost: [0.0; STAGES.len()],
        })
    }

    pub fn event(&mut self, e: Event, tick: &Tick) {
        match e {
            Event::Now(n) => {
                let n = self.scenes.station(n);
                self.song(n, tick);
            }
            Event::Scene(i) => {
                if let Some(n) = self.scenes.event(i, tick.t, &mut self.ty) {
                    self.song(n, tick);
                }
            }
            Event::Post(p) => {
                let (id, no) = (p.id, p.no); // anything that counts posts must leave out p.repeat
                if self.posts.add(p, tick.t, tick.real >= 1_798_761_600.0) {
                    self.first_2027 = Some((id, no));
                }
            }
            Event::Flags(f) => self.flags(f),
            Event::LiveSound(_) | Event::Lead(_) => {} // not a matter of the picture
            Event::Live(f) => self.window.set(f),
            Event::WallMax(n) => self.window.max = n.clamp(1, 4),
            Event::LiveGain(g) => self.window.gain_shift = g,
            Event::Photo(p) if self.scenes.has_print(p.id) => {} // shown large
            Event::Photo(p) => self.cards.add(p),
        }
    }

    fn song(&mut self, n: Now, tick: &Tick) {
        if new_track(&self.now, &n) {
            self.wave = Some(tick.n);
        }
        if (&n.title, &n.artist, &n.dj) != (&self.now.title, &self.now.artist, &self.now.dj) {
            self.old_meta = self.meta.take();
        }
        self.now = n;
    }

    fn flags(&mut self, f: Flags) {
        self.scenes.set_flags(f);
        self.posts.set_flags(f);
    }

    /// One frame of picture; sounds that are due go to the mixer. Returns true if the board changed.
    pub fn draw(&mut self, f: &mut Frame, tick: &Tick, sig: &Signals, mixer: &mut Mixer) -> bool {
        let t = tick.t;
        let m = moment(&self.stops, t);
        self.journey.step(tick);
        self.show.step(t, &self.stops, sig.hit, sig.bass, mixer);
        self.posts.lower = self.window.wall() && self.window.tiles.len() > 2;
        let ground = match self.window.view {
            View::Scenery => Ground::Scenery,
            _ if self.window.wall() => Ground::Wall,
            _ => Ground::Camera,
        };
        // Doors of a tile or a column count as well: a scene begins only when nothing moves.
        let moving = if self.window.still() { 0.0 } else { self.window.doors().max(0.01) };
        let look = scenes::Look { t, ground, card: self.cards.showing(), doors: moving };
        self.scenes.step(look, &mut self.ty, &scenes::Art { night: &self.art.sky[0] }, mixer);
        self.window.hold = self.scenes.holds_window();
        if self.scenes.posts() == scenes::Posts::Flying {
            self.posts.step(t, &mut self.ty);
        }
        self.lost += (if tick.silent { 1.0 } else { -1.0f32 } / 45.0).clamp(-self.lost, 1.0 - self.lost);
        if sig.hit && self.stripes.last().is_none_or(|n| (tick.n - n) as f64 / k::FPS >= k::STRIPE_GAP) {
            self.stripes.push(tick.n);
        }
        self.stripes.retain(|n| tick.n - n < 48);
        if self.wave.is_some_and(|n| tick.n - n > 90) {
            self.wave = None;
        }

        let mut clock = Instant::now();
        let mut lap = |cost: &mut [f64], i: usize| {
            let now = Instant::now();
            cost[i] += (now - clock).as_secs_f64();
            clock = now;
        };
        let idle = self.window.idle();
        let panel = self.window.panel.max(self.scenes.panel());
        self.floor = if panel >= 1.0 { k::SILL.0 } else { k::PLINTH_Y };
        let live = self.window.view == View::Live;
        f.set_clip(self.area());
        if self.scenes.draw_full(f) {
            lap(&mut self.cost, 0);
        } else if live {
            let wall = self.window.wall();
            if !self.scenes.draw_held(f) {
                if wall {
                    self.wall.draw(f, &mut self.ty, &self.window);
                } else if let Some(p) = self.window.tiles.first().and_then(|t| self.window.picture(t)) {
                    crate::yuv::blit(p, k::LIVE_W, k::LIVE_H, &mut f.px, k::W, 0, 0, f.clip);
                }
                self.scenes.draw_behind(f);
            }
            lap(&mut self.cost, 0);
            self.camera_midnight(f, t, &m);
            if !wall && self.scenes.captions() {
                self.caption(f, false);
            }
            self.scenes.draw_front(f, &mut self.ty);
            lap(&mut self.cost, 3);
        } else {
            if !self.scenes.draw_held(f) {
                self.sky(f, tick, &m, sig);
                lap(&mut self.cost, 0);
                self.journey.behind(f, tick, &self.stops, self.floor);
                f.set_clip(self.area());
                lap(&mut self.cost, 1);
                self.train(f, tick, sig);
                self.journey.front(f, tick);
                self.scenes.draw_behind(f);
            }
            lap(&mut self.cost, 2);
            if m.phase == Phase::Final60 && m.to_go <= 10.0 {
                self.numeral(f, m.to_go);
            }
            self.show.draw_streamers(f, t, if self.window.view == View::Scenery { Rect::incl(36, 108, 722, 401) } else { Rect::new(0, 0, 0, 0) });
            year(f, &m, &self.year, k::YEAR.0, k::YEAR.1);
            lap(&mut self.cost, 3);
            if self.window.view == View::Scenery {
                self.type_block(f, tick, sig);
                let calm = m.phase == Phase::Ordinary || (m.phase == Phase::Between && m.to_go >= CLEAR);
                let busy = !idle;
                self.cards.step(tick.n, calm && !busy && self.scenes.card_may(), busy, &mut self.ty);
                self.cards.draw(f, tick.n);
            } else if self.scenes.captions() {
                self.caption(f, true);
            }
            self.scenes.draw_front(f, &mut self.ty);
        }
        if self.scenes.posts() == scenes::Posts::Behind {
            self.posts.draw(f);
            f.set_clip(self.area());
        }
        doors(f, self.window.doors().max(self.scenes.doors()));
        if self.scenes.posts() == scenes::Posts::Flying {
            self.posts.draw(f);
        }
        lap(&mut self.cost, 4);
        let b = Board::of(&self.stops, &m, &self.now, tick.real);
        let mut changed = false;
        if panel < 1.0 {
            if panel > 0.0 {
                self.panel.reset();
            }
            changed = self.panel.board(f, &mut self.ty, &b);
        }
        if panel > 0.0 {
            changed |= self.panel.compact(f, &mut self.ty, &b, &self.now, self.lost > 0.5, tick.n, panel, self.last_panel < 1.0 || self.scenes.words_changed());
            if changed {
                self.scenes.draw_words(f, &mut self.ty, panel);
            }
        }
        self.last_panel = panel;
        f.unclip();
        lap(&mut self.cost, 5);
        changed
    }

    /// The part of the picture that belongs to the window.
    fn area(&self) -> Rect {
        Rect::new(0, 0, k::W, self.floor)
    }

    /// Countdown and fireworks around a camera picture, leaving its middle free.
    fn camera_midnight(&mut self, f: &mut Frame, t: f64, m: &Moment) {
        f.set_clip(Rect::new(0, 0, k::W, 449));
        self.show.draw_edges(f, t, &self.art.halo);
        self.show.draw_streamers(f, t, Rect::incl(180, 110, 1100, 360));
        f.set_clip(self.area());
        if m.phase == Phase::Final60 && m.to_go <= 10.0 {
            f.disc(1145.0, 204.0, 74.0, k::NAVY, 1.0);
            f.disc(1145.0, 204.0, 70.0, k::PEACH, 1.0);
            let n = m.to_go.ceil().clamp(1.0, 10.0);
            let size = 88.0 * (0.94 + 0.06 * smooth((n - m.to_go) / 0.16));
            self.ty.draw_mid(f, 1145.0, 236, size, &n.to_string(), k::NAVY);
        }
        if self.window.wall() {
            year(f, m, &self.small_year, 640, 153);
        } else {
            year(f, m, &self.year, 1010, 423);
        }
    }

    fn caption(&mut self, f: &mut Frame, away: bool) {
        let name = if away { "RECONNECTING".to_string() } else { self.window.tiles.first().map(|t| t.feed.caption.clone()).unwrap_or_default() };
        if self.tag.as_ref().is_none_or(|t| t.0 != name) {
            let r = Rect::incl(25, 390, 414, 447);
            let mut c = Frame::canvas(r.w(), r.h());
            let all = c.clip;
            c.round_rect(all, 14, k::NAVY);
            let text = self.ty.clean(&name);
            let line = match (away, text.is_empty()) {
                (true, _) => format!("●  {text}"),
                (_, true) => "●  LIVE".into(),
                _ => format!("●  LIVE  /  {text}"),
            };
            let (s, px) = self.ty.line(&line, (0, 0, 28.0, 350.0), 21.0);
            self.ty.draw(&mut c, (44 - r.x0) as f32, 429 - r.y0, px, &s, if away { k::LILAC } else { k::MINT });
            self.tag = Some((name, c.bake()));
        }
        f.sprite(&self.tag.as_ref().unwrap().1, 25, 390);
    }

    /// Everything behind the place in the window. Left of the shade only its solid colour shows.
    fn sky(&mut self, f: &mut Frame, tick: &Tick, m: &Moment, sig: &Signals) {
        let (sx, sy) = k::SHADE;
        let right = Rect::new(sx, 0, k::W - sx, self.floor);
        f.fill(Rect::new(0, 0, sx, sy), k::NIGHT);
        let a = -m.to_go;
        let dawn = if m.phase == Phase::Sunrise { smooth((a - k::HOLD_SMALL) / 10.0) * (1.0 - smooth((a - k::SUNSET_AT) / 10.0)) } else { 0.0 };
        for y in 0..self.floor {
            let x0 = if y < sy { sx } else { 0 };
            let o = (y * k::W) as usize;
            let span = o + x0 as usize..o + k::W as usize;
            let row = f.row(y, x0, k::W);
            match dawn {
                0.0 => row.copy_from_slice(&self.art.sky[0].px[span]),
                1.0 => row.copy_from_slice(&self.art.sky[1].px[span]),
                d => lerp_row(row, &self.art.sky[0].px[span.clone()], &self.art.sky[1].px[span], (d * 256.0) as u32),
            }
        }

        f.set_clip(right);
        let mut stars = 1.0 - dawn;
        if m.phase == Phase::Final60 {
            stars *= 1.0 - 0.5 * smooth((30.0 - m.to_go) / 2.0);
        } else if m.phase == Phase::Arrival {
            stars *= 0.5 + 0.5 * smooth(a / 2.0);
        }
        if stars > 0.0 {
            for (i, (x, y)) in k::STARS.iter().enumerate() {
                let o = 0.65 + 0.2 * ((tick.n as f64 / k::FPS + i as f64) as f32 % std::f32::consts::TAU).sin() + 0.15 * sig.treble;
                f.sprite_op(&self.art.star, x - 3, y - 3, o * stars);
                if i % 6 == 0 {
                    f.sprite_op(&self.art.ray, x - 8, y - 9, o * stars);
                }
            }
        }

        self.journey.sky(f, tick);

        // Moon, lower and warmer as the sun.
        let y4 = ((k::MOON.1 as f32 + (k::MOON.2 - k::MOON.1) as f32 * dawn) * 4.0).round() as i32;
        let (y, frac) = (y4 / 4, (y4 % 4) as usize);
        let pulse = 0.1 + 0.55 * sig.bass + 0.25 * sig.beat;
        f.sprite_add(&self.art.glow, k::MOON.0 - 79, y - 79, pulse);
        f.sprite(&self.art.moon[0][frac], k::MOON.0, y);
        if dawn > 0.0 {
            f.sprite_op(&self.art.moon[1][frac], k::MOON.0, y, dawn);
        }
        if m.phase == Phase::Arrival && m.big {
            f.sprite_op(&self.art.veil, k::MOON.0, k::MOON.1, smooth(a / 0.45) * (1.0 - smooth((a - 66.0) / 4.0)));
        }

        let s = tick.n as f64 / k::FPS;
        f.strip(&self.art.cloud, s * k::CLOUD.1, k::CLOUD.0);
        f.set_clip(k::SKY_CLIP);
        self.show.draw_shells(f, tick.t, &self.art.halo);
    }

    fn train(&mut self, f: &mut Frame, tick: &Tick, sig: &Signals) {
        let come = |n: u64| self.journey.travelled(n, tick.t - (tick.n - n) as f64 / k::FPS);
        let travelled = come(tick.n);
        let part = self.journey.part(tick.n, tick.t);
        let train = &self.art.train[part];
        let len = train.w as i64;
        let y = k::TRAIN.0;
        let mut x = -(travelled.rem_euclid(len)) as i32;
        while x < k::W {
            f.sprite(train, x, y);
            x += len as i32;
        }
        let idle = tick.n as f32 / 30.0;
        let first = travelled.div_euclid(k::CAR as i64);
        for i in 0..11 {
            let car = first + i;
            let cx = (car * k::CAR as i64 - travelled) as i32;
            // A new song runs through the cars once, front to back.
            let gold = self.wave.map_or(0.0, |n| {
                let start = come(n).div_euclid(k::CAR as i64); // the car that was leftmost then
                let a = (tick.n - n) as f64 / k::FPS - (car - start) as f64 * 0.14;
                smooth(a / 0.12) * (1.0 - smooth((a - 0.33) / 0.12))
            });
            let base = if car.rem_euclid(2) == 0 { k::MINT } else { k::CREAM };
            for w in 0..7 {
                let j = (car.rem_euclid(6) * 7 + w) as usize;
                let band = sig.band[32 * j / k::WINDOWS];
                let sleepy = 0.12 + 0.12 * (idle * 1.3 - (i as f32 * 7.0 + w as f32) * 0.35).sin();
                let level = band.max(self.lost * sleepy);
                let h = (5.0 + 14.0 * level + 4.0 * sig.bass * (1.0 - self.lost)).min(19.0);
                let c = mix(base, k::GOLD, gold);
                window(f, cx + 9 + w as i32 * 20, part, 435.0, h + (19.0 - h) * gold, c);
            }
        }
        // Light spilling from the cars, and a flash of it running back along the train on each beat.
        f.set_clip(Rect { y0: 400, ..self.area() });
        for i in 0..10 {
            let cx = ((first + i) * k::CAR as i64 - travelled) as i32 + 79;
            f.sprite_add(&self.art.halo, cx - 32, 426 - 32, 0.05 + 0.18 * sig.bass + 0.12 * sig.beat);
        }
        for n in &self.stripes {
            let c = 1330.0 - 1850.0 * (tick.n - n) as f32 / 30.0;
            for y in 442..447 {
                let o = (y * k::W) as usize;
                for x in ((c - 120.0) as i32).max(0)..((c + 120.0) as i32).min(k::W) {
                    f.plot(o + x as usize, k::PEACH, 0.95 * (1.0 - (x as f32 - c).abs() / 120.0));
                }
            }
        }
        f.set_clip(self.area());
    }

    /// 10 to 1 on the moon, in front of the landmark.
    fn numeral(&mut self, f: &mut Frame, to_go: f64) {
        let n = to_go.ceil().clamp(1.0, 10.0) as u32;
        let step = (((n as f64 - to_go) / 0.16).clamp(0.0, 1.0) * 5.0).round() as u32;
        let ty = &mut self.ty;
        let (s, _, dy) = self.numerals.entry((n, step)).or_insert_with(|| {
            let size = k::NUMERAL.2 * (0.94 + 0.06 * smooth(step as f64 / 5.0));
            ty.outlined(&[(0.0, size, k::NAVY, &n.to_string())], &[(k::OUTLINE, k::PEACH)])
        });
        f.sprite(s, k::NUMERAL.0 - s.w / 2, k::NUMERAL.1 + *dy);
        if self.numerals.len() > 80 {
            self.numerals.clear();
        }
    }

    /// Station, DJ, song and the small spectrum that doubles as the song's progress.
    fn type_block(&mut self, f: &mut Frame, tick: &Tick, sig: &Signals) {
        if self.meta.is_none() {
            self.meta = Some(self.set_type(tick.n));
        }
        let m = self.meta.as_ref().unwrap();
        f.sprite(&self.brand, META.x0, META.y0);
        let a = (tick.n - m.since) as f64 / k::FPS;
        match &self.old_meta {
            Some(o) if a < 0.2 => o.draw(f, tick.n, 1.0 - smooth(a / 0.2)),
            Some(_) if a < 0.45 => m.draw(f, tick.n, smooth((a - 0.2) / 0.25)),
            _ => {
                m.draw(f, tick.n, 1.0);
                self.old_meta = None;
            }
        }
        let (bx, by, step) = k::BARS;
        let done = progress(&self.now, tick.real).map_or(32, |p| (32.0 * p) as i32);
        for j in 0..32 {
            let h = 4.0 + 30.0 * sig.band[j as usize];
            let (x, up) = ((bx + step * j) as f32 + 2.0, h / 2.0 - 2.0);
            let c = if j < done { k::MELON } else { k::BAR_REST };
            f.stroke((x, by as f32 + 0.5 - up), (x, by as f32 + 0.5 + up), 4.0, c, 1.0 - self.lost);
        }
        if self.lost > 0.0 {
            let breathe = 0.75 + 0.25 * (tick.n as f32 / 30.0 * 1.6).sin();
            let c = mix(k::NIGHT, k::LILAC, self.lost * breathe);
            f.fill(Rect::new(bx, by - 18, 224, 36), k::NIGHT);
            self.ty.draw(f, bx as f32, by + 8, 22.0, "still travelling…", c);
        }
    }

    fn set_type(&mut self, n: u64) -> Meta {
        let mut f = Frame::canvas(META.w(), META.h());
        let ty = &mut self.ty;
        let put = |ty: &mut Type, f: &mut Frame, s: &str, x: i32, y: i32, px: f32, c: Px| {
            ty.draw(f, (x - META.x0) as f32, y - META.y0, px, s, c);
        };
        let dj = ty.clean(&self.now.dj);
        if !dj.is_empty() {
            let (s, px) = ty.line(&format!("DJ  {dj}"), k::DJ, k::DJ_MIN);
            put(ty, &mut f, &s, k::DJ.0, k::DJ.1, px, k::LILAC);
        }
        let artist = ty.clean(&self.now.artist);
        let (s, px) = ty.line(&artist, k::ARTIST, k::ARTIST_MIN);
        put(ty, &mut f, &s, k::ARTIST.0, k::ARTIST.1, px, k::MELON);
        let title = ty.clean(&self.now.title);
        let pages = ty.title(&title, &k::TITLE).into_iter().map(|lines| {
            let mut f = Frame::canvas(META.w(), META.h());
            for l in lines {
                put(ty, &mut f, &l.text, k::TITLE_LOW.0, l.y, l.px, k::CREAM);
            }
            f.bake()
        });
        Meta { pages: pages.collect(), fixed: f.bake(), since: n }
    }

    pub fn state(&self, t: f64) -> (Moment, usize) {
        (moment(&self.stops, t), self.posts.waiting())
    }
}

/// 2027 for a big arrival, (x, y) is the middle of its baseline.
fn year(f: &mut Frame, m: &Moment, year: &(Sprite, i32, i32), x: i32, y: i32) {
    if m.phase == Phase::Arrival && m.big {
        let a = -m.to_go;
        let alpha = smooth(a / 0.4) * (1.0 - smooth((a - 68.0) / 2.0));
        let rise = (1.0 - smooth(a / 0.4)) * 14.0;
        let (s, _, dy) = year;
        f.sprite_op(s, x - s.w / 2, y + dy + rise as i32, alpha);
    }
}


/// Two train doors, closed at 1. They cover the window and nothing below it.
fn doors(f: &mut Frame, closed: f32) {
    if closed <= 0.0 {
        return;
    }
    let half = k::W / 2;
    let edge = (half as f32 * closed).round() as i32;
    f.set_clip(Rect::new(0, 0, k::W, k::SILL.0));
    for (x, lead) in [(edge - half, edge - 8), (k::W - edge, k::W - edge)] {
        f.fill(Rect::new(x, 0, half, k::SILL.0), k::NAVY);
        for pane in [Rect::new(x + 70, 126, 220, 230), Rect::new(x + 350, 126, 220, 230)] {
            f.round_rect(pane, 26, k::NIGHT);
        }
        f.fill(Rect::new(lead, 0, 8, k::SILL.0), k::MINT);
    }
}

/// One lit train window growing from its sill, with a soft top edge so it moves smoothly.
/// `part` moves it right by quarters of a pixel.
fn window(f: &mut Frame, x: i32, part: usize, bottom: f32, h: f32, c: Px) {
    let top = bottom - h;
    let whole = top.ceil() as i32;
    let rest = part as f32 / 4.0;
    for (x, w, a) in [(x, 1, 1.0 - rest), (x + 1, 14, 1.0), (x + 15, 1, rest)] {
        f.fill_a(Rect { x0: x, y0: whole, x1: x + w, y1: bottom as i32 }, c, a);
        f.fill_a(Rect::new(x, whole - 1, w, 1), c, (whole as f32 - top) * a);
    }
}

/// Played part of the song, or None while a DJ is live and nobody knows the length.
pub fn progress(n: &Now, real: f64) -> Option<f64> {
    (n.start > 0.0 && n.end > n.start).then(|| ((real - n.start) / (n.end - n.start)).clamp(0.0, 1.0))
}

/// A different song, as opposed to a corrected spelling.
pub fn new_track(old: &Now, new: &Now) -> bool {
    if old.title.is_empty() && old.artist.is_empty() {
        return false; // the first thing we hear about
    }
    let key = |n: &Now| (n.title.to_lowercase() + &n.artist.to_lowercase()).chars().filter(|c| c.is_alphanumeric()).collect::<Vec<_>>();
    let (a, b) = (key(old), key(new));
    if a == b {
        return false;
    }
    if (old.start - new.start).abs() > 5.0 && old.start > 0.0 && new.start > 0.0 {
        return true;
    }
    // Same start: a new song only if the text is mostly different.
    let same = a.iter().zip(&b).take_while(|(x, y)| x == y).count() + a.iter().rev().zip(b.iter().rev()).take_while(|(x, y)| x == y).count();
    same * 2 < a.len().max(b.len())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn now(title: &str, start: f64) -> Now {
        Now { title: title.into(), artist: "Someone".into(), start, end: start + 200.0, ..Default::default() }
    }

    #[test]
    fn new_songs_are_told_from_corrections() {
        assert!(new_track(&now("Night Train", 1000.0), &now("Morning Sun", 1200.0)));
        assert!(!new_track(&now("Night Train", 1000.0), &now("Nigth Train", 1000.0)));
        assert!(!new_track(&now("Night Train", 1000.0), &now("Night Train", 1300.0)));
        assert!(new_track(&now("Night Train", 0.0), &now("Another Thing Entirely Different", 0.0)));
        assert!(!new_track(&Now::default(), &now("Night Train", 1000.0)));
    }

    #[test]
    fn live_sets_have_no_progress() {
        let n = Now { start: 1000.0, end: 1000.0, ..Default::default() };
        assert_eq!(progress(&n, 1100.0), None);
        assert_eq!(progress(&Now { end: 1200.0, ..n.clone() }, 1100.0), Some(0.5));
        assert_eq!(progress(&Now { end: 1200.0, ..n }, 5000.0), Some(1.0));
        assert_eq!(progress(&Now::default(), 5000.0), None);
    }
}
