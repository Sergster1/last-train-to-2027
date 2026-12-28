//! The window. Drawn on a fixed 1060 x 640 board that grows and shrinks with the window, so it always fits.
use crate::ai::{AiSettings, HAIKU, LOCAL, Provider, Who};
use crate::cameraman::Style;
use crate::checks::{self, Check, Fix, Level};
use crate::clock::{SECOND, now};
use crate::config::{Settings, Ticket, name, server_address};
use crate::join::{Identity, Join};
use crate::place::Place;
use crate::shared::{Aboard, Card, Sending, Server, Shared, Source, State, Tally};
use crate::{BAND, GUIDE, W, encode, engine, gpu, logln};
use eframe::egui::{self, Align2, Color32, FontFamily, FontId, Id, Pos2, Rect, Response, Sense, Shape, Stroke, StrokeKind, TextEdit, Ui, Vec2, pos2, vec2};
use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::Duration;

const NAVY: Color32 = Color32::from_rgb(0x10, 0x14, 0x2B);
const PANEL: Color32 = Color32::from_rgb(0x1B, 0x21, 0x42);
const LINE: Color32 = Color32::from_rgb(0x35, 0x3D, 0x68);
const CREAM: Color32 = Color32::from_rgb(0xFF, 0xF1, 0xD7);
const MELON: Color32 = Color32::from_rgb(0xFF, 0x98, 0x78);
const MINT: Color32 = Color32::from_rgb(0x76, 0xE2, 0xD1);
const DIM: Color32 = Color32::from_rgb(0xA9, 0xAC, 0xC4);

pub const BOARD: Vec2 = vec2(1060.0, 640.0);
/// Fits VRChat's chat box (144 characters).
pub const CHAT_LINE: &str = "Heads up: my camera may show this instance live on the New Year radio stream (no sound). Don't want to be on it? Tell me and I'll stop.";
pub const CHAT_SOUND: &str = "Heads up: this instance may go live on the New Year radio stream, picture and sound. Don't want to be on it? Tell me and I'll stop the camera.";
/// Red-brown that reads on cream.
const RUST: Color32 = Color32::from_rgb(0x9A, 0x35, 0x18);

fn light(size: f32) -> FontId { FontId::new(size, FontFamily::Proportional) }
fn bold(size: f32) -> FontId { FontId::new(size, FontFamily::Name("bold".into())) }
fn r(x: f32, y: f32, w: f32, h: f32) -> Rect { Rect::from_min_size(pos2(x, y), vec2(w, h)) }

/// Fonts that every Windows 10 and 11 has: Bahnschrift (the DIN of road and rail signs) and Yu Gothic for Japanese.
fn fonts(ctx: &egui::Context) {
    let mut f = egui::FontDefinitions::default();
    let dir = std::path::PathBuf::from(std::env::var_os("WINDIR").unwrap_or_else(|| "C:\\Windows".into())).join("Fonts");
    let mut chain = |names: &[(&str, &str, f32)], fam: FontFamily| {
        let base = f.families.get(&FontFamily::Proportional).cloned().unwrap_or_default();
        let mut list = vec![];
        for (key, file, wght) in names {
            if let Ok(b) = std::fs::read(dir.join(file)) {
                let mut t = egui::FontTweak::default();
                if *wght > 0.0 { t.coords.push(b"wght", *wght); }
                f.font_data.insert(key.to_string(), Arc::new(egui::FontData::from_owned(b).tweak(t)));
                list.push(key.to_string());
            }
        }
        list.extend(base);
        f.families.insert(fam, list);
    };
    chain(&[("din-b", "bahnschrift.ttf", 700.0), ("yu-b", "YuGothB.ttc", 0.0), ("ui-b", "seguisb.ttf", 0.0)], FontFamily::Name("bold".into()));
    chain(&[("din", "bahnschrift.ttf", 400.0), ("yu", "YuGothM.ttc", 0.0), ("ui", "segoeui.ttf", 0.0)], FontFamily::Proportional);
    ctx.set_fonts(f);
}

#[derive(Clone, Copy, PartialEq)]
enum Ask { Join, Send }

pub struct App {
    s: Arc<Shared>,
    threads: Vec<std::thread::JoinHandle<()>>,
    instance: String,
    operator: String,
    server: String,
    /// The card that must be read before anything is sent: before the first request, and before sending in each session.
    asking: Option<Ask>,
    /// Pressed "leave" once.
    leaving: i64,
    ai_open: bool,
    /// Which of the three choices is shown.
    ai_tab: Who,
    ai_agreed: bool,
    /// Who should take over from the host's AI, and whether the notice for that was accepted.
    ai_backup: Who,
    ai_backup_agreed: bool,
    ai_text: [String; 8],
    /// Which of the AI card's copy buttons was pressed last.
    ai_copied: (usize, i64),
    told: bool,
    copied: i64,
    open_row: Option<usize>,
    tex: Option<egui::TextureHandle>,
    tex_t: i64,
    born: i64,
    shot: bool,
    auto_set: bool,
    auto_ai: bool,
    did: usize,
    title: Tally,
}

impl App {
    pub fn new(cc: &eframe::CreationContext, s: Arc<Shared>) -> App {
        fonts(&cc.egui_ctx);
        cc.egui_ctx.set_theme(egui::Theme::Dark);
        cc.egui_ctx.all_styles_mut(|st| {
            st.visuals.override_text_color = Some(CREAM);
            st.visuals.selection.bg_fill = Color32::from_rgb(0x4A, 0x55, 0x90);
            st.visuals.text_cursor.stroke = Stroke::new(2.0, MELON);
            st.interaction.selectable_labels = false;
        });
        let set = s.settings().clone();
        let t = s.args.test.clone();
        if t.consent { s.consent.store(true, Ordering::Relaxed); }
        if t.window { s.wish().window = true; }
        if let Some(t) = t.ticket.as_deref().and_then(Ticket::parse) { s.settings().me = Identity { key: t.key, n: t.n, ..Default::default() }; }
        let _ = s.ctx.set(cc.egui_ctx.clone());
        let threads = engine::start(&s);
        let ai = &set.ai;
        let ai_text = [ai.base.clone(), ai.model.clone(), ai.key.clone(), num(ai.every), num(ai.price_in), num(ai.price_out), num(ai.cap), num(ai.app_every)];
        let mut a = App {
            operator: if t.instance.is_some() && set.operator.is_empty() { "Mina".into() } else { set.operator }, instance: t.instance.unwrap_or(set.instance), server: set.server, s, threads,
            asking: None, leaving: 0, ai_open: false, ai_tab: Who::Nobody, ai_agreed: false, ai_backup: Who::Nobody, ai_backup_agreed: false, ai_text, ai_copied: (0, 0), told: false, copied: 0, open_row: None, tex: None, tex_t: 0, born: now(), shot: false, auto_set: false, auto_ai: false, did: 0, title: Tally::Off,
        };
        a.keep();
        a
    }

    /// Takes over what was typed, and saves it.
    fn keep(&mut self) {
        let mut g = self.s.settings();
        let new = Settings { instance: name(&self.instance, 40), operator: name(&self.operator, 24), server: self.server.trim().chars().take(200).collect(), ..g.clone() };
        if *g != new {
            *g = new;
            drop(g);
            self.s.save();
        }
    }

    fn tests(&mut self, ctx: &egui::Context) {
        let shared = self.s.clone();
        let t = &shared.args.test;
        let age = (now() - self.born) as f32 / SECOND as f32;
        if t.autostart && !self.s.wants() && self.s.st().notice.is_empty() && engine::ready(&self.s) && self.s.latest(1).is_some() {
            if self.s.consent.load(Ordering::Relaxed) { self.s.start(); } else { self.asking = Some(Ask::Send); }
        }
        if let (Some(a), false) = (&t.auto, self.auto_set) {
            if self.s.st().pose.is_some() || age > 8.0 || a == "off" {
                let y = match a.as_str() { "gentle" => Style::Gentle, "party" => Style::Party, _ => Style::Off };
                self.s.settings().style = y;
                self.s.wish().style = y;
                self.auto_set = true;
            }
        }
        match t.card.as_deref() { Some("consent") => { self.asking = Some(Ask::Send); } Some("trust") => { self.asking = Some(Ask::Join); } Some("ai") if !self.ai_open => { self.open_ai(); } _ => {} }
        if let Some(b) = &t.ai { // a fake AI service on this PC
            if b.starts_with("http://127.0.0.1:") && self.s.wants() && !self.auto_ai {
                self.auto_ai = true;
                self.s.settings().ai = AiSettings { provider: Provider::Compatible, base: b.clone(), model: "fake".into(), every: 5.0, price_in: 300.0, price_out: 300.0, ..Default::default() };
                self.s.wish().ai = Who::Own;
            }
        }
        if let (Some(p), false) = (&t.shot, self.shot) {
            if age > t.shot_after {
                self.shot = true;
                let p = p.clone();
                ctx.request_screenshot(move |i| {
                    let rgb: Vec<u8> = i.pixels().iter().flat_map(|c| [c.r(), c.g(), c.b()]).collect();
                    let _ = image::save_buffer(&p, &rgb, i.resolution()[0] as u32, i.resolution()[1] as u32, image::ExtendedColorType::Rgb8);
                });
            }
        }
        while let Some((at, what)) = t.todo.get(self.did) {
            if age < *at { break; }
            self.did += 1;
            logln!("test: {what}");
            match what.as_str() {
                "mark" => self.s.wish().mark = true,
                "hostai" => self.s.wish().ai = Who::Host,
                "appai" => self.s.wish().ai = Who::App,
                "noai" => self.s.wish().ai = Who::Nobody,
                "thenkey" => { self.ai_backup = Who::Own; self.ai_backup_agreed = true; self.s.wish().backup = Who::Own; }
                "thenapp" => { self.ai_backup = Who::App; self.ai_backup_agreed = true; self.s.wish().backup = Who::App; }
                "thennobody" => { self.ai_backup = Who::Nobody; self.ai_backup_agreed = false; self.s.wish().backup = Who::Nobody; }
                "aicard" => self.open_ai(),
                "tabapp" => self.ai_tab = Who::App,
                "tabown" => self.ai_tab = Who::Own,
                "tabhost" => self.ai_tab = Who::Host,
                "stop" => self.s.wish().halt += 1,
                "home" => { self.s.settings().style = Style::Off; self.s.wish().style = Style::Off; }
                "off" => self.s.wish().style = Style::Off,
                "gentle" => self.s.wish().style = Style::Gentle,
                "photo" => self.s.take_photo(false),
                "open" => self.s.wish().open_camera = true,
                "end" => self.s.halt(""),
                "start" => self.s.start(),
                "join" => self.s.wish().join = true,
                "leave" => self.s.wish().leave = true,
                "sound" => self.s.settings().sound = true,
                "count" => self.s.settings().passengers = true,
                "yes" => { let v = self.s.st().visit; self.s.anyway(v); }
                "no" => self.s.st().card = Card::None,
                "minimize" => ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(true)),
                "nocount" => self.s.settings().passengers = false,
                _ => {}
            }
        }
        if t.exit_after > 0.0 && age > t.exit_after { ctx.send_viewport_cmd(egui::ViewportCommand::Close); }
    }
}

