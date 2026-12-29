//! The one thing to do next, in plain words. Never two at a time.
use crate::clock::{SECOND, now};
use crate::place::Place;
use crate::shared::{Server, Shared, Source, State};

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Fix { /** Ask VRChat for the camera's picture. */ ShowCamera, UseWindow }

#[derive(Clone, Debug, PartialEq)]
pub struct Check { pub title: String, pub text: String, pub fix: Option<Fix> }

/// What the person has chosen: the game window instead of the camera, sound, and that the program films.
#[derive(Clone, Copy, Default)]
pub struct Choice { pub window: bool, pub sound: bool, pub films: bool }

const TAKE_OUT: &str = "Take out your camera in VRChat";

pub fn first(s: &Shared) -> Option<Check> {
    let window = s.wish().window;
    let c = { let g = s.settings(); Choice { window, sound: g.sound, films: g.style != crate::cameraman::Style::Off } };
    make(&s.st(), s.vr_pid().is_some(), s.wants(), c, now())
}

pub fn make(st: &State, vr: bool, wants: bool, c: Choice, t: i64) -> Option<Check> {
    let say = |title: &str, text: &str, fix| Some(Check { title: title.into(), text: text.into(), fix });
    match &st.server {
        Server::BadTicket => return say("The server does not know this camera", "I am asking it why.", None),
        Server::SwitchedOff => return say("The host switched your camera off", "Ask them.", None),
        Server::Old(e) => return say("The program and the server do not fit", e, None),
        Server::Away(e) => return say("The server cannot be reached", &format!("Is your internet connection all right? I keep trying. ({e})"), None),
        _ => {}
    }
    if !vr { return say("Start VRChat", "Then go to your instance.", None); }
    if st.place == Place::Blind && !st.anyway { return say("VRChat writes no log", "VRChat's Settings > Debug > Logging: Full. Then start VRChat again. Without it I cannot notice private instances.", None); }
    let live = matches!(st.source, Source::Window) || matches!(st.source, Source::Spout(_)) && !st.shut;
    if c.films && !st.osc_on { return say("Switch on OSC in VRChat", if live { "Action Menu > Options > OSC > Enabled. Then I film for you." } else { "Action Menu > Options > OSC > Enabled. Then press START SENDING." }, None); }
    let open = st.osc_on.then_some(Fix::ShowCamera);
    if !live {
        if !st.pic_error.is_empty() { return say("I cannot read the camera's picture", &st.pic_error, Some(Fix::UseWindow)); }
        // VRChat lets nobody open a closed camera from outside, only set one that is out.
        if st.opening != 0 { return if wants || t - st.opening > 2 * SECOND { say(TAKE_OUT, "Action Menu > Tools > Camera. I do the rest.", None) } else { None }; }
        if wants { return if st.osc_on { say(TAKE_OUT, "Action Menu > Tools > Camera. Then press:", Some(Fix::ShowCamera)) } else { say(TAKE_OUT, "Action Menu > Tools > Camera. Choose Stream, then switch on Spout Stream.", None) }; }
        // Before START nothing is wrong with a closed camera.
        if !st.osc_on { return say(TAKE_OUT, "Action Menu > Tools > Camera. Choose Stream, switch on Spout Stream, press START SENDING.", None); }
        if st.unopened != 0 { return say(TAKE_OUT, "Action Menu > Tools > Camera. Then press START SENDING.", None); }
        return None;
    }
    if t - st.pic_at > 3 * SECOND {
        return if c.window { say("The game window gives no picture", "Is it minimised? Bring it back.", None) } else { say("The camera gives no picture", "Put it away in VRChat, take it out again, then press:", open) };
    }
    if wants && st.broken() { return say("The video line broke", "I keep trying. You do not need to do anything.", None); }
    if t - st.pic_changed > 20 * SECOND { return say("The picture stands still", "Is your camera in VRChat still out?", open); }
    if st.nowhere { return say("Move your camera a little", "Take it in your hand in VRChat and let go. Then I know where it is and can fly it.", None); }
    if c.window { return say("You send the whole game window", "Menus included. To change that, press \"Back to the stream camera\".", None); }
    if !c.sound { return None; }
    if !st.sound_error.is_empty() && !st.sound_open { return say("No sound from VRChat", "This needs Windows 10 version 2004 or newer. Try closing and starting this program again.", None); }
    if st.music { return say("I hear music", "Is it the world's video player? Mute it for yourself, or the radio hears its own echo.", None); }
    if st.sound_at == 0 || t - st.sound_at > 15 * SECOND { return say("It is silent", "If people are talking: check VRChat's volume, also in Windows' volume mixer.", None); }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::place::Kind;
    use crate::shared::Sending;
    #[test]
    fn one_thing_at_a_time() {
        let films = Choice { films: true, sound: true, window: false };
        let title = |st: &State, vr, wants, c| make(st, vr, wants, c, 2 * SECOND).map_or(String::new(), |c| c.title);
        assert_eq!(title(&State::default(), false, false, films), "Start VRChat");
        let mut st = State { osc_on: true, place: Place::Here(Kind::Public), source: Source::Spout("VRCSender1".into()), pic_at: SECOND, pic_changed: SECOND, sound_open: true, sound_at: SECOND, server: Server::Ok, ..Default::default() };
        assert_eq!(make(&st, true, true, films, 2 * SECOND), None);
        st.sending = Sending::Retry { at: 0, why: String::new() };
        assert_eq!(title(&st, true, true, films), "The video line broke");
        st.sending = Sending::On;
        st.nowhere = true;
        assert_eq!(title(&st, true, true, films), "Move your camera a little");
        (st.nowhere, st.music) = (false, true);
        assert_eq!(title(&st, true, true, films), "I hear music");
        assert_eq!(title(&st, true, true, Choice { films: true, ..Default::default() }), "", "without sound nobody cares");
        st.source = Source::None;
        assert_eq!(title(&st, true, false, films), "", "START comes first");
        assert_eq!(make(&st, true, true, films, 2 * SECOND).unwrap().fix, Some(Fix::ShowCamera));
        st.opening = SECOND;
        assert!(make(&st, true, false, films, 2 * SECOND).is_none() && make(&st, true, false, films, 5 * SECOND).unwrap().text.ends_with("I do the rest."));
        (st.opening, st.source, st.shut) = (0, Source::Spout("VRCSender1".into()), true);
        assert_eq!(title(&st, true, true, films), TAKE_OUT, "closed, though its picture is still shared");
        (st.source, st.shut) = (Source::None, false);
        st.unopened = SECOND;
        assert!(make(&st, true, false, films, 2 * SECOND).unwrap().text.contains("START SENDING"));
        st.osc_on = false;
        assert_eq!(title(&st, true, false, films), "Switch on OSC in VRChat");
        assert_eq!(make(&st, true, false, Choice::default(), 2 * SECOND).unwrap(), Check { title: TAKE_OUT.into(), text: "Action Menu > Tools > Camera. Choose Stream, switch on Spout Stream, press START SENDING.".into(), fix: None });
        st.place = Place::Blind;
        assert_eq!(title(&st, true, false, films), "VRChat writes no log");
        st.server = Server::Away("no connection".into());
        assert_eq!(title(&st, false, false, films), "The server cannot be reached");
    }
}
