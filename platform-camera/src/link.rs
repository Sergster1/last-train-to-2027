//! The person's own AI app films (Claude Code, Codex, ...). The app is in charge: the person starts it and tells it to film. It starts `mcp.rs`,
//! which comes in here through the pipe. All it can do is take a shot from our list and get the next picture when that is due.
use crate::ai::{self, AppSeat, SETTLED, Who};
use crate::clock::{SECOND, now};
use crate::pipe::{self, End, Gone};
use crate::shared::Shared;
use crate::{gpu, logln, relay};
use crate::cameraman::Style;
use serde_json::{Value, json};
use std::sync::Arc;
use std::time::Duration;

/// Nobody films for so long: another app may take over, and the person is told.
const IDLE: i64 = 60 * SECOND;
/// An answer later than this is about a picture nobody remembers.
const LATE: i64 = 30 * SECOND;
/// So long without anything to film: the app is told to stop, because every question uses up the person's plan.
const ENOUGH: i64 = 600 * SECOND;

struct Call { id: i64, since: i64, longest: i64, first: &'static str }

struct Guest { end: End, inside: bool, name: String, stuck: i64, call: Option<Call>, last: i64 }

/// The app that films, and the picture it was given last.
#[derive(Default)]
struct Seat { who: Option<usize>, given: Option<(i64, i64)>, next: i64, barren: i64 }

/// The names of the best known apps as people know them; others as they call themselves.
pub fn known(name: &str) -> String {
    let n = crate::config::name(name, 40);
    match n.to_ascii_lowercase().as_str() {
        "" => "an AI app".into(),
        "claude-code" => "Claude Code".into(),
        c if c.starts_with("codex") => "Codex".into(),
        _ => n.chars().filter(|c| c.is_alphanumeric() || " .-_()".contains(*c)).take(24).collect(),
    }
}

/// The app's choice, in the same words and through the same strict reader as every other AI's. Missing words mean "nothing special".
pub fn choice(a: &Value) -> Result<Option<ai::Look>, &'static str> {
    let Some(m) = a.as_object() else { return if a.is_null() { Ok(None) } else { Err(HOW) } };
    let get = |k: &str, d: Value| m.get(k).filter(|v| !v.is_null()).cloned().unwrap_or(d);
    let blocked = get("blocked", json!(false));
    if get("shot", Value::Null).is_null() {
        if m.values().all(Value::is_null) { return Ok(None); }
        if blocked != json!(true) { return Err("Say which shot: back, faces, sweep, side or rise."); }
    }
    let shot = get("shot", json!("back"));
    let direction = get("direction", json!("none"));
    if shot == "sweep" && direction == "none" { return Err("A sweep needs direction left or right."); }
    // `reason` and anything else is not read: no words of an AI go anywhere.
    let v = json!({"blocked": blocked, "aim": get("aim", json!("ok")), "shot": shot, "direction": direction, "zoom": get("zoom", json!("same"))});
    ai::read_look(&v.to_string()).map(Some).ok_or(HOW)
}

const HOW: &str = "Not understood. shot: back, faces, sweep, side or rise; direction: left, right or none; zoom: in, out or same; aim: high, low or ok; blocked: true or false.";

/// Why there is no picture, for the app to pass on.
fn why(s: &Shared) -> &'static str {
    let w = s.wish().clone();
    if w.ai == Who::Host && w.backup == Who::App { if s.st().ai.turn == Who::App { "Nothing is filmed at the moment" } else { "The host's AI is filming, you are next" } }
    else if w.ai != Who::App { "The person has not switched you on in Platform Camera (Advanced, My own AI, My AI app)" }
    else if !s.sends() { "Platform Camera is not sending at the moment" }
    else if w.style == Style::Off { "The auto camera is off" }
    else { "Nothing is filmed at the moment" }
}

fn picture(s: &Shared) -> Option<Vec<u8>> {
    let f = s.leaving(2)?;
    let (w, h, rgb) = gpu::rgb(&f.nv12, 2);
    Some(gpu::jpeg(&rgb, w, h, 60))
}

pub fn run(s: Arc<Shared>) {
    let name = pipe::name(s.args.pipe.as_deref());
    let mut said = false;
    while !s.stopping() {
        match pipe::serve(&name) {
            Ok(v) => { logln!("ready for an AI app"); serve(&s, v); }
            Err(e) => if !said { said = true; logln!("no AI app can connect: {e}"); }
        }
        for _ in 0..50 { if s.stopping() { break; } std::thread::sleep(Duration::from_millis(100)); }
    }
}