impl Drop for App {
    fn drop(&mut self) {
        self.s.want.store(false, Ordering::Relaxed);
        self.s.stop.store(true, Ordering::Relaxed);
        let t = std::time::Instant::now();
        while t.elapsed() < Duration::from_secs(4) && self.threads.iter().any(|h| !h.is_finished()) { std::thread::sleep(Duration::from_millis(20)); }
        logln!("closed");
    }
}

/// The tally as the person should read it. When the server is silent we must not pretend to know.
pub fn tally(st: &State, wants: bool, t: i64) -> (Tally, String) {
    if !wants && st.stopped { return (Tally::Off, "Your camera is stopped. Nobody sees or hears this instance.".into()); }
    if !wants { return (Tally::Off, "No picture is sent. Nobody sees or hears your instance.".into()); }
    if st.may() != Some(true) { return (Tally::Off, "You are changing instance. Nothing is sent on the way.".into()); }
    if t - st.beat_at > 7 * SECOND {
        return match st.tally {
            Tally::Live if t - st.beat_at < 30 * SECOND => (Tally::Live, "Lost contact with the server. Assume you are still on air.".into()),
            _ => (Tally::Off, "No contact with the server. I keep trying.".into()),
        };
    }
    match (&st.sending, st.tally) {
        (_, Tally::Live) => (Tally::Live, "Everyone watching sees your instance.".into()),
        (Sending::Retry { .. }, _) => (Tally::Off, "The video line broke. I am reconnecting.".into()),
        (Sending::Starting, _) => (Tally::Off, "Connecting...".into()),
        (_, Tally::Next) => (Tally::Next, "You are next. Point the camera at your people.".into()),
        (_, Tally::Ready) => (Tally::Ready, "The director sees you. You are not on air.".into()),
        (_, Tally::Off) => (Tally::Off, "Sending. Waiting for the director's side to see it.".into()),
    }
}

pub const BACK: &str = "You are back. Start the camera again?";

/// Why the camera was stopped by itself, and what that means.
pub fn stopped(p: Place) -> (&'static str, &'static str) {
    if p == Place::Blind { ("I cannot read VRChat's log any more, so I stopped your camera.", "Without it I cannot notice when you go to a private instance.") }
    else { ("You joined a private instance, so I stopped your camera.", "Nothing from here is sent: no picture, no sound, no photos. Viewers see the closed doors, and nobody is told why.") }
}

/// How many are aboard, or why nobody is counted. True: there is a number.
fn aboard(st: &State, on: bool) -> (String, bool) {
    (match st.aboard {
        _ if !on => "Press to count the passengers in your instance (only the number is sent).",
        _ if st.radio.is_none() => "Counting starts when the server is reached.",
        Aboard::Here(n) => return (format!("{n} aboard in your instance"), true),
        Aboard::Unknown => "One moment, I am counting.",
        Aboard::Closed => "Counting starts when VRChat is running.",
        Aboard::Elsewhere => "Counting starts when the radio plays in your world.",
        Aboard::NoLog => "I cannot count yet. Please switch on Logging in VRChat's settings.",
    }.into(), false)
}

pub fn clock_text(secs: i64) -> String {
    if secs <= 0 { return "now!".into(); }
    if secs >= 100 * 3600 { return format!("{} days", secs / 86400); }
    format!("{:02}:{:02}:{:02}", secs / 3600, secs / 60 % 60, secs % 60)
}

/// Why the big button cannot be pressed yet, if so.
fn missing(st: &State, vr: bool, picture: bool) -> Option<&'static str> {
    match st.server { Server::Ok => {} Server::SwitchedOff => return Some("Switched off by the director"), Server::Old(_) => return Some("Program or server too old"), _ => return Some("Looking for the server...") }
    if !vr { return Some("Start VRChat first"); }
    if st.place == Place::Unsure { return Some("Waiting for your instance..."); }
    if !picture { return Some("Open the stream camera first"); }
    if !st.encoder_error.is_empty() { return Some("No video encoder"); }
    if st.encoder.is_empty() { return Some("One moment..."); }
    None
}

fn wrap(ui: &Ui, at: Pos2, width: f32, text: &str, font: FontId, color: Color32) -> f32 {
    let g = ui.painter().layout(text.into(), font, color, width);
    let h = g.size().y;
    ui.painter().galley(at, g, color);
    h
}

/// One line that shrinks (down to 60 %) and is then cut, so nothing ever runs out of its box.
fn fit(ui: &Ui, at: Pos2, anchor: Align2, width: f32, text: &str, size: f32, heavy: bool, color: Color32) {
    let f = |s| if heavy { bold(s) } else { light(s) };
    let mut s = size;
    let mut text = text.to_string();
    loop {
        let g = ui.painter().layout_no_wrap(text.clone(), f(s), color);
        if g.size().x <= width || text.is_empty() { let p = anchor.anchor_size(at, g.size()).min + vec2(0.0, s * 0.12); ui.painter().galley(p, g, color); return; }
        if s > size * 0.6 { s -= 1.0; } else { text = text.trim_end_matches('…').chars().take(text.chars().count().saturating_sub(2)).collect::<String>() + "…"; if text == "…" { return; } }
    }
}

fn button(ui: &mut Ui, rect: Rect, label: &str, size: f32, fill: Color32, ink: Color32, on: bool) -> Response {
    let resp = ui.interact(rect, Id::unique(("b", label, rect.min.x as i32, rect.min.y as i32)), if on { Sense::click() } else { Sense::hover() });
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, on, label));
    let (mut fill, mut ink) = (fill, ink);
    if on && resp.hovered() { fill = if fill == Color32::TRANSPARENT { LINE } else { fill.lerp_to_gamma(Color32::WHITE, 0.25) }; ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand); }
    if !on { fill = PANEL; ink = DIM; }
    ui.painter().rect(rect, 6.0, fill, Stroke::new(1.5, if on { ink.gamma_multiply(0.8) } else { LINE }), StrokeKind::Inside);
    if resp.has_focus() { ui.painter().rect_stroke(rect.expand(3.0), 8.0, Stroke::new(2.0, CREAM), StrokeKind::Inside); }
    fit(ui, rect.center(), Align2::CENTER_CENTER, rect.width() - 16.0, label, size, true, ink);
    resp
}

impl eframe::App for App {
    fn logic(&mut self, ctx: &egui::Context, _: &mut eframe::Frame) {
        ctx.request_repaint_after(Duration::from_millis(60));
    }

    fn ui(&mut self, ui: &mut Ui, _: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        self.tests(&ctx);
        // Fit the board into the window.
        let room = ctx.content_rect().size() * ctx.zoom_factor();
        let z = (room.x / BOARD.x).min(room.y / BOARD.y).clamp(0.4, 4.0);
        if (z - ctx.zoom_factor()).abs() > 0.004 { ctx.set_zoom_factor(z); }
        let room = ctx.content_rect();
        ui.painter().rect_filled(room, 0.0, NAVY);

        let st = self.s.st().clone();
        let (vr, wants, t) = (self.s.vr_pid().is_some(), self.s.wants(), now());
        let (lamp, words) = tally(&st, wants, t);
        if lamp != self.title {
            self.title = lamp;
            ctx.send_viewport_cmd(egui::ViewportCommand::Title(match lamp { Tally::Live => "● ON AIR - Platform Camera", Tally::Next => "NEXT - Platform Camera", Tally::Ready => "Ready - Platform Camera", Tally::Off => "Platform Camera" }.into()));
        }

        let open = self.asking.is_none() && !self.ai_open && st.card == Card::None;
        let inside = self.s.settings().me.joined();
        self.sign(ui, &st, lamp, &words, t);
        if inside { self.preview(ui, &st, vr, lamp, open); self.passengers(ui, &st, open); } else { self.outside(ui, &st, open, t); }
        self.meter(ui, &st, open);
        self.moves(ui, &st, wants, open, t);
        self.setup(ui, &st, wants, open, inside, t);
        self.list(ui, open);
        self.big_button(ui, &st, vr, wants, open, inside, t);
        if lamp == Tally::Live {
            ui.painter().rect_stroke(room, 0.0, Stroke::new(8.0, MELON), StrokeKind::Inside);
        }
        if st.card != Card::None { self.place_card(ui, room, &st); }
        else if let Some(a) = self.asking { self.trust(ui, room, a, t); }
        else if self.ai_open { self.ai_card(ui, room, &st); }
    }
}

