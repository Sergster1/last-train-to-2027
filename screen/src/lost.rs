//! "Signal lost": the station is silent and our own backup music plays. A calm, honest line instead of an alarm.
//! DESIGN3.md, "Signal lost".
//!
//! The player of that music tells us through run/backup.json: {"on":true,"title":"...","artist":"..."}. No file, or anything
//! but "on":true, means the station is back.

use crate::consts::{self as k, smooth};
use crate::data::Now;
use crate::gfx::{Frame, Rect, Sprite};
use crate::text::Type;
use serde_json::Value;

pub const FULL: &str = "Signal lost  ·  Backup music";
const SHORT: &str = "Backup music";
const PLATE: Rect = Rect::incl(742, 328, 1253, 390);

#[derive(Clone, Debug, PartialEq, Default)]
pub struct Backup {
    pub title: String,
    pub artist: String,
}

pub fn parse(s: &str) -> Option<Backup> {
    let v: Value = serde_json::from_str(s).ok()?;
    let word = |k: &str| v[k].as_str().unwrap_or("").chars().take(600).collect();
    (v["on"] == true).then(|| Backup { title: word("title"), artist: word("artist") })
}

pub struct Lost {
    on: Option<Backup>,
    /// What the station said last.
    station: Now,
    plate: f64,
    fresh: bool,
    art: Sprite,
    names: [Sprite; 2],
}

impl Lost {
    pub fn new(ty: &mut Type) -> Lost {
        let mut f = Frame::canvas(PLATE.w(), PLATE.h());
        f.round_rect(f.clip, 14, k::NAVY);
        let (s, px) = ty.line(FULL, (0, 0, 31.0, 475.0), 20.0);
        ty.draw_mid(&mut f, (998 - PLATE.x0) as f32, 370 - PLATE.y0, px, &s, k::GOLD);
        let mut name = |s: &str, px: f32, c| {
            let mut f = Frame::canvas(224, 50);
            let px = ty.fit(s, px, 10.0, 214.0);
            ty.draw(&mut f, 0.0, 35, px, s, c);
            f.bake()
        };
        let names = [name("Local set", 31.0, k::LILAC), name(SHORT, 28.0, k::GOLD)];
        Lost { on: None, station: Now::default(), plate: 0.0, fresh: true, art: f.bake(), names }
    }

    pub fn on(&self) -> bool {
        self.on.is_some()
    }

    /// The song to show: the station's, or ours while it is silent.
    pub fn now(&self) -> Now {
        match &self.on {
            None => self.station.clone(),
            Some(b) => {
                let known = b.title.chars().any(|c| !c.is_whitespace() && !c.is_control());
                Now {
                    title: if known { b.title.clone() } else { SHORT.into() },
                    artist: if known { b.artist.clone() } else { String::new() },
                    listeners: self.station.listeners,
                    ..Now::default()
                }
            }
        }
    }

    pub fn station(&mut self, n: Now) -> Now {
        self.station = n;
        self.now()
    }

    pub fn set(&mut self, b: Option<Backup>) -> Now {
        self.on = b;
        self.now()
    }

    /// `covered`: something else needs the place of the plate.
    pub fn step(&mut self, covered: bool) {
        let want = self.on() && !covered;
        let step = 1.0 / (0.45 * k::FPS);
        self.plate = if self.fresh { want as u8 as f64 } else { (self.plate + if want { step } else { -step }).clamp(0.0, 1.0) };
        self.fresh = false;
    }

    /// In the landscape's layout; beside a camera the panel says it.
    pub fn draw(&self, f: &mut Frame) {
        let s = smooth(self.plate);
        f.sprite_op(&self.art, PLATE.x0, PLATE.y0 + ((1.0 - s) * 12.0).round() as i32, s);
        if self.on() {
            let short = smooth((0.5 - self.plate) * 4.0);
            f.sprite_op(&self.names[0], k::DJ.0, k::DJ.1 - 35, 1.0 - short);
            f.sprite_op(&self.names[1], k::DJ.0, k::DJ.1 - 35, short);
        }
    }
}
