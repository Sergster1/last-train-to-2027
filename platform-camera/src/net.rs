//! Talking to the server: hello, a beat every two seconds, small preview pictures, photos.
use crate::cameraman::Order;
use crate::clock::{SECOND, now};
use crate::config::{Ticket, name};
use crate::join::{self, Answer, Identity, Join};
use crate::shared::{Hello, Sending, Server, Shared, Source, Tally};
use crate::{VERSION, gpu, logln, logx, passengers};
use serde_json::{Value, json};
use std::sync::Arc;
use std::time::Duration;
use ureq::Agent;
use ureq::unversioned::resolver::{DefaultResolver, ResolvedSocketAddrs, Resolver};
use ureq::unversioned::transport::{DefaultConnector, NextTimeout};
use ureq::tls::{RootCerts, TlsConfig, TlsProvider};

/// Looks names up on the calling thread and remembers them for a minute. ureq's own way starts a new thread for every request, and graphics
/// drivers keep some memory for every thread there ever was: over an evening that adds up.
#[derive(Debug, Default)]
struct Names(std::sync::Mutex<std::collections::HashMap<String, (i64, Vec<std::net::SocketAddr>)>>);

impl Resolver for Names {
    fn resolve(&self, uri: &ureq::http::Uri, _: &ureq::config::Config, _: NextTimeout) -> Result<ResolvedSocketAddrs, ureq::Error> {
        use std::net::ToSocketAddrs;
        let (Some(scheme), Some(host)) = (uri.scheme(), uri.authority()) else { return Err(ureq::Error::HostNotFound) };
        let name = DefaultResolver::host_and_port(scheme, host).ok_or(ureq::Error::HostNotFound)?;
        let known = self.0.lock().unwrap_or_else(|e| e.into_inner()).get(&name).filter(|k| now() - k.0 < 60 * SECOND).map(|k| k.1.clone());
        let list = match known {
            Some(l) => l,
            None => {
                let l: Vec<_> = name.to_socket_addrs()?.take(8).collect();
                self.0.lock().unwrap_or_else(|e| e.into_inner()).insert(name, (now(), l.clone()));
                l
            }
        };
        let mut out = self.empty();
        for a in list { out.push(a); }
        if out.is_empty() { Err(ureq::Error::HostNotFound) } else { Ok(out) }
    }
}

pub fn agent(secs: u64) -> Agent { agent_ms(secs * 1000) }

pub fn agent_ms(ms: u64) -> Agent {
    let c = Agent::config_builder()
        .timeout_global(Some(Duration::from_millis(ms)))
        .http_status_as_error(false)
        .max_redirects(0)
        .user_agent(concat!("PlatformCamera/", env!("CARGO_PKG_VERSION")))
        .tls_config(TlsConfig::builder().provider(TlsProvider::NativeTls).root_certs(RootCerts::PlatformVerifier).build())
        .build();
    Agent::with_parts(c, DefaultConnector::default(), Names::default())
}

fn post(a: &Agent, s: &Shared, t: &Ticket, path: &str, v: &Value) -> Result<(u16, Value), String> {
    let mut r = a.post(format!("{}/cam/api/{path}", s.server())).header("Authorization", format!("Ticket {}", t.full())).header("Content-Type", "application/json").send(v.to_string()).map_err(|e| logx::clean(&e.to_string()))?;
    let code = r.status().as_u16();
    let body = r.body_mut().with_config().limit(65536).read_to_string().unwrap_or_default();
    Ok((code, serde_json::from_str(&body).unwrap_or(Value::Null)))
}