impl App {
    /// The tally: a platform departure sign across the whole width.
    fn sign(&self, ui: &Ui, st: &State, lamp: Tally, words: &str, t: i64) {
        let p = ui.painter();
        let full = Rect::from_min_max(pos2(0.0, 0.0), pos2(ui.ctx().content_rect().max.x.max(BOARD.x), 112.0));
        let (fill, ink, word) = match lamp {
            Tally::Off => (PANEL, DIM, "OFF"),
            Tally::Ready => (Color32::from_rgb(0x17, 0x3F, 0x4A), MINT, "READY"),
            Tally::Next => (CREAM, NAVY, "NEXT"),
            Tally::Live => (MELON, NAVY, "ON AIR"),
        };
        p.rect_filled(full, 0.0, fill);
        // Lamp: hollow, ring, half, full. Readable without colours too.
        let c = pos2(62.0, 56.0);
        match lamp {
            Tally::Off => { p.circle_stroke(c, 22.0, Stroke::new(4.0, LINE)); }
            Tally::Ready => { p.circle_stroke(c, 22.0, Stroke::new(5.0, ink)); p.circle_filled(c, 8.0, ink); }
            Tally::Next => {
                let on = t / (SECOND / 2) % 2 == 0;
                p.circle_stroke(c, 22.0, Stroke::new(5.0, ink));
                if on { p.circle_filled(c, 15.0, MELON); }
            }
            Tally::Live => {
                let k = (t % (2 * SECOND)) as f32 / SECOND as f32 * std::f32::consts::PI;
                p.circle_filled(c, 24.0 + 6.0 * k.sin().abs(), ink.gamma_multiply(0.25));
                p.circle_filled(c, 23.0, ink);
            }
        }
        fit(ui, pos2(108.0, 46.0), Align2::LEFT_CENTER, 480.0, word, 68.0, true, ink);
        fit(ui, pos2(110.0, 93.0), Align2::LEFT_CENTER, 490.0, words, 17.0, false, ink);

        let b = r(640.0, 14.0, 400.0, 84.0);
        let empty = st.message.is_empty();
        p.rect_filled(b, 6.0, if lamp == Tally::Off { NAVY } else { NAVY.gamma_multiply(if lamp == Tally::Ready { 0.6 } else { 1.0 }) });
        p.text(b.min + vec2(14.0, 9.0), Align2::LEFT_TOP, "FROM THE DIRECTOR", bold(12.0), MINT);
        if empty && !self.s.wants() {
            // The first thing to read before anything is sent.
            p.rect_filled(b, 6.0, CREAM);
            p.text(b.min + vec2(14.0, 8.0), Align2::LEFT_TOP, "PLEASE READ FIRST", bold(12.0), RUST);
            wrap(ui, b.min + vec2(14.0, 25.0), b.width() - 24.0, "People in your instance may be seen on the public radio screen: tell them. The auto camera drives your VRChat camera to film the crowd.", bold(14.0), NAVY);
        }
        else if empty { p.text(b.min + vec2(14.0, 32.0), Align2::LEFT_TOP, "no message", light(17.0), DIM); }
        else {
            let long = st.message.chars().count() > 44;
            let q = p.with_clip_rect(b.shrink(4.0));
            let g = q.layout(st.message.clone(), bold(if st.message.chars().count() > 96 { 13.0 } else if long { 16.0 } else { 20.0 }), CREAM, b.width() - 28.0);
            q.galley(b.min + vec2(14.0, 27.0), g, CREAM);
        }
        p.rect_filled(Rect::from_min_max(pos2(0.0, 112.0), pos2(full.max.x, 116.0)), 0.0, if lamp == Tally::Live { NAVY } else { MELON });
    }

    fn preview(&mut self, ui: &mut Ui, st: &State, vr: bool, lamp: Tally, open: bool) {
        ui.painter().rect_filled(r(20.0, 130.0, 600.0, 317.25), 0.0, PANEL);
        let b = r(38.0, 130.0, 564.0, 317.25);
        self.picture(ui, st, vr, lamp, b);
        if st.stopped && st.may() == Some(true) {
            let q = r(b.min.x + 60.0, b.center().y - 56.0, b.width() - 120.0, 112.0);
            ui.painter().rect_filled(q, 6.0, CREAM);
            ui.painter().text(q.center() - vec2(0.0, 30.0), Align2::CENTER_CENTER, BACK, bold(21.0), NAVY);
            let why = missing(st, vr, self.s.latest(3).is_some());
            if button(ui, r(q.center().x - 150.0, q.center().y - 2.0, 300.0, 42.0), why.unwrap_or("START THE CAMERA AGAIN"), 18.0, MINT, NAVY, open && why.is_none()).clicked() { self.s.start(); }
        }
        // Always there while an AI is switched on: who gets the pictures now.
        if let Some((on, words)) = crate::ai::sign(&self.s) {
            let p = ui.painter();
            let g = p.layout_no_wrap(words, bold(13.0), if on { NAVY } else { CREAM });
            let q = Rect::from_min_size(b.min + vec2(8.0, 7.0), g.size() + vec2(16.0, 6.0));
            p.rect(q, 4.0, if on { MINT } else { NAVY }, Stroke::new(1.0, if on { MINT } else { LINE }), StrokeKind::Inside);
            p.galley(q.min + vec2(8.0, 3.0), g, NAVY);
        }
    }

