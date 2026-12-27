//! The platform board. Redrawn only when what it says changes.

use crate::consts as k;
use crate::data::Now;
use crate::gfx::{mix, Frame, Px, Rect, Sprite};
use crate::schedule::{Moment, Phase, Stop};
use crate::text::{Line, Type};

#[derive(Clone, PartialEq, Debug)]
pub enum Strip {
    /// Previous and next place, focused stop, whether it has arrived.
    Route { from: String, to: String, focus: usize, count: usize, arrived: bool },
    /// Seconds played, and the length if known.
    Song { played: Option<u32>, length: Option<u32> },
}

#[derive(Clone, PartialEq, Debug)]
pub struct Board {
    pub label: &'static str,
    pub name: String,
    pub also: String,
    pub note: String,
    pub right: &'static str,
    pub figure: String,
    /// 0 mint .. 64 melon
    pub warmth: u32,
    pub strip: Strip,
}

pub fn clock(s: u32) -> String {
    if s >= 3600 { format!("{}:{:02}:{:02}", s / 3600, s / 60 % 60, s % 60) } else { format!("{:02}:{:02}", s / 60, s % 60) }
}

const DEPARTS: &str = "DEPARTS IN";

/// Time to the departure: days, hours and minutes, on the last day hours, minutes and seconds.
fn departs(s: u32) -> String {
    let (d, h, m) = (s / 86400, s / 3600 % 24, s / 60 % 60);
    if d > 0 { format!("{d}d {h:02}h {m:02}m") } else { format!("{h:02}:{m:02}:{:02}", s % 60) }
}

fn listeners(n: i64) -> String {
    match n {
        ..=0 => String::new(),
        1 => "1 listener".into(),
        _ => format!("{} listeners", grouped(n)),
    }
}

pub fn grouped(n: i64) -> String {
    let s = n.to_string();
    s.char_indices().fold(String::new(), |mut o, (i, c)| {
        if i > 0 && (s.len() - i) % 3 == 0 {
            o.push(',');
        }
        o.push(c);
        o
    })
}

impl Board {
    pub fn of(stops: &[Stop], m: &Moment, now: &Now, real: f64) -> Board {
        let stop = &stops[m.focus];
        let a = -m.to_go;
        let warmth = match m.phase {
            Phase::Final60 => k::smooth((k::PRE_ROLL - m.to_go) / 2.0),
            Phase::Arrival => 1.0 - k::smooth((a - stop.hold() + 2.0) / 2.0),
            _ => 0.0,
        };
        let near = |i: Option<usize>, end: &str| i.and_then(|i| stops.get(i)).map_or(end.to_string(), |s| s.name.clone());
        let route = Strip::Route {
            from: near(m.focus.checked_sub(1), "2026"),
            to: near(Some(m.focus + 1), "2027"),
            focus: m.focus,
            count: stops.len(),
            arrived: m.arrived(),
        };
        let (label, name, right, figure, strip) = match m.phase {
            Phase::Ordinary => {
                // During a live set the station reports no length: end equals start.
                let played = (now.start > 0.0 && real >= now.start && real - now.start < 86400.0).then(|| (real - now.start) as u32);
                let length = (now.start > 0.0 && now.end > now.start).then(|| (now.end - now.start) as u32);
                let strip = Strip::Song { played: played.map(|p| length.map_or(p, |l| p.min(l))), length };
                if m.to_go > 0.0 {
                    ("FIRST STOP", stop.name.as_str(), DEPARTS, departs(m.to_go.ceil() as u32), strip)
                } else {
                    let count = if now.listeners > 0 { grouped(now.listeners) } else { "–".into() };
                    ("HAPPY NEW YEAR", "2027", "LISTENERS", count, strip)
                }
            }
            Phase::Between | Phase::Final60 => {
                ("NEXT STOP", stop.name.as_str(), "MIDNIGHT IN", clock(m.to_go.ceil().max(0.0) as u32), route)
            }
            Phase::Arrival => ("HAPPY NEW YEAR", stop.name.as_str(), "LOCAL TIME", "00:00".into(), route),
            Phase::Sunrise => ("LAST STOP", stop.name.as_str(), "ALL 37 ARRIVED", "2027".into(), route),
        };
        let arrival = m.phase == Phase::Arrival;
        Board {
            label,
            name: name.into(),
            also: if arrival {
                stop.also.join("  ·  ")
            } else if right == DEPARTS {
                listeners(now.listeners)
            } else {
                String::new()
            },
            note: stop.note.clone().filter(|_| arrival).unwrap_or_default(),
            right,
            figure,
            warmth: (warmth * 64.0) as u32,
            strip,
        }
    }

