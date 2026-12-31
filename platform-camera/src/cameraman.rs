//! The auto camera: which path the in-game camera flies next. Pure arithmetic, no OSC and no AI here.
//! It films everybody, not the person who runs the program: fixed cameras around a marked spot, the middle of the crowd, facing the stage.
//! VRChat's own Camera Dolly (VRC+) flies the paths; without VRC+ oscio.rs writes the places from `expected` itself. While no path plays VRChat shows the place where the person's own camera hangs, often
//! somebody's feet (measured Dec 31). So many shots go to VRChat at once, as a `reel`: one path each, played one after the other with a hard cut and no break between them. They are fixed in the world,
//! around the mark, so it does not matter how the player dances. Only when it is not known where the player stands are they relative to the player (origin between their feet, x to their right, y up,
//! z the way they face). This never takes their thumbsticks.
//! Angles: pitch positive looks down, yaw positive turns right.
use serde_json::json;
use std::collections::VecDeque;

#[derive(Clone, Copy, Debug, PartialEq, Default)]
pub struct Pose { pub pos: [f32; 3], pub pitch: f32, pub yaw: f32, pub roll: f32 }

#[derive(Clone, Copy, Debug, PartialEq, Default, serde::Serialize, serde::Deserialize)]
pub enum Style { #[default] Off, Gentle, Party }

/// Never farther than this from the marked spot, in metres.
pub const LEASH: f32 = 18.0;
/// Without VRC+ the camera is an ordinary user camera, and VRChat keeps that within about 15 m of the player (wiki.vrchat.com, Camera; the dolly may go 150 m).
/// So the shots are smaller: never more than 12 m from where the camera hung, in fact less than 10, because the player may stand or walk some metres away from it.
pub const ORDINARY: f32 = 0.55;
/// The middle of a head in a crowd, above the floor.
const HEADS: f32 = 1.5;
/// How high above the floor people hang a camera.
const CAMERA: f32 = 1.4;
/// Points of a path. The first and the last only shape the curve.
const POINTS: usize = 9;
/// So many shots in one reel at most. Two points for each, a straight ride, are enough (measured in the real game on Dec 31).
pub const REEL: usize = 16;
/// An import never has more bytes than this. Measured: 3 501 worked; 4 558 and more were ignored without a word, and the old reel played again. Probably 4 096 for the whole message.
pub const REEL_SIZE: usize = 3500;
/// A longer ride gets a third point in its middle: 60 s are the most for a point.
const RIDE: f64 = 55.0;
pub const DEFAULT_ZOOM: f32 = 45.0;
/// How much farther than asked VRChat's local x and z may count, as far as it is believable.
pub const SCALES: std::ops::RangeInclusive<f32> = 0.2..=6.0;
/// Farther than this from the mark the player is somewhere else, and the crowd they stand in counts.
pub const ELSEWHERE: f32 = 30.0;
/// The same as long as nobody has marked the middle: then it was only taken from where the player stood at first.
pub const STRAYED: f32 = 20.0;

/// The shots there are. The AI may name one of these and nothing else.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Kind { /** Behind the crowd, their backs, the stage and the world's own countdown above it. */ Back, /** From the stage, all the faces. */ Faces, SweepLeft, SweepRight, Side, /** Up from among the crowd. */ Rise }

impl Kind {
    pub fn name(self) -> &'static str { match self { Kind::Back => "behind the crowd", Kind::Faces => "all the faces", Kind::SweepLeft => "sweep left", Kind::SweepRight => "sweep right", Kind::Side => "from the side", Kind::Rise => "rising behind" } }
    fn family(self) -> usize { match self { Kind::Back => 0, Kind::Faces => 1, Kind::SweepLeft | Kind::SweepRight => 2, Kind::Side => 3, Kind::Rise => 4 } }
}

/// What the host may order by hand, with a message that begins with `/cam `. Works without any AI; the person's own "You hold it" and STOP always win.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Order { /** The next shot, or only how near it is. */ Shot(Option<Kind>, f32), Stop, Go, /** Seconds that a shot without VRC+ moves, see oscio.rs. */ Glide(f64) }

impl Order {
    /// `/cam faces`, `/cam back in 2`: a number at the end only makes the message a new one. None: no order at all; Some(None): one that nobody knows.
    pub fn read(message: &str) -> Option<Option<Order>> {
        let words = message.trim().to_lowercase();
        let mut w = words.strip_prefix("/cam").filter(|r| r.is_empty() || r.starts_with(' '))?.split_whitespace().peekable();
        let near = |w: &str| match w { "in" => Some(1.25), "out" => Some(0.8), _ => None };
        let kind = |w: &str| Some(match w { "back" => Kind::Back, "faces" => Kind::Faces, "left" => Kind::SweepLeft, "right" => Kind::SweepRight, "side" => Kind::Side, "rise" => Kind::Rise, _ => return None });
        let first = w.next().unwrap_or("");
        let order = match first {
            "stop" => Order::Stop,
            "go" => Order::Go,
            "glide" => match w.next().and_then(|n| n.parse::<f64>().ok()).filter(|n| (0.0..=99.0).contains(n)) { Some(n) => Order::Glide(n), None => return Some(None) },
            _ => match (kind(first), near(first)) {
                (Some(k), _) => { let z = w.peek().and_then(|x| near(x)); if z.is_some() { w.next(); } Order::Shot(Some(k), z.unwrap_or(1.0)) }
                (_, Some(z)) => Order::Shot(None, z),
                _ => return Some(None),
            },
        };
        Some(w.all(|x| x.parse::<u32>().is_ok()).then_some(order))
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Plan { pub kind: Kind, pub zoom: f32, pub reason: String }

/// A place to film: the middle of the crowd, and the way the crowd looks.
#[derive(Clone, Copy, Debug, PartialEq, Default)]
pub struct Mark { pub feet: [f32; 3], pub yaw: f32 }

/// One path: how long it takes, and the JSON text for `/dolly/Import`.
#[derive(Clone, Debug)]
pub struct Path { pub json: String, pub secs: f64, pub kind: Kind, pub size: f32, pub zoom: f32,
    /// This shot was clear before from just here.
    pub proven: bool,
    /// The host asked for it.
    pub ordered: bool }

/// The shot on its way: everything needed to know where the camera should be now, and to send the rest of it again.
#[derive(Clone, Copy, Debug)]
struct Shot { kind: Kind, side: f32, size: f32, zoom: f32, from: f64, secs: f64, player: Mark, lift: f32,
    /// Part of a reel: straight and with the same speed from its first place to its last.
    ride: bool }

/// One shot of a reel: when it begins, and how many had been chosen by then.
#[derive(Clone, Copy, Debug)]
struct Cut { shot: Shot, at: f64, n: usize, ordered: bool }

/// What is known about one kind of shot at this mark.
#[derive(Clone, Copy, Debug)]
struct Room { /** How far out it goes, 1 as designed. */ size: f32, /** Here something was in the way. */ wall: f32, /** Seen to be clear from just here. */ proven: bool, /** Even near was blocked: left out this many times. */ rest: u32 }
const OPEN: Room = Room { size: 1.0, wall: 9.0, proven: false, rest: 0 };

pub struct Cameraman {
    pub style: Style,
    pub scale: f32,
    pub exposure: f32,
    pub mark: Mark,
    /// Shrinks all shots around the mark: 1, or `ORDINARY` without VRC+.
    pub reach: f32,
    /// Looks this much higher (metres), when somebody said that the faces are too high in the picture.
    pub lift: f32,
    /// `ELSEWHERE` or `STRAYED`.
    pub far: f32,
    /// The mark is a real place in the world: reels are fixed there. Else they are relative to the player.
    pub world: bool,
    /// So many characters in one reel, fewer if VRChat does not take that many.
    pub most: usize,
    /// Only for a test in the real game: a reel of about so many seconds.
    pub trial: Option<f64>,
    /// The reel in VRChat, which shot of it runs, and how many seconds later than planned VRChat is by now.
    reel: Vec<Cut>,
    i: usize,
    slip: f64,
    /// The next shot did not come: only a part of the reel was loaded.
    pub missed: bool,
    /// Kinds that turned out to be blocked after the reel was made.
    spoilt: [bool; 5],
    player: Mark,
    n: usize,
    now: Option<Shot>,
    wish: Option<Plan>,
    /// From the host, by hand: before any wish.
    order: Option<(Option<Kind>, f32)>,
    room: [Room; 5],
    pub moves: VecDeque<&'static str>,
}

const CYCLE: [Kind; 6] = [Kind::Back, Kind::Faces, Kind::SweepLeft, Kind::Rise, Kind::Side, Kind::SweepRight];

/// Starts and ends with no speed and no jerk.
fn ease(x: f64) -> f64 { let x = x.clamp(0.0, 1.0); x * x * x * (x * (x * 6.0 - 15.0) + 10.0) }
/// Moves from the first moment to the last, a little calmer at both ends: between two cuts a camera should never stand.
fn glide(x: f64) -> f64 { 0.7 * x + 0.3 * ease(x) }
fn mix(a: f32, b: f32, k: f64) -> f32 { (a as f64 + (b as f64 - a as f64) * k) as f32 }
pub fn wrap(a: f32) -> f32 { (a + 180.0).rem_euclid(360.0) - 180.0 }
pub fn distance(a: &Pose, b: &Pose) -> f32 { apart(&a.pos, &b.pos) }
fn apart(a: &[f32; 3], b: &[f32; 3]) -> f32 { (0..3).map(|i| (a[i] - b[i]).powi(2)).sum::<f32>().sqrt() }
/// From somebody's own frame into the world, and back.
fn out(m: &Mark, p: [f32; 3]) -> [f32; 3] { let (s, c) = m.yaw.to_radians().sin_cos(); [m.feet[0] + p[0] * c + p[2] * s, m.feet[1] + p[1], m.feet[2] + p[2] * c - p[0] * s] }
fn into(m: &Mark, w: [f32; 3]) -> [f32; 3] { let (s, c) = m.yaw.to_radians().sin_cos(); let (x, z) = (w[0] - m.feet[0], w[2] - m.feet[2]); [x * c - z * s, w[1] - m.feet[1], x * s + z * c] }

/// A path point as VRChat wants it.
fn point(local: bool, p: &Pose, zoom: f32, exposure: f32, secs: f64) -> serde_json::Value {
    let r = |v: f32| (v as f64 * 1000.0).round() / 1000.0;
    json!({"IsLocal": local, "Index": -1, "PathIndex": 0, "Duration": (secs * 1000.0).round() / 1000.0, "Zoom": r(zoom), "Exposure": r(exposure),
        "Position": {"X": r(p.pos[0]), "Y": r(p.pos[1]), "Z": r(p.pos[2])}, "Rotation": {"X": r(p.pitch), "Y": r(p.yaw), "Z": 0.0}})
}

/// A camera that stands still in the player's frame, looking at them from the front: for measuring.
pub fn still(height: f32, z: f32, exposure: f32) -> (String, f64) {
    let p = Pose { pos: [0.0, height, z], yaw: 180.0, ..Default::default() };
    (serde_json::Value::from(vec![point(true, &p, DEFAULT_ZOOM, exposure, 0.3); 7]).to_string(), 1.2)
}

/// Stands at one place in the world (nearly: two centimetres between the two points, so that it is a path).
pub fn there(p: &Pose, zoom: f32, exposure: f32) -> (String, f64) {
    let mut a = *p;
    a.pos[1] += 0.02;
    (serde_json::Value::from([a, *p].map(|p| point(false, &p, zoom, exposure, 0.5)).to_vec()).to_string(), 0.5)
}

/// From one place in the world to another, eased: the way back to where the person had put the camera.
pub fn back(from: &Pose, to: &Pose, zoom: (f32, f32), exposure: f32) -> (String, f64) {
    let secs = (distance(from, to) as f64 * 1.875 / 1.2).clamp(2.5, 9.0);
    let turn = wrap(to.yaw - from.yaw);
    let pts: Vec<_> = (0..POINTS).map(|i| {
        let k = ease((i as f64 - 1.0) / (POINTS - 3) as f64);
        let p = Pose { pos: std::array::from_fn(|j| mix(from.pos[j], to.pos[j], k)), pitch: mix(from.pitch, to.pitch, k), yaw: from.yaw + turn * k as f32, roll: 0.0 };
        point(false, &p, mix(zoom.0, zoom.1, k), exposure, secs / (POINTS - 3) as f64)
    }).collect();
    (serde_json::Value::from(pts).to_string(), secs)
}

impl Cameraman {
    pub fn new(style: Style, scale: f32, exposure: f32) -> Cameraman {
        Cameraman { style, scale, exposure, mark: Mark::default(), reach: 1.0, lift: 0.0, far: ELSEWHERE, world: false, most: REEL_SIZE, trial: None, reel: Vec::new(), i: 0, slip: 0.0, missed: false, spoilt: [false; 5], player: Mark::default(), n: 0, now: None, wish: None, order: None, room: [OPEN; 5], moves: Default::default() }
    }

    pub fn player(&self) -> Mark { self.player }
    pub fn kind(&self) -> Option<Kind> { self.now.map(|s| s.kind) }
    pub fn back_is_open(&self) -> bool { self.room[0].rest == 0 }

    /// A wish for the next path. It waits until the present one is finished and keeps to the same limits.
    pub fn suggest(&mut self, p: Plan) { self.wish = Some(p); }

    /// The next shot as the host ordered it, also twice the same.
    pub fn order(&mut self, kind: Option<Kind>, zoom: f32) { self.order = Some((kind, zoom)); }

    /// Without VRC+ nobody can say where the player stands. Then the middle is where the person hung the camera, and the stage is where it looks.
    pub fn under(camera: &Pose) -> Mark { Mark { feet: [camera.pos[0], camera.pos[1] - CAMERA, camera.pos[2]], yaw: camera.yaw } }

    /// Where the player stands and looks, from the world pose VRChat reports for a camera whose place in the player's frame is known.
    pub fn anchor(&self, seen: &Pose, local: &Pose) -> Mark {
        let yaw = wrap(seen.yaw - local.yaw);
        let off = out(&Mark { feet: [0.0; 3], yaw }, [local.pos[0] * self.scale, local.pos[1], local.pos[2] * self.scale]);
        Mark { feet: std::array::from_fn(|i| seen.pos[i] - off[i]), yaw }
    }

    /// The player is here now. Far away from the mark this is another crowd: film that one. True if so.
    pub fn stands(&mut self, p: Mark) -> bool {
        self.player = p;
        let far = apart(&p.feet, &self.mark.feet) > self.far;
        if far { self.set_mark(p); }
        far
    }

    /// "Here is the middle of the crowd, and there is the stage."
    pub fn set_mark(&mut self, p: Mark) { self.player = p; self.mark = p; self.room = [OPEN; 5]; self.now = None; self.lift = 0.0; }

    /// Something stood in the way: nearer next time, and if even that does not help, leave this kind of shot alone for a while.
    pub fn blocked(&mut self) {
        let Some(s) = self.now else { return };
        let r = &mut self.room[s.kind.family()];
        r.proven = false;
        r.wall = s.size;
        self.spoilt[s.kind.family()] = true;
        if s.size > 0.3 { r.size = s.size * 0.62; } else { r.rest = 17; }
        self.wish = None;
    }

    /// The whole path was clear: next time it may go farther out again, as far as it was meant to.
    pub fn clear(&mut self) {
        let Some(s) = self.now else { return };
        let r = &mut self.room[s.kind.family()];
        let more = (s.size * 1.2).min(1.0).min(r.wall * 0.9).max(s.size);
        *r = Room { size: more, wall: r.wall, proven: more == s.size, rest: 0 };
    }

    /// `to_midnight`: seconds until the next midnight, negative for the time since the last one.
    pub fn next(&mut self, to_midnight: Option<f64>) -> Path {
        let (proven, ordered) = self.pick(to_midnight);
        self.told();
        Path { ordered, ..self.path(proven) }
    }

    fn told(&mut self) {
        if let Some(s) = self.now { self.moves.push_back(s.kind.name()); }
        if self.moves.len() > 6 { self.moves.pop_front(); }
    }

    /// Chooses the next shot. Whether it was clear before, and whether the host asked for it.
    fn pick(&mut self, to_midnight: Option<f64>) -> (bool, bool) {
        let last = self.now.map(|n| n.kind);
        let fits = |k: Kind| last.is_none_or(|l| l.family() != k.family());
        let wish = self.wish.take().filter(|w| fits(w.kind));
        for r in &mut self.room { r.rest = r.rest.saturating_sub(1); }
        let open = |k: Kind| self.room[k.family()].rest == 0;
        // Behind the crowd in one long shot until it is midnight, so that nothing cuts into the countdown. Then all the faces.
        let countdown = to_midnight.filter(|t| (0.0..75.0).contains(t) && open(Kind::Back));
        let after = to_midnight.is_some_and(|t| (-75.0..0.0).contains(&t));
        // The first thing after midnight: all the faces.
        if after && last == Some(Kind::Back) { self.n = 0; }
        let order = if countdown.is_some() { None } else { self.order.take() };
        let k = if countdown.is_some() { Kind::Back } else if let Some((Some(k), _)) = order { k } else if let (Some(w), false) = (&wish, after) { w.kind } else {
            let list: &[Kind] = if after { &[Kind::Faces, Kind::SweepLeft, Kind::Faces, Kind::SweepRight] } else { &CYCLE };
            // Each demand is given up only when nothing meets it.
            let tries: Vec<usize> = (self.n..self.n + list.len()).collect();
            let i = tries.iter().find(|i| fits(list[*i % list.len()]) && open(list[*i % list.len()])).or(tries.iter().find(|i| open(list[*i % list.len()]))).copied().unwrap_or(self.n);
            self.n = i + 1;
            list[i % list.len()]
        };
        let secs = if let Some(t) = countdown { (t + 3.0).max(10.0) } else if self.style == Style::Party && k.family() != 2 { 10.0 + (self.n * 3 % 5) as f64 * 0.5 } else { 14.0 + (self.n * 5 % 5) as f64 * 0.5 };
        let zoom = if let Some((_, z)) = order { z } else { wish.filter(|w| w.kind == k).map_or(1.0, |w| w.zoom.clamp(0.9, if matches!(k, Kind::Back | Kind::Rise) { 1.0 } else { 1.1 })) };
        let Room { size, proven, .. } = self.room[k.family()];
        self.now = Some(Shot { kind: k, side: if self.n % 2 == 0 { 1.0 } else { -1.0 }, size, zoom, from: 0.0, secs, player: self.player, lift: self.lift, ride: false });
        (proven, order.is_some())
    }

    /// Many shots at once: the text for `/dolly/Import` and how many seconds they take. A midnight on the way gets its long shot from behind in the middle of it, so that nothing begins anew then.
    pub fn reel(&mut self, to_midnight: Option<f64>) -> (String, f64) {
        let (rest, last) = (self.room.map(|r| r.rest), self.now);
        let (mut pts, mut at) = (Vec::new(), 0.0);
        self.reel.clear();
        let mut size = 2;
        for i in 0..REEL {
            let before = (self.n, self.now, self.order, self.wish.clone(), self.room);
            let (_, ordered) = self.pick(to_midnight.map(|t| t - at));
            let mut shot = Shot { ride: true, ..self.now.expect("a shot") };
            if let Some(x) = self.trial {
                if at > x - 5.0 { (self.n, self.now, self.order, self.wish, self.room) = before; break; }
                if shot.secs < 20.0 { shot.secs = shot.secs.min(x / 2.0); }
            }
            let more = self.ride(&shot, i);
            size += more.iter().map(|p| p.to_string().len() + 1).sum::<usize>();
            // Too much: this shot comes in the next reel.
            if i > 0 && size > self.most.min(REEL_SIZE) { (self.n, self.now, self.order, self.wish, self.room) = before; break; }
            pts.extend(more);
            self.reel.push(Cut { shot, at, n: self.n, ordered });
            at += shot.secs;
        }
        // What is only planned has not been shown yet: see `enter`.
        for (r, rest) in self.room.iter_mut().zip(rest) { r.rest = rest; }
        (self.now, self.spoilt, self.i, self.slip) = (last, [false; 5], 0, 0.0);
        (serde_json::Value::from(pts).to_string(), at)
    }

    /// Shot `i` of the reel is on.
    pub fn enter(&mut self, i: usize) -> Option<Path> {
        let c = *self.reel.get(i)?;
        for r in &mut self.room { r.rest = r.rest.saturating_sub(1); }
        (self.i, self.n, self.now) = (i, c.n, Some(c.shot));
        self.told();
        let r = self.room[c.shot.kind.family()];
        Some(Path { json: String::new(), secs: c.shot.secs, kind: c.shot.kind, size: c.shot.size, zoom: self.at(&c.shot, 1.0).1, proven: r.proven && (r.size - c.shot.size).abs() < 0.001, ordered: c.ordered })
    }

    pub fn place(&self) -> (usize, usize) { (self.i, self.reel.len()) }
    /// When the shot that runs began, in seconds since the reel did, and how long it still takes at `x`.
    pub fn begun(&self) -> f64 { self.reel.get(self.i).map_or(0.0, |c| c.at + self.slip) }
    pub fn left(&self, x: f64) -> f64 { self.reel.get(self.i).map_or(0.0, |c| self.begun() + c.shot.secs - x) }

    /// `x` seconds into the reel and the camera seen at `seen` (None: not just now, and `told`: VRChat does tell it): is the next shot on? VRChat's cut comes a little later each time, so the picture's jump counts, not only the clock.
    pub fn cuts(&mut self, x: f64, seen: Option<&Pose>, told: bool) -> bool {
        self.missed = false;
        let Some(next) = self.reel.get(self.i + 1).copied() else { return false };
        let over = -self.left(x);
        // VRChat takes a little longer than the Duration, 1 to 3 % (measured): twice that is waited for. As long as the camera flies along, that is no fault.
        let late = (self.now.map_or(0.0, |s| s.secs) * 0.06).max(1.5);
        let Some(p) = seen else { self.missed = told && over > late; return over >= if told { late } else { 0.0 } };
        let (Some(now), then) = (self.now, self.at(&next.shot, 0.0).0) else { return over >= 0.0 };
        if over < -0.3 { return false; }
        let jumped = distance(p, &then) < distance(p, &self.at(&now, 1.0).0);
        if jumped { self.slip += over; }
        self.missed = !jumped && over > late;
        jumped || self.missed
    }

    /// Something was in the way of this kind of shot since the reel was made.
    pub fn next_is_spoilt(&self) -> bool { self.reel.get(self.i + 1).is_some_and(|c| self.spoilt[c.shot.kind.family()]) }
    /// The host has ordered something that is not in the reel.
    pub fn has_order(&self) -> bool { self.order.is_some() }
    /// The AI would like something else than what comes next. If it is what comes, the wish is fulfilled.
    pub fn has_wish(&mut self) -> bool {
        let next = self.reel.get(self.i + 1).map(|c| c.shot.kind);
        if self.wish.as_ref().is_some_and(|w| Some(w.kind) == next && (w.zoom - 1.0).abs() < 0.05) { self.wish = None; }
        self.wish.as_ref().is_some_and(|w| self.now.is_none_or(|n| n.kind.family() != w.kind.family()))
    }

    /// The camera is not where the reel has it. Is the crowd well in the picture all the same?
    pub fn shows(&self, p: &Pose, done: f64) -> bool {
        let Some((made, zoom)) = self.expected(done) else { return false };
        let m = into(&self.mark, p.pos);
        m[1] > HEADS && m[0].hypot(m[2]) < LEASH * 1.2 && !(30.0..150.0).contains(&p.pitch) && self.sees(p, zoom) >= 0.75 * self.sees(&made, zoom)
    }

    /// Which share of a crowd around the mark is in the part of the picture that viewers see.
    fn sees(&self, cam: &Pose, zoom: f32) -> f32 {
        let (f, (s, k)) = (18.4 * zoom, cam.pitch.to_radians().sin_cos());
        let all = (-2..=2).flat_map(|x| (-2..=2).map(move |z| [x as f32 * 1.4, HEADS, z as f32 * 1.4]));
        all.filter(|h| {
            let v = into(&Mark { feet: cam.pos, yaw: cam.yaw }, out(&self.mark, *h));
            let (y, z) = (v[1] * k + v[2] * s, v[2] * k - v[1] * s);
            z > 0.3 && (v[0] / z * f).abs() < 640.0 && (y / z * f).abs() < 230.0
        }).count() as f32 / 25.0
    }

    /// The rest of the present shot, made anew for a player who moved or turned. `done`: how much of it has been shown. Since the reels are fixed in the world only a test uses it.
    pub fn again(&mut self, done: f64) -> Option<Path> {
        let me = self.player;
        let s = self.now.as_mut()?;
        let left = 1.0 - done.clamp(0.0, 1.0);
        (s.from, s.secs, s.player) = (s.from + (1.0 - s.from) * (1.0 - left), (s.secs * left).max(2.0), me);
        Some(self.path(false))
    }

    /// Where the camera is in the world after a share `done` of the present path, and with which zoom.
    pub fn expected(&self, done: f64) -> Option<(Pose, f32)> { self.now.map(|s| self.at(&s, s.from + (1.0 - s.from) * done)) }

    /// The same as the player's frame has it, as sent.
    pub fn local(&self, done: f64) -> Option<Pose> { Some(self.to_local(&self.now?.player, &self.expected(done)?.0)) }

    fn to_local(&self, player: &Mark, w: &Pose) -> Pose {
        let p = into(player, w.pos);
        Pose { pos: [p[0] / self.scale, p[1], p[2] / self.scale], pitch: w.pitch, yaw: wrap(w.yaw - player.yaw), roll: 0.0 }
    }

    /// One shot of a reel, from path number `first` on, in as few letters as possible.
    fn ride(&self, s: &Shot, path: usize) -> Vec<serde_json::Value> {
        let n = if s.secs > RIDE { 2 } else { 1 };
        let r = |v: f32, k: f64| (v as f64 * k).round() / k;
        let mut before: Option<f32> = None;
        (0..=n).map(|k| {
            let (w, z) = self.at(s, k as f64 / n as f64);
            let mut p = if self.world { w } else { self.to_local(&s.player, &w) };
            if let Some(b) = before { p.yaw = b + wrap(p.yaw - b); }
            before = Some(p.yaw);
            // The time of a point is that until the next one: that of the last does not count.
            let mut q = json!({"IsLocal": !self.world, "PathIndex": path, "Duration": if k < n { (s.secs / n as f64 * 100.0).round() / 100.0 } else { 1.0 }, "Zoom": r(z, 10.0),
                "Position": {"X": r(p.pos[0], 100.0), "Y": r(p.pos[1], 100.0), "Z": r(p.pos[2], 100.0)}, "Rotation": {"X": r(p.pitch, 10.0), "Y": r(p.yaw, 10.0), "Z": 0.0}});
            if self.exposure != 0.0 { q["Exposure"] = r(self.exposure, 100.0).into(); }
            q
        }).collect()
    }

    fn points(&self, s: &Shot, n: usize, local: bool) -> Vec<serde_json::Value> {
        let step = s.secs / (n - 3) as f64;
        let mut before: Option<f32> = None;
        (0..n).map(|k| {
            let (w, z) = self.at(s, s.from + (1.0 - s.from) * (k as f64 - 1.0) / (n - 3) as f64);
            let mut p = if local { self.to_local(&s.player, &w) } else { w };
            if let Some(b) = before { p.yaw = b + wrap(p.yaw - b); } // never the long way round
            before = Some(p.yaw);
            point(local, &p, z, self.exposure, step)
        }).collect()
    }

    fn path(&self, proven: bool) -> Path {
        let s = self.now.expect("a shot");
        let pts = self.points(&s, POINTS, true);
        Path { json: serde_json::Value::from(pts).to_string(), secs: s.secs, kind: s.kind, size: s.size, zoom: self.at(&s, 1.0).1, proven, ordered: false }
    }

    /// The design of the shots, in the frame of the mark, `x` from 0 to 1. Heights are above the heads.
    fn at(&self, s: &Shot, x: f64) -> (Pose, f32) {
        if s.ride {
            let [(a, y), (b, z)] = [0.0, 1.0].map(|x| self.at(&Shot { ride: false, ..*s }, x));
            let on = |a: f32, b: f32| a + (b - a) * x as f32;
            return (Pose { pos: std::array::from_fn(|i| on(a.pos[i], b.pos[i])), pitch: on(a.pitch, b.pitch), yaw: a.yaw + wrap(b.yaw - a.yaw) * x as f32, roll: 0.0 }, on(y, z));
        }
        let (e, k, side) = (glide(x) as f32, s.size * self.reach, s.side);
        let (pos, look, zoom) = match s.kind {
            // The world's own countdown usually hangs above the screen.
            Kind::Back => ([0.0, (4.0 + 2.5 * e) * k, -(10.0 + 6.0 * e) * k], [0.0, 5.0 - 0.8 * e, 8.0], 27.0),
            Kind::Faces => ([0.0, (3.5 + 2.5 * e) * k, (9.0 + 5.0 * e) * k], [0.0, 0.0, -(3.0 + e) * k], 41.0 - 5.0 * e),
            Kind::SweepLeft => ([(9.0 - 18.0 * e) * k, 4.5 * k, 7.0 * k], [0.0, 0.0, -2.0 * k], 38.0),
            Kind::SweepRight => ([(18.0 * e - 9.0) * k, 4.5 * k, 7.0 * k], [0.0, 0.0, -2.0 * k], 38.0),
            Kind::Side => ([side * (8.5 + 2.0 * e) * k, (2.6 + 1.2 * e) * k, (4.0 - 5.0 * e) * k], [0.0, 0.0, 0.5 * k], 40.0),
            Kind::Rise => ([side * 2.5 * k, 0.9 + 3.6 * e * k, -(6.0 + 2.0 * e) * k], [0.0, 0.9 + 1.2 * e, 8.0], 29.0),
        };
        let (pos, look) = ([pos[0], pos[1] + HEADS, pos[2]], [look[0], look[1] + HEADS + s.lift, look[2]]);
        let (a, b) = (out(&self.mark, pos), out(&self.mark, look));
        let d: [f32; 3] = std::array::from_fn(|i| b[i] - a[i]);
        (Pose { pos: a, pitch: (-d[1]).atan2(d[0].hypot(d[2])).to_degrees(), yaw: d[0].atan2(d[2]).to_degrees(), roll: 0.0 }, (zoom * s.zoom).clamp(20.0, 80.0))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::Value;

    fn points(j: &str) -> Vec<([f32; 3], f32, f32, f32, f64)> {
        serde_json::from_str::<Vec<Value>>(j).unwrap().iter().map(|p| {
            let f = |a: &str, b: &str| p[a][b].as_f64().unwrap() as f32;
            assert_eq!((p["Index"].as_i64(), p["PathIndex"].as_i64(), f("Rotation", "Z")), (Some(-1), Some(0), 0.0));
            ([f("Position", "X"), f("Position", "Y"), f("Position", "Z")], f("Rotation", "X"), f("Rotation", "Y"), p["Zoom"].as_f64().unwrap() as f32, p["Duration"].as_f64().unwrap())
        }).collect()
    }

    fn crowd() -> Vec<[f32; 3]> { (-2..=2).flat_map(|x| (-2..=2).map(move |z| [x as f32 * 1.4, HEADS, z as f32 * 1.4])).collect() }

    #[test]
    fn everybody_is_in_every_shot() {
        for style in [Style::Gentle, Style::Party] { for scale in [1.0, 1.063, 0.5] {
            let mut c = Cameraman::new(style, scale, 0.0);
            c.set_mark(Mark { feet: [5.0, 2.0, 7.0], yaw: 140.0 });
            c.stands(c.mark); c.n = 0;
            // The host has walked off to the side and looks elsewhere: that must not matter.
            c.stands(Mark { feet: [12.0, 2.0, -3.0], yaw: -60.0 });
            let mut last: Option<Kind> = None;
            let mut worst = 1.0f32;
            for i in 0..120 {
                if i % 9 == 5 { c.blocked(); } else { c.clear(); }
                if i % 5 == 3 { c.suggest(Plan { kind: CYCLE[i % 6], zoom: 9.0, reason: String::new() }); }
                let p = c.next(None);
                assert!(last.is_none_or(|l| l.family() != p.kind.family()), "two alike in a row");
                last = Some(p.kind);
                assert!((10.0..=16.0).contains(&p.secs) && p.json.len() < 4000);
                let q = points(&p.json);
                assert_eq!(q.len(), POINTS);
                assert!((q[1..POINTS - 2].iter().map(|p| p.4).sum::<f64>() - p.secs).abs() < 0.01);
                let world: Vec<[f32; 3]> = q.iter().map(|q| out(&c.player, [q.0[0] * scale, q.0[1], q.0[2] * scale])).collect();
                assert!(q.windows(2).all(|w| (w[1].2 - w[0].2).abs() < 60.0), "yaw jumps: some would turn the long way round");
                for w in 1..POINTS - 2 {
                    let (v, turn) = (apart(&world[w], &world[w + 1]) as f64 / q[w].4, wrap(q[w].2 - q[w + 1].2).abs() as f64 / q[w].4);
                    assert!(v > 0.02 && v < 2.6 && turn < 14.0, "{:?}: {v:.2} m/s, {turn:.1} deg/s", p.kind);
                }
                for (i, (w, q)) in world.iter().zip(&q).enumerate() {
                    let l = into(&c.mark, *w);
                    assert!(l[0].hypot(l[2]) <= LEASH && l[1] > 1.5, "{:?} {l:?}", p.kind);
                    if i == 0 || i == POINTS - 1 { continue; } // these only shape the curve
                    // Which part of the crowd lies in the band that viewers see?
                    let cam = Mark { feet: *w, yaw: q.2 + c.player.yaw };
                    let f = 18.4 * q.3;
                    let seen = crowd().iter().filter(|h| {
                        let v = into(&cam, out(&c.mark, **h));
                        let (s, k) = q.1.to_radians().sin_cos();
                        let (y, z) = (v[1] * k + v[2] * s, v[2] * k - v[1] * s);
                        z > 0.3 && (v[0] / z * f).abs() < 640.0 && (y / z * f).abs() < 230.0
                    }).count() as f32 / 25.0;
                    // From behind, the stage and the countdown count; the backs fill the lower edge.
                    let least = if p.kind.family() == 0 || p.kind.family() == 4 { 0.35 } else { 0.7 };
                    if p.size > 0.6 { worst = worst.min(seen); assert!(seen >= least, "{:?} size {} shows only {seen}", p.kind, p.size); }
                }
            }
            println!("{style:?} scale {scale}: at least {worst} of the crowd in the picture");
        } }
    }
    #[test]
    fn an_ordinary_camera_stays_near() {
        let start = Pose { pos: [7.0, 3.4, -6.0], pitch: 5.0, yaw: 200.0, roll: 0.0 };
        for style in [Style::Gentle, Style::Party] {
            let mut c = Cameraman::new(style, 1.0, 0.0);
            c.reach = ORDINARY;
            c.set_mark(Cameraman::under(&start));
            let mut far = 0.0f32;
            for i in 0..300 {
                if i % 7 == 3 { c.order(Some(CYCLE[i % 6]), 1.25); }
                if i % 11 == 5 { c.lift = 1.5; }
                c.next(match i % 50 { 48 => Some(60.0), 49 => Some(-3.0), _ => None });
                for x in 0..=20 { let p = c.expected(x as f64 / 20.0).unwrap().0; far = far.max(distance(&p, &start)); assert!(p.pos[1] > start.pos[1] - 1.4 + 1.0, "never into the floor"); }
                c.clear();
            }
            assert!(far < 10.0, "{far} m, and 12 is the limit");
        }
    }
    #[test]
    fn left_is_the_cameras_own_left() {
        let mut c = Cameraman::new(Style::Party, 1.0, 0.0);
        c.suggest(Plan { kind: Kind::SweepLeft, zoom: 1.0, reason: String::new() });
        let q = points(&c.next(None).json);
        // On the stage and looking back at the crowd, the camera's right is the crowd's left: it moves from their right to their left.
        assert!(q[1].0[0] > 8.0 && q[POINTS - 2].0[0] < -8.0);
    }
    #[test]
    fn countdown_from_behind_then_faces() {
        let mut c = Cameraman::new(Style::Party, 1.0, 0.0);
        for _ in 0..3 { c.next(Some(400.0)); }
        let p = c.next(Some(70.0));
        assert!(p.kind == Kind::Back && (p.secs - 73.0).abs() < 0.1, "one shot through midnight");
        let kinds: Vec<Kind> = [-4.0, -16.0, -28.0].iter().map(|t| c.next(Some(*t)).kind).collect();
        assert!(kinds[0] == Kind::Faces && kinds.iter().all(|k| matches!(k, Kind::Faces | Kind::SweepLeft | Kind::SweepRight)), "{kinds:?}");
        assert!((0..12).map(|_| c.next(Some(3000.0)).kind).any(|k| k == Kind::Side));
    }
    #[test]
    fn orders_of_the_host() {
        let of = |m: &str| Order::read(m);
        for m in ["", "hello", "camera", "/camera faces", "cam faces", "see /cam stop"] { assert_eq!(of(m), None, "{m}: an ordinary message"); }
        for m in ["/cam", "/cam ", "/cam dance", "/cam stop now", "/cam glide", "/cam glide -1", "/cam glide 100", "/cam glide nan", "/cam faces back"] { assert_eq!(of(m), Some(None), "{m}"); }
        for (m, o) in [("/cam faces", Order::Shot(Some(Kind::Faces), 1.0)), (" /CAM Back 2 ", Order::Shot(Some(Kind::Back), 1.0)), ("/cam left", Order::Shot(Some(Kind::SweepLeft), 1.0)), ("/cam side in 3", Order::Shot(Some(Kind::Side), 1.25)),
            ("/cam in", Order::Shot(None, 1.25)), ("/cam out", Order::Shot(None, 0.8)), ("/cam stop", Order::Stop), ("/cam go", Order::Go), ("/cam glide 0", Order::Glide(0.0)), ("/cam glide 4.5", Order::Glide(4.5))] { assert_eq!(of(m), Some(Some(o)), "{m}"); }
        let mut c = Cameraman::new(Style::Gentle, 1.0, 0.0);
        for _ in 0..2 { c.order(Some(Kind::Faces), 1.0); let p = c.next(None); assert!(p.kind == Kind::Faces && p.ordered, "also twice in a row"); }
        let plain = c.next(None);
        assert!(!plain.ordered && plain.kind != Kind::Faces);
        c.order(None, 1.25);
        let p = c.next(None);
        assert!(p.ordered && (20.0..=80.0).contains(&p.zoom));
        c.order(Some(Kind::Side), 1.0);
        assert_eq!(c.next(Some(30.0)).kind, Kind::Back, "nothing cuts into a countdown");
        assert_eq!(c.next(Some(-3.0)).kind, Kind::Side, "it waits until then");
        assert_eq!(Cameraman::under(&Pose { pos: [1.0, 3.4, 2.0], yaw: 30.0, ..Default::default() }), Mark { feet: [1.0, 2.0, 2.0], yaw: 30.0 });
    }
    #[test]
    fn walls_bring_the_camera_nearer_then_elsewhere() {
        let mut c = Cameraman::new(Style::Gentle, 1.0, 0.0);
        let mut sizes = vec![];
        for _ in 0..60 { let p = c.next(None); if p.kind == Kind::Back { sizes.push(p.size); c.blocked(); } else { c.clear(); } }
        assert!(sizes[0] == 1.0 && sizes[1] < 0.7 && sizes.len() < 8, "{sizes:?}");
        for _ in 0..200 { c.next(None); c.blocked(); } // a cupboard: never hangs, never panics
        c.set_mark(Mark::default());
        assert_eq!(c.next(None).size, 1.0);
    }
    #[test]
    fn aims_anew_when_the_player_turns() {
        let mut c = Cameraman::new(Style::Gentle, 1.063, 0.0);
        c.set_mark(Mark { feet: [5.0, 0.0, 2.0], yaw: 30.0 });
        c.next(None);
        let (want, sent) = (c.expected(0.4).unwrap().0, c.local(0.4).unwrap());
        // VRChat plays the path around the player as they are now, not as they were when it was made.
        let now = Mark { feet: [6.0, 0.0, 2.5], yaw: 75.0 };
        let seen = Pose { pos: out(&now, [sent.pos[0] * 1.063, sent.pos[1], sent.pos[2] * 1.063]), pitch: sent.pitch, yaw: sent.yaw + now.yaw, roll: 0.0 };
        assert!(distance(&seen, &want) > 1.0);
        let found = c.anchor(&seen, &sent);
        assert!(apart(&found.feet, &now.feet) < 0.01 && wrap(found.yaw - now.yaw).abs() < 0.01, "{found:?}");
        assert!(!c.stands(found));
        let p = c.again(0.4).unwrap();
        let q = points(&p.json)[1];
        let world = out(&now, [q.0[0] * 1.063, q.0[1], q.0[2] * 1.063]);
        assert!(apart(&world, &want.pos) < 0.02 && wrap(q.2 + now.yaw - want.yaw).abs() < 0.05, "goes on where it should be");
        assert!(c.stands(Mark { feet: [90.0, 0.0, 0.0], yaw: 0.0 }) && c.mark.feet[0] == 90.0, "another place, another crowd");
    }
    fn points_secs(j: &str) -> f64 { serde_json::from_str::<Vec<Value>>(j).unwrap().iter().map(|p| p["Duration"].as_f64().unwrap()).fold(0.0, f64::max) }
    /// As VRChat plays it: two points for each path, straight from one to the other in the time of the first, one path after the other.
    fn played(q: &[Value], mut t: f64) -> (Pose, f32) {
        for w in q.windows(2).filter(|w| w[0]["PathIndex"] == w[1]["PathIndex"]) {
            let secs = w[0]["Duration"].as_f64().unwrap();
            assert!(secs <= 60.0);
            if t < secs {
                let f = |a: &str, b: &str| { let g = |k: usize| (if b.is_empty() { &w[k][a] } else { &w[k][a][b] }).as_f64().unwrap(); (g(0) + (g(1) - g(0)) * t / secs) as f32 };
                return (Pose { pos: [f("Position", "X"), f("Position", "Y"), f("Position", "Z")], pitch: f("Rotation", "X"), yaw: f("Rotation", "Y"), roll: 0.0 }, f("Zoom", ""));
            }
            t -= secs;
        }
        unreachable!()
    }
    #[test]
    fn a_reel_is_many_shots_fixed_in_the_world() {
        let mark = Mark { feet: [5.0, 2.0, 7.0], yaw: 140.0 };
        for style in [Style::Gentle, Style::Party] { for round in 0..6 {
            let mut c = Cameraman::new(style, 1.063, 0.0);
            c.set_mark(mark);
            c.world = true;
            // Asking for more does not help: VRChat ignores a longer message.
            c.most = if round % 2 == 0 { REEL_SIZE } else { 25_000 };
            c.n = round;
            // The player stands somewhere else and looks elsewhere: that is in no number of it.
            c.stands(Mark { feet: [9.0, 2.0, 1.0], yaw: -70.0 });
            let (json, secs) = c.reel(None);
            let q: Vec<Value> = serde_json::from_str(&json).unwrap();
            let n = c.reel.len();
            println!("{n} shots, {secs:.0} s, {} characters", json.len());
            assert!(q.len() == n * 2 && (10..=REEL).contains(&n) && q.len() <= 100 && q.iter().all(|p| p["IsLocal"] == false && (0.1..=60.0).contains(&p["Duration"].as_f64().unwrap())) && json.len() <= 3500, "{} characters", json.len());
            assert!((10.0..=16.1).contains(&(secs / n as f64)), "{secs} s");
            assert!(c.kind().is_none() && c.moves.is_empty(), "only planned");
            // VRChat's cuts come 0.02 s later each time. We find them all by looking, and know at every moment where the camera is.
            let mut last: Option<Kind> = None;
            c.enter(0).unwrap();
            let mut x = 0.0;
            while x < secs + 0.2 {
                let k = c.reel.iter().enumerate().rposition(|(i, s)| s.at + 0.02 * i as f64 <= x).unwrap();
                let (p, zoom) = played(&q, (x - 0.02 * k as f64).min(secs - 0.001).min(c.reel.get(k + 1).map_or(1e9, |s| s.at - 0.0001)));
                if c.cuts(x, Some(&p), true) { last = c.kind(); c.enter(c.i + 1).unwrap(); assert!(last.unwrap().family() != c.kind().unwrap().family()); }
                assert_eq!(c.i, k, "at {x:.2} s");
                let (e, z) = c.expected(((x - c.begun()) / c.now.unwrap().secs).clamp(0.0, 1.0)).unwrap();
                assert!(distance(&p, &e) < 0.1 && wrap(p.yaw - e.yaw).abs() < 0.5 && (p.pitch - e.pitch).abs() < 0.5 && (z - zoom).abs() < 1.0, "{:?} at {x:.2}: {p:?} {e:?}", c.kind());
                assert!(c.shows(&p, 0.5) || c.kind() == Some(Kind::Back) || c.kind() == Some(Kind::Rise));
                x += 0.05;
            }
            assert!(c.i == n - 1 && last.is_some() && c.moves.len() == n.min(6));
        } }
    }
    #[test]
    fn a_reel_goes_through_midnight_without_a_break() {
        for ahead in [10.0, 40.0, 61.0, 74.0, 76.0, 88.0, 90.0, 120.0, 133.0, 171.0] {
            let mut c = Cameraman::new(Style::Party, 1.0, 0.0);
            c.world = true;
            let (json, secs) = c.reel(Some(ahead));
            let on = |t: f64| c.reel.iter().rev().find(|s| s.at <= ahead + t).unwrap().shot.kind;
            if secs < ahead + 20.0 { continue; }
            let back = c.reel.iter().find(|s| s.at <= ahead && s.at + s.shot.secs > ahead).unwrap();
            assert!(back.shot.kind == Kind::Back && (back.at == 0.0 || (58.0..75.0).contains(&(ahead - back.at))) && (back.at + back.shot.secs - ahead - 3.0).abs() < 0.01 || ahead == 10.0, "{ahead}: {back:?}");
            assert!(on(4.0) == Kind::Faces && json.len() <= 3500 && points_secs(&json) <= 60.0, "{ahead}");
        }
    }
    #[test]
    fn what_changes_a_reel() {
        let mut c = Cameraman::new(Style::Gentle, 1.0, 0.0);
        c.reel(None);
        c.enter(0);
        assert!(!c.next_is_spoilt() && !c.has_order() && !c.has_wish());
        // Blocked: left out of the rest and of the next reel.
        let bad = c.kind().unwrap();
        c.blocked();
        assert!((0..c.reel.len() - 1).any(|i| { c.i = i; c.next_is_spoilt() }));
        c.now.as_mut().unwrap().size = 0.3; // even near
        c.blocked();
        c.reel(None);
        assert!(c.reel.iter().all(|s| s.shot.kind.family() != bad.family()));
        c.enter(0);
        assert!((0..c.reel.len() - 1).all(|i| { c.i = i; !c.next_is_spoilt() }));
        c.i = 0;
        let (now, next) = (c.kind().unwrap(), c.reel[1].shot.kind);
        c.suggest(Plan { kind: next, zoom: 1.0, reason: String::new() });
        assert!(!c.has_wish(), "it comes anyway");
        let other = CYCLE.into_iter().find(|k| k.family() != now.family() && k.family() != next.family()).unwrap();
        c.suggest(Plan { kind: other, zoom: 1.0, reason: String::new() });
        assert!(c.has_wish());
        c.order(Some(Kind::Faces), 1.25);
        assert!(c.has_order());
        c.reel(None);
        assert!(!c.has_order() && c.reel[0].ordered && c.reel[0].shot.kind == Kind::Faces && !c.reel[1].ordered);
        // Nobody tells where the camera is: by the clock.
        c.enter(0);
        let end = c.reel[1].at;
        assert!(!c.cuts(end - 0.01, None, false) && c.cuts(end + 0.01, None, false) && !c.missed && !c.cuts(end + 1.4, None, true) && c.cuts(end + 1.6, None, true) && c.missed);
        // A wall of a world: never hangs.
        for _ in 0..300 { c.reel(None); c.enter(0); c.blocked(); }
    }
    #[test]
    fn the_way_back_ends_at_the_start() {
        let a = Pose { pos: [1.0, 2.0, 3.0], pitch: 10.0, yaw: 350.0, roll: 0.0 };
        let b = Pose { pos: [3.0, 1.5, 1.0], pitch: -5.0, yaw: 20.0, roll: 0.0 };
        let (j, secs) = back(&a, &b, (50.0, 45.0), 0.0);
        let q = points(&j);
        assert!(j.contains("\"IsLocal\":false") && (2.5..=9.0).contains(&secs));
        assert_eq!((q[1].0, q[POINTS - 2].0, q[POINTS - 2].3), (a.pos, b.pos, 45.0));
        assert!(wrap(q[POINTS - 2].2 - 20.0).abs() < 0.01 && wrap(q[4].2).abs() < 40.0, "turns the short way");
        assert!(still(1.5, 3.0, 0.0).0.contains("\"IsLocal\":true"));
    }
}
