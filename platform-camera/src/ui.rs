//! The window. Drawn on a fixed 1060 x 640 board that grows and shrinks with the window, so it always fits.
use crate::ai::{AiSettings, HAIKU, LOCAL, Provider, Who};
use crate::cameraman::Style;
use crate::checks::{self, Fix};
use crate::clock::{SECOND, now};
use crate::config::{Settings, Ticket, name, server_address};
use crate::join::{Identity, Join};
use crate::place::Place;
use crate::shared::{Aboard, Card, Sending, Server, Shared, Source, State, Tally, Way};
use crate::{BAND, GUIDE, W, engine, gpu, logln};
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
pub const CHAT_SOUND: &str = "Heads up: this instance may go live on the New Year radio stream, picture and sound. Don't want to be on it? Tell me and I'll stop.";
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

/// Said by the lamp next to the clock when X was pressed and the person wants to go on.
pub const UNANSWERED: &str = "You closed the window, so I stopped sending.";
/// So long X waits for an answer while something is sent.
const PATIENCE: i64 = 15 * SECOND;
pub const BACKGROUND: &str = "Platform Camera keeps sending. Click the round lamp next to the clock to open it.";
pub const OFFER: &str = "The host offers an AI cameraman. Look at Platform Camera.";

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
    /// The card behind "More...", and whether its first tab (the settings) is shown.
    ai_open: bool,
    settings_tab: bool,
    /// X was pressed: the question is open, since then.
    closing: bool,
    closing_at: i64,
    /// The host's AI: asked now, asked once already in this session.
    offer: bool,
    offered: bool,
    /// ffmpeg.exe is not next to the program: started from inside the zip.
    zipped: bool,
    /// The code we know of, and whether it is in the clipboard.
    code: String,
    code_copied: bool,
    /// The cursor was put into the name field.
    focused: bool,
    /// When the line for the friends was copied.
    heads_up: i64,
    /// START was pressed and could not do anything.
    nudge: i64,
    /// Which of the three choices is shown.
    ai_tab: Who,
    ai_agreed: bool,
    /// Who should take over from the host's AI, and whether the notice for that was accepted.
    ai_backup: Who,
    ai_backup_agreed: bool,
    ai_text: [String; 8],
    /// Which of the AI card's copy buttons was pressed last.
    ai_copied: (usize, i64),
    copied: i64,
    tex: Option<egui::TextureHandle>,
    tex_t: i64,
    born: i64,
    shot: bool,
    auto_set: bool,
    auto_ai: bool,
    did: usize,
    title: Lamp,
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
            operator: if t.instance.is_some() && set.operator.is_empty() { "Mina".into() } else { set.operator }, code: set.me.code, zipped: !s.args.ffmpeg_path().exists(), instance: if set.typed { set.instance } else { String::new() }, server: set.server, s, threads,
            asking: None, leaving: 0, ai_open: false, settings_tab: true, closing: false, closing_at: 0, heads_up: 0, offer: false, offered: false, code_copied: false, focused: false, nudge: 0, ai_tab: Who::Nobody, ai_agreed: false, ai_backup: Who::Nobody, ai_backup_agreed: false, ai_text, ai_copied: (0, 0), copied: 0, tex: None, tex_t: 0, born: now(), shot: false, auto_set: false, auto_ai: false, did: 0, title: Lamp::Off,
        };
        if let Some(i) = t.instance { a.instance = i; }
        a.keep();
        a
    }

    /// Takes over what was typed, and saves it.
    fn keep(&mut self) {
        let mut g = self.s.settings();
        let new = Settings { instance: name(&self.instance, 40), typed: !name(&self.instance, 40).is_empty(), operator: name(&self.operator, 24), server: self.server.trim().chars().take(200).collect(), ..g.clone() };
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
        match t.card.as_deref() { Some("consent") => { self.asking = Some(Ask::Send); } Some("trust") => { self.asking = Some(Ask::Join); } Some("ai") if !self.ai_open => { self.open_ai(); } Some("more" | "address") if !self.ai_open => { self.more(); } Some("closing") => { self.closing = true; self.closing_at = now(); } Some("offer") => self.offer = true, _ => {} }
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
                "films" => self.films(true),
                "holds" => self.films(false),
                "gentle" => self.s.wish().style = Style::Gentle,
                "photo" => self.s.take_photo(false),
                "open" => self.s.st().opening = now(),
                "end" => self.s.halt(""),
                "start" => self.s.start(),
                "join" => self.s.wish().join = true,
                "leave" => self.s.wish().leave = true,
                "sound" => self.s.settings().sound = true,
                "count" => self.s.settings().passengers = true,
                "close" => ctx.send_viewport_cmd(egui::ViewportCommand::Close),
                "closeyes" => self.close(ctx),
                "background" => self.background(ctx),
                "show" => { crate::tray::call_first(self.s.args.pipe.as_deref()); }
                "flies" => self.s.wish().flies = Some(true),
                "still" => self.s.wish().flies = Some(false),
                "moretab" => self.more(),
                "paste" => ctx.send_viewport_cmd(egui::ViewportCommand::RequestPaste),
                "ok" => self.agree(),
                "name" => { self.operator = "Mina".into(); self.keep(); }
                "yes" if self.offer => self.answer(true),
                "no" if self.offer => self.answer(false),
                "yes" => { let v = self.s.st().visit; self.s.anyway(v); }
                "no" => self.s.st().card = Card::None,
                "minimize" => ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(true)),
                "nocount" => self.s.settings().passengers = false,
                _ => {}
            }
        }
        if t.exit_after > 0.0 && age > t.exit_after { self.s.bye.store(true, Ordering::Relaxed); ctx.send_viewport_cmd(egui::ViewportCommand::Close); }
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