    pub fn strip_colour(&self) -> Px {
        mix(k::MINT, k::MELON, self.warmth as f32 / 64.0)
    }
}

/// What the panel beside a camera says now.
struct Small {
    board: Board,
    now: Now,
    lost: bool,
    since: u64,
    page: usize,
    pages: Vec<Vec<Line>>,
    art: Sprite,
}

#[derive(Default)]
pub struct Panel {
    shown: Option<Board>,
    small: Option<Small>,
    /// Frames left of a change of song, words or page.
    fade: u32,
}

/// Right-aligned figures whose digits keep their places while they count.
pub fn figures(ty: &mut Type, f: &mut Frame, right: f32, y: i32, px: f32, max: f32, s: &str, c: Px) {
    let px = ty.fit(s, px, 10.0, max);
    let cell = ty.width("0", px);
    let wide = |ty: &Type, ch: char| if ch.is_ascii_digit() { cell } else { ty.width(ch.encode_utf8(&mut [0; 4]), px) };
    let mut x = right - s.chars().map(|ch| wide(ty, ch)).sum::<f32>();
    for ch in s.chars() {
        let w = wide(ty, ch);
        ty.draw_mid(f, x + w / 2.0, y, px, ch.encode_utf8(&mut [0; 4]), c);
        x += w;
    }
}

impl Panel {
    /// Forgets what is on screen, so the next board is drawn in any case.
    pub fn reset(&mut self) {
        self.shown = None;
    }

    /// The panel beside a camera: song on the left, a small board on the right. `opacity` below 1 blends it over the
    /// ordinary board. Returns whether the rows below the window changed.
    #[allow(clippy::too_many_arguments)]
    pub fn compact(&mut self, f: &mut Frame, ty: &mut Type, b: &Board, now: &Now, lost: bool, n: u64, opacity: f32, force: bool) -> bool {
        let song = |o: &Now| (&o.title, &o.artist, &o.dj) == (&now.title, &now.artist, &now.dj);
        let mut fresh = false;
        match &mut self.small {
            Some(s) if song(&s.now) => {
                let page = ((n - s.since) as f64 / k::FPS / k::PAGE) as usize % s.pages.len();
                if s.board != *b || s.lost != lost || s.page != page {
                    if s.lost != lost || s.page != page || s.board.name != b.name {
                        self.fade = 10;
                    }
                    (s.board, s.lost, s.page) = (b.clone(), lost, page);
                    s.art = small(ty, b, now, &s.pages[page], lost);
                    fresh = true;
                }
            }
            _ => {
                let title = ty.clean(&now.title);
                let pages = ty.title(&title, &k::TITLE_LIVE);
                let art = small(ty, b, now, &pages[0], lost);
                self.fade = if self.small.is_some() { 10 } else { 0 };
                self.small = Some(Small { board: b.clone(), now: now.clone(), lost, since: n, page: 0, pages, art });
                fresh = true;
            }
        }
        if force || opacity < 1.0 {
            self.fade = 0;
        } else if !fresh && self.fade == 0 {
            return false;
        }
        f.unclip();
        let step = 1.0 / self.fade.max(1) as f32;
        self.fade = self.fade.saturating_sub(1);
        f.sprite_op(&self.small.as_ref().unwrap().art, 0, k::SILL.0, opacity * step);
        self.shown = None;
        true
    }

