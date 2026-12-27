//! Thread posts flying over the scene on two lanes.

use crate::consts as k;
use crate::data::{Flags, Post};
use crate::gfx::{Frame, Px, Sprite};
use crate::text::Type;
use std::collections::VecDeque;

struct Waiting {
    post: Post,
    since: f64,
    first: bool,
}

struct Flying {
    vrg: bool,
    no: i64,
    sprite: Sprite,
    dx: i32,
    dy: i32,
    width: f64,
    x: f64,
    /// Middle of the award, for the sparks of trips and better.
    award: Option<f64>,
    sparks: Option<u32>,
    fade: f32,
}

#[derive(Default)]
struct Lane {
    flying: VecDeque<Flying>,
    speed: f64, // 0..=2, between the three speeds
}

#[derive(Default)]
pub struct Posts {
    queue: [VecDeque<Waiting>; 2], // a, vrg
    lanes: [Lane; 2],
    idle: [f64; 2], // when each board last had something waiting
    shown: VecDeque<(bool, i64)>,
    flags: Flags,
    /// The lower lane runs further down, over the second row of a wall. It glides there.
    pub lower: bool,
    glide: f32,
    /// Somebody already won the first post of 2027.
    pub first_taken: bool,
}

/// "77" for 592348477, "" when the last digits differ.
pub fn repeats(no: i64) -> String {
    if no <= 0 {
        return String::new();
    }
    let s = no.to_string();
    let last = s.chars().last().unwrap();
    let n = s.chars().rev().take_while(|c| *c == last).count();
    if n >= 2 { last.to_string().repeat(n) } else { String::new() }
}

impl Posts {
    pub fn waiting(&self) -> usize {
        self.queue[0].len() + self.queue[1].len()
    }

    fn off(&self, vrg: bool) -> bool {
        self.flags.no_posts || if vrg { self.flags.no_vrg } else { self.flags.no_a }
    }

    pub fn set_flags(&mut self, f: Flags) {
        self.flags = f;
        for vrg in [false, true] {
            if self.off(vrg) {
                self.queue[vrg as usize].clear();
            }
        }
    }

    /// Takes a new post. Returns true when it is the first /vrg/ post of the new year.
    pub fn add(&mut self, post: Post, t: f64, new_year: bool) -> bool {
        let key = (post.vrg, post.no);
        if self.off(post.vrg) {
            return false;
        }
        if post.repeat {
            // Only into a gap, and not while the same one is still on its way.
            let here = self.queue.iter().flatten().any(|w| (w.post.vrg, w.post.no) == key)
                || self.lanes.iter().flat_map(|l| &l.flying).any(|f| post.no > 0 && (f.vrg, f.no) == key);
            if !here && self.waiting() < 6 {
                self.queue[post.vrg as usize].push_back(Waiting { post, since: t, first: false });
            }
            return false;
        }
        if post.no > 0 && self.shown.contains(&key) {
            return false;
        }
        self.shown.push_back(key);
        if self.shown.len() > 500 {
            self.shown.pop_front();
        }
        let first = post.vrg && new_year && !self.first_taken;
        self.first_taken |= first;
        // New posts go before the old ones that fill the gap.
        let q = &mut self.queue[post.vrg as usize];
        let at = q.iter().position(|w| w.post.repeat).unwrap_or(q.len());
        q.insert(at, Waiting { post, since: t, first });
        while self.waiting() > k::QUEUE {
            // Drop the oldest of both boards, but never the winner.
            let age = |q: &VecDeque<Waiting>| q.iter().find(|w| !w.first).map_or(f64::MAX, |w| w.since);
            let q = (age(&self.queue[1]) < age(&self.queue[0])) as usize;
            match self.queue[q].iter().position(|w| !w.first) {
                Some(i) => drop(self.queue[q].remove(i)),
                None => break,
            }
        }
        first
    }