/// The big word and its lamp.
#[derive(Clone, Copy, PartialEq, Debug, Default)]
pub enum Lamp { #[default] Off, /** Just let in. */ In, Ready, Next, Live, /** We send, but there is no picture to send. */ Dark }
impl Lamp { pub fn word(self) -> &'static str { match self { Lamp::Off => "OFF", Lamp::In => "YOU ARE IN", Lamp::Ready => "READY", Lamp::Next => "NEXT", Lamp::Live => "ON AIR", Lamp::Dark => "NO PICTURE" } } }

/// What the person has to know, in one word and one sentence. When the server is silent or our picture is gone we must not pretend to know better.
pub fn sign(st: &State, wants: bool, t: i64) -> (Lamp, String) {
    let is = |l, s: &str| (l, s.to_string());
    if !wants {
        if !st.notice.is_empty() { return is(Lamp::Off, &st.notice); }
        if st.opening != 0 { return is(Lamp::Off, "Sending starts when your camera is out."); }
        if st.stopped { return is(Lamp::Off, "I stopped sending. Nothing is sent."); }
        if st.in_at != 0 && t - st.in_at < 15 * SECOND { return is(Lamp::In, crate::net::LET_IN); }
        return match &st.join {
            Join::Waiting => is(Lamp::Off, "Waiting for the host's yes."),
            Join::Refused(m) | Join::Gone(m) => is(Lamp::Off, m),
            _ => is(Lamp::Off, "Nothing is sent."),
        };
    }
    if st.may() != Some(true) { return is(Lamp::Off, "You are changing instance. Nothing is sent on the way."); }
    // Put on the screen or taken off it without the person's doing.
    let off = st.off_air.filter(|o| t - o.0 < 30 * SECOND).map(|o| if o.1 { "Taken off the screen: no picture for 20 seconds. The host can put you back." } else { "You are off the screen again." });
    if st.dark_at != 0 {
        let card = if st.tally == Tally::Live { "Viewers see a waiting card." } else { "The host sees a waiting card." };
        return (Lamp::Dark, match (&st.sending, off) {
            (_, Some(o)) => o.into(),
            _ if st.broken() => "The video line broke. Reconnecting.".into(),
            _ if st.source == Source::None || st.shut => format!("VRChat's camera closed. {card}"),
            _ => format!("The camera sends nothing. {card}"),
        });
    }
    if t - st.beat_at > 7 * SECOND {
        return if st.tally == Tally::Live && t - st.beat_at < 30 * SECOND { is(Lamp::Live, "Lost contact with the server. Assume you are still on air.") } else { is(Lamp::Off, "No contact with the server. I keep trying.") };
    }
    match (&st.sending, st.tally) {
        (_, Tally::Live) => {
            let s = if st.live_at == 0 { 0 } else { (t - st.live_at) / SECOND };
            (Lamp::Live, format!("You are on the radio screen now.  {}:{:02}", s / 60, s % 60))
        }
        (Sending::Starting | Sending::Off | Sending::Retry { .. }, _) => is(Lamp::Off, "Connecting..."),
        (_, Tally::Next) => is(Lamp::Next, "You are next on the screen."),
        (_, x) => {
            let lamp = if x == Tally::Ready { Lamp::Ready } else { Lamp::Off };
            is(lamp, off.unwrap_or(if x == Tally::Ready { "The host sees your picture. You are not on the screen yet." } else { "Sending. Waiting for the host's side to see it." }))
        }
    }
}

/// The one line about the camera.
fn flight(st: &State, films: bool, wants: bool, style: Style, t: i64) -> String {
    if let Some((p, _)) = st.photo_note.as_ref().filter(|(_, at)| t - at < 8 * SECOND) { return p.clone(); }
    if !st.cam_note.is_empty() && (films || st.cam_active) { return st.cam_note.clone(); }
    if st.way == Way::Stuck { return "Your camera stays where you put it.".into(); }
    if !films { return if st.cam_active { "Going back to where you put the camera.".into() } else { "You hold the camera.".into() }; }
    if !wants { return "Starts when you send.".into(); }
    if style == Style::Off { return "The camera stands still. Your picture is still sent.".into(); }
    if !st.ai.note.is_empty() && t - st.ai.ended < 60 * SECOND && st.ai.ended != 0 { return st.ai.note.clone(); }
    if !st.ordered.is_empty() { return format!("The host chose: {}", st.ordered); }
    let shot = st.moves.last().copied().unwrap_or("the crowd");
    match st.way {
        Way::Zoom => "Slow zoom. Flying needs VRC+.".into(),
        Way::Pose if !st.sure => format!("Filming without VRC+ (not checked): {shot}"),
        Way::Pose => format!("Filming without VRC+: {shot}"),
        _ => format!("Flying: {shot}"),
    }
}

pub const BACK: &str = "You are back. Send again?";

/// Why the camera was stopped by itself, and what that means.
pub fn stopped(p: Place) -> (&'static str, &'static str) {
    if p == Place::Blind { ("I cannot read VRChat's log any more, so I stopped sending.", "Without it I cannot notice when you go to a private instance.") }
    else { ("You joined a private instance, so I stopped sending.", "Nothing from here is sent: no picture, no sound, no photos. Viewers see the closed doors, and nobody is told why.") }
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
        Aboard::NoLog => "I cannot count yet: VRChat's Settings > Debug > Logging must be Full.",
    }.into(), false)
}

pub fn clock_text(secs: i64) -> String {
    if secs <= 0 { return "now!".into(); }
    if secs >= 100 * 3600 { return format!("{} days", secs / 86400); }
    format!("{:02}:{:02}:{:02}", secs / 3600, secs / 60 % 60, secs % 60)
}

/// Why the big button cannot be pressed yet, if so. A closed camera is no reason: START opens it.
fn missing(st: &State, vr: bool) -> Option<&'static str> {
    match st.server { Server::Ok => {} Server::SwitchedOff => return Some("Switched off by the host"), Server::Old(_) => return Some("Program or server too old"), _ => return Some("One moment...") }
    if !vr { return Some("Start VRChat first"); }
    if st.place == Place::Unsure { return Some("Waiting for VRChat..."); }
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
    /// Also called while the window is minimised or hidden.
    fn logic(&mut self, ctx: &egui::Context, _: &mut eframe::Frame) {
        ctx.request_repaint_after(Duration::from_millis(60));
        self.tests(ctx);
        let st = self.s.st().clone();
        let (code, joined) = { let g = self.s.settings(); (g.me.code.clone(), g.me.joined()) };
        // The code goes into the clipboard by itself, once, when it arrives.
        if code != self.code { if !code.is_empty() && !joined { self.copy(ctx, code.clone()); } self.code = code; }
        let sends = self.s.sends();
        if ctx.input(|i| i.viewport().close_requested()) && !self.s.bye.load(Ordering::Relaxed) && !self.zipped && (self.s.wants() || joined || !self.code.is_empty()) {
            ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
            ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(false));
            logln!("asked whether to close");
            // Whoever closes the window does not want to begin now. And a second X does not give more time.
            self.s.st().opening = 0;
            if !self.closing { self.closing_at = now(); }
            self.closing = true;
        }
        // No answer: the person has turned away, and believes it is closed. Then it must not go on sending.
        if self.closing && self.s.wants() && now() - self.closing_at >= PATIENCE {
            logln!("no answer to the question: sending stops");
            self.closing = false;
            self.s.halt(UNANSWERED);
            self.s.say(UNANSWERED);
        }
        // The host offers their AI: one question in each session.
        let may = st.host_ai && sends && st.way != Way::Zoom && { let w = self.s.wish(); w.ai == Who::Nobody && w.style != Style::Off };
        if may && !self.offered && !self.ai_open && st.card == Card::None && !self.closing { (self.offer, self.offered) = (true, true); self.s.say(OFFER); }
        if !(st.host_ai && sends) && self.s.args.test.card.is_none() { self.offer = false; }
    }

    fn ui(&mut self, ui: &mut Ui, _: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        // Fit the board into the window.
        let room = ctx.content_rect().size() * ctx.zoom_factor();
        let z = (room.x / BOARD.x).min(room.y / BOARD.y).clamp(0.4, 4.0);
        if (z - ctx.zoom_factor()).abs() > 0.004 { ctx.set_zoom_factor(z); }
        let room = ctx.content_rect();
        ui.painter().rect_filled(room, 0.0, NAVY);
        if self.zipped { return self.unzip_card(ui); }

        let st = self.s.st().clone();
        let (vr, wants, t) = (self.s.vr_pid().is_some(), self.s.wants(), now());
        let (lamp, words) = sign(&st, wants, t);
        // Only a button that is there is named.
        let words = if lamp == Lamp::In && missing(&st, vr).is_none() { format!("{words} Press START SENDING.") } else { words };
        if lamp != self.title {
            self.title = lamp;
            ctx.send_viewport_cmd(egui::ViewportCommand::Title(if lamp == Lamp::Off { "Platform Camera".into() } else { format!("{}{} - Platform Camera", if lamp == Lamp::Live { "● " } else { "" }, lamp.word()) }));
        }

        let open = self.asking.is_none() && !self.ai_open && !self.closing && !self.offer && st.card == Card::None;
        let inside = self.s.settings().me.joined();
        self.board(ui, &st, lamp, &words, t);
        if inside { self.preview(ui, &st, vr, lamp, open); self.moves(ui, &st, wants, open, t); } else { self.outside(ui, &st, open, t); }
        self.plate(ui, &st, wants, open, inside, t);
        if inside && !wants && st.message.is_empty() { self.heads_up(ui, r(640.0, 320.0, 400.0, 48.0), NAVY, CREAM, open); }
        self.one_thing(ui, &st, open, inside, t);
        if lamp == Lamp::Live {
            ui.painter().rect_stroke(room, 0.0, Stroke::new(8.0, MELON), StrokeKind::Inside);
        }
        // STOP stays in reach under the questions that are not about stopping.
        let ask = self.closing || self.offer;
        if !(ask && wants) { self.big_button(ui, &st, vr, wants, open, inside, t); }
        if st.card != Card::None { self.place_card(ui, room, &st); }
        else if self.closing { self.close_card(ui, room, wants); }
        else if let Some(a) = self.asking { self.trust(ui, room, a, t); }
        else if self.ai_open { if self.settings_tab { self.settings_card(ui, room, &st, wants, inside, t); } else { self.ai_card(ui, room, &st); } }
        else if self.offer { self.offer_card(ui, room); }
        if ask && wants { self.big_button(ui, &st, vr, wants, st.card == Card::None, inside, t); }
    }
}

