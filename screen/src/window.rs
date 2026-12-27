//! What the big window shows: the landscape, a camera or a wall of up to four, and the train doors that close and open
//! between them. Which cameras are wanted comes from outside; which are shown follows from what they really send.

use crate::consts::{self as k, smooth};
use crate::data::{Cast, Feed};
use crate::gfx::{Rect, Sprite};
use crate::live::{Broadcast, Hearing, Input, Size};
use std::sync::Arc;

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum View {
    /// The usual screen.
    Scenery,
    Live,
    /// Landscape in the camera's layout, while the feed is away.
    Waiting,
}

const CLOSE: f64 = 0.55;
const STALE: u32 = 30;
const GIVE_UP: u32 = 300;
/// Commands may come in quick turns, so nothing follows them at once. Frames an "off" must stand, frames a camera stays
/// at least, frames the landscape stays at least, and frames the source goes on running after an "off".
const OFF: u32 = 75;
const STAY: u32 = 240;
const REST: u32 = 300;
const WARM: u32 = 1800;
/// Frames the wall waits for cameras that have not come yet, before it opens without them.
const GATHER: u32 = 90;
/// Good frames in a row after which a camera that was given up may come back.
const PROOF: u32 = 150;
/// Doors of a column or a tile: frames to close or open, and frames between two columns.
const SPLIT: f32 = 10.5;
const BETWEEN: u32 = 15;
/// Never more sources than this at once: the server is small.
const MOST: usize = 8;

pub enum Sources {
    None,
    Command(String, Arc<Broadcast>),
    /// The first picture stands for any camera without a number.
    Test(Arc<Vec<Sprite>>),
}

/// One camera on show.
#[derive(Clone)]
pub struct Tile {
    pub feed: Feed,
    pub r: Rect,
    /// 0 its doors are open, 1 closed, 1.5 closed with the word RECONNECTING on them.
    pub shut: f32,
    away: bool,
}

/// Doors that close over one column of the wall only.
struct Split {
    n: u32,
    left: bool,
    /// The left column follows after the right one.
    more: bool,
    to: Vec<Feed>,
}

pub struct Window {
    sources: Sources,
    want: Vec<Feed>,
    inputs: Vec<Input>,
    pub view: View,
    /// The cameras on show; the first is the main room.
    pub tiles: Vec<Tile>,
    /// Frames into closing (to the next view) or opening.
    closing: Option<(u32, View, Vec<Feed>)>,
    opening: Option<(u32, f64)>,
    split: Option<Split>,
    /// 0 the board, 1 the compact panel beside a camera.
    pub panel: f32,
    away: u32,
    /// Frames the doors have been at rest, frames nobody has wanted a camera, and the sources kept for a return.
    rest: u32,
    off: u32,
    warm: (Vec<(String, Size)>, u32),
    /// Those of the wanted cameras that can be shown, and for how many frames the list has been the same.
    goal: Vec<Feed>,
    steady: u32,
    /// Cameras that were on show and stopped sending for too long.
    lost: Vec<String>,
    /// At most this many at once; less when the server is too busy.
    pub max: usize,
    focus: Option<(String, i64)>,
    told: bool,
    glow: Option<(String, u32)>,
    sound: Vec<f32>,
    pub gain_shift: f32,
    /// A scene of ours has the window (scenes.rs): change nothing underneath it.
    pub hold: bool,
}

/// Where `n` cameras stand.
pub fn layout(n: usize) -> &'static [Rect] {
    const L: i32 = 0;
    const R: i32 = 644;
    const ONE: [Rect; 1] = [Rect::new(0, 0, k::LIVE_W, k::LIVE_H)];
    const TWO: [Rect; 2] = [Rect::new(L, 0, 636, 456), Rect::new(R, 0, 636, 456)];
    const THREE: [Rect; 3] = [Rect::new(L, 0, 636, 456), Rect::new(R, 0, 636, 224), Rect::new(R, 232, 636, 224)];
    const FOUR: [Rect; 4] =
        [Rect::new(L, 0, 636, 224), Rect::new(R, 0, 636, 224), Rect::new(L, 232, 636, 224), Rect::new(R, 232, 636, 224)];
    match n {
        0 | 1 => &ONE,
        2 => &TWO,
        3 => &THREE,
        _ => &FOUR,
    }
}

fn size(r: Rect) -> Size {
    (r.w(), r.h())
}

fn arrange(feeds: &[Feed]) -> Vec<Tile> {
    feeds.iter().zip(layout(feeds.len())).map(|(f, r)| Tile { feed: f.clone(), r: *r, shut: 0.0, away: false }).collect()
}