/// The code and, if the server refused, its reason.
fn put(a: &Agent, s: &Shared, t: &Ticket, path: &str, body: &[u8]) -> Result<(u16, String), String> {
    let mut r = a.put(format!("{}/cam/api/{path}", s.server())).header("Authorization", format!("Ticket {}", t.full())).header("Content-Type", "image/jpeg").send(body).map_err(|e| logx::clean(&e.to_string()))?;
    let v: Value = serde_json::from_str(&r.body_mut().with_config().limit(65536).read_to_string().unwrap_or_default()).unwrap_or(Value::Null);
    Ok((r.status().as_u16(), join::sentence(v["error"].as_str().unwrap_or(""))))
}

pub fn parse_hello(v: &Value) -> Option<Hello> {
    let h = Hello {
        n: v["n"].as_u64()? as u8,
        rtsp: v["rtsp"].as_str()?.to_string(),
        user: v["user"].as_str()?.to_string(),
        kbps: v["video"]["kbps"].as_u64().unwrap_or(3000).clamp(500, 8000) as u32,
    };
    (crate::relay::split(&h.rtsp).is_some() && !h.user.is_empty() && h.user.chars().all(|c| c.is_ascii_alphanumeric())).then_some(h)
}

/// What the server says about counting passengers, in every answer: its key changes when it restarts. None from a server that is too old for us.
pub fn parse_radio(v: &Value) -> Option<(String, String)> {
    let text = |k| v["passengers"][k].as_str().filter(|s| (1..=100).contains(&s.len()) && s.bytes().all(|b| b.is_ascii_graphic())).map(str::to_string);
    Some((text("key")?, text("host")?))
}

pub fn parse_tally(s: &str) -> Tally {
    match s { "live" => Tally::Live, "next" => Tally::Next, "ready" => Tally::Ready, _ => Tally::Off }
}

pub const LET_IN: &str = "The host let you in.";
const OLD_SERVER: &str = "This server is older than your program. Please ask the host to update it.";

fn code_state(c: u16, v: &Value) -> Option<Server> {
    let said = || join::sentence(v["error"].as_str().unwrap_or(""));
    match c { 200..=299 => None, 426 => Some(Server::Old(Some(said()).filter(|m| !m.is_empty()).unwrap_or("This program is too old. Please download the new one.".into()))), 401 => Some(Server::BadTicket), 403 => Some(Server::SwitchedOff), c => Some(Server::Away(format!("it answered {c}"))) }
}

/// One question about joining. `Guest KEY` proves who we are; the key itself goes to this server only.
fn guest(a: &Agent, s: &Shared, method: &str, key: &str, code: &str) -> Result<(u16, Value), String> {
    let url = format!("{}/cam/join/{code}", s.server());
    let auth = format!("Guest {key}");
    let mut r = if method == "DELETE" { a.delete(url).header("Authorization", auth).call() } else { a.get(url).header("Authorization", auth).call() }.map_err(|e| logx::clean(&e.to_string()))?;
    let c = r.status().as_u16();
    let body = r.body_mut().with_config().limit(65536).read_to_string().unwrap_or_default();
    Ok((c, serde_json::from_str(&body).unwrap_or(Value::Null)))
}

fn ask(a: &Agent, s: &Shared, key: &str) -> Result<(u16, Value), String> {
    let place = s.instance();
    let v = { let g = s.settings(); join::request(key, &g.operator, &place) }.ok_or("no random numbers from Windows")?;
    let mut r = a.post(format!("{}/cam/join", s.server())).header("Content-Type", "application/json").send(v.to_string()).map_err(|e| logx::clean(&e.to_string()))?;
    let c = r.status().as_u16();
    let body = r.body_mut().with_config().limit(65536).read_to_string().unwrap_or_default();
    Ok((c, serde_json::from_str(&body).unwrap_or(Value::Null)))
}