    /// Draws the board if it says something new. Returns whether it did.
    pub fn board(&mut self, f: &mut Frame, ty: &mut Type, b: &Board) -> bool {
        if self.shown.as_ref() == Some(b) {
            return false;
        }
        f.set_clip(Rect { x0: 0, y0: k::PLINTH_Y, x1: k::W, y1: k::H });
        f.fill(f.clip, k::INK);
        f.round_rect(k::BOARD, 20, k::CREAM);
        f.round_rect_ends(Rect { y0: k::STRIP_Y, ..k::BOARD }, 0, 18, b.strip_colour());
        f.fill(Rect::incl(879, 535, 882, 611), k::DIVIDER);
        let left = |ty: &mut Type, f: &mut Frame, x: i32, y: i32, px: f32, max: f32, s: &str, c: Px| {
            let px = ty.fit(s, px, 10.0, max);
            ty.draw(f, x as f32, y, px, s, c);
            ty.width(s, px)
        };
        left(ty, f, 76, 548, 22.0, 745.0, b.label, k::NAVY);
        if !b.also.is_empty() {
            let px = ty.fit(&b.also, 25.0, 10.0, 546.0);
            ty.draw_right(f, 852.0, 548, px, &b.also, k::NAVY);
        }
        let wide = left(ty, f, 73, 613, 58.0, 745.0, &b.name, k::NAVY);
        if !b.note.is_empty() {
            let x = (73.0 + wide + 34.0).max(274.0) as i32;
            left(ty, f, x, 606, 29.0, (560.0f32).min(860.0 - x as f32), &b.note, k::NOTE);
        }
        ty.draw_right(f, 1199.0, 548, ty.fit(b.right, 22.0, 10.0, 300.0), b.right, k::NAVY);
        figures(ty, f, 1202.0, 614, 64.0, 300.0, &b.figure, k::NAVY);
        match &b.strip {
            Strip::Route { from, to, focus, count, arrived } => {
                left(ty, f, 74, 669, 25.0, 290.0, &format!("←  {from}"), k::NAVY);
                let to = format!("{to}  →");
                ty.draw_right(f, 1203.0, 669, ty.fit(&to, 25.0, 10.0, 290.0), &to, k::NAVY);
                for j in 0..*count {
                    let (y0, y1) = if j == *focus { (649, 669) } else { (653, 665) };
                    let dark = j < *focus || (j == *focus && *arrived);
                    let x = 395 + 11 * j as i32;
                    f.fill(Rect::incl(x, y0, x + 6, y1), if dark { k::NAVY } else { k::WHITE });
                }
                left(ty, f, 820, 668, 23.0, 106.0, &format!("{:02} / {count}", focus + 1), k::NAVY);
            }
            Strip::Song { played, length } => {
                let time = |t: &Option<u32>| t.map_or("--:--".to_string(), clock);
                left(ty, f, 76, 669, 25.0, 96.0, &time(played), k::NAVY);
                let (x0, x1) = (180, 1098);
                if let Some(l) = length {
                    ty.draw_right(f, 1201.0, 669, ty.fit(&clock(*l), 25.0, 10.0, 96.0), &clock(*l), k::NAVY);
                    f.round_rect(Rect::incl(x0, 655, x1, 663), 4, k::TRACK);
                    let at = x0 + ((x1 - x0) as f64 * played.unwrap_or(0) as f64 / (*l).max(1) as f64) as i32;
                    f.round_rect(Rect::incl(x0, 655, at, 663), 4, k::NAVY);
                    f.disc(at as f32 + 0.5, 659.5, 9.0, k::NAVY, 1.0);
                } else {
                    // A live set has no end to draw towards. The line becomes a minute hand: one tick per second.
                    ty.draw_right(f, 1201.0, 669, 25.0, "LIVE", k::NAVY);
                    let lit = played.map_or(0, |p| p % 60 + 1) as i32;
                    for j in 0..60 {
                        let x = x0 + (x1 - x0 - 7) * j / 59;
                        let r = if j == lit - 1 { Rect::incl(x, 649, x + 6, 669) } else { Rect::incl(x, 653, x + 6, 665) };
                        f.fill(r, if j < lit { k::NAVY } else { k::TRACK });
                    }
                }
            }
        }
        self.shown = Some(b.clone());
        true
    }
}