fn same<'a>(a: impl IntoIterator<Item = &'a Feed>, b: impl IntoIterator<Item = &'a Feed>) -> bool {
    a.into_iter().map(|f| &f.feed).eq(b.into_iter().map(|f| &f.feed))
}

impl Window {
    pub fn new(sources: Sources) -> Window {
        Window {
            sources,
            want: Vec::new(),
            inputs: Vec::new(),
            view: View::Scenery,
            tiles: Vec::new(),
            closing: None,
            opening: None,
            split: None,
            panel: 0.0,
            away: 0,
            rest: REST,
            off: 0,
            warm: (Vec::new(), 0),
            goal: Vec::new(),
            steady: 0,
            lost: Vec::new(),
            max: 4,
            focus: None,
            told: false,
            glow: None,
            sound: vec![0.0; k::SAMPLES * 2],
            gain_shift: 0.0,
            hold: false,
        }
    }

    pub fn set(&mut self, cast: Cast) {
        // Only a caption changed: no need to close the doors for that.
        for t in &mut self.tiles {
            if let Some(w) = cast.feeds.iter().find(|w| w.feed == t.feed.feed) {
                t.feed.caption = w.caption.clone();
            }
        }
        if cast.focus != self.focus {
            // What stands in the file when we start was pointed out before.
            self.glow = cast.focus.as_ref().filter(|_| self.told).map(|f| (f.0.clone(), 0));
            self.focus = cast.focus;
        }
        self.told = true;
        self.away = 0;
        self.off = 0;
        self.lost.retain(|l| cast.feeds.iter().any(|f| f.feed == *l));
        self.want = cast.feeds;
    }

    fn input(&self, feed: &str, size: Size) -> Option<&Input> {
        self.inputs.iter().find(|i| i.feed == feed && i.size == size)
    }

    fn of(&self, t: &Tile) -> Option<&Input> {
        self.input(&t.feed.feed, size(t.r))
    }

    /// The last picture of a tile.
    pub fn picture(&self, t: &Tile) -> Option<&[u8]> {
        let i = self.of(t)?;
        (i.picture.len() == crate::yuv::size(i.size.0 as usize, i.size.1 as usize)).then_some(&i.picture)
    }

    /// 0 doors open, 1 closed.
    pub fn doors(&self) -> f32 {
        match (&self.closing, &self.opening) {
            (Some((n, ..)), _) => smooth(*n as f64 / k::FPS / CLOSE),
            (_, Some((n, secs))) => 1.0 - smooth(*n as f64 / k::FPS / secs),
            _ => 0.0,
        }
    }

    /// Doors over the left or right column of the wall, and how far they are closed.
    pub fn column(&self) -> Option<(bool, f32)> {
        let s = self.split.as_ref()?;
        let (n, u) = (s.n as f32, SPLIT.ceil());
        Some((s.left, if n <= u { smooth((n / SPLIT) as f64) } else { 1.0 - smooth(((n - u) / SPLIT) as f64) }))
    }

    /// 0 to 1: how golden the frame of a camera is.
    pub fn glow(&self, feed: &str) -> f32 {
        match &self.glow {
            Some((f, n)) if f == feed => smooth(*n as f64 / 9.0) * (1.0 - smooth((*n as f64 - 159.0) / 9.0)),
            _ => 0.0,
        }
    }

    pub fn wall(&self) -> bool {
        self.view == View::Live && self.tiles.len() > 1
    }

    pub fn idle(&self) -> bool {
        self.view == View::Scenery && self.closing.is_none() && self.opening.is_none() && self.panel == 0.0
    }

    /// Sources at work.
    pub fn running(&self) -> usize {
        self.inputs.len()
    }

    /// Nothing is moving.
    pub fn still(&self) -> bool {
        self.doors() == 0.0 && self.split.is_none()
    }

    fn close(&mut self, to: View, feeds: Vec<Feed>) {
        self.rest = 0;
        if self.want.is_empty() {
            self.warm = (self.tiles.iter().map(|t| (t.feed.feed.clone(), size(t.r))).collect(), WARM);
        }
        self.closing = Some((0, to, feeds));
    }

    fn alive(&self, feed: &str) -> bool {
        let good = self.inputs.iter().filter(|i| i.feed == feed && i.ready()).map(|i| i.good).max();
        if self.lost.iter().any(|l| l == feed) {
            return good.is_some_and(|g| g >= PROOF);
        }
        // A camera on show has ten seconds to come back.
        good.is_some() || (self.view == View::Live && self.tiles.iter().any(|t| t.feed.feed == feed))
    }