/// Until the owner accepted us: ask once, then look every ten seconds. Returns when to look again.
fn outside(a: &Agent, s: &Shared) -> i64 {
    let me = s.settings().me.clone();
    logx::add_secret(&me.key);
    let wish = { let mut w = s.wish(); let r = (w.join, w.leave); w.leave = false; r };
    if wish.1 { leave(a, s); return 0; }
    let first = me.code.is_empty();
    if first && !wish.0 { return 0; }
    if first {
        s.st().join = Join::Asking;
        if me.key.is_empty() {
            let Some(i) = Identity::fresh() else { s.st().join = Join::Trouble("Windows gave no random numbers.".into()); return 10 };
            s.settings().me = i;
            s.save(); // before it is used: after a crash the same key asks again and gets the same code
        }
    }
    let key = s.settings().me.key.clone();
    logx::add_secret(&key);
    let r = if first { ask(a, s, &key) } else { guest(a, s, "GET", &key, &me.code) };
    let r = match r { Ok((c, v)) => join::read(c, &v), Err(e) => { logln!("join: {e}"); Answer::Retry("No connection to the server.".into()) } };
    if s.wish().leave { return 0; }
    take(s, r, first)
}

fn take(s: &Shared, r: Answer, first: bool) -> i64 {
    match r {
        Answer::Waiting(code) => {
            s.st().join_fails = 0;
            if let (true, Some(c)) = (first, code) { logln!("asked to join, code {c}"); s.settings().me.code = c; s.wish().join = false; s.save(); }
            if s.settings().me.code.is_empty() { s.st().join = Join::Trouble("The server sent no code.".into()); return 20; }
            s.st().join = Join::Waiting;
            10
        }
        Answer::Accepted(n) => {
            logln!("accepted as camera {n}");
            { let mut st = s.st(); st.in_at = now(); st.notice.clear(); }
            s.say(LET_IN);
            s.settings().me.n = n;
            s.wish().join = false;
            s.save();
            s.st().join = Join::Accepted;
            0
        }
        Answer::Refused(m) => { logln!("refused"); s.settings().me = Identity::default(); s.wish().join = false; s.save(); s.st().join = Join::Refused(m); 5 }
        Answer::Gone(m) => { logln!("the request is gone"); s.settings().me = Identity::default(); s.wish().join = false; s.save(); s.st().join = Join::Gone(m); 0 }
        Answer::Retry(m) => { let mut st = s.st(); st.join_fails += 1; st.join = if first || st.join != Join::Waiting { Join::Trouble(m) } else { Join::Waiting }; 20 }
    }
}

/// Withdraws the request, or gives the camera's number back. Our key is forgotten either way.
fn leave(a: &Agent, s: &Shared) {
    let me = s.settings().me.clone();
    s.halt("");
    if !me.code.is_empty() { let r = guest(a, s, "DELETE", &me.key, &me.code); logln!("left: {:?}", r.map(|x| x.0)); }
    s.settings().me = Identity::default();
    s.wish().join = false;
    s.save();
    s.st().join = Join::Nothing;
}

/// The server does not know our key (any more). Somebody who joined asks once what became of it. Returns when to try again.
fn stranger(a: &Agent, s: &Shared) -> i64 {
    let me = s.settings().me.clone();
    if me.code.is_empty() { s.halt("The server does not know this camera."); return 10; }
    match guest(a, s, "GET", &me.key, &me.code).map(|(c, v)| join::read(c, &v)) {
        Ok(Answer::Accepted(_)) => 5, // it learns new keys a few seconds later
        Ok(Answer::Refused(m)) => { s.halt(&m); take(s, Answer::Refused(m), false) }
        Ok(Answer::Gone(m)) => { s.halt(&m); take(s, Answer::Gone(m), false) }
        Ok(Answer::Waiting(_)) => { s.halt("The host has to accept you again."); s.settings().me.n = 0; s.save(); 5 }
        _ => 10,
    }
}