    fn picture(&mut self, ui: &mut Ui, st: &State, vr: bool, lamp: Tally, b: Rect) {
        let fresh = self.s.latest(3);
        if let Some(f) = &fresh {
            if f.t - self.tex_t >= SECOND / 16 {
                self.tex_t = f.t;
                let (w, h, rgb) = gpu::rgb(&f.nv12, 2);
                let img = egui::ColorImage::from_rgb([w, h], &rgb);
                match &mut self.tex { Some(x) => x.set(img, egui::TextureOptions::LINEAR), None => self.tex = Some(ui.ctx().load_texture("preview", img, egui::TextureOptions::LINEAR)) }
            }
        }
        let p = ui.painter().clone();
        let k = b.width() / W as f32;
        if let (Some(_), Some(x)) = (&fresh, &self.tex) {
            p.image(x.id(), b, Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)), Color32::WHITE);
            // What viewers do not see is dimmed; where faces should be is framed.
            let shade = Color32::from_rgba_unmultiplied(0x10, 0x14, 0x2B, 190);
            let (y0, y1) = (b.min.y + BAND.0 as f32 * k, b.min.y + BAND.1 as f32 * k);
            p.rect_filled(Rect::from_min_max(b.min, pos2(b.max.x, y0)), 0.0, shade);
            p.rect_filled(Rect::from_min_max(pos2(b.min.x, y1), b.max), 0.0, shade);
            for y in [y0, y1] { p.hline(b.x_range(), y, Stroke::new(1.0, CREAM.gamma_multiply(0.6))); }
            let g = r(b.min.x + GUIDE.0 as f32 * k, b.min.y + GUIDE.1 as f32 * k, GUIDE.2 as f32 * k, GUIDE.3 as f32 * k);
            let line = |c: Color32, w: f32| for q in [[g.left_top(), g.right_top()], [g.right_top(), g.right_bottom()], [g.right_bottom(), g.left_bottom()], [g.left_bottom(), g.left_top()]] {
                p.extend(Shape::dashed_line(&q, Stroke::new(w, c), 9.0, 7.0));
            };
            line(NAVY.gamma_multiply(0.7), 3.5);
            line(CREAM.gamma_multiply(0.85), 1.5);
            let tag = r(g.min.x, g.min.y - 20.0, 88.0, 17.0);
            p.rect_filled(tag, 3.0, NAVY.gamma_multiply(0.75));
            p.text(tag.center(), Align2::CENTER_CENTER, "faces in here", light(13.0), CREAM);
            p.text(b.right_top() + vec2(-10.0, 8.0), Align2::RIGHT_TOP, "dimmed: photos only, not on air", light(12.0), DIM);
            if st.holding() {
                let q = r(b.min.x + 60.0, b.center().y - 34.0, b.width() - 120.0, 68.0);
                p.rect_filled(q, 6.0, CREAM);
                p.text(q.center() - vec2(0.0, 13.0), Align2::CENTER_CENTER, "The view is blocked", bold(20.0), NAVY);
                p.text(q.center() + vec2(0.0, 14.0), Align2::CENTER_CENTER, "Viewers see the \"back in a moment\" card until it is clear.", light(15.0), NAVY);
            }
            if self.s.wish().window && button(ui, r(b.min.x + 10.0, b.max.y - 36.0, 210.0, 26.0), "Back to the stream camera", 13.0, NAVY, CREAM, true).clicked() { self.s.wish().window = false; }
        } else {
            p.rect_filled(b, 0.0, PANEL);
            // An empty track running to the horizon.
            let c = b.center() + vec2(0.0, -30.0);
            let q = p.with_clip_rect(b);
            for i in -7..=7 { q.line_segment([c + vec2(i as f32 * 12.0, 40.0), c + vec2(i as f32 * 95.0, 260.0)], Stroke::new(1.0, LINE)); }
            for i in 0..9 { let y = 40.0 + 1.55f32.powi(i) * 5.0; q.hline(b.x_range(), c.y + y, Stroke::new(1.0, LINE)); }
            p.text(c - vec2(0.0, 44.0), Align2::CENTER_CENTER, if self.s.sends() { "Picture lost" } else { "No picture yet" }, bold(30.0), CREAM);
            p.text(c - vec2(0.0, 12.0), Align2::CENTER_CENTER, if vr && self.s.sends() { "Viewers see a \"back in a moment\" card. Open the Stream camera again." } else if vr { "Open the camera in VRChat and choose Stream" } else { "VRChat is not running" }, light(17.0), DIM);
            if vr && st.source == Source::None {
                let others: Vec<_> = st.senders.iter().take(3).collect();
                if !others.is_empty() && self.s.args.sender.is_none() {
                    p.text(pos2(b.center().x, b.max.y - 78.0), Align2::CENTER_CENTER, "Other programs share a picture. Use one only if it is the right one:", light(14.0), DIM);
                    let n = others.len() as f32;
                    for (i, o) in others.iter().enumerate() {
                        let x = b.center().x - n * 95.0 + i as f32 * 190.0 + 5.0;
                        if button(ui, r(x, b.max.y - 58.0, 180.0, 30.0), o, 15.0, NAVY, CREAM, true).clicked() { self.s.wish().picked = Some(o.to_string()); }
                    }
                }
            }
        }
        p.rect_stroke(b, 0.0, Stroke::new(if lamp == Tally::Live { 4.0 } else { 1.5 }, if lamp == Tally::Live { MELON } else { LINE }), StrokeKind::Outside);
            }

    /// The people in this instance, counted here. Only the number goes to the server, also while no picture is sent.
    fn passengers(&self, ui: &mut Ui, st: &State, open: bool) {
        let on = self.s.settings().passengers;
        if button(ui, r(20.0, 455.0, 112.0, 24.0), if on { "COUNT: ON" } else { "COUNT: OFF" }, 13.5, if on { MINT } else { NAVY }, if on { NAVY } else { CREAM }, open).clicked() { self.s.settings().passengers = !on; self.s.save(); }
        let (words, good) = aboard(st, on);
        fit(ui, pos2(146.0, 466.5), Align2::LEFT_CENTER, if good { 300.0 } else { 474.0 }, &words, if good { 17.0 } else { 14.5 }, good, if good { CREAM } else { DIM });
        if good { ui.painter().text(pos2(620.0, 468.0), Align2::RIGHT_CENTER, "only the number is sent", light(14.5), DIM); }
    }

    fn meter(&self, ui: &mut Ui, st: &State, open: bool) {
        let on = self.s.settings().sound;
        if button(ui, r(20.0, 484.0, 112.0, 24.0), if on { "SOUND: ON" } else { "SOUND: OFF" }, 13.5, if on { MINT } else { NAVY }, if on { NAVY } else { CREAM }, open).clicked() { self.s.settings().sound = !on; self.s.save(); }
        let p = ui.painter();
        if !on { p.text(pos2(146.0, 497.0), Align2::LEFT_CENTER, "No sound is sent. Press to send VRChat's sound with the picture.", light(14.5), DIM); return; }
        let (x0, n) = (146.0, 52);
        let lit = ((st.db + 60.0) / 60.0 * n as f32).round() as i32;
        for i in 0..n {
            let c = if i >= 49 { MELON } else if i >= 40 { CREAM } else { MINT };
            p.rect_filled(r(x0 + i as f32 * 7.6, 488.0, 5.4, 16.0), 1.0, if i < lit { c } else { PANEL });
        }
        let word = if !st.sound_open { "waiting" } else if st.db < -70.0 { "silent" } else if st.db < -45.0 { "quiet" } else if st.db > -5.0 { "very loud" } else { "good" };
        p.text(pos2(620.0, 496.0), Align2::RIGHT_CENTER, word, light(15.0), DIM);
    }

    /// Before the director has let us in: what to do, then the code. In the place where the picture will be.
    fn outside(&mut self, ui: &mut Ui, st: &State, open: bool, t: i64) {
        let b = r(20.0, 130.0, 600.0, 342.0);
        let p = ui.painter().clone();
        p.rect_filled(b, 6.0, PANEL);
        let me = self.s.settings().me.clone();
        let x = b.min.x + 30.0;
        if !me.code.is_empty() {
            p.text(pos2(x, b.min.y + 24.0), Align2::LEFT_TOP, "YOUR CODE", bold(14.0), MINT);
            let q = r(x, b.min.y + 48.0, 540.0, 104.0);
            p.rect_filled(q, 4.0, CREAM);
            p.rect_filled(r(q.min.x, q.max.y - 12.0, q.width(), 12.0), 0.0, MELON);
            fit(ui, pos2(q.min.x + 22.0, q.min.y + 45.0), Align2::LEFT_CENTER, 388.0, &me.code, 54.0, true, NAVY);
            let done = t - self.copied < 3 * SECOND && self.copied != 0;
            if button(ui, r(q.max.x - 112.0, q.min.y + 24.0, 94.0, 44.0), if done { "Copied" } else { "Copy" }, 18.0, NAVY, MINT, open).clicked() { ui.ctx().copy_text(me.code.clone()); self.copied = t; }
            p.text(pos2(x, b.min.y + 170.0), Align2::LEFT_TOP, "Post this code in the thread.", bold(25.0), CREAM);
            let words = match &st.join {
                Join::Trouble(m) => format!("{m} I try again by myself."),
                _ => "Waiting for the director to accept it. You can close the program meanwhile: the code stays yours for 48 hours. Nothing of your camera is sent yet.".into(),
            };
            wrap(ui, pos2(x, b.min.y + 208.0), 540.0, &words, light(16.0), if matches!(st.join, Join::Trouble(_)) { MELON } else { DIM });
            let turn = (t / (SECOND / 2) % 3) as usize;
            for i in 0..3 { p.circle_filled(pos2(x + 8.0 + i as f32 * 20.0, b.max.y - 34.0), 5.0, if i == turn { MINT } else { LINE }); }
            let sure = t - self.leaving < 4 * SECOND && self.leaving != 0;
            if button(ui, r(b.max.x - 180.0, b.max.y - 52.0, 150.0, 32.0), if sure { "Sure? Withdraw" } else { "Withdraw" }, 14.0, NAVY, if sure { MELON } else { CREAM }, open).clicked() {
                if sure { self.s.wish().leave = true; self.leaving = 0; } else { self.leaving = t; }
            }
            return;
        }
        p.text(pos2(x, b.min.y + 22.0), Align2::LEFT_TOP, "Join the platform", bold(32.0), CREAM);
        wrap(ui, pos2(x, b.min.y + 66.0), 540.0, "There is no password and nothing to paste. This program makes its own key, asks the director, and gives you a code to post in the thread.", light(16.0), CREAM);
        let steps = [("1", "Write your name", "a nickname is fine", !name(&self.operator, 24).is_empty()), ("2", "Name your instance", "how it is shown on the screen", !name(&self.instance, 40).is_empty()), ("3", "Press ASK TO JOIN", "you read one page first", false)];
        for (i, (n, a, c, done)) in steps.into_iter().enumerate() {
            let y = b.min.y + 140.0 + i as f32 * 38.0;
            let m = pos2(x + 13.0, y);
            p.circle(m, 13.0, if done { MINT } else { NAVY }, Stroke::new(2.0, MINT));
            if done { p.line(vec![m + vec2(-5.0, 0.5), m + vec2(-1.5, 4.5), m + vec2(6.0, -4.5)], Stroke::new(3.0, NAVY)); } else { p.text(m + vec2(0.0, 1.0), Align2::CENTER_CENTER, n, bold(15.0), MINT); }
            p.text(pos2(x + 40.0, y + 1.0), Align2::LEFT_CENTER, a, bold(18.0), CREAM);
            p.text(pos2(x + 250.0, y + 1.0), Align2::LEFT_CENTER, c, light(15.0), DIM);
        }
        let foot = b.max.y - 66.0;
        let given = self.s.server_is_given() && self.s.args.test.card.as_deref() != Some("address");
        if !given {
            p.text(pos2(x, foot + 2.0), Align2::LEFT_TOP, "SERVER ADDRESS (it stands in the thread)", bold(12.0), MINT);
            let q = r(x, foot + 18.0, 540.0, 32.0);
            p.rect(q, 5.0, NAVY, Stroke::new(1.5, if server_address(&self.server).is_some() { LINE } else { MELON }), StrokeKind::Inside);
            if self.server.is_empty() { p.text(q.left_center() + vec2(12.0, 1.0), Align2::LEFT_CENTER, "https://...", light(16.0), DIM); }
            let e = TextEdit::singleline(&mut self.server).frame(egui::Frame::NONE).font(light(16.0)).char_limit(200).align(Align2::LEFT_CENTER);
            if ui.add_enabled_ui(open, |ui| ui.put(q.shrink2(vec2(12.0, 2.0)), e)).inner.changed() { self.keep(); }
        }
        let (text, ink) = match &st.join {
            Join::Asking => ("Asking the server...".to_string(), MINT),
            Join::Trouble(m) => (format!("{m} I try again by myself."), MELON),
            Join::Gone(m) => (if m.contains("ask again") { m.clone() } else { format!("{m} You can ask again.") }, MELON),
            Join::Refused(m) => (m.clone(), MELON),
            _ => (String::new(), DIM),
        };
        if !text.is_empty() { wrap(ui, pos2(x, if given { foot + 12.0 } else { foot - 22.0 }), 540.0, &text, bold(16.0), ink); }
    }

    fn moves(&mut self, ui: &mut Ui, st: &State, wants: bool, open: bool, t: i64) {
        let b = r(20.0, 516.0, 600.0, 114.0);
        ui.painter().rect_filled(b, 6.0, PANEL);
        ui.painter().text(b.min + vec2(14.0, 12.0), Align2::LEFT_TOP, "AUTO CAMERA", bold(14.0), CREAM);
        let (now_on, chosen) = (self.s.wish().style, self.s.settings().style);
        for (i, (l, s, w)) in [("I hold it", Style::Off, 78.0), ("Gentle", Style::Gentle, 66.0), ("Party", Style::Party, 62.0)].into_iter().enumerate() {
            let on = s == now_on && (s != Style::Off || chosen == Style::Off);
            let rect = r(b.min.x + 14.0 + [0.0, 82.0, 152.0][i], b.min.y + 34.0, w, 38.0);
            let pick = button(ui, rect, l, 16.0, if on { MINT } else { NAVY }, if on { NAVY } else { CREAM }, open).clicked();
            // Chosen, but resting until something is sent.
            if !on && s == chosen { ui.painter().rect_stroke(rect, 6.0, Stroke::new(2.5, MINT), StrokeKind::Inside); }
            if pick {
                self.s.settings().style = s;
                self.s.save();
                // While nothing is sent, a press on the chosen style tries it out.
                if wants || s == Style::Off || s == chosen { self.s.wish().style = s; }
                self.s.st().cam_note.clear();
            }
        }
        let style = now_on;
        if button(ui, r(b.min.x + 234.0, b.min.y + 34.0, 70.0, 38.0), "MARK", 16.0, if st.marked || chosen == Style::Off { NAVY } else { CREAM }, if st.marked || chosen == Style::Off { CREAM } else { NAVY }, open && chosen != Style::Off && st.osc_on && st.source != Source::None).clicked() { self.s.wish().mark = true; }
        if button(ui, r(b.min.x + 310.0, b.min.y + 34.0, 96.0, 38.0), "STOP NOW", 16.0, if st.cam_active { MELON } else { NAVY }, if st.cam_active { NAVY } else { CREAM }, open && st.cam_active).clicked() { self.s.wish().halt += 1; }
        if button(ui, r(b.min.x + 434.0, b.min.y + 34.0, 152.0, 38.0), "TAKE PHOTO", 16.0, NAVY, CREAM, open && wants).clicked() { self.s.take_photo(false); }
        let ai = self.s.wish().ai != Who::Nobody;
        let short = if !st.ai.lack.is_empty() { "AI: waiting" } else { match st.ai.turn { Who::Host => "AI: host", Who::Own => "AI: yours", Who::App => "AI: your app", Who::Nobody => "AI: on" } };
        let ended = !ai && !st.ai.note.is_empty() && now() - st.ai.ended < 60 * SECOND;
        if button(ui, r(b.min.x + 294.0, b.min.y + 7.0, 110.0, 22.0), if ai { short } else if ended { "AI: ended" } else { "Advanced..." }, 12.5, if ai && st.ai.lack.is_empty() { MINT } else if ai || ended { MELON } else { PANEL }, if ai || ended { NAVY } else { DIM }, open).clicked() { self.open_ai(); }
        let ai_words = if ai && !st.ai.lack.is_empty() { st.ai.lack.clone() } else if (ai || ended) && !st.ai.note.is_empty() { st.ai.note.clone() } else if ai && !st.ai.last.is_empty() { format!("AI: {}", st.ai.last) } else { String::new() };
        let note = if !st.cam_note.is_empty() { st.cam_note.as_str() }
            else if chosen != Style::Off && !st.osc_on { "Needs OSC: in VRChat, Action Menu > Options > OSC > Enabled." }
            else if style != Style::Off && !ai_words.is_empty() { ai_words.as_str() }
            else if style != Style::Off { if st.marked { "Films everybody around the marked spot. Your thumbsticks stay yours." } else { "Stand in the middle of the crowd, face the stage, press MARK. You have six seconds." } }
            else if st.cam_active { "Going back to where you put the camera." }
            else if chosen == Style::Off { "You hold the camera. The program only sends its picture and controls nothing." }
            else { "Films the crowd from fixed places when you start sending. Press again to try it now." };
        let photo = st.photo_note.as_ref().filter(|(_, at)| t - at < 8 * SECOND).map(|x| x.0.as_str());
        ui.painter().vline(b.min.x + 419.0, b.min.y + 14.0..=b.max.y - 14.0, Stroke::new(1.0, LINE));
        wrap(ui, b.min + vec2(14.0, 78.0), 396.0, note, light(13.5), DIM);
        wrap(ui, b.min + vec2(434.0, 78.0), 156.0, photo.unwrap_or(if wants { "Goes to the director first." } else { "Works while you send." }), light(12.5), if photo.is_some() { MINT } else { DIM });
    }

    /// Who, which camera, and the station's name plate.
    fn setup(&mut self, ui: &mut Ui, st: &State, wants: bool, open: bool, inside: bool, t: i64) {
        let x = 640.0;
        let mut changed = false;
        let asked = inside || !self.s.settings().me.code.is_empty();
        let who = r(x, 130.0, if inside { 216.0 } else { 400.0 }, 32.0);
        ui.painter().rect_filled(who, 5.0, PANEL);
        if asked { fit(ui, who.left_center() + vec2(12.0, 0.0), Align2::LEFT_CENTER, who.width() - 24.0, &self.operator, 16.0, true, CREAM); }
        else {
            if self.operator.is_empty() {
                ui.painter().rect_stroke(who, 5.0, Stroke::new(1.5, MELON), StrokeKind::Inside);
                ui.painter().text(who.left_center() + vec2(12.0, 1.0), Align2::LEFT_CENTER, "1. Your name", light(16.0), CREAM);
            }
            let e = TextEdit::singleline(&mut self.operator).frame(egui::Frame::NONE).font(bold(16.0)).char_limit(24).align(Align2::LEFT_CENTER);
            changed |= ui.add_enabled_ui(open, |ui| ui.put(who.shrink2(vec2(12.0, 2.0)), e)).inner.changed();
        }
        if inside {
            let n = self.s.settings().me.n;
            let q = r(x + 224.0, 130.0, 176.0, 32.0);
            ui.painter().rect_filled(q, 5.0, PANEL);
            ui.painter().text(q.left_center() + vec2(12.0, 1.0), Align2::LEFT_CENTER, format!("Camera {n}"), bold(16.0), MINT);
            let sure = t - self.leaving < 4 * SECOND && self.leaving != 0;
            if button(ui, r(q.max.x - 66.0, q.min.y + 4.0, 62.0, 24.0), if sure { "Sure?" } else { "Leave" }, 13.0, NAVY, if sure { MELON } else { CREAM }, open && !wants).clicked() {
                if sure { self.s.wish().leave = true; self.leaving = 0; } else { self.leaving = t; }
            }
        }

        // The plate: name in the middle, the line's colour below it, the next stop to the right.
        let b = r(x, 172.0, 400.0, 118.0);
        let p = ui.painter().clone();
        p.rect_filled(b, 4.0, CREAM);
        let named = !name(&self.instance, 40).is_empty();
        p.text(b.min + vec2(200.0, 9.0), Align2::CENTER_TOP, if named { "THIS INSTANCE" } else { "2. NAME YOUR INSTANCE" }, bold(11.5), Color32::from_rgb(0x5A, 0x50, 0x4C));
        let line = r(x + 14.0, b.min.y + 24.0, 372.0, 44.0);
        let size = match self.instance.chars().map(|c| if c.is_ascii() { 1 } else { 2 }).sum::<usize>() { 0..=18 => 33.0, 19..=26 => 25.0, 27..=40 => 17.0, _ => 13.0 };
        if self.instance.is_empty() { p.text(line.center(), Align2::CENTER_CENTER, "for example: Rooftop 03", light(19.0), Color32::from_rgb(0x85, 0x78, 0x6E)); }
        let e = TextEdit::singleline(&mut self.instance).frame(egui::Frame::NONE).font(bold(size)).text_color(NAVY).align(Align2::CENTER_CENTER).char_limit(40);
        if wants { fit(ui, line.center(), Align2::CENTER_CENTER, line.width(), &name(&self.instance, 40), size, true, NAVY); }
        else { changed |= ui.add_enabled_ui(open, |ui| ui.put(line, e)).inner.changed(); }
        // The band with its square and its arrow.
        let y = b.min.y + 72.0;
        p.rect_filled(r(x, y, 386.0, 14.0), 0.0, MELON);
        p.add(Shape::convex_polygon(vec![pos2(x + 386.0, y), pos2(x + 400.0, y + 7.0), pos2(x + 386.0, y + 14.0)], MELON, Stroke::NONE));
        p.rect(r(x + 192.0, y - 2.0, 18.0, 18.0), 1.0, CREAM, Stroke::new(3.0, NAVY), StrokeKind::Inside);
        let foot = b.max.y - 16.0;
        match &st.midnight {
            Some((n, at)) => {
                fit(ui, pos2(x + 14.0, foot), Align2::LEFT_CENTER, 236.0, &format!("Next midnight: {n}"), 15.5, false, NAVY);
                p.text(pos2(b.max.x - 14.0, foot), Align2::RIGHT_CENTER, clock_text((at - t + SECOND - 1) / SECOND), bold(19.0), NAVY);
            }
            None => { p.text(pos2(b.center().x, foot), Align2::CENTER_CENTER, "the next midnight shows here", light(14.0), Color32::from_rgb(0x6E, 0x63, 0x5C)); }
        }
        if changed { self.keep(); }
    }

    fn list(&mut self, ui: &mut Ui, open: bool) {
        let all: Vec<Check> = checks::list(&self.s);
        let first = |l| all.iter().position(|c| c.level == l);
        let auto = first(Level::Bad).or(first(Level::Warn));
        let chosen = self.open_row.filter(|&i| all.get(i).is_some_and(|c| !c.text.is_empty() && c.level != Level::Ok)).or(auto);
        let x = 640.0;
        let mut y = 302.0;
        for (i, c) in all.iter().enumerate() {
            let row = r(x, y, 400.0, 24.0);
            let p = ui.painter().clone();
            let m = pos2(x + 13.0, y + 12.0);
            match c.level {
                Level::Ok => { p.line(vec![m + vec2(-6.0, 0.5), m + vec2(-1.5, 5.0), m + vec2(7.0, -5.0)], Stroke::new(3.0, MINT)); }
                Level::Wait => { p.circle_stroke(m, 5.0, Stroke::new(1.5, DIM)); }
                Level::Warn => { p.add(Shape::convex_polygon(vec![m + vec2(0.0, -8.0), m + vec2(9.0, 7.0), m + vec2(-9.0, 7.0)], CREAM, Stroke::NONE)); p.text(m + vec2(0.0, 1.5), Align2::CENTER_CENTER, "!", bold(12.0), NAVY); }
                Level::Bad => { p.circle_filled(m, 8.5, MELON); for s in [-1.0, 1.0] { p.line_segment([m + vec2(-3.5, -3.5 * s), m + vec2(3.5, 3.5 * s)], Stroke::new(2.2, NAVY)); } }
            }
            let ink = match c.level { Level::Ok => CREAM, Level::Wait => DIM, _ => CREAM };
            let bad = matches!(c.level, Level::Bad | Level::Warn);
            p.text(pos2(x + 32.0, y + 12.5), Align2::LEFT_CENTER, c.title, if bad { bold(16.0) } else { light(16.0) }, ink);
            if chosen == Some(i) {
                y += 24.0;
                let w = if c.fix.is_some() { 254.0 } else { 362.0 };
                let mut h = wrap(ui, pos2(x + 32.0, y), w, &c.text, light(14.0), if c.level == Level::Bad { MELON } else { CREAM });
                if let Some(f) = c.fix {
                    let l = match f { Fix::OpenCamera => "Open it for me", Fix::UseWindow => "Use game window" };
                    if button(ui, r(x + 292.0, y - 6.0, 108.0, 30.0), l, 13.5, MINT, NAVY, open).clicked() {
                        let mut w = self.s.wish();
                        match f { Fix::OpenCamera => w.open_camera = true, Fix::UseWindow => w.window = true }
                    }
                    h = h.max(28.0);
                }
                y += h + 5.0;
            } else {
                if bad && ui.interact(row, Id::unique(("row", i)), Sense::click()).clicked() { self.open_row = Some(i); }
                if c.level == Level::Ok && !c.text.is_empty() { p.text(pos2(x + 400.0, y + 12.5), Align2::RIGHT_CENTER, &c.text, light(13.0), DIM); }
                if bad { p.text(pos2(x + 400.0, y + 12.5), Align2::RIGHT_CENTER, "show", light(13.0), DIM); }
                y += 24.0;
            }
        }
    }

    fn big_button(&mut self, ui: &mut Ui, st: &State, vr: bool, wants: bool, open: bool, inside: bool, t: i64) {
        let b = r(640.0, 546.0, 400.0, 56.0);
        if wants {
            if button(ui, b, "STOP SENDING", 28.0, MELON, NAVY, open).clicked() { self.s.halt(""); }
        } else if !inside {
            let why = if !self.s.settings().me.code.is_empty() { Some("Waiting for the director") }
                else if self.s.server().is_empty() { Some("Write the server address") }
                else if name(&self.operator, 24).is_empty() { Some("1. Write your name") }
                else if name(&self.instance, 40).is_empty() { Some("2. Name your instance") }
                else if self.s.wish().join { Some("Asking...") }
                else if matches!(st.join, Join::Refused(_)) { Some("The director said no") } else { None };
            if button(ui, b, why.unwrap_or("ASK TO JOIN"), if why.is_some() { 21.0 } else { 28.0 }, MINT, NAVY, open && why.is_none()).clicked() { self.asking = Some(Ask::Join); }
        } else {
            let why = if name(&self.instance, 40).is_empty() { Some("Name your instance") } else { missing(st, vr, self.s.latest(3).is_some()) };
            if button(ui, b, why.unwrap_or("START SENDING"), if why.is_some() { 21.0 } else { 28.0 }, MINT, NAVY, open && why.is_none()).clicked() {
                if self.s.consent.load(Ordering::Relaxed) { self.s.start(); } else { self.asking = Some(Ask::Send); self.told = false; }
            }
        }
        let (text, ink) = match &st.sending {
            _ if !st.encoder_error.is_empty() => (st.encoder_error.clone(), MELON),
            _ if !wants && !st.notice.is_empty() => (st.notice.clone(), MELON),
            Sending::On => (format!("Sending {:.1} Mbit/s, {:.0} pictures a second, {} encoder", st.kbps as f32 / 1000.0, st.sent_fps, encode::friendly(&st.encoder)), DIM),
            Sending::Starting => ("Connecting to the server...".into(), DIM),
            Sending::Retry { at, why } => (format!("{} Trying again{}.", sentence(why), match (at - t) / SECOND { n if n > 0 => format!(" in {} s", n + 1), _ => " now".into() }), MELON),
            Sending::Off if inside && st.place == Place::Blind => ("I cannot read VRChat's log, so I cannot notice when you go to a private instance.".into(), MELON),
            _ if wants && st.may() != Some(true) => ("Nothing is sent until I know which instance this is.".into(), DIM),
            Sending::Off if inside => ("You are in. Before the first picture leaves, you are asked once more.".into(), DIM),
            Sending::Off => ("Nothing is sent before you have read what it is.".into(), DIM),
        };
        let g = ui.painter().layout(text, light(13.0), ink, 400.0);
        ui.painter().galley(pos2(640.0, if g.size().y > 20.0 { 604.0 } else { 610.0 }), g, ink);
    }

    /// The camera and private instances: what happened, or a question that the person answers for this one visit.
    fn place_card(&mut self, ui: &mut Ui, room: Rect, st: &State) {
        ui.painter().rect_filled(room, 0.0, Color32::from_rgba_unmultiplied(6, 8, 20, 225));
        let b = r(170.0, 150.0, 720.0, 330.0);
        let p = ui.painter().clone();
        p.rect_filled(b, 8.0, CREAM);
        p.rect_filled(r(b.min.x, b.min.y, b.width(), 8.0), 0.0, MELON);
        let (title, text, left, right) = match st.card {
            Card::Sure => ("Does everyone here know they can be seen on the stream?", "This is a private instance. Your yes holds only until you leave it, and the director sees that the picture comes from a private one.", "Yes, send", "NO, KEEP IT OFF"),
            Card::Blind => ("I cannot read VRChat's log, so I cannot notice private instances.", "Please stop the camera yourself before you go to one. If you want me to do it: switch on Logging in VRChat's settings and start VRChat again.", "Start anyway", "NOT NOW"),
            _ => { let (a, b) = stopped(st.place); (a, b, "KEEP IT OFF", "Send anyway") }
        };
        let (at, w) = (b.min + vec2(36.0, 40.0), b.width() - 72.0);
        let y = wrap(ui, at, w, title, bold(32.0), NAVY);
        wrap(ui, at + vec2(0.0, y + 16.0), w, text, light(18.5), NAVY);
        // The careful answer is the coloured one, and never where the last press was.
        let half = (w - 16.0) / 2.0;
        let mut press = |i: f32, l: &str| button(ui, r(at.x + i * (half + 16.0), b.max.y - 86.0, half, 56.0), l, 22.0, if l.chars().any(char::is_lowercase) { CREAM } else { MINT }, NAVY, true).clicked();
        let (l, r) = (press(0.0, left), press(1.0, right));
        let asked = st.card != Card::Stopped;
        if asked && l { self.s.anyway(st.visit); }
        else if !asked && r { self.s.start(); }
        else if l || r || ui.input(|i| i.key_pressed(egui::Key::Escape)) { self.s.st().card = Card::None; }
    }

    /// One page, in plain words, before anything leaves this PC.
    fn trust(&mut self, ui: &mut Ui, room: Rect, ask: Ask, t: i64) {
        ui.painter().rect_filled(room, 0.0, Color32::from_rgba_unmultiplied(6, 8, 20, 225));
        let b = r(120.0, 14.0, 820.0, 612.0);
        let p = ui.painter().clone();
        p.rect_filled(b, 8.0, CREAM);
        p.rect_filled(r(b.min.x, b.min.y + 56.0, b.width(), 8.0), 0.0, MELON);
        p.text(b.min + vec2(28.0, 14.0), Align2::LEFT_TOP, "Before anything leaves this PC", bold(30.0), NAVY);
        let (x, w) = (b.min.x + 28.0, b.width() - 56.0);
        let (c, cw) = (x + 128.0, w - 128.0);
        let mut y = b.min.y + 76.0;
        let head = |y: f32, s: &str| { p.text(pos2(x, y + 2.0), Align2::LEFT_TOP, s, bold(13.5), RUST); };
        let (sound, photos, count, style) = { let g = self.s.settings(); (g.sound, g.photos, g.passengers, g.style) };
        let tick = |ui: &mut Ui, at: Pos2, on: bool, words: &str, width: f32| {
            let q = r(at.x, at.y, width, 26.0);
            let resp = ui.interact(q, Id::unique(("tick", words)), Sense::click());
            resp.widget_info(|| egui::WidgetInfo::selected(egui::Role::CheckBox, true, on, words));
            let k = r(at.x, at.y + 2.0, 21.0, 21.0);
            p.rect(k, 4.0, if on { NAVY } else { Color32::WHITE }, Stroke::new(2.0, NAVY), StrokeKind::Inside);
            if on { p.line(vec![k.min + vec2(5.0, 10.5), k.min + vec2(9.0, 15.0), k.min + vec2(16.0, 6.0)], Stroke::new(3.0, MINT)); }
            p.text(pos2(at.x + 30.0, at.y + 13.5), Align2::LEFT_CENTER, words, bold(15.5), NAVY);
            resp.clicked()
        };
        head(y, "WHAT IS SENT");
        y += wrap(ui, pos2(c, y), cw, "The picture of your VRChat camera, your name, and the name of your instance. If you want:", light(15.5), NAVY) + 3.0;
        if tick(ui, pos2(c, y), sound, "VRChat's sound, with every voice in the instance (off unless you tick it)", cw) { self.s.settings().sound = !sound; self.s.save(); }
        y += 27.0;
        if tick(ui, pos2(c, y), photos, "photos, when you press the button or the director asks for one", cw) { self.s.settings().photos = !photos; self.s.save(); }
        y += 27.0;
        if tick(ui, pos2(c, y), count, "Count the passengers in my instance (only the number is sent)", cw) { self.s.settings().passengers = !count; self.s.save(); }
        y += 27.0;
        y += wrap(ui, pos2(c + 30.0, y), cw - 30.0, "For that the program reads VRChat's own log on this PC, also while your camera is off. Nobody's name leaves it.", light(14.5), NAVY) + 9.0;
        head(y, "WHERE TO");
        let host = self.s.server();
        let host = host.split("://").nth(1).unwrap_or("the server").to_string();
        y += wrap(ui, pos2(c, y), cw, &format!("To {host}. The director looks at it there and decides what goes on the public radio screen. What goes on air can be watched, and recorded, by anyone."), light(15.5), NAVY) + 10.0;
        head(y, "STAYS HERE");
        y += wrap(ui, pos2(c, y), cw, "The names of the people around you, your microphone, Discord, other windows, your files. No autostart, no updates.", light(15.5), NAVY) + 10.0;
        head(y, "YOUR CAMERA");
        let half = (cw - 12.0) / 2.0;
        for (i, (l, auto)) in [("The program films the crowd", true), ("I hold the camera myself", false)].into_iter().enumerate() {
            let sel = (style != Style::Off) == auto;
            if button(ui, r(c + i as f32 * (half + 12.0), y - 2.0, half, 32.0), l, 15.5, if sel { NAVY } else { CREAM }, if sel { MINT } else { NAVY }, true).clicked() { self.s.settings().style = if auto { Style::Gentle } else { Style::Off }; self.s.save(); }
        }
        y += 34.0;
        y += wrap(ui, pos2(c, y), cw, if style != Style::Off { "While you send, it drives your VRChat camera by OSC, up to 18 m around the crowd you stand in. It films everybody there." } else { "The program only sends what your camera sees and controls nothing." }, light(14.5), NAVY) + 10.0;
        head(y, "TO STOP");
        y += wrap(ui, pos2(c, y), cw, "Press STOP SENDING, or right-click the little lamp next to the clock, or close the program. It ends at once. In a private instance (invite, invite+) it stops by itself and asks you.", light(15.5), NAVY) + 10.0;
        head(y, "TELL PEOPLE");
        let line = if sound { CHAT_SOUND } else { CHAT_LINE };
        let q = r(c, y, cw, 60.0);
        p.rect_filled(q, 5.0, NAVY);
        wrap(ui, q.min + vec2(12.0, 9.0), cw - 122.0, line, light(14.5), CREAM);
        let done = t - self.copied < 3 * SECOND && self.copied != 0;
        if button(ui, r(q.max.x - 98.0, q.center().y - 17.0, 86.0, 34.0), if done { "Copied" } else { "Copy" }, 15.0, MINT, NAVY, true).clicked() { ui.ctx().copy_text(line.into()); self.copied = t; }
        y = q.max.y + 9.0;
        if ask == Ask::Send && tick(ui, pos2(c, y), self.told, "I have told the people in my instance", cw) { self.told = !self.told; }
        if ask == Ask::Join { wrap(ui, pos2(c, y + 2.0), cw, "Now only your name and the name of your instance go out, and the number once you are in. The camera waits until you press START.", light(14.5), NAVY); }
        let y = b.max.y - 58.0;
        if button(ui, r(x, y, 130.0, 44.0), "Not now", 17.0, CREAM, NAVY, true).clicked() || ui.input(|i| i.key_pressed(egui::Key::Escape)) { self.asking = None; }
        let go = r(b.max.x - 28.0 - 430.0, y, 430.0, 44.0);
        let ok = ask == Ask::Join || self.told;
        if button(ui, go, match ask { Ask::Join => "I UNDERSTAND, ASK TO JOIN", Ask::Send if ok => "OK, START SENDING", Ask::Send => "Tick the last box first" }, 20.0, MINT, NAVY, ok).clicked() {
            self.asking = None;
            match ask {
                Ask::Join => { logln!("page read, asking to join"); self.s.wish().join = true; }
                Ask::Send => { self.s.consent.store(true, Ordering::Relaxed); logln!("consent confirmed"); self.s.start(); }
            }
        }
    }
}