    /// Which cameras should be on show, judging by what arrives.
    fn plan(&mut self) {
        let gone: Vec<String> = self.tiles.iter().filter(|t| self.of(t).is_none_or(|i| i.age >= GIVE_UP)).map(|t| t.feed.feed.clone()).collect();
        for g in gone {
            // Right after a change of layout the picture may come from another size of the same camera.
            if !self.lost.contains(&g) && !self.inputs.iter().any(|i| i.feed == g && i.ready()) {
                self.lost.push(g);
            }
        }
        let goal: Vec<Feed> = self.want.iter().filter(|w| self.alive(&w.feed)).take(self.max).cloned().collect();
        self.steady = if same(&goal, &self.goal) { self.steady.saturating_add(1) } else { 0 };
        self.goal = goal;
        let lost: Vec<String> = self.lost.iter().filter(|l| !self.goal.iter().any(|g| g.feed == **l)).cloned().collect();
        self.lost = lost;
    }

    /// All that are wanted are there, or we have waited long enough for the rest.
    fn agreed(&self) -> bool {
        self.steady >= if self.goal.len() == self.want.len().min(self.max) { 15 } else { GATHER }
    }

    /// One camera is wanted or possible, and at most one is on show.
    fn single(&self) -> Option<&Feed> {
        if self.tiles.len() > 1 || (self.want.len() > 1 && self.goal.len() > 1) {
            return None;
        }
        self.goal.first().or(self.want.first())
    }

    /// Starts the sources that are needed and ends the others.
    fn supply(&mut self) {
        self.warm.1 = self.warm.1.saturating_sub(1);
        if self.warm.1 == 0 || (!self.want.is_empty() && !self.warm.0.iter().all(|w| self.want.iter().any(|f| f.feed == w.0))) {
            self.warm.0.clear();
        }
        let mut need: Vec<(Feed, Size)> = Vec::new();
        let mut add = |feeds: &[Feed]| need.extend(feeds.iter().zip(layout(feeds.len())).map(|(f, r)| (f.clone(), size(*r))));
        if let Some((.., to)) = &self.closing {
            add(to);
        }
        if let Some(s) = &self.split {
            add(&s.to);
        }
        if self.want.len() == 1 {
            add(&self.want);
        } else if self.agreed() {
            add(&self.goal);
        }
        need.extend(self.tiles.iter().map(|t| (t.feed.clone(), size(t.r))));
        // Wanted cameras we know nothing about yet, at the size they would have if all came.
        let all = layout(self.want.len().min(self.max));
        let mut count = 0;
        for f in &self.want {
            if count == self.max {
                break;
            }
            if !need.iter().any(|n| n.0.feed == f.feed) {
                need.push((f.clone(), size(all[count])));
            }
            count += !self.lost.contains(&f.feed) as usize;
        }
        let warm = &self.warm.0;
        let needed = |i: &Input| need.iter().any(|n| n.0.feed == i.feed && n.1 == i.size);
        // A camera in the wrong size stays until the right one is there: it is the proof that the camera sends.
        let there: Vec<String> = self.inputs.iter().filter(|i| needed(i) && i.ready()).map(|i| i.feed.clone()).collect();
        let proof = |i: &Input| self.goal.iter().any(|g| g.feed == i.feed) && !there.contains(&i.feed);
        self.inputs.retain(|i| needed(i) || proof(i) || warm.iter().any(|w| w.0 == i.feed && w.1 == i.size));
        let most = if self.want.len() <= 1 && self.tiles.len() <= 1 { 2 } else { MOST };
        for (f, size) in need {
            if self.input(&f.feed, size).is_none() && self.inputs.len() < most {
                match &self.sources {
                    Sources::None => {}
                    Sources::Command(t, past) => self.inputs.push(Input::command(&f, size, t, past.clone())),
                    Sources::Test(rooms) => self.inputs.push(Input::test(&f, size, rooms)),
                }
            }
        }
    }