impl App {
    /// The tally: a platform departure sign across the whole width.
    fn board(&self, ui: &Ui, st: &State, lamp: Lamp, words: &str, t: i64) {
        let p = ui.painter();
        let full = Rect::from_min_max(pos2(0.0, 0.0), pos2(ui.ctx().content_rect().max.x.max(BOARD.x), 150.0));
        let (fill, ink) = match lamp {
            Lamp::Off => (PANEL, CREAM),
            Lamp::Ready => (Color32::from_rgb(0x17, 0x3F, 0x4A), MINT),
            Lamp::In => (MINT, NAVY),
            Lamp::Next => (CREAM, NAVY),
            Lamp::Dark => (CREAM, RUST),
            Lamp::Live => (MELON, NAVY),
        };
        p.rect_filled(full, 0.0, fill);
        // Lamp: hollow, ring, half, full. Readable without colours too.
        let c = pos2(62.0, 62.0);
        let blink = t / (SECOND / 2) % 2 == 0;
        match lamp {
            Lamp::Off => { p.circle_stroke(c, 22.0, Stroke::new(4.0, LINE)); }
            Lamp::Ready | Lamp::In => { p.circle_stroke(c, 22.0, Stroke::new(5.0, ink)); p.circle_filled(c, 8.0, ink); }
            Lamp::Next => {
                p.circle_stroke(c, 22.0, Stroke::new(5.0, ink));
                if blink { p.circle_filled(c, 15.0, MELON); }
            }
            Lamp::Dark => { if blink { p.circle_stroke(c, 22.0, Stroke::new(5.0, ink)); } }
            Lamp::Live => {
                let k = (t % (2 * SECOND)) as f32 / SECOND as f32 * std::f32::consts::PI;
                p.circle_filled(c, 24.0 + 6.0 * k.sin().abs(), ink.gamma_multiply(0.25));
                p.circle_filled(c, 23.0, ink);
            }
        }
        fit(ui, pos2(108.0, 50.0), Align2::LEFT_CENTER, 920.0, lamp.word(), 68.0, true, if lamp == Lamp::Off { DIM } else { ink });
        let copied = st.join == Join::Waiting && !self.s.wants() && self.code_copied;
        fit(ui, pos2(110.0, 116.0), Align2::LEFT_CENTER, 920.0, &if copied { format!("{words} Your code is copied.") } else { words.to_string() }, 28.0, true, if lamp == Lamp::Dark { NAVY } else { ink });
        p.rect_filled(Rect::from_min_max(pos2(0.0, 150.0), pos2(full.max.x, 154.0)), 0.0, if lamp == Lamp::Live { NAVY } else { MELON });

        if st.message.is_empty() { return; }
        let b = r(640.0, 296.0, 400.0, 84.0);
        p.rect(b, 6.0, PANEL, Stroke::new(1.5, MINT), StrokeKind::Inside);
        p.text(b.min + vec2(14.0, 8.0), Align2::LEFT_TOP, "FROM THE HOST", bold(12.0), MINT);
        let q = p.with_clip_rect(b.shrink(4.0));
        let lay = |s: f32| q.layout(st.message.clone(), bold(s), CREAM, b.width() - 28.0);
        let g = [28.0, 24.0, 20.0, 17.0].into_iter().map(lay).find(|g| g.size().y < 58.0).unwrap_or_else(|| lay(13.5));
        q.galley(b.min + vec2(14.0, 24.0), g, CREAM);
    }