fn small(ty: &mut Type, b: &Board, now: &Now, title: &[Line], lost: bool) -> Sprite {
    let top = k::SILL.0;
    let mut f = Frame::new(k::W, k::H - top);
    let all = f.clip;
    f.fill(all, k::NAVY);
    f.fill(Rect::incl(0, 0, k::W - 1, k::SILL.1 - top), k::MINT);
    let put = |ty: &mut Type, f: &mut Frame, s: &str, slot: k::Slot, min: f32, c: Px| {
        let (s, px) = ty.line(s, slot, min);
        ty.draw(f, slot.0 as f32, slot.1 - top, px, &s, c);
    };
    put(ty, &mut f, "R/a/dio", (29, 504, 30.0, 148.0), 20.0, k::MELON);
    let dj = ty.clean(&now.dj);
    if lost {
        put(ty, &mut f, "still travelling…", (187, 503, 26.0, 490.0), 20.0, k::LILAC);
    } else if !dj.is_empty() {
        put(ty, &mut f, &format!("DJ  {dj}"), (187, 503, 26.0, 490.0), 22.0, k::LILAC);
    }
    for l in title {
        ty.draw(&mut f, k::TITLE_LIVE.low.0 as f32, l.y - top, l.px, &l.text, k::CREAM);
    }
    let artist = ty.clean(&now.artist);
    put(ty, &mut f, &artist, (30, 666, 33.0, 650.0), 27.0, k::MELON);

    let board = Rect::incl(712, 480 - top, 1257, 699 - top);
    f.round_rect(board, 17, k::CREAM);
    f.round_rect_ends(Rect { y0: 640 - top, ..board }, 0, 17, b.strip_colour());
    let detail = if b.right == DEPARTS { b.right } else if !b.also.is_empty() { &b.also } else if !b.note.is_empty() { &b.note } else { b.right };
    put(ty, &mut f, b.label, (735, 517, 25.0, 500.0), 10.0, k::NAVY);
    put(ty, &mut f, &b.name, (733, 577, 50.0, 500.0), 10.0, k::NAVY);
    put(ty, &mut f, detail, (735, 619, 26.0, 490.0), 10.0, k::NAVY);
    let (index, timer) = match &b.strip {
        Strip::Route { focus, count, .. } => (format!("{:02} / {count}", focus + 1), b.figure.clone()),
        Strip::Song { .. } if b.right == DEPARTS => (b.also.clone(), b.figure.clone()),
        Strip::Song { played, .. } => (b.figure.clone(), played.map_or("--:--".into(), clock)),
    };
    put(ty, &mut f, &index, (735, 683, 32.0, 200.0), 10.0, k::NAVY);
    figures(ty, &mut f, 1231.0, 687 - top, 48.0, 280.0, &timer, k::NAVY);
    f.bake()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::schedule::{moment, tests::stops};

    #[test]
    fn numbers_read_well() {
        assert_eq!((grouped(0).as_str(), grouped(999).as_str(), grouped(1284).as_str(), grouped(1234567).as_str()), ("0", "999", "1,284", "1,234,567"));
        assert_eq!((clock(0).as_str(), clock(3599).as_str(), clock(3600).as_str()), ("00:00", "59:59", "1:00:00"));
    }

    #[test]
    fn the_board_tells_the_truth_around_a_midnight() {
        let s = stops();
        let b = |t: f64| Board::of(&s, &moment(&s, t), &Now::default(), t);
        let tokyo = s[8].at;
        let before = b(tokyo - 7.0);
        assert_eq!((before.label, before.name.as_str(), before.figure.as_str(), before.warmth), ("NEXT STOP", "Tokyo", "00:07", 64));
        assert_eq!(b(tokyo - 0.001).figure, "00:01");
        let at = b(tokyo);
        assert_eq!((at.label, at.also.as_str(), at.figure.as_str()), ("HAPPY NEW YEAR", "Seoul", "00:00"));
        assert!(matches!(at.strip, Strip::Route { arrived: true, focus: 8, .. }));
        let after = b(tokyo + 72.0);
        assert_eq!((after.name.as_str(), after.warmth), ("Eucla", 0));
        assert_eq!(b(s[9].at + 1.0).note, "A whole train just for you.");
        assert_eq!(b(s[36].at + 60.0).figure, "2027");
    }

    #[test]
    fn a_live_set_shows_elapsed_time_without_a_length() {
        let s = stops();
        let now = Now { start: 1000.0, end: 1000.0, listeners: 361, ..Default::default() };
        let b = Board::of(&s, &moment(&s, 0.0), &now, 1125.0);
        assert_eq!(b.strip, Strip::Song { played: Some(125), length: None });
        assert_eq!(b.also, "361 listeners");
    }

    #[test]
    fn before_the_trip_the_sign_counts_to_the_departure() {
        let s = stops();
        let b = |to_go: f64, listeners: i64| {
            let t = s[0].at - to_go;
            Board::of(&s, &moment(&s, t), &Now { listeners, ..Default::default() }, t)
        };
        let far = b(3.0 * 86400.0 + 21.0 * 3600.0 + 4.0 * 60.0 + 59.0, 1234);
        assert_eq!((far.label, far.name.as_str(), far.right, far.figure.as_str(), far.also.as_str()), ("FIRST STOP", "Kiritimati", "DEPARTS IN", "3d 21h 04m", "1,234 listeners"));
        assert!(matches!(far.strip, Strip::Song { .. }));
        assert_eq!((b(1.0, 0).also.as_str(), b(9999.0, 0).also.as_str(), b(9999.0, -1).also.as_str(), b(9999.0, 1).also.as_str()), ("", "", "", "1 listener"));
        let figure = |to_go: f64| b(to_go, 5).figure;
        assert_eq!((figure(86400.0).as_str(), figure(86399.99).as_str(), figure(86399.0).as_str()), ("1d 00h 00m", "1d 00h 00m", "23:59:59"));
        // The hour before is the usual sign, with the same seconds.
        assert_eq!((figure(3600.0).as_str(), figure(3599.01).as_str(), figure(3599.0).as_str(), figure(3598.0).as_str()), ("01:00:00", "01:00:00", "59:59", "59:58"));
        assert_eq!((b(3599.01, 5).label, b(3599.0, 5).label, b(3599.0, 5).right, b(3599.0, 5).also.as_str()), ("FIRST STOP", "NEXT STOP", "MIDNIGHT IN", ""));
        let t = s[36].at + 200.0;
        let after = |listeners| Board::of(&s, &moment(&s, t), &Now { listeners, ..Default::default() }, t);
        let a = after(1234);
        assert_eq!((a.label, a.name.as_str(), a.right, a.figure.as_str(), a.also.as_str()), ("HAPPY NEW YEAR", "2027", "LISTENERS", "1,234", ""));
        assert_eq!(after(0).figure, "–");
    }

    #[test]
    fn the_longest_countdown_fits() {
        let ty = crate::text::tests::font();
        for s in ["999d 23h 59m", "3d 21h 04m", "23:59:59"] {
            assert!(ty.fit(s, 64.0, 10.0, 300.0) > 40.0 && ty.fit(s, 48.0, 10.0, 280.0) > 34.0, "{s}");
        }
        let px = ty.fit("1,234,567 listeners", 32.0, 10.0, 200.0);
        assert!(px > 18.0 && ty.width("1,234,567 listeners", px) <= 200.5, "{px}");
        assert!(ty.width("1,234,567 listeners", 25.0) < 546.0);
    }
}