    /// Moves every source on by a frame. Only the main room is heard; the one that follows it already listens in.
    fn tick(&mut self) {
        let main = self.tiles.first().map(|t| (t.feed.feed.clone(), size(t.r)));
        let next = self.goal.first().or(self.want.first()).map(|f| f.feed.clone());
        let mut spare = vec![0.0; if self.inputs.len() > 1 { k::SAMPLES * 2 } else { 0 }];
        let mut heard = false;
        for i in &mut self.inputs {
            let is_main = main.as_ref().is_some_and(|m| m.0 == i.feed && m.1 == i.size) || (main.is_none() && !heard);
            i.listen(is_main || main.as_ref().is_some_and(|m| m.0 == i.feed) || next.as_ref() == Some(&i.feed));
            if is_main {
                i.tick(&mut self.sound);
                heard = true;
            } else {
                spare.resize(k::SAMPLES * 2, 0.0);
                i.tick(&mut spare);
            }
        }
        if !heard {
            self.sound.fill(0.0);
        }
    }

    /// One frame. `calm` is false in the last seconds before a midnight: then the wall keeps its layout. `loud` tells
    /// whether the room is being heard. Returns the main room's raw sound and how open the window is for it.
    pub fn step(&mut self, calm: bool, loud: bool) -> (&[f32], f32) {
        self.plan();
        self.supply();
        self.tick();

        for i in 0..self.tiles.len() {
            let (age, ready) = self.of(&self.tiles[i]).map_or((9999, false), |i| (i.age, i.ready()));
            let wall = self.wall();
            let t = &mut self.tiles[i];
            t.away = wall && (age >= STALE || (t.away && !ready));
            t.shut = (t.shut + if t.away { 1.0 } else { -1.0 } / SPLIT).clamp(0.0, 1.5);
        }
        if let Some((_, n)) = &mut self.glow {
            *n += 1;
            if *n > 170 {
                self.glow = None;
            }
        }

        let compact = match (&self.closing, self.view) {
            (Some(_), _) => true, // until the landscape is back
            (None, View::Scenery) => self.opening.is_some(),
            _ => true,
        };
        self.panel = (self.panel + if compact { 1.0 / 8.0 } else { -1.0 / 9.0 }).clamp(0.0, 1.0);

        if let Some((n, to, feeds)) = &mut self.closing {
            *n += 1;
            if *n as f64 >= CLOSE * k::FPS {
                let (from, to, feeds) = (self.view, *to, std::mem::take(feeds));
                let secs = match (from, to) {
                    (_, View::Scenery) => 0.65,
                    (View::Scenery, _) => 0.85,
                    _ => 0.55,
                };
                self.view = to;
                self.tiles = arrange(&feeds);
                self.closing = None;
                self.opening = Some((0, secs));
            }
        } else if let Some((n, secs)) = &mut self.opening {
            *n += 1;
            if *n as f64 >= *secs * k::FPS {
                self.opening = None;
            }
        } else if self.split.is_some() {
            self.slide();
        } else if !self.hold {
            self.rest = self.rest.saturating_add(1);
            self.off = if self.want.is_empty() { self.off.saturating_add(1) } else { 0 };
            if self.tiles.len() > 1 || self.single().is_none() && !self.want.is_empty() {
                self.decide_wall(calm, loud);
            } else {
                self.decide();
            }
        }
        let mut open = if self.view == View::Live { 1.0 - self.doors() } else { 0.0 };
        if self.wall() {
            open *= 1.0 - self.tiles[0].shut.min(1.0);
            if let Some((true, c)) = self.column() {
                open *= 1.0 - c;
            }
        }
        (&self.sound, open)
    }

    /// The doors of one column: close, change what is behind them, open; then the other column.
    fn slide(&mut self) {
        let s = self.split.as_mut().unwrap();
        s.n += 1;
        let u = SPLIT.ceil() as u32;
        if s.n == u {
            let left = s.left;
            let keep = |r: &Rect| (r.x0 < 640) != left;
            let mut tiles: Vec<Tile> = self.tiles.drain(..).filter(|t| keep(&t.r)).collect();
            tiles.extend(arrange(&s.to).into_iter().filter(|t| !keep(&t.r)));
            // The main room stands at the top left and comes first.
            tiles.sort_by_key(|t| (t.r.y0, t.r.x0));
            self.tiles = tiles;
        }
        if s.n >= 2 * u + if s.more { BETWEEN } else { 0 } {
            if s.more {
                (s.n, s.left, s.more) = (0, true, false);
            } else {
                self.tiles = {
                    let to = arrange(&s.to);
                    let find = |t: &Tile| self.tiles.iter().find(|o| o.r == t.r && o.feed.feed == t.feed.feed).cloned();
                    to.into_iter().map(|t| find(&t).unwrap_or(t)).collect()
                };
                self.split = None;
                self.rest = 0;
            }
        }
    }