fn num(v: f64) -> String { format!("{v}") }

/// What to say to the AI app.
const FILM: &str = "Film the party: keep calling film until I stop you.";

/// The lines that make this program known to the person's AI app. They run them; we never do.
fn commands(exe: &str) -> [String; 2] {
    [format!("claude mcp add --scope user platform-camera \"{exe}\" mcp"), format!("codex mcp add platform-camera \"{exe}\" mcp")]
}

fn ago(t: i64) -> String { let s = (t / SECOND).max(0); if s < 90 { format!("{s} s ago") } else { format!("{} min ago", s / 60) } }

/// A box to tick on the light card.
fn tick(ui: &mut Ui, at: Pos2, width: f32, id: &str, label: &str, on: &mut bool) -> bool {
    let c = r(at.x, at.y, width, 30.0);
    let resp = ui.interact(c, Id::unique(id), Sense::click());
    resp.widget_info(|| egui::WidgetInfo::selected(egui::Role::CheckBox, true, *on, label));
    if resp.clicked() { *on = !*on; }
    let p = ui.painter();
    let k = r(at.x, at.y + 2.0, 26.0, 26.0);
    p.rect(k, 4.0, if *on { NAVY } else { Color32::WHITE }, Stroke::new(2.5, NAVY), StrokeKind::Inside);
    if *on { p.line(vec![k.min + vec2(6.0, 13.0), k.min + vec2(11.0, 19.0), k.min + vec2(20.0, 7.0)], Stroke::new(3.5, MINT)); }
    p.text(at + vec2(38.0, 15.0), Align2::LEFT_CENTER, label, bold(16.0), NAVY);
    resp.clicked()
}

