//! Draws the party wall: up to four cameras with their names, the doors of single tiles and columns, and the golden
//! frame around the one that is pointed out. What is on the wall is decided in window.rs.

use crate::consts::{self as k, smooth};
use crate::gfx::{Frame, Rect, Sprite};
use crate::text::Type;
use crate::window::{Tile, Window};

const PLATE: (i32, i32) = (284, 45);

#[derive(Default)]
pub struct Wall {
    /// Name plates, plain and golden, by name.
    plates: Vec<(String, [Sprite; 2])>,
    word: Option<Sprite>,
}

impl Wall {
    pub fn draw(&mut self, f: &mut Frame, ty: &mut Type, w: &Window) {
        let area = f.clip;
        // Between the pictures.
        f.fill(Rect::new(636, 0, 8, k::SILL.0), k::NAVY);
        for t in &w.tiles {
            if t.r.y0 > 0 {
                f.fill(Rect::new(t.r.x0, t.r.y0 - 8, t.r.w(), 8), k::NAVY);
            }
        }
        self.plates.retain(|p| w.tiles.iter().any(|t| t.feed.caption == p.0));
        for t in &w.tiles {
            f.set_clip(t.r.and(area));
            let shown = t.shut < 1.0 && w.picture(t).is_some();
            if shown {
                crate::yuv::blit(w.picture(t).unwrap(), t.r.w(), t.r.h(), &mut f.px, k::W, t.r.x0, t.r.y0, f.clip);
            }
            self.closed(f, ty, t, shown);
            self.name(f, ty, t, w.glow(&t.feed.feed));
        }
        if let Some((left, c)) = w.column() {
            let r = Rect::new(if left { 0 } else { 644 }, 0, 636, k::SILL.0);
            f.set_clip(r.and(area));
            leaves(f, r, c, 1.0);
        }
        f.set_clip(area);
    }

    /// The doors of a tile whose camera is away.
    fn closed(&mut self, f: &mut Frame, ty: &mut Type, t: &Tile, shown: bool) {
        if t.shut <= 0.0 && shown {
            return;
        }
        let word = smooth((t.shut - 1.0) as f64 * 2.0);
        leaves(f, t.r, if shown { smooth(t.shut as f64) } else { 1.0 }, 1.0 - word);
        let s = self.word.get_or_insert_with(|| {
            let mut c = Frame::canvas(ty.width("RECONNECTING", 30.0) as i32 + 8, 44);
            ty.draw(&mut c, 4.0, 33, 30.0, "RECONNECTING", k::MINT);
            c.bake()
        });
        f.sprite_op(s, (t.r.x0 + t.r.x1 - s.w) / 2, (t.r.y0 + t.r.y1) / 2 + 11 - 33, word);
    }

    fn name(&mut self, f: &mut Frame, ty: &mut Type, t: &Tile, gold: f32) {
        if gold > 0.0 {
            let (b, r) = ((6.0 * gold).round() as i32, t.r);
            for side in [Rect { y1: r.y0 + b, ..r }, Rect { y0: r.y1 - b, ..r }, Rect { x1: r.x0 + b, ..r }, Rect { x0: r.x1 - b, ..r }] {
                f.fill(side, k::GOLD);
            }
        }
        let name = &t.feed.caption;
        let i = self.plates.iter().position(|p| p.0 == *name).unwrap_or_else(|| {
            let text = shorten(&ty.clean(name));
            let make = |ty: &mut Type, ground, ink| {
                let mut c = Frame::canvas(PLATE.0, PLATE.1);
                let all = c.clip;
                c.round_rect(all, 14, ground);
                let line = format!("●  {}", if text.is_empty() { "LIVE" } else { &text });
                let s = ty.ellipsize(&line, 28.0, 256.0);
                ty.draw(&mut c, 14.0, 32, 28.0, &s, ink);
                c.bake()
            };
            let both = [make(ty, k::NAVY, k::MINT), make(ty, k::GOLD, k::NAVY)];
            self.plates.push((name.clone(), both));
            self.plates.len() - 1
        });
        let [plain, golden] = &self.plates[i].1;
        let (x, y) = (t.r.x0 + 14, t.r.y1 - 56);
        if gold < 1.0 {
            f.sprite(plain, x, y);
        }
        f.sprite_op(golden, x, y, gold);
    }
}