    /// With the doors at rest: is it time to change the view? One camera or none.
    fn decide(&mut self) {
        let want = self.single().cloned();
        let one = size(layout(1)[0]);
        let ready = want.as_ref().and_then(|w| self.input(&w.feed, one)).is_some_and(Input::ready);
        let shown = self.tiles.first().map(|t| t.feed.clone());
        let age = self.tiles.first().and_then(|t| self.of(t)).map_or(9999, |i| i.age);
        let other = want.as_ref().map(|w| &w.feed) != shown.as_ref().map(|s| &s.feed);
        let list = |f: Option<Feed>| f.into_iter().collect::<Vec<_>>();
        match self.view {
            View::Scenery if ready && self.rest >= REST => self.close(View::Live, list(want)),
            View::Live if want.is_none() && self.off >= OFF && self.rest >= STAY => self.close(View::Scenery, Vec::new()),
            View::Live if other && ready && self.rest >= STAY / 2 => self.close(View::Live, list(want)),
            View::Live if age >= STALE => {
                self.away = 0;
                self.close(View::Waiting, list(shown));
            }
            View::Waiting => {
                self.away += 1;
                if ready {
                    self.close(View::Live, list(want));
                } else if want.is_none() || self.away >= GIVE_UP - STALE {
                    self.close(View::Scenery, Vec::new());
                }
            }
            _ => {}
        }
    }

    /// The same for several cameras.
    fn decide_wall(&mut self, calm: bool, loud: bool) {
        if self.want.is_empty() {
            if self.off >= OFF && self.rest >= STAY {
                self.close(View::Scenery, Vec::new());
            }
            return;
        }
        if !calm || self.steady < 1 {
            return;
        }
        if self.goal.is_empty() {
            self.away = 0;
            let first = self.want[..1].to_vec();
            self.close(View::Waiting, first); // nobody left
            return;
        }
        if !self.agreed() || same(&self.goal, self.tiles.iter().map(|t| &t.feed)) {
            return;
        }
        let dead = self.tiles.iter().any(|t| self.lost.contains(&t.feed.feed));
        let rest = match self.view {
            View::Scenery => REST,
            View::Live if !dead => STAY / 2,
            _ => 0,
        };
        let to = layout(self.goal.len());
        let ready = |(f, r): (&Feed, &Rect)| self.input(&f.feed, size(*r)).is_some_and(Input::ready);
        if self.rest < rest || !self.goal.iter().zip(to).all(ready) {
            return;
        }
        let main = |t: &Tile| t.r == to[0] && t.feed.feed == self.goal[0].feed;
        if loud && !self.tiles.first().is_some_and(main) && !self.input(&self.goal[0].feed, size(to[0])).is_some_and(Input::settled) {
            return;
        }
        let goal = self.goal.clone();
        if self.view != View::Live || self.tiles.len() < 2 || goal.len() < 2 || dead {
            self.close(View::Live, goal);
            return;
        }
        let new = arrange(&goal);
        let column = |tiles: &[Tile], left: bool| -> Vec<(String, Size)> {
            tiles.iter().filter(|t| (t.r.x0 < 640) == left).map(|t| (t.feed.feed.clone(), size(t.r))).collect()
        };
        let differs = |left| column(&self.tiles, left) != column(&new, left);
        let (left, right) = (differs(true), differs(false));
        self.rest = 0;
        self.split = Some(Split { n: 0, left: !right, more: left && right, to: goal });
    }

    /// Frames since the main room last sent a new picture.
    pub fn age(&self) -> u32 {
        self.tiles.first().and_then(|t| self.of(t)).map_or(0, |i| i.age)
    }

    /// What the echo canceller of the main room is doing.
    pub fn hearing(&self) -> Hearing {
        self.tiles.first().and_then(|t| self.of(t)).map(|i| i.hearing.clone()).unwrap_or_default()
    }