    fn preview(&mut self, ui: &mut Ui, st: &State, vr: bool, lamp: Lamp, open: bool) {
        ui.painter().rect_filled(r(20.0, 166.0, 600.0, 317.25), 0.0, PANEL);
        let b = r(38.0, 166.0, 564.0, 317.25);
        self.picture(ui, st, vr, lamp, b);
        if st.stopped && st.may() == Some(true) {
            let q = r(b.min.x + 60.0, b.center().y - 56.0, b.width() - 120.0, 112.0);
            ui.painter().rect_filled(q, 6.0, CREAM);
            ui.painter().text(q.center() - vec2(0.0, 30.0), Align2::CENTER_CENTER, BACK, bold(21.0), NAVY);
            let why = missing(st, vr);
            if button(ui, r(q.center().x - 150.0, q.center().y - 2.0, 300.0, 42.0), why.unwrap_or("START SENDING AGAIN"), 18.0, MINT, NAVY, open && why.is_none()).clicked() { self.s.start(); }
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

    fn picture(&mut self, ui: &mut Ui, st: &State, vr: bool, lamp: Lamp, b: Rect) {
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
            // Whoever holds the camera sees which part goes on air, and where the faces belong. When the program films nobody needs marks.
            if self.s.settings().style == Style::Off {
            let shade = Color32::from_rgba_unmultiplied(0x10, 0x14, 0x2B, 190);
            let (y0, y1) = (b.min.y + BAND.0 as f32 * k, b.min.y + BAND.1 as f32 * k);
            p.rect_filled(Rect::from_min_max(b.min, pos2(b.max.x, y0)), 0.0, shade);
            p.rect_filled(Rect::from_min_max(pos2(b.min.x, y1), b.max), 0.0, shade);
            for y in [y0, y1] { p.hline(b.x_range(), y, Stroke::new(1.0, CREAM.gamma_multiply(0.6))); }
            p.text(pos2(b.center().x, (b.min.y + y0) / 2.0 + 1.0), Align2::CENTER_CENTER, "between the lines: what viewers see", light(16.0), CREAM);
            let g = r(b.min.x + GUIDE.0 as f32 * k, b.min.y + GUIDE.1 as f32 * k, GUIDE.2 as f32 * k, GUIDE.3 as f32 * k);
            let line = |c: Color32, w: f32| for q in [[g.left_top(), g.right_top()], [g.right_top(), g.right_bottom()], [g.right_bottom(), g.left_bottom()], [g.left_bottom(), g.left_top()]] {
                p.extend(Shape::dashed_line(&q, Stroke::new(w, c), 9.0, 7.0));
            };
            line(NAVY.gamma_multiply(0.7), 3.5);
            line(CREAM.gamma_multiply(0.85), 1.5);
            let tag = r(g.min.x, g.min.y - 20.0, 88.0, 17.0);
            p.rect_filled(tag, 3.0, NAVY.gamma_multiply(0.75));
            p.text(tag.center(), Align2::CENTER_CENTER, "faces in here", light(13.0), CREAM);
            }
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
            p.text(c - vec2(0.0, 44.0), Align2::CENTER_CENTER, if self.s.sends() { "No picture" } else { "Your camera is closed" }, bold(30.0), CREAM);
            p.text(c - vec2(0.0, 12.0), Align2::CENTER_CENTER, if !vr { "VRChat is not running" } else if self.s.sends() || !st.osc_on || st.opening != 0 { "Action Menu > Tools > Camera" } else { "Press START SENDING, then take it out" }, light(22.0), DIM);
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
        p.rect_stroke(b, 0.0, Stroke::new(if lamp == Lamp::Live { 4.0 } else { 1.5 }, if lamp == Lamp::Live { MELON } else { LINE }), StrokeKind::Outside);
    }

    /// Before the host has let us in: the name, then the code. In the place where the picture will be.
    fn outside(&mut self, ui: &mut Ui, st: &State, open: bool, t: i64) {
        let b = r(20.0, 166.0, 600.0, 464.0);
        let p = ui.painter().clone();
        p.rect_filled(b, 6.0, PANEL);
        let me = self.s.settings().me.clone();
        let x = b.min.x + 30.0;
        if button(ui, r(b.max.x - 134.0, b.max.y - 50.0, 114.0, 32.0), "More...", 14.0, PANEL, DIM, open).clicked() { self.more(); }
        if !me.code.is_empty() {
            p.text(pos2(x, 186.0), Align2::LEFT_TOP, "YOUR CODE", bold(14.0), MINT);
            let q = r(x, 210.0, 540.0, 104.0);
            p.rect_filled(q, 4.0, CREAM);
            p.rect_filled(r(q.min.x, q.max.y - 12.0, q.width(), 12.0), 0.0, MELON);
            fit(ui, pos2(q.min.x + 22.0, q.min.y + 45.0), Align2::LEFT_CENTER, 380.0, &me.code, 54.0, true, NAVY);
            let again = t - self.copied < 3 * SECOND && self.copied != 0;
            if button(ui, r(q.max.x - 126.0, q.min.y + 24.0, 110.0, 44.0), if again { "Copied again" } else { "Copy" }, 18.0, NAVY, MINT, open).clicked() { self.copy(ui.ctx(), me.code.clone()); self.copied = t; }
            fit(ui, pos2(x, 334.0), Align2::LEFT_TOP, 540.0, if self.code_copied { "Copied. Paste it to the host (thread or DM)." } else { "Copy it and paste it to the host (thread or DM)." }, 27.0, true, CREAM);
            let trouble = if let Join::Trouble(m) = &st.join { Some(format!("{m} I try again by myself.")) } else { None };
            wrap(ui, pos2(x, 382.0), 540.0, trouble.as_deref().unwrap_or("Then wait for the host's yes. You can close the program meanwhile: the code stays yours for 48 hours."), light(20.0), if trouble.is_some() { MELON } else { DIM });
            let turn = (t / (SECOND / 2) % 3) as usize;
            for i in 0..3 { p.circle_filled(pos2(x + 8.0 + i as f32 * 20.0, 480.0), 5.0, if i == turn { MINT } else { LINE }); }
            let sure = t - self.leaving < 4 * SECOND && self.leaving != 0;
            if button(ui, r(x, b.max.y - 50.0, 150.0, 32.0), if sure { "Sure? Withdraw" } else { "Withdraw" }, 14.0, PANEL, if sure { MELON } else { DIM }, open).clicked() {
                if sure { self.s.wish().leave = true; self.leaving = 0; } else { self.leaving = t; }
            }
            return;
        }
        fit(ui, pos2(x, 186.0), Align2::LEFT_TOP, 540.0, "Show your party on the radio screen", 32.0, true, CREAM);
        p.text(pos2(x, 247.0), Align2::LEFT_TOP, "YOUR NAME", bold(14.0), MINT);
        let q = r(x, 270.0, 540.0, 60.0);
        p.rect(q, 6.0, NAVY, Stroke::new(2.0, MELON), StrokeKind::Inside);
        if self.operator.is_empty() { p.text(q.left_center() + vec2(18.0, 1.0), Align2::LEFT_CENTER, "type a nickname", light(26.0), DIM); }
        let id = Id::unique("your name");
        let e = TextEdit::singleline(&mut self.operator).id(id).frame(egui::Frame::NONE).font(bold(30.0)).char_limit(24).align(Align2::LEFT_CENTER);
        if ui.add_enabled_ui(open, |ui| ui.put(q.shrink2(vec2(16.0, 6.0)), e)).inner.changed() { self.keep(); }
        // The cursor is in it from the start.
        if open && !self.focused { self.focused = true; ui.memory_mut(|m| m.request_focus(id)); }
        let place = self.s.instance();
        let private = matches!(st.place, Place::Here(k) if k.private());
        fit(ui, pos2(x, 350.0), Align2::LEFT_TOP, 540.0, &if !place.is_empty() { format!("Instance: {place}") } else if private { "Instance: private, its name is not sent".into() } else if self.s.vr_pid().is_some() { "Instance: not known yet".into() } else { "Instance: filled in when VRChat runs".into() }, 20.0, false, DIM);
        let (text, ink) = match &st.join {
            Join::Asking => ("Asking the server...".to_string(), MINT),
            Join::Trouble(m) => (format!("{m} I try again by myself."), MELON),
            // The reason stands in the big sign.
            Join::Gone(m) if !m.contains("ask again") => ("You can ask again.".into(), CREAM),
            _ => (String::new(), DIM),
        };
        if !text.is_empty() {
            let h = wrap(ui, pos2(x, 404.0), 540.0, &text, bold(26.0), ink);
            if st.join_fails >= 2 && matches!(st.join, Join::Trouble(_) | Join::Asking) { wrap(ui, pos2(x, 412.0 + h), 540.0, "Still nothing? Tell the host, or check the address under More.", light(22.0), CREAM); }
        }
    }

    /// Who moves the camera, what it does now, and the small things.
    fn moves(&mut self, ui: &mut Ui, st: &State, wants: bool, open: bool, t: i64) {
        let b = r(20.0, 494.0, 600.0, 136.0);
        let films = self.s.settings().style != Style::Off && st.way != Way::Stuck;
        // Something to read or to answer comes instead of the buttons.
        if wants && (st.stuck_note || st.ask_flying) {
            ui.painter().rect_filled(b, 6.0, CREAM);
            if st.stuck_note {
                let words = if st.pose.is_some() { "Your camera stays where you put it. Flying needs VRC+. Your picture is still sent." } else { "Your camera stays where you put it. Another program uses VRChat's OSC port, so I can only fly it with VRC+. Your picture is still sent." };
                wrap(ui, b.min + vec2(20.0, 14.0), 440.0, words, bold(if st.pose.is_some() { 27.0 } else { 21.0 }), NAVY);
                if button(ui, r(b.max.x - 128.0, b.center().y - 28.0, 108.0, 56.0), "OK", 26.0, MINT, NAVY, open).clicked() { self.s.st().stuck_note = false; }
            } else {
                ui.painter().text(b.center_top() + vec2(0.0, 32.0), Align2::CENTER_CENTER, "Is your camera flying around?", bold(30.0), NAVY);
                let mut say = |x: f32, w: f32, l: &str| button(ui, r(b.min.x + x, b.min.y + 66.0, w, 54.0), l, 24.0, MINT, NAVY, open).clicked();
                let (yes, no) = (say(20.0, 180.0, "YES"), say(216.0, 364.0, "NO, IT STANDS STILL"));
                if yes || no { self.s.wish().flies = Some(yes); }
            }
            return;
        }
        ui.painter().rect_filled(b, 6.0, PANEL);
        for (x, w, l, auto) in [(12.0, 240.0, "THE PROGRAM FILMS", true), (260.0, 142.0, "YOU HOLD IT", false)] {
            // Lit is only what is true: not THE PROGRAM FILMS while the camera is held still.
            let on = films == auto && !(auto && wants && self.s.wish().style == Style::Off);
            if button(ui, r(b.min.x + x, b.min.y + 10.0, w, 46.0), l, 20.0, if on { MINT } else { NAVY }, if on { NAVY } else { CREAM }, open).clicked() { self.films(auto); }
        }
        let flies = st.cam_active;
        // Not in the colour of STOP SENDING: it does not end anything.
        if button(ui, r(b.max.x - 180.0, b.min.y + 10.0, 168.0, 46.0), "HOLD STILL", 20.0, NAVY, CREAM, open && flies).clicked() { self.s.still(); }
        let style = self.s.wish().style;
        fit(ui, pos2(b.min.x + 14.0, b.min.y + 77.0), Align2::LEFT_CENTER, 572.0, &flight(st, films, wants, style, t), 24.0, true, CREAM);
        let y = b.max.y - 38.0;
        if button(ui, r(b.min.x + 12.0, y, 176.0, 30.0), "Set the middle here", 15.0, PANEL, CREAM, open && flies && films && st.osc_on && st.way != Way::Zoom).clicked() { self.s.wish().mark = true; }
        if button(ui, r(b.min.x + 196.0, y, 200.0, 30.0), "Send a photo to the host", 15.0, PANEL, CREAM, open && wants).clicked() { self.s.take_photo(false); }
        // With an AI switched on this says how it is.
        let ai = self.s.wish().ai != Who::Nobody;
        let (label, ink) = if ai && !st.ai.lack.is_empty() { ("AI waits, more...", MELON) } else if ai { ("AI is on, more...", MINT) } else { ("More...", CREAM) };
        if button(ui, r(b.max.x - 172.0, y, 160.0, 30.0), label, 15.0, PANEL, ink, open).clicked() { if ai { self.open_ai(); } else { self.more(); } }
    }

    /// The person chooses who moves the camera. The program begins only while something is sent.
    fn films(&mut self, auto: bool) {
        {
            let mut g = self.s.settings();
            if !auto { g.style = Style::Off; } else if g.style == Style::Off { g.style = Style::Gentle; }
        }
        self.s.save();
        { let mut st = self.s.st(); st.cam_note.clear(); if auto && (st.way == Way::Stuck || st.way == Way::Zoom && !st.cam_active) { (st.way, st.stuck_note) = (Way::Unknown, false); } }
        if !auto { self.s.wish().style = Style::Off; } else if self.s.wants() { self.s.film(); }
    }

    /// The station's name plate: name in the middle, the line's colour below it, the next stop to the right.
    fn plate(&mut self, ui: &mut Ui, st: &State, wants: bool, open: bool, inside: bool, t: i64) {
        let x = 640.0;
        let b = r(x, 166.0, 400.0, 118.0);
        let p = ui.painter().clone();
        p.rect_filled(b, 4.0, CREAM);
        let brown = Color32::from_rgb(0x5A, 0x50, 0x4C);
        let head = if inside { format!("THIS INSTANCE - CAMERA {}", self.s.settings().me.n) } else { "THIS INSTANCE".into() };
        p.text(b.min + vec2(200.0, 9.0), Align2::CENTER_TOP, head, bold(12.0), brown);
        let line = r(x + 14.0, b.min.y + 24.0, 372.0, 44.0);
        let own = self.s.instance();
        // What the log says stands there like a typed name; whoever types another one overrules it until the field is empty again.
        if self.instance.is_empty() || wants {
            let private = matches!(st.place, Place::Here(k) if k.private());
            if own.is_empty() || private && !st.anyway { p.text(line.center(), Align2::CENTER_CENTER, if private { "private, not named" } else if self.s.vr_pid().is_some() { "type a name if you like" } else { "filled in when VRChat runs" }, light(21.0), Color32::from_rgb(0x72, 0x66, 0x5E)); }
            else { fit(ui, line.center(), Align2::CENTER_CENTER, line.width(), &own, 33.0, true, NAVY); }
        }
        let size = match self.instance.chars().map(|c| if c.is_ascii() { 1 } else { 2 }).sum::<usize>() { 0..=18 => 33.0, 19..=26 => 25.0, 27..=40 => 17.0, _ => 13.0 };
        let e = TextEdit::singleline(&mut self.instance).frame(egui::Frame::NONE).font(bold(size)).text_color(NAVY).align(Align2::CENTER_CENTER).char_limit(40);
        if !wants && ui.add_enabled_ui(open, |ui| ui.put(line, e)).inner.changed() { self.keep(); }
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
    }

    /// What to tell the people around, as long as the person has not begun to send: that is when they need it.
    fn heads_up(&mut self, ui: &mut Ui, at: Rect, fill: Color32, ink: Color32, open: bool) {
        let done = self.heads_up != 0 && now() - self.heads_up < 4 * SECOND;
        if button(ui, at, if done { "Copied. Paste it into VRChat's chat" } else { "Copy the heads-up for your friends" }, 19.0, fill, ink, open).clicked() {
            let sound = self.s.settings().sound;
            self.put(ui.ctx(), if sound { CHAT_SOUND } else { CHAT_LINE }.into());
            self.heads_up = now();
        }
    }

    /// The first thing that is wrong, and what to do about it. Before the host's yes only what can be made ready meanwhile.
    fn one_thing(&mut self, ui: &mut Ui, st: &State, open: bool, inside: bool, t: i64) {
        if !inside && self.s.settings().me.code.is_empty() { return; }
        let b = r(640.0, 392.0, 400.0, 140.0);
        let p = ui.painter().clone();
        let Some(c) = checks::first(&self.s).filter(|c| inside || c.fix.is_none()) else {
            if inside && st.server == Server::Ok && st.may() == Some(true) && !st.ask_flying && !st.stuck_note && st.dark_at == 0 {
                let m = pos2(662.0, 462.0);
                p.line(vec![m + vec2(-9.0, 1.0), m + vec2(-2.0, 8.0), m + vec2(11.0, -8.0)], Stroke::new(4.5, MINT));
                p.text(pos2(688.0, 463.0), Align2::LEFT_CENTER, "Everything works.", light(24.0), CREAM);
            }
            return;
        };
        p.rect_filled(b, 6.0, PANEL);
        p.rect_filled(r(b.min.x, b.min.y, 6.0, b.height()), 0.0, MELON);
        // START was pressed and this is in the way.
        if self.nudge != 0 && t - self.nudge < 2 * SECOND && t / (SECOND / 4) % 2 == 0 { p.rect_stroke(b, 6.0, Stroke::new(4.0, CREAM), StrokeKind::Inside); }
        let (x, w) = (b.min.x + 20.0, b.width() - 32.0);
        fit(ui, pos2(x, b.min.y + 10.0), Align2::LEFT_TOP, w, &c.title, 26.0, true, CREAM);
        let room = b.height() - 48.0 - if c.fix.is_some() { 52.0 } else { 6.0 };
        let size = [24.0, 22.0, 20.0, 18.0].into_iter().find(|s| p.layout(c.text.clone(), light(*s), CREAM, w).size().y <= room).unwrap_or(16.0);
        wrap(ui, pos2(x, b.min.y + 44.0), w, &c.text, light(size), CREAM);
        if let Some(f) = c.fix {
            if button(ui, r(x, b.max.y - 52.0, 210.0, 44.0), match f { Fix::ShowCamera => "Show it again", Fix::UseWindow => "Use game window" }, 20.0, MINT, NAVY, open).clicked() {
                match f { Fix::ShowCamera => self.s.st().opening = now(), Fix::UseWindow => self.s.wish().window = true }
            }
        }
    }

    fn big_button(&mut self, ui: &mut Ui, st: &State, vr: bool, wants: bool, open: bool, inside: bool, t: i64) {
        let b = r(640.0, 546.0, 400.0, 56.0);
        if wants {
            if button(ui, b, "STOP SENDING", 28.0, MELON, NAVY, open).clicked() { self.s.halt(""); }
        } else if !inside {
            if self.s.server().is_empty() {
                if button(ui, b, "SET THE SERVER ADDRESS", 24.0, MINT, NAVY, open).clicked() { self.more(); }
                return;
            }
            let why = if !self.s.settings().me.code.is_empty() { Some("Waiting for the host") }
                else if name(&self.operator, 24).is_empty() { Some("Type your name") }
                else if self.s.wish().join { Some("Asking...") }
                else if matches!(st.join, Join::Refused(_)) { Some("The host said no") } else { None };
            if button(ui, b, why.unwrap_or("ASK TO JOIN"), if why.is_some() { 26.0 } else { 28.0 }, MINT, NAVY, open && why.is_none()).clicked() { self.asking = Some(Ask::Join); }
        } else if st.opening != 0 {
            if button(ui, b, "CANCEL", 28.0, MELON, NAVY, open).clicked() { self.s.halt(""); }
        } else {
            let why = missing(st, vr);
            if button(ui, b, why.unwrap_or("START SENDING"), if why.is_some() { 26.0 } else { 28.0 }, MINT, NAVY, open && why.is_none()).clicked() {
                if self.s.consent.load(Ordering::Relaxed) { self.begin(); } else { self.asking = Some(Ask::Send); }
            }
        }
        let (text, ink) = match &st.sending {
            Sending::On if st.dark_at != 0 => return, // the big word says NO PICTURE
            Sending::On => (if st.sent_fps > 26.0 { "Sending well." } else { "Sending, but slowly." }.to_string(), DIM),
            Sending::Starting => ("Connecting to the server...".into(), DIM),
            Sending::Retry { at, .. } => (format!("Trying again{}.", match (at - t) / SECOND { n if n > 0 => format!(" in {} s", n + 1), _ => " now".into() }), MELON),
            Sending::Off if inside || !self.s.settings().me.code.is_empty() => return,
            Sending::Off => ("Nothing is sent before you have read what it is.".into(), DIM),
        };
        fit(ui, pos2(640.0, 606.0), Align2::LEFT_TOP, 400.0, &text, 20.0, false, ink);
    }

    /// START, after the page was read.
    fn begin(&mut self) {
        self.s.start();
        let st = self.s.st();
        if !self.s.wants() && st.opening == 0 && st.card == Card::None { self.nudge = now(); }
    }

    fn agree(&mut self) {
        let Some(ask) = self.asking.take() else { return };
        self.s.consent.store(true, Ordering::Relaxed);
        match ask {
            Ask::Join => { logln!("page read, asking to join"); self.s.wish().join = true; }
            Ask::Send => { logln!("consent confirmed"); self.begin(); }
        }
    }

    /// Into the clipboard. Tests leave it alone: it belongs to whoever sits at this PC.
    fn put(&self, ctx: &egui::Context, text: String) {
        let t = &self.s.args.test;
        if t.hide && !t.clipboard { logln!("a test: not into the clipboard"); } else { ctx.copy_text(text); }
    }
    fn copy(&mut self, ctx: &egui::Context, code: String) { self.put(ctx, code); self.code_copied = true; logln!("the code is in the clipboard"); }

    fn close(&mut self, ctx: &egui::Context) {
        self.s.halt("");
        self.s.bye.store(true, Ordering::Relaxed);
        ctx.send_viewport_cmd(egui::ViewportCommand::Close);
    }
    fn background(&mut self, ctx: &egui::Context) {
        self.closing = false;
        ctx.send_viewport_cmd(egui::ViewportCommand::Visible(false));
        logln!("goes on in the background");
        self.s.say(BACKGROUND);
    }
    fn answer(&mut self, yes: bool) {
        self.offer = false;
        logln!("the host's AI: {}", if yes { "yes" } else { "no" });
        if yes { self.s.wish().ai = Who::Host; self.s.st().ai.note.clear(); }
    }

    /// A light card over everything else.
    fn card(&self, ui: &Ui, room: Rect, b: Rect, title: &str) -> f32 {
        ui.painter().rect_filled(room, 0.0, Color32::from_rgba_unmultiplied(6, 8, 20, 225));
        ui.painter().rect_filled(b, 8.0, CREAM);
        ui.painter().rect_filled(r(b.min.x, b.min.y, b.width(), 8.0), 0.0, MELON);
        b.min.y + 32.0 + wrap(ui, b.min + vec2(30.0, 32.0), b.width() - 60.0, title, bold(30.0), NAVY) + 14.0
    }

    /// X was pressed. Nobody should think it is closed while it sends, or the other way round.
    fn close_card(&mut self, ui: &mut Ui, room: Rect, wants: bool) {
        let b = r(170.0, 170.0, 720.0, 260.0);
        let y = self.card(ui, room, b, if wants { "You are still being sent. Stop and close?" } else { "Close Platform Camera?" });
        let q = |x: f32, w: f32| r(b.min.x + x, b.max.y - 88.0, w, 60.0);
        let ctx = ui.ctx().clone();
        let mut back = ui.input(|i| i.key_pressed(egui::Key::Escape));
        if wants {
            let left = ((PATIENCE - (now() - self.closing_at)) / SECOND + 1).clamp(0, 15);
            wrap(ui, pos2(b.min.x + 30.0, y), b.width() - 60.0, &format!("Without an answer I stop sending in {left} s."), light(24.0), NAVY);
            if button(ui, q(30.0, 230.0), "STOP AND CLOSE", 22.0, MINT, NAVY, true).clicked() { self.close(&ctx); }
            if button(ui, q(274.0, 306.0), "Keep sending in the background", 22.0, CREAM, NAVY, true).clicked() { self.background(&ctx); }
            back |= button(ui, q(594.0, 96.0), "Back", 22.0, CREAM, NAVY, true).clicked();
        } else {
            wrap(ui, pos2(b.min.x + 30.0, y), b.width() - 60.0, if self.s.settings().me.joined() { "Your place stays yours. Next time you only press START SENDING." } else { "Your code stays yours for 48 hours. Open the program again to see the host's yes." }, light(22.0), NAVY);
            if button(ui, q(30.0, 230.0), "CLOSE", 22.0, MINT, NAVY, true).clicked() { self.close(&ctx); }
            back |= button(ui, q(274.0, 230.0), "Keep it open", 22.0, CREAM, NAVY, true).clicked();
        }
        if back { self.closing = false; }
    }

    /// The host's AI, with one clear yes. The same promise as in its tab.
    fn offer_card(&mut self, ui: &mut Ui, room: Rect) {
        let b = r(170.0, 166.0, 720.0, 340.0);
        let y = self.card(ui, room, b, "Let the host's AI pick your camera shots?");
        wrap(ui, pos2(b.min.x + 30.0, y), b.width() - 60.0, "A small still picture of your instance, with the people in it, goes through the host's server to Anthropic every few seconds. No sound. It can only choose the next camera move. The host pays.", light(23.0), NAVY);
        // As on the other cards: the careful answer is the coloured one.
        let no = button(ui, r(b.min.x + 30.0, b.max.y - 84.0, 330.0, 56.0), "NO THANKS", 24.0, MINT, NAVY, true).clicked();
        let yes = button(ui, r(b.min.x + 376.0, b.max.y - 84.0, 240.0, 56.0), "Yes, let it look", 22.0, CREAM, NAVY, true).clicked();
        let no = no || ui.input(|i| i.key_pressed(egui::Key::Escape));
        if yes || no { self.answer(yes); }
    }

    /// Started from inside the zip: nothing else makes sense before it is unpacked.
    fn unzip_card(&self, ui: &mut Ui) {
        let b = r(170.0, 130.0, 720.0, 380.0);
        let y = self.card(ui, ui.ctx().content_rect(), b, "Unzip first");
        wrap(ui, pos2(b.min.x + 30.0, y), b.width() - 60.0, "Right-click PlatformCamera.zip > Extract All. Then start PlatformCamera.exe in the new folder.", bold(30.0), NAVY);
        if button(ui, r(b.min.x + 30.0, b.max.y - 88.0, 230.0, 60.0), "CLOSE", 24.0, MINT, NAVY, true).clicked() { ui.ctx().send_viewport_cmd(egui::ViewportCommand::Close); }
    }

    /// The camera and private instances: what happened, or a question that the person answers for this one visit.
    fn place_card(&mut self, ui: &mut Ui, room: Rect, st: &State) {
        ui.painter().rect_filled(room, 0.0, Color32::from_rgba_unmultiplied(6, 8, 20, 225));
        let b = r(170.0, 150.0, 720.0, 330.0);
        let p = ui.painter().clone();
        p.rect_filled(b, 8.0, CREAM);
        p.rect_filled(r(b.min.x, b.min.y, b.width(), 8.0), 0.0, MELON);
        let (title, text, left, right) = match st.card {
            Card::Sure => ("Does everyone here know they can be seen on the stream?", "This is a private instance. Your yes holds only until you leave it, and the host sees that the picture comes from a private one.", "Yes, send", "NO, KEEP IT OFF"),
            Card::Blind => ("I cannot read VRChat's log, so I cannot notice private instances.", "Please press STOP SENDING yourself before you go to one. If you want me to do it: Settings > Debug > Logging: Full, then start VRChat again.", "Start anyway", "NOT NOW"),
            _ => { let (a, b) = stopped(st.place); (a, b, "KEEP IT OFF", "Send anyway") }
        };
        let (at, w) = (b.min + vec2(36.0, 40.0), b.width() - 72.0);
        let y = wrap(ui, at, w, title, bold(32.0), NAVY);
        wrap(ui, at + vec2(0.0, y + 14.0), w, text, light(23.0), NAVY);
        // The careful answer is the coloured one, and never where the last press was.
        let half = (w - 16.0) / 2.0;
        let mut press = |i: f32, l: &str| button(ui, r(at.x + i * (half + 16.0), b.max.y - 86.0, half, 56.0), l, 22.0, if l.chars().any(char::is_lowercase) { CREAM } else { MINT }, NAVY, true).clicked();
        let (l, r) = (press(0.0, left), press(1.0, right));
        let asked = st.card != Card::Stopped;
        if asked && l { self.s.anyway(st.visit); }
        else if !asked && r { self.s.start(); }
        else if l || r || ui.input(|i| i.key_pressed(egui::Key::Escape)) { self.s.st().card = Card::None; }
    }

    /// One page, in plain words, before anything leaves this PC. Every sentence has to be true with the settings as they are.
    fn trust(&mut self, ui: &mut Ui, room: Rect, ask: Ask, t: i64) {
        let b = r(120.0, 60.0, 820.0, 548.0);
        ui.painter().rect_filled(room, 0.0, Color32::from_rgba_unmultiplied(6, 8, 20, 225));
        let p = ui.painter().clone();
        p.rect_filled(b, 8.0, CREAM);
        p.rect_filled(r(b.min.x, b.min.y + 56.0, b.width(), 8.0), 0.0, MELON);
        p.text(b.min + vec2(28.0, 14.0), Align2::LEFT_TOP, "Before anything leaves this PC", bold(30.0), NAVY);
        let (x, w) = (b.min.x + 28.0, b.width() - 56.0);
        let g = self.s.settings().clone();
        let host = self.s.server();
        let mut y = b.min.y + 78.0;
        let lines = page(&g, host.split("://").nth(1).unwrap_or("the server"));
        // As large as there is room for.
        let size = [24.0, 23.0, 22.0, 21.0].into_iter().find(|s| lines.iter().map(|l| p.layout(l.clone(), light(*s), NAVY, w).size().y + 9.0).sum::<f32>() < 298.0).unwrap_or(20.0);
        for line in lines { y += wrap(ui, pos2(x, y), w, &line, light(size), NAVY) + 9.0; }
        let line = if g.sound { CHAT_SOUND } else { CHAT_LINE };
        p.text(pos2(x, y + 5.0), Align2::LEFT_TOP, "TELL PEOPLE", bold(13.5), RUST);
        let q = r(x, y + 25.0, w, 62.0);
        p.rect_filled(q, 5.0, NAVY);
        wrap(ui, q.min + vec2(14.0, 9.0), w - 140.0, line, light(17.0), CREAM);
        let done = t - self.copied < 3 * SECOND && self.copied != 0;
        if button(ui, r(q.max.x - 108.0, q.center().y - 22.0, 96.0, 44.0), if done { "Copied" } else { "Copy" }, 18.0, MINT, NAVY, true).clicked() { self.put(ui.ctx(), line.into()); self.copied = t; }
        let y = b.max.y - 70.0;
        if button(ui, r(x, y, 130.0, 52.0), "Not now", 20.0, CREAM, NAVY, true).clicked() || ui.input(|i| i.key_pressed(egui::Key::Escape)) { self.asking = None; }
        if button(ui, r(b.max.x - 28.0 - 430.0, y, 430.0, 52.0), match ask { Ask::Join => "OK, ASK TO JOIN", Ask::Send => "OK, START SENDING" }, 26.0, MINT, NAVY, true).clicked() { self.agree(); }
    }

    fn more(&mut self) { (self.ai_open, self.settings_tab) = (true, true); }

    /// The tabs of the card behind "More...". The AI's only show; just "No AI" acts at once, because it takes something away.
    fn tabs(&mut self, ui: &mut Ui, st: &State, x: f32, y: f32) {
        if button(ui, r(x, y, 154.0, 38.0), "Settings", 17.0, if self.settings_tab { NAVY } else { CREAM }, if self.settings_tab { MINT } else { NAVY }, true).clicked() { self.settings_tab = true; }
        let who = self.s.wish().ai;
        let offered = st.host_ai || who == Who::Host;
        if self.ai_tab == Who::Host && !offered { self.ai_tab = Who::Nobody; }
        for (i, (l, v)) in [("No AI", Who::Nobody), ("My own AI", Who::Own), ("AI from the host", Who::Host)].into_iter().enumerate() {
            if v == Who::Host && !offered { continue; }
            let sel = !self.settings_tab && (self.ai_tab == v || (v == Who::Own && self.ai_tab == Who::App));
            if button(ui, r(x + 170.0 + i as f32 * 165.0, y, 154.0, 38.0), l, 17.0, if sel { NAVY } else { CREAM }, if sel { MINT } else { NAVY }, true).clicked() && !sel {
                self.settings_tab = false;
                self.ai_tab = v;
                self.ai_agreed = false;
                if v == Who::Nobody && who != Who::Nobody { self.ai_off(); }
            }
        }
    }

    /// What nobody needs on the way in.
    fn settings_card(&mut self, ui: &mut Ui, room: Rect, st: &State, wants: bool, inside: bool, t: i64) {
        ui.painter().rect_filled(room, 0.0, Color32::from_rgba_unmultiplied(6, 8, 20, 225));
        let b = r(170.0, 34.0, 720.0, 572.0);
        let p = ui.painter().clone();
        p.rect_filled(b, 8.0, CREAM);
        p.rect_filled(r(b.min.x, b.min.y + 58.0, b.width(), 8.0), 0.0, MINT);
        p.text(b.min + vec2(28.0, 15.0), Align2::LEFT_TOP, "More", bold(30.0), NAVY);
        let (x, w) = (b.min.x + 28.0, b.width() - 56.0);
        self.tabs(ui, st, x, b.min.y + 80.0);
        let g = self.s.settings().clone();
        let mut y = b.min.y + 136.0;
        let people = aboard(st, g.passengers).0;
        let rows = [
            ("SOUND", g.sound, if g.sound { "Everybody near you can be heard on the radio. Tell them.".into() } else { "No sound is sent. Switched on, everybody near you is heard.".into() }),
            ("PHOTOS", g.photos, if g.photos { "The host may take a still picture while you send.".into() } else { "Only you take photos.".into() }),
            ("COUNT", g.passengers, people),
        ];
        for (i, (l, on, words)) in rows.into_iter().enumerate() {
            if button(ui, r(x, y, 170.0, 44.0), &format!("{l}: {}", if on { "ON" } else { "OFF" }), 18.0, if on { NAVY } else { CREAM }, if on { MINT } else { NAVY }, true).clicked() {
                { let mut g = self.s.settings(); match i { 0 => g.sound = !on, 1 => g.photos = !on, _ => g.passengers = !on } }
                self.s.save();
            }
            let h = p.layout(words.clone(), light(18.0), NAVY, w - 190.0).size().y;
            wrap(ui, pos2(x + 190.0, y + 22.0 - h / 2.0), w - 190.0, &words, light(18.0), NAVY);
            y += 58.0;
        }
        for (i, (l, s)) in [("GENTLE", Style::Gentle), ("PARTY", Style::Party)].into_iter().enumerate() {
            let on = g.style == s || g.style == Style::Off && s == Style::Gentle;
            if button(ui, r(x + i as f32 * 88.0, y, 82.0, 44.0), l, 17.0, if on { NAVY } else { CREAM }, if on { MINT } else { NAVY }, g.style != Style::Off).clicked() {
                self.s.settings().style = s;
                self.s.save();
                let mut w = self.s.wish();
                if w.style != Style::Off { w.style = s; }
            }
        }
        p.text(pos2(x + 190.0, y + 23.0), Align2::LEFT_CENTER, "How often the shot changes. Party: more often.", light(18.0), NAVY);
        y += 66.0;
        // The key belongs to one server: the address can change only while there is none.
        let asked = inside || !g.me.code.is_empty();
        p.text(pos2(x, y), Align2::LEFT_TOP, if asked { "SERVER ADDRESS (to change it, leave first)" } else { "SERVER ADDRESS (stands in the thread)" }, bold(13.0), RUST);
        let q = r(x, y + 20.0, w, 44.0);
        let now_used = self.s.server();
        p.rect(q, 5.0, if asked { CREAM } else { Color32::WHITE }, Stroke::new(1.5, if now_used.is_empty() { MELON } else { NAVY }), StrokeKind::Inside);
        if asked || self.server.is_empty() { p.text(q.left_center() + vec2(12.0, 1.0), Align2::LEFT_CENTER, if now_used.is_empty() { "https://..." } else { &now_used }, light(20.0), if asked { NAVY } else { Color32::from_rgb(0x72, 0x66, 0x5E) }); }
        if !asked {
            let e = TextEdit::singleline(&mut self.server).frame(egui::Frame::NONE).font(light(20.0)).text_color(NAVY).char_limit(200).align(Align2::LEFT_CENTER);
            if ui.put(q.shrink2(vec2(12.0, 2.0)), e).changed() { self.keep(); }
            if !self.server.trim().is_empty() && server_address(&self.server).is_none() { p.text(pos2(q.max.x - 12.0, q.center().y), Align2::RIGHT_CENTER, "not an address yet", light(16.0), RUST); }
        }
        let bottom = b.max.y - 60.0;
        self.heads_up(ui, r(x, bottom - 58.0, 380.0, 44.0), CREAM, NAVY, true);
        if button(ui, r(x, bottom, 150.0, 44.0), "Close", 20.0, CREAM, NAVY, true).clicked() || ui.input(|i| i.key_pressed(egui::Key::Escape)) { self.ai_open = false; }
        if inside {
            let sure = t - self.leaving < 4 * SECOND && self.leaving != 0;
            if button(ui, r(b.max.x - 28.0 - 330.0, bottom, 330.0, 44.0), if sure { "Sure? You will need a new code" } else { "Leave for good" }, 18.0, CREAM, if sure { RUST } else { NAVY }, !wants).clicked() {
                if sure { self.s.wish().leave = true; self.leaving = 0; self.ai_open = false; } else { self.leaving = t; }
            }
        }
    }
}

/// What the page before sending says, sentence by sentence.
fn page(g: &Settings, host: &str) -> Vec<String> {
    vec![
        format!("Your VRChat camera's picture goes to {host}. The host can put it on the public radio screen. Anyone can watch and record it.{}", if g.photos { " The host can also take photos from it." } else { "" }),
        format!("The host gets your nickname{} may be shown too.", if g.typed { " and the name you gave your instance. Both" } else { ", the world's name and the instance number. They" }),
        if g.style == Style::Off { "You hold the camera. The program does not move it.".into() } else { "The program moves your VRChat camera to film the crowd, and the host can choose the shots.".into() },
        format!("{}{}", if g.sound { "With sound: everybody near you is heard." } else { "No sound." }, if g.passengers { " It counts the people here from VRChat's log and sends only the number." } else { "" }),
        "In a private instance (invite, invite+) it stops by itself.".into(),
        "To end it: STOP SENDING stops at once. If you close the window, it asks first; without an answer it stops after 15 seconds.".into(),
    ]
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
        (self.ai_open, self.settings_tab) = (true, false);
    }

    /// Settings, notice and switch of the AI helper. Everything works without ever opening this.
    fn ai_card(&mut self, ui: &mut Ui, room: Rect, st: &State) {
        ui.painter().rect_filled(room, 0.0, Color32::from_rgba_unmultiplied(6, 8, 20, 225));
        let b = r(170.0, 34.0, 720.0, 572.0);
        let p = ui.painter().clone();
        p.rect_filled(b, 8.0, CREAM);
        p.rect_filled(r(b.min.x, b.min.y + 58.0, b.width(), 8.0), 0.0, MINT);
        p.text(b.min + vec2(28.0, 15.0), Align2::LEFT_TOP, "More: AI cameraman", bold(30.0), NAVY);
        p.text(pos2(b.max.x - 28.0, b.min.y + 34.0), Align2::RIGHT_CENTER, "you do not need this", light(15.0), NAVY);
        let (x, w) = (b.min.x + 28.0, b.width() - 56.0);
        self.tabs(ui, st, x, b.min.y + 76.0);
        if self.settings_tab { return; }
        let mut y = b.min.y + 124.0;
        y += wrap(ui, pos2(x, y), w, "The auto camera works without AI. If you like, an AI model looks at a small still picture now and then and picks the next shot. It can do nothing else.", light(15.0), NAVY) + 10.0;
        let who = self.s.wish().ai;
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
        if !on { tick(ui, pos2(x, top + 91.0), w, "ai-agree", "I agree", &mut self.ai_agreed); }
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
                self.put(ui.ctx(), full.get(i).cloned().unwrap_or(FILM.into()));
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::place::Kind;
    #[test]
    fn chat_lines_fit_vrchat() { for l in [CHAT_LINE, CHAT_SOUND] { assert!(l.chars().count() <= 144, "{}", l.chars().count()); } }
    #[test]
    fn the_sign_never_promises_too_much() {
        let s = 100 * SECOND;
        let mut st = State { tally: Tally::Live, beat_at: s, pic_at: s, sending: Sending::On, place: Place::Here(Kind::Public), source: Source::Spout("x".into()), ..Default::default() };
        let at = |st: &State, wants, t| sign(st, wants, t);
        assert_eq!(at(&st, true, s).0, Lamp::Live);
        assert_eq!(at(&st, false, s).0, Lamp::Off);
        assert_eq!(at(&st, true, s + 15 * SECOND).0, Lamp::Live, "maybe still on air: say so");
        assert_eq!(at(&st, true, s + 40 * SECOND).0, Lamp::Off);
        for p in [Place::Unsure, Place::Blind, Place::Here(Kind::Invite)] { assert_eq!(at(&State { place: p, ..st.clone() }, true, s).0, Lamp::Off); }
        // Without a picture of our own the server's word counts for nothing.
        for tally in [Tally::Live, Tally::Next, Tally::Ready, Tally::Off] { let st = State { tally, dark_at: s, source: Source::None, ..st.clone() }; let (l, w) = at(&st, true, s); assert!(l == Lamp::Dark && w.contains("camera closed"), "{w}"); }
        assert!(at(&State { dark_at: s, off_air: Some((s, true)), tally: Tally::Ready, ..st.clone() }, true, s).1.starts_with("Taken off"));
        let ready = State { tally: Tally::Ready, ..st.clone() };
        assert_eq!(at(&ready, true, s).0, Lamp::Ready);
        for (why, words) in [(true, "Taken off the screen: no picture for 20 seconds. The host can put you back."), (false, "You are off the screen again.")] {
            let st = State { off_air: Some((s, why)), beat_at: s + 29 * SECOND, ..ready.clone() };
            assert_eq!(at(&st, true, s + 29 * SECOND), (Lamp::Ready, words.into()));
            assert!(at(&st, true, s + 31 * SECOND).1.starts_with("The host sees"));
        }
        assert_eq!(at(&ready, true, s + 10 * SECOND).0, Lamp::Off);
        st.live_at = s;
        assert!(at(&State { beat_at: s + 42 * SECOND, ..st.clone() }, true, s + 42 * SECOND).1.ends_with("0:42"));
        let new = State { in_at: s, join: Join::Accepted, ..Default::default() };
        assert_eq!((at(&new, false, s).0, at(&new, false, s + 16 * SECOND).0), (Lamp::In, Lamp::Off));
        assert_eq!(at(&State { join: Join::Refused("Not this year.".into()), ..Default::default() }, false, s), (Lamp::Off, "Not this year.".into()));
    }
    #[test]
    fn the_page_is_true_with_every_setting() {
        for n in 0..32 {
            let on = |b: i32| n >> b & 1 == 1;
            let g = Settings { sound: on(0), photos: on(1), passengers: on(2), typed: on(3), style: if on(4) { Style::Gentle } else { Style::Off }, ..Default::default() };
            let all = page(&g, "radio.example.org").join(" ");
            assert_eq!((all.contains("No sound"), all.contains("everybody near you is heard")), (!g.sound, g.sound));
            assert_eq!((all.contains("photos"), all.contains("counts the people")), (g.photos, g.passengers));
            assert_eq!((all.contains("world's name and the instance number"), all.contains("name you gave")), (!g.typed, g.typed));
            assert_eq!((all.contains("moves your VRChat camera"), all.contains("You hold")), (on(4), !on(4)));
            assert!(page(&g, "x").iter().any(|l| l.starts_with("To end it: STOP SENDING stops at once.") && l.contains(&format!("after {} seconds", PATIENCE / SECOND))) && all.matches("at once").count() == 1, "how to end it, once, and as it really is");
            assert!(all.contains("nickname") && all.contains("radio.example.org") && all.contains("private instance") && !all.contains("No names"));
        }
    }
    #[test]
    fn the_line_about_the_camera() {
        let say = |st: &State, films, wants, style| flight(st, films, wants, style, 0);
        let mut st = State { moves: vec!["all the faces"], way: Way::Dolly, sure: true, cam_active: true, ..Default::default() };
        assert_eq!(say(&st, true, true, Style::Gentle), "Flying: all the faces");
        st.way = Way::Pose;
        assert_eq!(say(&st, true, true, Style::Gentle), "Filming without VRC+: all the faces");
        st.ordered = "rising behind".into();
        assert_eq!(say(&st, true, true, Style::Gentle), "The host chose: rising behind");
        assert!(say(&st, true, true, Style::Off).ends_with("Your picture is still sent."));
        assert_eq!(say(&st, true, false, Style::Off), "Starts when you send.");
        st.ordered.clear();
        st.way = Way::Zoom;
        assert_eq!(say(&st, true, true, Style::Gentle), "Slow zoom. Flying needs VRC+.");
        (st.cam_active, st.way) = (false, Way::Stuck);
        assert_eq!(say(&st, false, true, Style::Off), "Your camera stays where you put it.");
        st.way = Way::Unknown;
        assert_eq!(say(&st, false, true, Style::Off), "You hold the camera.");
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