    /// One frame of movement; launches what is due.
    pub fn step(&mut self, t: f64, ty: &mut Type) {
        self.glide = (self.glide + if self.lower { 1.0 } else { -1.0 } / 20.0).clamp(0.0, 1.0);
        for b in 0..2 {
            if !self.queue[b].is_empty() {
                self.idle[b] = t;
            }
        }
        let oldest = self.queue.iter().flatten().filter(|w| !w.post.repeat).map(|w| t - w.since).fold(0.0, f64::max);
        let want = if self.waiting() > k::CROWD { 2.0 } else if oldest > k::LATE { 1.0 } else { 0.0 };
        for l in 0..2 {
            let off = [self.off(false), self.off(true)];
            let lane = &mut self.lanes[l];
            lane.speed += (want - lane.speed).clamp(-1.0 / 60.0, 1.0 / 60.0);
            let i = lane.speed as usize;
            let (a, b) = (k::POST_SPEED[i], k::POST_SPEED[(i + 1).min(2)]);
            let px = a + (b - a) * crate::consts::smooth(lane.speed - i as f64) as f64;
            for p in &mut lane.flying {
                let before = p.x;
                p.x -= px;
                if off[p.vrg as usize] {
                    p.fade -= 1.0 / 9.0;
                }
                if let Some(a) = p.award {
                    if before + a > 640.0 && p.x + a <= 640.0 {
                        p.sparks = Some(0);
                    }
                }
                p.sparks = p.sparks.map(|n| n + 1);
            }
            lane.flying.retain(|p| p.x + p.width > -20.0 && p.fade > 0.0);
            if lane.flying.back().is_some_and(|p| p.x + p.width > k::NEXT_AT) {
                continue;
            }
            // Its own board first; a lane whose board has been quiet helps the other out.
            let other = 1 - l;
            let from = if !self.queue[l].is_empty() {
                l
            } else if !self.queue[other].is_empty() && t - self.idle[l] >= k::LEND {
                other
            } else {
                continue;
            };
            let w = self.queue[from].pop_front().unwrap();
            if let Some(p) = Flying::new(&w, ty) {
                self.lanes[l].flying.push_back(p);
            }
        }
    }

    pub fn draw(&self, f: &mut Frame) {
        let down = ((k::LANE_LOW - k::LANE_Y[1]) as f32 * crate::consts::smooth(self.glide as f64)).round() as i32;
        for (i, (lane, y)) in self.lanes.iter().zip(k::LANE_Y).enumerate() {
            let y = y + if i == 1 { down } else { 0 };
            f.set_clip(if i == 1 && down > 0 { crate::gfx::Rect::new(0, y - 43, k::W, 56) } else { k::LANE_CLIP });
            for p in &lane.flying {
                let x = p.x.round() as i32;
                f.sprite_op(&p.sprite, x + p.dx, y + p.dy, p.fade);
                if let (Some(n), Some(a)) = (p.sparks.filter(|n| *n < 18), p.award) {
                    let age = n as f32 / 30.0;
                    for j in 0..8 {
                        let (s, c) = (j as f32 * std::f32::consts::FRAC_PI_4).sin_cos();
                        let r = 34.0 + 55.0 * age;
                        f.disc(x as f32 + a as f32 + c * r * 1.5, y as f32 - 14.0 + s * r, 3.5, k::GOLD, (1.0 - age / 0.6) * p.fade);
                    }
                }
            }
        }
        f.unclip();
    }
}