pub fn run(s: Arc<Shared>) {
    let a = agent(8);
    let mut known: Option<(String, String, String)> = None; // what the server was told
    let mut seen = (None, 0i64); // what is typed, and since when
    let mut photo: Option<i64> = None;
    let mut order: Option<String> = None; // the host's last message, so that an order counts once
    let mut fails = 0u32;
    let mut next = 0i64;
    let mut wait = 0i64;
    let mut told = false; // that the camera is paused
    while !s.stopping() {
        std::thread::sleep(Duration::from_millis(50));
        let (ticket, me) = {
            let place = s.instance();
            let g = s.settings();
            let t = g.me.ticket();
            (t.clone(), t.map(|t| (t.full(), place, name(&g.operator, 24))))
        };
        if s.server().is_empty() { let mut st = s.st(); st.server = Server::Nowhere; st.hello = None; st.radio = None; known = None; continue; }
        if seen.0 != me { seen = (me.clone(), now()); next = 0; }
        let (Some(t), Some(me)) = (ticket, me) else {
            { let mut st = s.st(); st.server = Server::Outside; st.hello = None; st.radio = None; st.host_ai = false; }
            known = None;
            let seen_code = s.settings().me.code.clone();
            let w = {
                let mut w = s.wish();
                if !seen_code.is_empty() { w.join = false; } // asked already: only looking from now on
                w.leave || (w.join && s.st().join != Join::Asking && !matches!(s.st().join, Join::Trouble(_)))
            };
            if w || now() >= wait { wait = now() + outside(&a, &s) * SECOND; }
            continue;
        };
        if std::mem::take(&mut s.wish().leave) { leave(&a, &s); continue; }
        { let mut st = s.st(); if st.join != Join::Accepted { st.join = Join::Accepted; } }
        logx::add_secret(&t.key);
        // A stop or a pause is told at once.
        let paused = { let st = s.st(); st.stopped || s.wants() && st.may() != Some(true) };
        if paused != told { (told, next) = (paused, 0); }
        if now() < next { continue; }

        if known.as_ref() != Some(&me) {
            if now() - seen.1 < SECOND * 12 / 10 { continue; } // still typing
            { let mut st = s.st(); if !matches!(st.server, Server::Ok | Server::Away(_)) { st.server = Server::Trying; } }
            let r = post(&a, &s, &t, "hello", &json!({"instance": me.1, "operator": me.2, "version": VERSION}));
            let (state, wait) = match r {
                Ok((c, v)) => match (code_state(c, &v), parse_hello(&v), parse_radio(&v)) {
                    (None, Some(h), Some(r)) => {
                        logln!("server reached, camera {}", h.n);
                        { let mut st = s.st(); st.hello = Some(h); st.radio = Some(r); }
                        known = Some(me);
                        photo = None;
                        fails = 0;
                        (Server::Ok, 0)
                    }
                    (None, Some(_), None) => (Server::Old(OLD_SERVER.into()), 30),
                    (None, None, _) => (Server::Away("its answer made no sense".into()), 10),
                    (Some(x), ..) => (x, 10),
                },
                Err(e) => { fails += 1; logln!("hello failed: {e}"); (Server::Away("no connection".into()), (2 * fails as i64).min(10)) }
            };
            let wait = if state == Server::BadTicket { stranger(&a, &s) } else { wait };
            if let Server::Old(e) = &state { logln!("server: {e}"); }
            if state == Server::SwitchedOff { s.halt("The host switched your camera off."); }
            s.st().server = state;
            next = now() + wait * SECOND;
            continue;
        }

        next = now() + 2 * SECOND;
        let (sound, count) = { let g = s.settings(); (g.sound, g.passengers) };
        let (body, good) = {
            let st = s.st();
            let good = st.sending == Sending::On && s.sends();
            let blind = good && (st.shut || now() - st.pic_at > 3 * SECOND);
            let mut b = json!({
                "state": if paused { "idle" } else if blind || matches!(st.sending, Sending::Retry { .. }) { "error" } else if good || st.sending == Sending::Starting { "sending" } else { "idle" },
                "fps": if blind || !good { 0.0 } else { (st.sent_fps as f64 * 10.0).round() / 10.0 }, "kbps": st.kbps, "audio_db": if sound { (st.db as f64 * 10.0).round() / 10.0 } else { -90.0 }, "music_warning": sound && st.music,
            });
            passengers::tell(&st, count, &mut b);
            // Why it is paused is not told. The kind of instance only while its picture is sent, so that the host can hide it.
            if paused { b["pause"] = json!(true); } else if s.sends() { b["place"] = json!(st.place.word()); }
            (b, good && !blind)
        };
        match post(&a, &s, &t, "beat", &body) {
            Ok((c, v)) if (200..300).contains(&c) => {
                fails = 0;
                let (mut ask, mut new) = (false, None);
                {
                    let mut st = s.st();
                    st.server = Server::Ok;
                    st.beat_at = now();
                    match parse_radio(&v) { Some(r) => st.radio = Some(r), None => known = None } // None: an older server took over, hello tells
                    let tally = parse_tally(v["tally"].as_str().unwrap_or(""));
                    st.hear(tally, good);
                    st.no_preview = v["preview"] == false;
                    st.host_ai = v["ai"] == true;
                    let said = name(v["message"].as_str().unwrap_or(""), 200);
                    let to_camera = Order::read(&said);
                    // The server's own sentence for somebody nobody has approved yet. It also says it to a camera that the host has put on by hand.
                    let odd = tally == Tally::Live && said.starts_with("Not on the list yet");
                    st.message = if to_camera.is_some() || odd { String::new() } else { said.clone() };
                    // What already stood there when we came is old. Only a new message is an order.
                    if let (Some(o), true) = (to_camera, order.as_ref().is_some_and(|x| *x != said)) { new = Some(o); }
                    order = Some(said);
                    let m = &v["midnight"];
                    st.midnight = m["name"].as_str().and_then(|n| Some((name(n, 40), now() + (m["in"].as_f64()?.clamp(-1e6, 1e8) * SECOND as f64) as i64)));
                    if let Some(p) = v["take_photo"].as_i64() {
                        ask = photo.is_some_and(|old| p > old);
                        photo = Some(p);
                    }
                }
                match new { Some(Some(o)) => s.order(o), Some(None) => logln!("an order of the host that I do not know"), None => {} }
                if ask { s.take_photo(true); }
            }
            Ok((429, _)) => next = now() + 6 * SECOND,
            Ok((c, v)) => {
                known = None; // 404 and the like: say hello again
                next = now() + 4 * SECOND;
                logln!("beat answered {c}");
                if let Some(x) = code_state(c, &v) {
                    if x == Server::SwitchedOff { s.halt("The host switched your camera off."); }
                    if x == Server::BadTicket { next = now() + stranger(&a, &s) * SECOND; }
                    s.st().server = x;
                }
            }
            Err(e) => {
                fails += 1;
                if fails == 1 { logln!("beat failed: {e}"); }
                if fails >= 2 { s.st().server = Server::Away("no connection".into()); known = None; }
            }
        }
    }
    // Tell the server we are leaving, so the host sees it at once.
    let t = s.settings().me.ticket();
    if let (Some(_), Some(t)) = (known, t) {
        let _ = post(&agent(2), &s, &t, "beat", &json!({"state": "idle", "fps": 0.0, "kbps": 0, "audio_db": -90.0, "music_warning": false}));
    }
}