impl App {
    fn open_ai(&mut self) {
        let who = self.s.wish().ai;
        if who != Who::Nobody { self.ai_tab = who; }
        self.ai_agreed = false;
        self.ai_open = true;
    }

    /// Settings, notice and switch of the AI helper. Everything works without ever opening this.
    fn ai_card(&mut self, ui: &mut Ui, room: Rect, st: &State) {
        ui.painter().rect_filled(room, 0.0, Color32::from_rgba_unmultiplied(6, 8, 20, 225));
        let b = r(170.0, 34.0, 720.0, 572.0);
        let p = ui.painter().clone();
        p.rect_filled(b, 8.0, CREAM);
        p.rect_filled(r(b.min.x, b.min.y + 58.0, b.width(), 8.0), 0.0, MINT);
        p.text(b.min + vec2(28.0, 15.0), Align2::LEFT_TOP, "Advanced: AI director", bold(30.0), NAVY);
        p.text(pos2(b.max.x - 28.0, b.min.y + 34.0), Align2::RIGHT_CENTER, "you do not need this", light(15.0), NAVY);
        let (x, w) = (b.min.x + 28.0, b.width() - 56.0);
        let mut y = b.min.y + 78.0;
        y += wrap(ui, pos2(x, y), w, "The auto camera works without AI. If you like, an AI model looks at a small still picture now and then and picks the next shot. It can do nothing else.", light(15.0), NAVY) + 10.0;
        // What is switched on. The tabs only show; just "No AI" acts at once, because it takes something away.
        let who = self.s.wish().ai;
        let offered = st.host_ai || who == Who::Host;
        if self.ai_tab == Who::Host && !offered { self.ai_tab = Who::Nobody; }
        for (i, (l, v)) in [("No AI", Who::Nobody), ("My own AI", Who::Own), ("From the host", Who::Host)].into_iter().enumerate() {
            if v == Who::Host && !offered { continue; }
            let sel = self.ai_tab == v || (v == Who::Own && self.ai_tab == Who::App);
            if button(ui, r(x + i as f32 * 226.0, y, 212.0, 36.0), l, 17.0, if sel { NAVY } else { CREAM }, if sel { MINT } else { NAVY }, true).clicked() && !sel {
                self.ai_tab = v;
                self.ai_agreed = false;
                if v == Who::Nobody && who != Who::Nobody { self.ai_off(); }
            }
        }
        y += 48.0;
        let bottom = b.max.y - 60.0;
        let close = |ui: &mut Ui| button(ui, r(x, bottom, 130.0, 44.0), "Close", 17.0, CREAM, NAVY, true).clicked() || ui.input(|i| i.key_pressed(egui::Key::Escape));
        if self.ai_tab == Who::Nobody {
            y += wrap(ui, pos2(x, y + 6.0), w, "This is the normal way. The program films from fixed places around the crowd, changes them every 10 to 16 seconds, and looks at the picture by itself: when a wall is in the way or it is too dark, it goes elsewhere. No picture leaves this PC for that.", light(17.0), NAVY) + 26.0;
            y += wrap(ui, pos2(x, y), w, if st.host_ai { "The host offers you their AI: see \"From the host\"." } else { "With your own API key, a model that runs on your PC, or your own AI app (Claude Code, Codex) you can add an AI: see \"My own AI\"." }, light(15.0), NAVY) + 14.0;
            if !st.ai.note.is_empty() { wrap(ui, pos2(x, y), w, &st.ai.note, bold(15.0), RUST); }
            if close(ui) { self.ai_open = false; }
            return;
        }
        let on = who == self.ai_tab;
        if self.ai_tab != Who::Host {
            for (i, (l, v)) in [("Claude (key)", Some(Provider::Anthropic)), ("Other key, or on this PC", Some(Provider::Compatible)), ("My AI app (uses your own plan)", None)].into_iter().enumerate() {
                let have = self.s.settings().ai.provider;
                let sel = match v { Some(v) => self.ai_tab == Who::Own && have == v, None => self.ai_tab == Who::App };
                // While the key's AI is on, its settings stay as they were agreed to.
                let locked = who == Who::Own && v.is_some_and(|v| v != have);
                if button(ui, r(x + [0.0, 142.0, 358.0][i], y, [132.0, 206.0, 306.0][i], 30.0), l, 14.5, if sel { NAVY } else { CREAM }, if sel { MINT } else { NAVY }, !locked).clicked() && !sel {
                    self.ai_agreed = false;
                    let Some(v) = v else { self.ai_tab = Who::App; continue };
                    self.ai_tab = Who::Own;
                    if v != have {
                        // A key belongs to one company: never carry it over to another.
                        let t = &mut self.ai_text;
                        let (base, model, tin, tout) = if v == Provider::Anthropic { ("", HAIKU, "0.1", "0.5") } else { (LOCAL, "", "0", "0") };
                        (t[0], t[1], t[2], t[4], t[5]) = (base.into(), model.into(), String::new(), tin.into(), tout.into());
                        self.withdraw_key();
                        self.s.settings().ai.change_company(v, base, model);
                    }
                }
            }
            y += 40.0;
        }
        let (words, why) = match self.ai_tab {
            Who::Host => self.host_tab(ui, st, pos2(x, y), w),
            Who::App => self.app_tab(ui, st, pos2(x, y), w, on),
            _ => self.key_tab(ui, st, pos2(x, y), w, on),
        };
        // The notice, the tick and the switch sit in the same place for all three kinds.
        let host = self.ai_tab == Who::Host;
        let top = if host { y + 26.0 } else { bottom - 128.0 };
        let box_ = r(x, top, w, 86.0);
        p.rect_filled(box_, 5.0, NAVY);
        wrap(ui, box_.min + vec2(14.0, 6.0), w - 28.0, &words, light(14.5), CREAM);
        if !on { tick(ui, pos2(x, top + 91.0), w, "ai-agree", "I agree, and I have told the people in my instance", &mut self.ai_agreed); }
        else { p.text(pos2(x, top + 106.0), Align2::LEFT_CENTER, "Switched on. You agreed to this.", bold(16.0), NAVY); }
        if host { self.backup(ui, st, pos2(x, top + 132.0), w); }
        if close(ui) { self.ai_open = false; }
        let go = r(b.max.x - 28.0 - 330.0, bottom, 330.0, 44.0);
        if on {
            if button(ui, go, "SWITCH OFF", 19.0, MELON, NAVY, true).clicked() { self.ai_off(); }
        } else {
            let why = why.or((!self.ai_agreed).then_some("Tick the box first"));
            if button(ui, go, why.unwrap_or("SWITCH ON"), 19.0, MINT, NAVY, why.is_none()).clicked() {
                logln!("ai notice confirmed: {:?}", self.ai_tab);
                self.s.wish().ai = self.ai_tab;
                self.s.st().ai.note.clear();
                self.ai_open = false;
            }
        }
        let note = if on && !st.ai.lack.is_empty() { &st.ai.lack } else { &st.ai.note };
        if !note.is_empty() { wrap(ui, pos2(x + 142.0, bottom + 4.0), 182.0, note, light(11.5), RUST); }
    }