impl Flying {
    fn new(w: &Waiting, ty: &mut Type) -> Option<Flying> {
        let text = ty.clean(&w.post.text);
        if text.is_empty() {
            return None;
        }
        let (tag, c): (&str, Px) = if w.post.vrg { ("/vrg/", k::MINT) } else { ("/a/", k::MELON) };
        let mut x = k::POST_BODY[w.post.vrg as usize] as f32;
        let mut runs = vec![(0.0, k::POST_SIZE, c, tag)];
        if w.first {
            runs.push((x, k::AWARD_SIZE, k::GOLD, "[FIRST 2027]"));
            x += ty.width("[FIRST 2027]", k::AWARD_SIZE) + 24.0;
        }
        runs.push((x, k::POST_SIZE, k::WHITE, &text));
        x += ty.width(&text, k::POST_SIZE);
        let digits = repeats(w.post.no);
        let badge = format!("[{digits}]");
        let mut award = None;
        if !digits.is_empty() {
            x += 24.0;
            runs.push((x, k::AWARD_SIZE, k::GOLD, &badge));
            let wide = ty.width(&badge, k::AWARD_SIZE);
            if digits.len() >= 3 && !w.post.repeat {
                award = Some((x + wide / 2.0) as f64);
            }
            x += wide;
        }
        let (sprite, dx, dy) = ty.outlined(&runs, &[(k::OUTLINE, k::NAVY)]);
        Some(Flying { vrg: w.post.vrg, no: w.post.no, sprite, dx, dy, width: x as f64, x: k::W as f64, award, sparks: None, fade: 1.0 })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn post(i: i64, vrg: bool) -> Post {
        Post { id: i, vrg, no: i * 10 + 1 + (i % 2), text: format!("post number {i}"), repeat: false }
    }

    #[test]
    fn dubs() {
        for (no, want) in [(592348444, "444"), (592345111, "111"), (5923455, "55"), (12, ""), (0, ""), (-11, ""), (7777777, "7777777")] {
            assert_eq!(repeats(no), want);
        }
    }

    #[test]
    fn a_burst_keeps_the_newest_forty_and_all_of_them_fly_in_order() {
        let mut ty = crate::text::tests::font();
        let mut p = Posts::default();
        for i in 1..=100 {
            p.add(post(i, i % 3 != 0), i as f64 * 0.001, false);
            assert!(p.waiting() <= 40);
        }
        assert!(p.queue.iter().flatten().all(|w| w.post.id > 60));
        let mut f = Frame::new(1280, 720);
        let mut n = 0;
        while p.waiting() > 0 || p.lanes.iter().any(|l| !l.flying.is_empty()) {
            n += 1;
            p.step(1.0 + n as f64 / 30.0, &mut ty);
            for l in &p.lanes {
                for w in l.flying.iter().collect::<Vec<_>>().windows(2) {
                    assert!(w[0].x + w[0].width < w[1].x, "posts overlap");
                }
            }
            if n % 50 == 0 {
                p.draw(&mut f);
            }
            assert!(n < 30 * 120, "too slow");
        }
    }

    #[test]
    fn each_post_once_and_switches_work() {
        let mut ty = crate::text::tests::font();
        let mut p = Posts::default();
        p.add(post(1, true), 0.0, false);
        p.add(post(1, true), 0.0, false);
        assert_eq!(p.waiting(), 1);
        p.step(0.0, &mut ty);
        p.add(post(2, true), 0.0, false);
        p.set_flags(Flags { no_vrg: true, ..Default::default() });
        assert_eq!(p.waiting(), 0);
        (0..20).for_each(|i| p.step(i as f64 / 30.0, &mut ty));
        assert!(p.lanes.iter().all(|l| l.flying.is_empty()));
        p.add(post(3, true), 0.0, false);
        p.add(post(4, false), 0.0, false);
        assert_eq!(p.waiting(), 1);
    }

    #[test]
    fn one_winner_of_the_first_post() {
        let mut p = Posts::default();
        assert!(!p.add(post(1, true), 0.0, false));
        assert!(!p.add(post(2, false), 0.0, true));
        assert!(p.add(post(3, true), 0.0, true));
        assert!(!p.add(post(4, true), 0.0, true));
    }

    #[test]
    fn repeats_cross_but_count_for_nothing() {
        let mut ty = crate::text::tests::font();
        let mut p = Posts::default();
        let again = |i: i64| Post { id: 1000 + i, repeat: true, ..post(i, true) };
        p.add(post(1, true), 0.0, false);
        let mut n = 0;
        let mut empty = |p: &mut Posts| {
            while p.waiting() > 0 || p.lanes.iter().any(|l| !l.flying.is_empty()) {
                n += 1;
                p.step(n as f64 / 30.0, &mut ty);
            }
            n as f64 / 30.0
        };
        let t = empty(&mut p);
        // Its number was seen before, and it crosses all the same; but it is not the first post of the year.
        assert!(!p.add(again(1), t, true) && !p.first_taken);
        assert_eq!(p.waiting(), 1);
        assert!(!p.add(again(1), t, true), "once at a time");
        assert_eq!(p.waiting(), 1);
        // A new post overtakes it and wins.
        assert!(p.add(post(2, true), t, true));
        assert_eq!(p.queue[1].iter().map(|w| w.post.repeat).collect::<Vec<_>>(), [false, true]);
        assert_eq!(p.shown.len(), 2);
        // Old posts never crowd out or hurry new ones.
        for i in 10..60 {
            p.add(again(i), t, true);
        }
        assert_eq!(p.waiting(), 6);
        empty(&mut p);
        // Three equal digits get their badge again, but no sparks.
        p.add(Post { no: 592345111, ..again(3) }, 0.0, true);
        p.step(0.0, &mut crate::text::tests::font());
        assert!(p.lanes[1].flying[0].award.is_none());
    }

    #[test]
    fn empty_posts_are_skipped() {
        let mut ty = crate::text::tests::font();
        let mut p = Posts::default();
        p.add(Post { text: "\u{200b}\u{202e} ".into(), ..post(1, true) }, 0.0, false);
        p.step(0.0, &mut ty);
        assert!(p.lanes[1].flying.is_empty());
    }
}
