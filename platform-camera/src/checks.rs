//! The checklist: what works, what does not, and in plain words what to do about it.
use crate::clock::{SECOND, now};
use crate::join::Join;
use crate::shared::{Server, Shared, Source, State};

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Level { Ok, Wait, Warn, Bad }

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Fix { OpenCamera, UseWindow }

#[derive(Clone, Debug)]
pub struct Check { pub title: &'static str, pub level: Level, pub text: String, pub fix: Option<Fix> }

pub fn list(s: &Shared) -> Vec<Check> {
    let w = s.wish().window;
    let (sound, auto) = { let g = s.settings(); (g.sound, g.style != crate::cameraman::Style::Off) };
    make(&s.st(), s.vr_pid().is_some(), w, (sound, auto), now())
}

pub fn make(st: &State, vr: bool, window: bool, (sound, auto): (bool, bool), t: i64) -> Vec<Check> {
    let c = |title, level, text: &str| Check { title, level, text: text.into(), fix: None };
    let wait = |title| c(title, Level::Wait, "waits for the steps above");
    let mut v = vec![];

    v.push(if vr { c("VRChat is running", Level::Ok, "") } else { c("VRChat is running", Level::Bad, "Start VRChat and go to your instance.") });

    v.push(if !vr { wait("OSC is on") } else if st.osc_on { c("OSC is on", Level::Ok, "") } else if !auto { c("OSC is on", Level::Ok, "not needed, you hold the camera") } else {
        // Only the auto camera and the "open it for me" button need it.
        c("OSC is on", Level::Warn, "Only the auto camera needs this. In VRChat: Action Menu > Options > OSC > Enabled.")
    });

    let live = matches!(st.source, Source::Spout(_) | Source::Window);
    v.push(if !vr { wait("Stream camera found") } else if live {
        c("Stream camera found", if window { Level::Warn } else { Level::Ok }, if window { "You are sending the whole game window, menus included." } else { "" })
    } else {
        let others = st.senders.iter().any(|n| !n.to_ascii_lowercase().starts_with("vrcsender"));
        let mut x = c("Stream camera found", Level::Bad, if !st.pic_error.is_empty() { &st.pic_error } else if others { "In VRChat, open the camera and choose Stream. Another program shares a picture too: pick it under the preview only if it is the right one." } else { "In VRChat, open the camera, then choose Stream as its mode." });
        x.fix = Some(if !st.pic_error.is_empty() { Fix::UseWindow } else if st.osc_on { Fix::OpenCamera } else { Fix::UseWindow });
        x
    });

    v.push(if !live { wait("Picture arrives") } else if t - st.pic_at > 3 * SECOND {
        c("Picture arrives", Level::Bad, if window { "The game window gives no picture. Is it minimised? Bring it back." } else { "The camera gives no picture. Close it in VRChat and open it again." })
    } else if t - st.pic_changed > 20 * SECOND {
        c("Picture arrives", Level::Warn, "The picture has not moved for a while. Is the camera still open?")
    } else { c("Picture arrives", Level::Ok, "") });

    v.push(if !sound { c("Sound arrives", Level::Ok, "off, you send no sound") } else if !vr { wait("Sound arrives") } else if !st.sound_error.is_empty() && !st.sound_open {
        c("Sound arrives", Level::Bad, "Windows does not hand over VRChat's sound. This needs Windows 10 version 2004 or newer. Try closing and starting this program again.")
    } else if st.sound_at == 0 || t - st.sound_at > 15 * SECOND {
        c("Sound arrives", Level::Warn, "It is silent. If people are talking, check VRChat's volume, in its settings and in the Windows volume mixer.")
    } else { c("Sound arrives", Level::Ok, "") });

    v.push(match &st.server {
        Server::Ok => c("Server reached", Level::Ok, ""),
        Server::Nowhere => c("Server reached", Level::Wait, "address missing"),
        Server::Outside => c("Server reached", Level::Wait, match st.join { Join::Waiting => "waiting for the director", _ => "you have not joined yet" }),
        Server::Trying => c("Server reached", Level::Wait, "asking..."),
        Server::BadTicket => c("Server reached", Level::Bad, "The server does not know this camera (any more). I am asking it why."),
        Server::SwitchedOff => c("Server reached", Level::Bad, "The director switched your camera off. Ask them."),
        Server::Old(e) => c("Server reached", Level::Bad, e),
        Server::Away(e) => c("Server reached", Level::Bad, &format!("Not reachable: {e}. Check your internet connection. I keep trying.")),
    });

    v.push(if !sound { c("World's video player muted", Level::Ok, "not needed without sound") } else if !vr || !st.sound_open { wait("World's video player muted") } else if st.music {
        c("World's video player muted", Level::Warn, "I hear music. If it is the world's video player, mute it for yourself, or the radio will hear its own echo. Live singing is fine.")
    } else { c("World's video player muted", Level::Ok, "no music heard") });
    v
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn one_problem_at_a_time() {
        let v = make(&State::default(), false, false, (true, true), SECOND);
        assert_eq!(v.iter().filter(|c| c.level == Level::Bad).count(), 1, "without VRChat only that is a problem");
        let mut st = State { osc_on: true, source: Source::Spout("VRCSender1".into()), pic_at: SECOND, pic_changed: SECOND, sound_open: true, sound_at: SECOND, server: Server::Ok, ..Default::default() };
        assert!(make(&st, true, false, (true, true), 2 * SECOND).iter().all(|c| c.level == Level::Ok));
        st.music = true;
        assert_eq!(make(&st, true, false, (true, true), 2 * SECOND).iter().filter(|c| c.level == Level::Warn).count(), 1);
        st.source = Source::None;
        assert!(make(&st, true, false, (true, true), 2 * SECOND)[2].fix == Some(Fix::OpenCamera));
    }
}