/// At most 16 characters, the last one an ellipsis if any had to go.
fn shorten(s: &str) -> String {
    if s.chars().count() <= 16 {
        return s.to_string();
    }
    s.chars().take(15).collect::<String>().trim_end().to_string() + "…"
}

/// Two door leaves that meet in the middle of `r` when `closed` is 1. `edge` is how visible their mint edges are.
fn leaves(f: &mut Frame, r: Rect, closed: f32, edge: f32) {
    if closed <= 0.0 {
        return;
    }
    let half = r.w() / 2;
    let go = (half as f32 * closed).round() as i32;
    let pane = Rect::new(80, r.h() * 27 / 100, half - 160, r.h() * 46 / 100);
    for (x, lead) in [(r.x0 + go - half, r.x0 + go - 8), (r.x1 - go, r.x1 - go)] {
        f.fill(Rect::new(x, r.y0, half, r.h()), k::NAVY);
        if edge >= 1.0 {
            f.round_rect(Rect::new(x + pane.x0, r.y0 + pane.y0, pane.w(), pane.h()), 20, k::NIGHT);
        } else if edge > 0.0 {
            f.round_rect(Rect::new(x + pane.x0, r.y0 + pane.y0, pane.w(), pane.h()), 20, crate::gfx::mix(k::NAVY, k::NIGHT, edge));
        }
        f.fill_a(Rect::new(lead, r.y0, 8, r.h()), k::MINT, edge);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::data::{Cast, Feed};
    use crate::window::{layout, Sources, Window};

    #[test]
    fn names_are_cut_politely() {
        assert_eq!(shorten("Night Market"), "Night Market");
        assert_eq!(shorten("Sixteen letters!"), "Sixteen letters!");
        assert_eq!(shorten("The very long room name"), "The very long r…");
        assert_eq!(shorten("年越しパーティー会場はこちらですよ皆さん").chars().count(), 16);
    }

    #[test]
    fn every_part_of_the_window_is_drawn_and_nothing_below() {
        let mut ty = crate::text::tests::font();
        let rooms = std::sync::Arc::new(vec![Sprite::new(8, 4, vec![crate::gfx::rgb(0x336699); 32])]);
        for n in 2..=4 {
            let mut w = Window::new(Sources::Test(rooms.clone()));
            let mut feeds: Vec<Feed> = ["cam/1", "gone/2", "cam/3", "cam/4"][..n].iter().map(|f| Feed::new(f)).collect();
            feeds[0].caption = String::new();
            w.set(Cast { feeds, focus: None });
            let mut wall = Wall::default();
            let mut frame = Frame::new(k::W, k::H);
            for i in 0..420 {
                w.step(true, false);
                if w.wall() && i % 3 == 0 {
                    let hole = crate::gfx::rgb(0xff00ff);
                    frame.px.fill(hole);
                    frame.set_clip(Rect::new(0, 0, k::W, k::SILL.0));
                    wall.draw(&mut frame, &mut ty, &w);
                    let (top, rest) = frame.px.split_at((k::W * k::SILL.0) as usize);
                    assert!(top.iter().all(|p| *p != hole), "a hole with {n} at {i}");
                    assert!(rest.iter().all(|p| *p == hole), "drawn over the sill");
                }
            }
        }
        assert!((2..=4).all(|n| layout(n).iter().all(|r| r.x0 % 2 == 0 && r.y0 % 2 == 0 && r.w() % 2 == 0 && r.h() % 4 == 0)));
    }
}