    fn ai_off(&mut self) {
        { let mut w = self.s.wish(); w.ai = Who::Nobody; w.backup = Who::Nobody; }
        self.ai_backup = Who::Nobody;
        self.ai_backup_agreed = false;
        self.s.st().ai.note.clear();
    }

    /// A white field with its name above. `i`: which of `ai_text`.
    fn field(&mut self, ui: &mut Ui, i: usize, at: Rect, name: &str, hint: &str, on: bool) {
        ui.painter().text(at.min, Align2::LEFT_TOP, name, bold(12.0), Color32::from_rgb(0x5A, 0x50, 0x4C));
        let q = Rect::from_min_max(at.min + vec2(0.0, 16.0), at.max);
        ui.painter().rect(q, 5.0, Color32::WHITE, Stroke::new(1.5, NAVY), StrokeKind::Inside);
        if self.ai_text[i].is_empty() { ui.painter().text(q.left_center() + vec2(10.0, 0.0), Align2::LEFT_CENTER, hint, light(15.0), Color32::from_rgb(0x80, 0x76, 0x70)); }
        let e = TextEdit::singleline(&mut self.ai_text[i]).password(i == 2).frame(egui::Frame::NONE).font(light(15.0)).text_color(NAVY).char_limit(300).align(Align2::LEFT_CENTER);
        ui.add_enabled_ui(on, |ui| ui.put(q.shrink2(vec2(9.0, 2.0)), e));
    }

    /// Takes over what was typed into the fields. A stand-in that would send the pictures to somebody else needs a new yes.
    fn keep_ai(&mut self) {
        let n = |s: &String, old: f64| s.trim().replace(',', ".").parse::<f64>().unwrap_or(old);
        let old = self.s.settings().ai.clone();
        let t = &self.ai_text;
        let mut a = AiSettings { provider: old.provider, base: t[0].trim().into(), model: t[1].trim().into(), key: t[2].trim().into(), app_every: n(&t[7], old.app_every), every: n(&t[3], old.every), price_in: n(&t[4], old.price_in), price_out: n(&t[5], old.price_out), cap: n(&t[6], old.cap), key_protected: String::new() };
        a.tidy();
        if (AiSettings { key_protected: String::new(), ..old.clone() }) == a { return; }
        if a.place() != old.place() { self.withdraw_key(); }
        self.s.settings().ai = a;
        self.s.save();
    }

    /// The pictures would go to somebody else than the person agreed to: before the change, the yes for the stand-in is gone.
    fn withdraw_key(&mut self) {
        if self.ai_backup != Who::Own { return; }
        self.ai_backup_agreed = false;
        self.s.wish().backup = Who::Nobody;
    }