/// Small pictures for the host while sending, and photos.
pub fn uploads(s: Arc<Shared>) {
    let a = agent(20);
    let mut next = 0;
    while !s.stopping() {
        std::thread::sleep(Duration::from_millis(100));
        let Some(t) = s.settings().me.ticket() else { continue };
        if !s.sends() {
            s.photos.lock().unwrap_or_else(|e| e.into_inner()).clear();
            continue;
        }
        let job = s.photos.lock().unwrap_or_else(|e| e.into_inner()).pop_front();
        if let Some((nv12, caption)) = job {
            let (w, h, rgb) = gpu::rgb(&nv12, 1);
            let j = gpu::jpeg(&rgb, w, h, 92);
            if !s.sends() { continue; }
            let r = put(&a, &s, &t, &format!("photo?caption={}", percent(&caption)), &j);
            logln!("photo {} kB: {r:?}", j.len() / 1000);
            s.st().photo_note = Some((match r {
                Ok((200..=299, _)) => "Photo sent. The host looks at it before anyone else does.".into(),
                Ok((429, m)) if m == "Too often." || m.is_empty() => "Too many photos in a short time. Try again in a minute.".into(),
                Ok((_, m)) if !m.is_empty() => format!("The photo was not taken: {m}"),
                _ => "The photo did not get through. Try again.".to_string(),
            }, now()));
        }
        if now() >= next && s.st().server == Server::Ok && s.st().source != Source::None && !s.st().no_preview {
            next = now() + 4 * SECOND;
            if let Some(f) = s.leaving(4) {
                let (w, h, rgb) = gpu::rgb(&f.nv12, 4);
                let j = [80, 60, 40, 20].iter().map(|q| gpu::jpeg(&rgb, w, h, *q)).find(|j| j.len() <= 40_000);
                if let Some(j) = j.filter(|_| s.sends()) { if let Ok((429, _)) = put(&a, &s, &t, "preview", &j) { next += 6 * SECOND; } }
            }
        }
    }
}

