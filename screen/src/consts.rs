//! Every size, colour and timing of the design (design/DESIGN.md), in one place.
//! Where a number differs from the design, screen/DEVIATIONS.md says why.

use crate::gfx::{rgb, Px, Rect};
use crate::text::Block;

pub const W: i32 = 1280;
pub const H: i32 = 720;
pub const FPS: f64 = 30.0;
pub const RATE: usize = 44100;
pub const SAMPLES: usize = 1470;

// Colours
pub const CREAM: Px = rgb(0xfff1d7);
pub const MELON: Px = rgb(0xff9878);
pub const MINT: Px = rgb(0x76e2d1);
pub const NAVY: Px = rgb(0x10142b);
pub const LILAC: Px = rgb(0xc1c0de);
pub const GOLD: Px = rgb(0xffca78);
pub const WHITE: Px = rgb(0xffffff);
pub const INK: Px = rgb(0x0c1026);
pub const NIGHT: Px = rgb(0x191b38);
pub const PEACH: Px = rgb(0xffe0a3);
pub const SHELL: Px = rgb(0xfffbd9);
pub const VEIL: Px = rgb(0x3a1743);
pub const BAR_REST: Px = rgb(0x635472);
pub const DIVIDER: Px = rgb(0xc4bdae);
pub const NOTE: Px = rgb(0x824541);
pub const TRACK: Px = rgb(0x51ada9);

// Timeline, seconds
pub const PRE_ROLL: f64 = 60.0;
pub const HOLD_SMALL: f64 = 40.0;
pub const HOLD_BIG: f64 = 72.0;
pub const SUNSET_AT: f64 = 150.0;
pub const SUNRISE_END: f64 = 160.0;

// Layers: y, speed in px/s. Speeds are whole or quarter pixels per frame so nothing judders.
pub const CLOUD: (i32, f64) = (219, 3.75);
pub const RIDGE: (i32, f64) = (332, 7.5);
pub const HILL: (i32, f64) = (377, 30.0);
pub const TRAIN: (i32, f64) = (401, 120.0);
pub const BRIDGE: (i32, f64) = (442, 60.0);
pub const PLINTH_Y: i32 = 499;
/// Where the opaque part of the shade ends: nothing behind it needs drawing left of here.
pub const SHADE: (i32, i32) = (680, 450);
/// The mock's stars.
pub const STARS: [(i32, i32); 41] = [
    (1204, 251), (1112, 163), (871, 142), (736, 181), (1244, 213), (812, 180), (771, 281), (1118, 138), (1192, 280),
    (1162, 135), (902, 155), (782, 123), (865, 224), (794, 293), (1122, 297), (834, 169), (939, 267), (959, 280),
    (1161, 117), (1003, 148), (1136, 166), (1079, 302), (774, 146), (735, 200), (786, 191), (1233, 130), (754, 155),
    (1164, 283), (844, 247), (733, 126), (932, 313), (937, 179), (738, 116), (866, 233), (747, 223), (816, 241),
    (1238, 232), (932, 202), (800, 196), (926, 258), (825, 274),
];
/// x, y at night, y at dawn
pub const MOON: (i32, i32, i32) = (884, 123, 175);
pub const SKY_CLIP: Rect = Rect::incl(730, 87, 1279, 400);

// Train
pub const CAR: i32 = 159;
pub const WINDOWS: usize = 42;
pub const BEAT: f32 = 0.6;
pub const STRIPE_GAP: f64 = 0.32;

// Text: x, baseline, size, max width
pub type Slot = (i32, i32, f32, f32);
pub const BRAND: Slot = (48, 157, 42.0, 180.0);
pub const DJ: Slot = (241, 155, 31.0, 214.0);
pub const TITLE_UP: Slot = (45, 253, 64.0, 682.0);
pub const TITLE_LOW: Slot = (46, 331, 61.0, 686.0);
pub const TITLE: Block = Block { up: TITLE_UP, low: TITLE_LOW, min: 50.0, three: (50.0, 44.0), floor: 333, pitch: 1.14 };
pub const TITLE_LIVE: Block =
    Block { up: (28, 558, 44.0, 656.0), low: (28, 611, 44.0, 656.0), min: 37.0, three: (35.0, 32.0), floor: 616, pitch: 1.08 };
/// Seconds a page of a very long title stays.
pub const PAGE: f64 = 8.0;
pub const ARTIST: Slot = (49, 383, 37.0, 665.0);
pub const ARTIST_MIN: f32 = 30.0;
pub const DJ_MIN: f32 = 26.0;
pub const BARS: (i32, i32, i32) = (470, 143, 7);

// Posts
pub const LANE_Y: [i32; 2] = [43, 94];
/// Second lane while a wall has two rows.
pub const LANE_LOW: i32 = 275;
pub const LANE_CLIP: Rect = Rect::incl(0, 0, 1279, 108);
pub const POST_SIZE: f32 = 40.0;
pub const POST_BODY: [i32; 2] = [96, 132];
pub const AWARD_SIZE: f32 = 38.0;
pub const OUTLINE: i32 = 5;
pub const NEXT_AT: f64 = 1184.0;
/// Pixels per frame: normal, late, crowded.
pub const POST_SPEED: [f64; 3] = [5.0, 7.0, 9.0];
pub const LATE: f64 = 20.0;
pub const CROWD: usize = 20;
pub const QUEUE: usize = 40;
pub const LEND: f64 = 3.0;

// Board
pub const BOARD: Rect = Rect::incl(44, 515, 1235, 687);
pub const STRIP_Y: i32 = 631;

// Arrival
pub const YEAR: (i32, i32, f32) = (1022, 256, 91.0);
pub const NUMERAL: (i32, i32, f32) = (991, 294, 133.0);
pub const VOLLEYS: [f64; 4] = [0.0, 24.0, 48.0, 66.0];
pub const SHELL_LIFE: f64 = 2.8;
pub const STREAMER_LIFE: f64 = 2.7;
pub const STREAMERS: [(f32, f32); 5] = [(22.0, 189.0), (415.0, 94.0), (728.0, 365.0), (1237.0, 137.0), (1160.0, 426.0)];

// Live window
pub const LIVE_W: i32 = 1280;
pub const LIVE_H: i32 = 460;
pub const SILL: (i32, i32) = (456, 461);

/// Smoothstep of u clamped to 0..1.
pub fn smooth(u: f64) -> f32 {
    let u = u.clamp(0.0, 1.0) as f32;
    u * u * (3.0 - 2.0 * u)
}

// The sound of a live window is heard around midnight only: seconds before and after, fades, and at which stops.
pub const HEAR_LEAD: f64 = 60.0;
pub const HEAR_TAIL: f64 = 45.0;
pub const HEAR_IN: f64 = 2.0;
pub const HEAR_OUT: f64 = 4.0;
pub const HEAR_BIG_ONLY: bool = true;
/// Voices come this much closer to the music while the crowd's own countdown and cheer arrive. That is some 7 s after our
/// bell: the crowd hears it on a screen 5.7 s late, and its answer needs another second to get here.
pub const COUNT_UP: f32 = 3.0;
pub const COUNT: (f64, f64) = (4.0, 16.0);

/// How late VRChat shows the stream (measured 27 December 2026: 5.69 s). run/lead changes it, slowly, and never this close
/// to a midnight.
pub const LEAD: f64 = 5.7;
pub const LEAD_CLEAR: (f64, f64) = (95.0, 95.0);
pub const LEAD_SLEW: f64 = 0.15;