fn serve(s: &Shared, ends: Vec<End>) {
    let mut g: Vec<Guest> = ends.into_iter().map(|end| Guest { end, inside: false, name: String::new(), stuck: 0, call: None, last: 0 }).collect();
    let mut seat = Seat::default();
    while !s.stopping() {
        std::thread::sleep(Duration::from_millis(if g.iter().any(|x| x.inside) { 40 } else { 200 }));
        for i in 0..g.len() {
            if !g[i].inside {
                if !g[i].end.arrived() { continue; }
                g[i].inside = true;
            }
            if guest(s, &mut g, i, &mut seat).is_err() {
                if !g[i].name.is_empty() { logln!("{} has left", g[i].name); }
                if seat.who == Some(i) { seat = Seat::default(); }
                g[i].end.free();
                (g[i].inside, g[i].name, g[i].stuck, g[i].call, g[i].last) = (false, String::new(), 0, None, 0);
            }
        }
        if seat.who.is_some_and(|w| g[w].call.is_none() && now() - g[w].last > IDLE) { seat = Seat::default(); }
        let filming = seat.who.is_some();
        let shown = seat.who.or_else(|| g.iter().position(|x| x.inside && !x.name.is_empty()));
        let mut st = s.st();
        let a = &mut st.ai.app;
        *a = AppSeat { connected: g.iter().filter(|x| x.inside && !x.name.is_empty()).count(), name: shown.map(|i| g[i].name.clone()).unwrap_or_default(), filming, looks: a.looks, last: a.last };
    }
}

/// One turn for one app: what it says, what it gets.
fn guest(s: &Shared, g: &mut [Guest], i: usize, seat: &mut Seat) -> Result<(), Gone> {
    for l in g[i].end.lines(4096)? {
        let v: Value = serde_json::from_str(&l).map_err(|_| Gone)?;
        if let Some(n) = v["hello"].as_str() {
            let new = known(n);
            if new != g[i].name { logln!("AI app connected: {new}"); g[i].name = new; }
        } else if v["cancel"].is_i64() {
            if g[i].call.as_ref().is_some_and(|c| Some(c.id) == v["cancel"].as_i64()) { g[i].call = None; g[i].last = now(); }
        } else if let Some(id) = v["id"].as_i64() {
            film(s, g, i, seat, id, &v);
        } else { return Err(Gone); }
    }
    // The picture, when it is due and may be given; else, after a while, words only.
    if let Some(c) = &g[i].call {
        let shot = s.st().shot_at;
        let t = now();
        let pic = if t >= seat.next && shot != 0 && t - shot >= SETTLED && ai::app_may(s) { picture(s) } else { None };
        let answer = if let Some(p) = pic {
            (seat.given, seat.barren) = (Some((shot, t)), 0);
            seat.next = t + (s.settings().ai.app_every * SECOND as f64) as i64;
            let moves = s.st().moves.join(", ");
            { let mut st = s.st(); st.ai.app.looks += 1; st.ai.app.last = t; }
            Some(json!({"id": c.id, "text": format!("{}Moves so far: {}. Call film with your next one.", c.first, if moves.is_empty() { "none" } else { &moves }), "jpeg": relay::base64(&p)}))
        } else if t - c.since >= c.longest {
            if seat.barren == 0 { seat.barren = c.since; }
            let next = { let w = s.wish(); w.ai == Who::Host && w.backup == Who::App } && s.wants();
            let end = if t - seat.barren > ENOUGH && !next { "Stop calling film now and tell the person; they can ask you again." } else { "No picture this time. Call film again." };
            Some(json!({"id": c.id, "text": format!("{}{}. {end}", c.first, why(s))}))
        } else { None };
        if let Some(a) = answer { g[i].end.say(&a); g[i].call = None; g[i].last = now(); }
    }
    if g[i].end.push()? { g[i].stuck = 0; }
    else if g[i].stuck == 0 { g[i].stuck = now(); }
    else if now() - g[i].stuck > 10 * SECOND { return Err(Gone); } // does not read
    Ok(())
}

fn film(s: &Shared, g: &mut [Guest], i: usize, seat: &mut Seat, id: i64, v: &Value) {
    let no = |g: &mut [Guest], t: &str| g[i].end.say(&json!({"id": id, "text": t, "bad": true}));
    if g[i].name.is_empty() { g[i].name = known(""); }
    if g[i].call.is_some() { return no(g, "You are already waiting for a picture. One call at a time."); }
    if seat.who.is_some_and(|w| w != i) { return no(g, "Another AI app is filming already. Stop calling film and tell the person."); }
    if seat.who.is_none() { *seat = Seat { who: Some(i), ..Default::default() }; logln!("{} films", g[i].name); }
    g[i].last = now();
    let look = match choice(&v["film"]) { Ok(l) => l, Err(e) => return no(g, e) };
    let mut first = "";
    if let Some(l) = look {
        match seat.given.take() {
            Some((shot, at)) if now() - at < LATE => if ai::app_may(s) {
                // After a wall, look again sooner.
                if l.blocked { seat.next = seat.next.min(now() + 5 * SECOND); }
                ai::accept(s, shot, l);
            },
            Some(_) => first = "Your last choice came too late and was not used. ",
            None => {}
        }
    }
    g[i].call = Some(Call { id, since: now(), longest: v["longest"].as_i64().unwrap_or(45).clamp(1, 110) * SECOND, first });
}