/// Asks the host's server what their AI thinks of this picture: only the picture goes out, no key and no words.
pub fn look(a: &Agent, s: &Shared, jpeg: &[u8]) -> Result<(u16, Value), String> {
    let t = s.settings().me.ticket().ok_or("no ticket")?;
    let mut r = a.post(format!("{}/ai/look", s.server())).header("Authorization", format!("Ticket {}", t.full())).header("Content-Type", "image/jpeg").send(jpeg).map_err(|e| logx::clean(&e.to_string()))?;
    let c = r.status().as_u16();
    let b = r.body_mut().with_config().limit(20_000).read_to_string().unwrap_or_default();
    Ok((c, serde_json::from_str(&b).unwrap_or(Value::Null)))
}

pub fn percent(s: &str) -> String {
    s.bytes().map(|b| if b.is_ascii_alphanumeric() || b"-_.~".contains(&b) { (b as char).to_string() } else { format!("%{b:02X}") }).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn answers() {
        let v = json!({"n":3,"rtsp":"rtsp://radio.example.org:554/cam/3","user":"cam3","video":{"w":1280,"h":720,"fps":30,"kbps":3000}});
        assert_eq!(parse_hello(&v).unwrap().kbps, 3000);
        assert!(parse_hello(&json!({"n":3,"rtsp":"file:///c:/x","user":"cam3"})).is_none());
        assert!(parse_hello(&json!({"n":3,"rtsp":"rtsp://a/b","user":"cam3@evil"})).is_none());
        assert!(parse_hello(&Value::Null).is_none());
        assert!(parse_radio(&v).is_none(), "an older server");
        assert!(matches!(code_state(426, &json!({"error": "Please download the new one"})), Some(Server::Old(m)) if m == "Please download the new one."));
        assert!(parse_radio(&json!({"passengers":{"key":"ab","host":"radio.example.org"}})).is_some());
        for bad in [json!(null), json!(["ab", "x"]), json!({"key":"ab"}), json!({"key":"ab","host":""}), json!({"key":7,"host":"x"}), json!({"key":"a\nb","host":"x"})] { assert!(parse_radio(&json!({"passengers": bad})).is_none()); }
        assert_eq!(parse_tally("live"), Tally::Live);
        assert_eq!(parse_tally("??"), Tally::Off);
        assert_eq!(percent("Rooftop 03 夜"), "Rooftop%2003%20%E5%A4%9C");
    }
}
