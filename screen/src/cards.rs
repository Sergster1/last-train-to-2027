//! Postcards: still photos from the group, shown now and then between midnights.

use crate::consts::{self as k, smooth};
use crate::data::{Photo, CARD_H, CARD_W};
use crate::gfx::{Frame, Rect, Sprite};
use crate::text::Type;
use std::collections::VecDeque;

const FRAME: Rect = Rect::incl(746, 111, 1254, 456);
const SLIDE: f64 = 0.65;
const HOLD: f64 = 9.0;
/// Seconds between the starts of two cards, and the quiet time kept before a midnight.
const APART: f64 = 120.0;
pub const CLEAR: f64 = 75.0;
const KEEP: usize = 12;

#[derive(Default)]
pub struct Cards {
    queue: VecDeque<Photo>,
    /// The card on show and the frame it started at.
    on: Option<(Photo, Sprite, u64)>,
    last: Option<u64>,
}

impl Cards {
    pub fn add(&mut self, p: Photo) {
        self.queue.push_back(p);
        if self.queue.len() > KEEP {
            self.queue.pop_front();
        }
    }

    pub fn showing(&self) -> bool {
        self.on.is_some()
    }

    pub fn waiting(&self) -> usize {
        self.queue.len()
    }

    /// `allowed`: an ordinary moment with no camera. `busy`: a camera needs the window now.
    pub fn step(&mut self, n: u64, allowed: bool, busy: bool, ty: &mut Type) {
        if busy {
            if let Some((p, ..)) = self.on.take() {
                self.queue.push_front(p); // seen only in part: once more later
                self.last = None;
            }
        }
        if self.on.as_ref().is_some_and(|(_, _, s)| (n - s) as f64 / k::FPS >= HOLD + 2.0 * SLIDE) {
            self.on = None;
        }
        let rested = self.last.is_none_or(|l| (n - l) as f64 / k::FPS >= APART);
        if allowed && !busy && rested && self.on.is_none() {
            if let Some(p) = self.queue.pop_front() {
                let s = print(&p, ty);
                self.on = Some((p, s, n));
                self.last = Some(n);
            }
        }
    }

    pub fn draw(&self, f: &mut Frame, n: u64) {
        if let Some((_, s, start)) = &self.on {
            let a = (n - start) as f64 / k::FPS;
            let inside = smooth(a / SLIDE) * (1.0 - smooth((a - SLIDE - HOLD) / SLIDE));
            let x = k::W as f32 + (FRAME.x0 - k::W) as f32 * inside;
            f.sprite(s, x.round() as i32, FRAME.y0);
        }
    }
}

fn print(p: &Photo, ty: &mut Type) -> Sprite {
    let mut f = Frame::canvas(FRAME.w(), FRAME.h());
    let all = f.clip;
    f.round_rect(all, 14, k::CREAM);
    let (x, y) = (760 - FRAME.x0, 125 - FRAME.y0);
    for (i, row) in p.px.chunks_exact(CARD_W as usize).enumerate().take(CARD_H as usize) {
        f.row(y + i as i32, x, x + CARD_W).copy_from_slice(row);
    }
    let caption = ty.clean(&p.caption);
    let (s, px) = ty.line(&caption, (0, 0, 29.0, 468.0), 25.0);
    ty.draw(&mut f, (766 - FRAME.x0) as f32, 436 - FRAME.y0, px, &s, k::NAVY);
    f.bake()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn photo(id: i64) -> Photo {
        Photo { id, caption: "北口 / The midnight crew".into(), px: vec![k::MINT; (CARD_W * CARD_H) as usize] }
    }

    #[test]
    fn one_at_a_time_two_minutes_apart_and_a_camera_goes_first() {
        let mut ty = crate::text::tests::font();
        let mut c = Cards::default();
        (0..20).for_each(|i| c.add(photo(i)));
        assert_eq!(c.waiting(), 12);
        let mut starts = Vec::new();
        for n in 0..30 * 400 {
            let busy = (30 * 125..30 * 130).contains(&n); // while the second card is up
            c.step(n, true, busy, &mut ty);
            if let Some((p, _, s)) = &c.on {
                if starts.last() != Some(&(*s, p.id)) {
                    starts.push((*s, p.id));
                }
            }
        }
        assert_eq!(starts, [(0, 8), (3600, 9), (3900, 9), (7500, 10), (11100, 11)]);
        let mut f = Frame::new(1280, 720);
        (0..330).for_each(|n| c.draw(&mut f, 11100 + n));
    }

    #[test]
    fn nothing_starts_when_it_is_not_allowed() {
        let mut ty = crate::text::tests::font();
        let mut c = Cards::default();
        c.add(photo(1));
        (0..100).for_each(|n| c.step(n, false, false, &mut ty));
        assert_eq!(c.waiting(), 1);
    }
}