    /// Own key, or a model on this PC. Returns the notice, and what is still missing.
    fn key_tab(&mut self, ui: &mut Ui, st: &State, at: Pos2, _w: f32, on: bool) -> (String, Option<&'static str>) {
        let (x, mut y) = (at.x, at.y);
        if self.s.settings().ai.provider == Provider::Compatible {
            self.field(ui, 0, r(x, y, 326.0, 46.0), "ADDRESS (OpenAI-compatible)", "https://.../v1", !on);
            self.field(ui, 1, r(x + 338.0, y, 160.0, 46.0), "MODEL", "a model that sees", !on);
            self.field(ui, 2, r(x + 510.0, y, 154.0, 46.0), "KEY (if it needs one)", "", !on);
        } else {
            self.field(ui, 1, r(x, y, 200.0, 46.0), "MODEL", HAIKU, !on);
            self.field(ui, 2, r(x + 212.0, y, 452.0, 46.0), "YOUR API KEY (stays on this PC, encrypted)", "paste it here", !on);
        }
        y += 54.0;
        for (i, (n, wd)) in [("EVERY ... SECONDS (5-60)", 158.0), ("$ PER MILLION IN", 158.0), ("$ PER MILLION OUT", 158.0), ("STOP AT ... $", 154.0)].into_iter().enumerate() { self.field(ui, 3 + i, r(x + i as f32 * 170.0, y, wd, 46.0), n, "", !on); }
        y += 54.0;
        if !on { self.keep_ai(); }
        let a = self.s.settings().ai.clone();
        ui.painter().text(pos2(x, y), Align2::LEFT_TOP, format!("This session: {} requests, {} tokens in, {} out, about ${:.4}", st.ai.requests, st.ai.tin, st.ai.tout, st.ai.cost), light(14.0), NAVY);
        (format!("Still pictures of your instance, with the people in it, go to {}, every {:.0} seconds while you send and the auto camera moves. Sound is not sent. What happens to the pictures there is up to them. The costs are yours; it stops at your amount.", a.place(), a.every), a.missing())
    }

    /// The person's own AI app: how to connect it, and whether it is there.
    fn app_tab(&mut self, ui: &mut Ui, st: &State, at: Pos2, w: f32, _on: bool) -> (String, Option<&'static str>) {
        let (x, mut y) = (at.x, at.y);
        let p = ui.painter().clone();
        let exe = std::env::current_exe().map(|e| e.display().to_string()).unwrap_or_default();
        p.text(pos2(x, y), Align2::LEFT_TOP, "Once: copy the line for your app and run it in a terminal (Start menu: PowerShell).", light(14.0), NAVY);
        y += 20.0;
        let t = now();
        let full = commands(&exe);
        // The window may be on somebody's stream: the folder, often with a real name in it, is only in the copy.
        for (i, (short, label)) in commands("...\\PlatformCamera.exe").iter().map(String::as_str).chain([FILM]).zip(["Copy for Claude Code", "Copy for Codex", "Copy sentence"]).enumerate() {
            if i == 2 { p.text(pos2(x, y + 2.0), Align2::LEFT_TOP, "Then start your app yourself and tell it this. When it asks whether it may use \"film\", allow it.", light(14.0), NAVY); y += 22.0; }
            let q = r(x, y, w - 170.0, 26.0);
            p.rect(q, 4.0, Color32::WHITE, Stroke::new(1.0, NAVY), StrokeKind::Inside);
            fit(ui, q.left_center() + vec2(9.0, 0.0), Align2::LEFT_CENTER, q.width() - 16.0, short, 13.5, false, NAVY);
            let done = self.ai_copied.0 == i && self.ai_copied.1 != 0 && t - self.ai_copied.1 < 3 * SECOND;
            if button(ui, r(q.max.x + 8.0, y, 162.0, 26.0), if done { "Copied" } else { label }, 13.5, NAVY, MINT, true).clicked() {
                ui.ctx().copy_text(full.get(i).cloned().unwrap_or(FILM.into()));
                self.ai_copied = (i, t);
            }
            y += 29.0;
        }
        let a = &st.ai.app;
        let status = if a.connected == 0 { "Not connected.".to_string() }
            else { format!("{} {}.{}", a.name, if a.filming { "films" } else { "is connected, not filming" }, if a.last != 0 { format!(" Picture {} was {}.", a.looks, ago(t - a.last)) } else { String::new() }) };
        let dot = pos2(x + 7.0, y + 14.0);
        if a.connected > 0 { p.circle_filled(dot, 6.0, Color32::from_rgb(0x1E, 0x8E, 0x6E)); } else { p.circle_stroke(dot, 5.0, Stroke::new(2.0, RUST)); }
        fit(ui, pos2(x + 22.0, y + 14.0), Align2::LEFT_CENTER, w - 250.0, &status, 15.0, true, NAVY);
        p.text(pos2(x + w - 62.0, y + 14.0), Align2::RIGHT_CENTER, "a picture every ... s (5-40)", light(13.0), NAVY);
        self.field(ui, 7, r(x + w - 54.0, y - 14.0, 54.0, 42.0), "", "", true);
        self.keep_ai();
        let every = self.s.settings().ai.app_every;
        (format!("Still pictures of your instance, with the people in it, go to the company of your AI app, about every {every:.0} seconds while you send and the auto camera moves. Sound is not sent. The app may also keep them on this PC. Every picture uses up your own plan's limits: check your plan's rules, also on filming for hours. You start and stop it in that app; here you only allow it."), None)
    }

    /// The host's AI.
    fn host_tab(&mut self, ui: &mut Ui, st: &State, at: Pos2, _w: f32) -> (String, Option<&'static str>) {
        ui.painter().text(at, Align2::LEFT_TOP, format!("This session: {} pictures looked at by all AIs. For the host's you need no key and pay nothing.", st.ai.requests), light(14.0), NAVY);
        ("A small still picture of your instance, with the people in it, goes to the host's server and from there to Anthropic every few seconds, while you send and the auto camera moves. Sound is not sent. The host can end this at any time, or it is used up; the camera then goes on without AI, unless you choose a stand-in below.".into(), (!st.host_ai).then_some("Not offered right now"))
    }

    /// Who takes over when the host's AI is gone. A second yes, for somebody else who gets the pictures and somebody else who pays.
    fn backup(&mut self, ui: &mut Ui, st: &State, at: Pos2, w: f32) {
        let p = ui.painter().clone();
        p.hline(at.x..=at.x + w, at.y, Stroke::new(1.0, NAVY));
        let mut y = at.y + 8.0;
        p.text(pos2(at.x, y + 15.0), Align2::LEFT_CENTER, "If it runs out, go on with:", bold(15.0), NAVY);
        for (i, (l, v)) in [("nothing", Who::Nobody), ("my key or PC model", Who::Own), ("my AI app", Who::App)].into_iter().enumerate() {
            let sel = self.ai_backup == v;
            if button(ui, r(at.x + [206.0, 298.0, 466.0][i], y, [84.0, 160.0, 198.0][i], 30.0), l, 14.5, if sel { NAVY } else { CREAM }, if sel { MINT } else { NAVY }, true).clicked() && !sel {
                self.ai_backup = v;
                self.ai_backup_agreed = false;
                self.s.wish().backup = Who::Nobody;
            }
        }
        y += 38.0;
        let a = self.s.settings().ai.clone();
        let (words, lack) = match self.ai_backup {
            Who::Own => (format!("Then the pictures go to {} instead, every {:.0} seconds, and you pay, up to ${:.2} in all. When the host's AI is back for a minute, it takes over again.", a.place(), a.every, a.cap), a.missing()),
            Who::App => (format!("Then the pictures go to the company of your AI app instead, about every {:.0} seconds, and use up your own plan. The app must be running and told to film before that; it waits until it is needed, and waiting uses a little of your plan too.", a.app_every), (st.ai.app.connected == 0).then_some("Your app is not connected yet: see My own AI.")),
            _ => { wrap(ui, pos2(at.x, y), w, "The normal auto camera goes on. No picture goes to anybody else.", light(14.5), NAVY); return; }
        };
        y += wrap(ui, pos2(at.x, y), w, &words, light(14.0), NAVY) + 6.0;
        let mut yes = self.ai_backup_agreed;
        if tick(ui, pos2(at.x, y), 330.0, "ai-agree-backup", "I agree to this too", &mut yes) {
            self.ai_backup_agreed = yes;
            self.s.wish().backup = if yes { self.ai_backup } else { Who::Nobody };
            logln!("stand-in for the host's ai: {:?}", self.s.wish().backup);
        }
        if let Some(l) = lack { p.text(pos2(at.x + w, y + 15.0), Align2::RIGHT_CENTER, if self.ai_backup == Who::Own { format!("Still missing: {}", l.trim_end_matches('.')) } else { l.into() }, light(13.0), RUST); }
    }
}

fn sentence(s: &str) -> String {
    let mut c = s.chars();
    let s = c.next().map(|f| f.to_uppercase().collect::<String>() + c.as_str()).unwrap_or_default();
    if s.ends_with(['.', '!', '?']) { s } else { s + "." }
}


#[cfg(test)]
mod tests {
    use super::*;
    use crate::place::Kind;
    #[test]
    fn chat_lines_fit_vrchat() { for l in [CHAT_LINE, CHAT_SOUND] { assert!(l.chars().count() <= 144, "{}", l.chars().count()); } }
    #[test]
    fn tally_never_promises_too_much() {
        let s = 100 * SECOND;
        let mut st = State { tally: Tally::Live, beat_at: s, sending: Sending::On, place: Place::Here(Kind::Public), ..Default::default() };
        assert_eq!(tally(&st, true, s).0, Tally::Live);
        assert_eq!(tally(&st, false, s).0, Tally::Off);
        assert_eq!(tally(&st, true, s + 15 * SECOND).0, Tally::Live, "maybe still on air: say so");
        assert_eq!(tally(&st, true, s + 40 * SECOND).0, Tally::Off);
        for p in [Place::Unsure, Place::Blind, Place::Here(Kind::Invite)] { assert_eq!(tally(&State { place: p, ..st.clone() }, true, s).0, Tally::Off); }
        st.tally = Tally::Ready;
        assert_eq!(tally(&st, true, s + 10 * SECOND).0, Tally::Off);
        st.sending = Sending::Retry { at: 0, why: String::new() };
        assert_eq!(tally(&st, true, s).0, Tally::Off);
    }
    #[test]
    fn lines_for_the_ai_apps() {
        let [a, b] = commands(r"C:\Some Folder\PlatformCamera.exe");
        assert_eq!(a, r#"claude mcp add --scope user platform-camera "C:\Some Folder\PlatformCamera.exe" mcp"#);
        assert_eq!(b, r#"codex mcp add platform-camera "C:\Some Folder\PlatformCamera.exe" mcp"#);
    }
    #[test]
    fn countdown() {
        assert_eq!(clock_text(3661), "01:01:01");
        assert_eq!(clock_text(0), "now!");
        assert_eq!(clock_text(5 * 86400), "5 days");
    }
}