    /// The view, the sources that run, and what became of each camera that is wanted.
    pub fn status(&self) -> (String, Vec<String>, Vec<(String, &'static str)>) {
        let wall = self.want.iter().map(|w| {
            let shown = self.tiles.iter().find(|t| t.feed.feed == w.feed && self.view == View::Live);
            let state = match shown {
                Some(t) if t.shut == 0.0 && self.of(t).is_some_and(|i| i.age < STALE) => "live",
                Some(_) => "reconnecting",
                None if self.lost.contains(&w.feed) => "lost",
                None if self.inputs.iter().any(|i| i.feed == w.feed) => "starting",
                None => "left_out",
            };
            (w.feed.clone(), state)
        });
        (format!("{:?}", self.view), self.inputs.iter().map(|i| i.feed.clone()).collect(), wall.collect())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn feed(f: &str) -> Cast {
        cast(&[f])
    }

    fn cast(f: &[&str]) -> Cast {
        Cast { feeds: f.iter().map(|f| Feed::new(f)).collect(), focus: None }
    }

    fn window() -> Window {
        Window::new(Sources::Test(Arc::new(vec![Sprite::new(8, 4, vec![crate::gfx::rgb(0x336699); 32])])))
    }

    fn names(w: &Window) -> Vec<&str> {
        w.tiles.iter().map(|t| t.feed.feed.as_str()).collect()
    }

    fn run(w: &mut Window, frames: u32) -> Vec<View> {
        let mut seen = vec![w.view];
        for _ in 0..frames {
            let doors = w.doors();
            let view = w.view;
            let (column, before) = (w.column(), names(w).join(" "));
            w.step(true, false);
            assert!(w.inputs.len() <= if w.want.len() < 2 && w.tiles.len() < 2 && w.rest > 2 { 2.max(w.warm.0.len()) } else { MOST });
            assert!((w.doors() - doors).abs() < 0.12, "doors jump");
            if w.view != view {
                assert!(doors > 0.98, "view changed with the doors open");
                seen.push(w.view);
            }
            if view == w.view && names(w).join(" ") != before {
                assert!(doors > 0.98 || column.is_some_and(|c| c.1 > 0.98) || w.split.is_none() && column.is_some(), "a tile changed in plain sight");
            }
            if w.view == View::Live {
                assert!(w.tiles.iter().all(|t| w.picture(t).is_some()));
                assert!(w.split.is_some() || w.tiles.iter().map(|t| t.r).eq(layout(w.tiles.len()).iter().copied()));
            }
        }
        seen
    }

    #[test]
    fn opens_hands_over_and_closes_behind_the_doors() {
        let mut w = window();
        w.set(feed("obs"));
        assert_eq!(run(&mut w, 120), [View::Scenery, View::Live]);
        assert_eq!((w.doors(), w.panel), (0.0, 1.0));
        w.set(feed("cam/2"));
        assert_eq!(run(&mut w, 240), [View::Live]);
        assert_eq!(names(&w), ["cam/2"]);
        assert_eq!(w.inputs.len(), 1);
        w.set(Cast::default());
        assert_eq!(run(&mut w, 400), [View::Live, View::Scenery]);
        assert!(w.idle() && w.inputs.len() == 1, "the source stays warm");
        run(&mut w, WARM);
        assert!(w.inputs.is_empty());
    }

    #[test]
    fn quick_off_and_on_does_not_flap() {
        let mut w = window();
        w.set(feed("obs"));
        run(&mut w, 400);
        // Off, and on again 1.7 s later: nothing happens.
        w.set(Cast::default());
        assert_eq!(run(&mut w, 50), [View::Live]);
        w.set(feed("obs"));
        assert_eq!(run(&mut w, 300), [View::Live]);
        // Off, and on again after 5 s: it closes once, the landscape stays a while, and the same source comes back.
        w.set(Cast::default());
        assert_eq!(run(&mut w, 150), [View::Live, View::Scenery]);
        w.set(feed("obs"));
        assert_eq!(run(&mut w, 200), [View::Scenery]);
        assert_eq!(run(&mut w, 300), [View::Scenery, View::Live]);
        // Ten hasty commands: nothing.
        for i in 0..10 {
            w.set(if i % 2 == 0 { Cast::default() } else { feed("obs") });
            assert_eq!(run(&mut w, 20), [View::Live]);
        }
    }

    #[test]
    fn a_lost_feed_waits_recovers_or_ends() {
        let mut w = window();
        w.set(feed("drop/1"));
        assert_eq!(run(&mut w, 700), [View::Scenery, View::Live, View::Waiting, View::Live]);
        let mut w = window();
        w.set(feed("gone/1"));
        assert_eq!(run(&mut w, 900), [View::Scenery, View::Live, View::Waiting, View::Scenery]);
    }

    #[test]
    fn a_feed_that_never_comes_changes_nothing() {
        let mut w = Window::new(Sources::None);
        w.set(feed("obs"));
        assert_eq!(run(&mut w, 400), [View::Scenery]);
        assert!(w.idle());
    }

    #[test]
    fn changing_minds_quickly_is_safe() {
        let mut w = window();
        for i in 0..200 {
            w.set([feed("obs"), Cast::default(), feed("cam/1"), feed("cam/2")][i % 4].clone());
            run(&mut w, (i as u32 * 7) % 40);
        }
        w.set(Cast::default());
        run(&mut w, 800);
        assert!(w.idle());
    }

    #[test]
    fn a_wall_grows_shrinks_and_ends() {
        let mut w = window();
        w.set(feed("cam/1"));
        run(&mut w, 400);
        for n in [2, 3, 4, 3, 2, 4, 1, 4] {
            w.set(cast(&["cam/1", "cam/2", "cam/3", "cam/4"][..n]));
            run(&mut w, 400);
            assert_eq!(names(&w), ["cam/1", "cam/2", "cam/3", "cam/4"][..n]);
            assert_eq!((w.view, w.inputs.len()), (View::Live, n), "only what is shown keeps running");
            assert!(w.still());
        }
        w.set(Cast::default());
        run(&mut w, 400);
        assert!(w.idle());
        // From the landscape straight to four, and another main room.
        w.set(cast(&["cam/4", "cam/3", "cam/2", "cam/1"]));
        assert_eq!(run(&mut w, 500), [View::Scenery, View::Live]);
        w.set(cast(&["cam/5", "cam/3"]));
        assert_eq!(run(&mut w, 500), [View::Live]);
        assert_eq!(names(&w), ["cam/5", "cam/3"]);
    }

    #[test]
    fn a_dead_tile_closes_alone_and_the_others_close_up() {
        let mut w = window();
        w.set(cast(&["cam/1", "gone/2", "cam/3"]));
        run(&mut w, 200);
        assert_eq!(names(&w), ["cam/1", "gone/2", "cam/3"]);
        run(&mut w, 170);
        let shut: Vec<f32> = w.tiles.iter().map(|t| t.shut).collect();
        assert_eq!(shut, [0.0, 1.5, 0.0]);
        assert_eq!(w.status().2.iter().map(|s| s.1).collect::<Vec<_>>(), ["live", "reconnecting", "live"]);
        run(&mut w, 400);
        assert_eq!(names(&w), ["cam/1", "cam/3"]);
        assert_eq!(w.status().2[1].1, "lost");
        // The main room dies: the next one moves up and is alone in the full window.
        let mut w = window();
        w.set(cast(&["gone/1", "cam/2"]));
        run(&mut w, 300);
        assert_eq!(names(&w), ["gone/1", "cam/2"]);
        run(&mut w, 600);
        assert_eq!((names(&w), w.tiles[0].r.w()), (vec!["cam/2"], 1280));
        // Everybody dies: landscape.
        let mut w = window();
        w.set(cast(&["gone/1", "gone/2"]));
        let seen = run(&mut w, 1400); // the test cameras start afresh in another size, so they may come back once
        assert!(seen.starts_with(&[View::Scenery, View::Live, View::Waiting]) && seen.ends_with(&[View::Scenery]), "{seen:?}");
    }

    #[test]
    fn a_tile_that_comes_back_in_time_stays() {
        let mut w = window();
        w.set(cast(&["cam/1", "drop/2"]));
        run(&mut w, 400);
        assert!(w.tiles[1].shut > 1.0);
        for _ in 0..300 {
            assert_eq!(run(&mut w, 1), [View::Live]);
            assert_eq!(names(&w), ["cam/1", "drop/2"]);
        }
        assert_eq!(w.tiles[1].shut, 0.0);
    }

    #[test]
    fn a_camera_that_never_sends_holds_nobody_up() {
        let mut w = window();
        w.set(cast(&["never/1", "cam/2", "cam/3"]));
        run(&mut w, 400);
        assert_eq!(names(&w), ["cam/2", "cam/3"]);
        assert_eq!(w.status().2[0].1, "starting");
        let mut w = window();
        w.set(cast(&["cam/1", "never/2"]));
        run(&mut w, 400);
        assert_eq!((names(&w), w.tiles[0].r.w()), (vec!["cam/1"], 1280));
    }

    #[test]
    fn a_busy_server_shows_fewer() {
        let mut w = window();
        w.set(cast(&["cam/1", "cam/2", "cam/3", "cam/4"]));
        run(&mut w, 400);
        for n in [3, 2, 4] {
            w.max = n;
            run(&mut w, 400);
            assert_eq!((names(&w).len(), w.inputs.len()), (n, n));
            assert_eq!(w.status().2.iter().filter(|s| s.1 == "left_out").count(), 4 - n);
        }
    }

    #[test]
    fn the_wall_keeps_still_before_midnight() {
        let mut w = window();
        w.set(cast(&["cam/1", "cam/2"]));
        run(&mut w, 400);
        w.set(cast(&["cam/1", "cam/2", "cam/3"]));
        for _ in 0..400 {
            w.step(false, true);
            assert!(w.still() && w.tiles.len() == 2);
        }
        run(&mut w, 200);
        assert_eq!(w.tiles.len(), 3);
    }

    #[test]
    fn only_the_main_room_is_heard_and_its_doors_take_the_sound_along() {
        let mut w = window();
        w.set(cast(&["cam/1", "cam/2"]));
        run(&mut w, 400);
        assert_eq!(w.step(true, true).1, 1.0);
        let main = w.of(&w.tiles[0]).unwrap().feed.clone();
        assert_eq!(main, "cam/1");
        // Column doors at the left silence it, at the right they do not.
        w.set(cast(&["cam/1", "cam/2", "cam/3", "cam/4"]));
        let mut least = [1.0f32; 2];
        for _ in 0..300 {
            w.step(true, true);
            if let Some((left, _)) = w.column() {
                let open = w.step(true, true).1;
                least[left as usize] = least[left as usize].min(open);
            }
        }
        assert!(least[0] == 1.0 && least[1] < 0.1, "{least:?}");
    }

    #[test]
    fn a_golden_frame_for_five_seconds() {
        let mut w = window();
        w.set(cast(&["cam/1", "cam/2"]));
        run(&mut w, 400);
        w.set(Cast { focus: Some(("cam/2".into(), 1)), ..cast(&["cam/1", "cam/2"]) });
        let g: Vec<f32> = (0..200)
            .map(|_| {
                w.step(true, false);
                w.glow("cam/2")
            })
            .collect();
        assert!(g[12] == 1.0 && g[150] == 1.0 && g[175] == 0.0 && w.glow("cam/1") == 0.0);
        let mut w = window();
        w.set(Cast { focus: Some(("cam/1".into(), 1)), ..cast(&["cam/1", "cam/2"]) });
        run(&mut w, 100);
        assert_eq!(w.glow("cam/1"), 0.0, "not again after a restart");
    }

    #[test]
    fn many_minds_about_the_wall() {
        let mut w = window();
        let all = ["cam/1", "drop/2", "cam/3", "gone/4", "obs", "never/6"];
        for i in 0..250usize {
            let n = i * 7 % 5;
            let feeds: Vec<&str> = (0..n).map(|j| all[(i * 5 + j) % 6]).collect();
            w.max = 2 + i % 3;
            w.set(cast(&feeds));
            run(&mut w, (i as u32 * 37) % 160);
        }
        w.set(Cast::default());
        run(&mut w, 900);
        assert!(w.idle());
    }

    /// Runs on the server only: four real children in the sizes of their tiles; one ends for good.
    #[cfg(unix)]
    #[test]
    fn a_wall_of_real_children() {
        let mark = std::env::temp_dir().join(format!("radio-screen-wall-{}", std::process::id()));
        // cam/3 ends after about seven seconds and does not come back.
        let cmd = format!(
            "test {{feed}} = cam/3 && test -e {m} && exit 1; test {{feed}} = cam/3 && touch {m}; i=0; \
             while [ $i -lt 2000 ]; do test {{feed}} = cam/3 && test $i -gt 200 && exit 1; \
             head -c $(({{w}}*{{h}}*3/2)) /dev/zero >&3; head -c 5880 /dev/zero; i=$((i+1)); sleep 0.03; done",
            m = mark.display()
        );
        let mut w = Window::new(Sources::Command(cmd, Default::default()));
        w.set(cast(&["cam/1", "cam/2", "cam/3", "cam/4"]));
        let start = std::time::Instant::now();
        let (mut four, mut n, mut closed) = (false, 0, 0.0f32);
        while start.elapsed().as_secs_f64() < 30.0 {
            w.step(true, false);
            four |= w.tiles.len() == 4;
            closed = closed.max(w.tiles.iter().find(|t| t.feed.feed == "cam/3").map_or(0.0, |t| t.shut));
            assert!(w.tiles.iter().all(|t| t.feed.feed == "cam/3" || t.shut < 1.0), "a healthy tile closed");
            n += 1;
            let due = start + std::time::Duration::from_secs_f64(n as f64 / k::FPS);
            std::thread::sleep(due.saturating_duration_since(std::time::Instant::now()));
        }
        let _ = std::fs::remove_file(&mark);
        assert!(four, "never four on show: {:?}", w.status());
        assert!(closed > 1.0, "the lost tile did not close");
        assert_eq!(names(&w), ["cam/1", "cam/2", "cam/4"], "{:?}", w.status());
    }
}
