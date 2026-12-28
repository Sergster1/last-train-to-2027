//! Platform Camera: sends a VRChat instance's camera picture and sound to the radio screen.
//! See CAMERAS.md for the contract with the server.
pub mod ai;
pub mod cameraman;
pub mod checks;
pub mod clock;
pub mod config;
pub mod encode;
pub mod engine;
pub mod eye;
pub mod gpu;
pub mod join;
pub mod link;
pub mod logx;
pub mod mcp;
pub mod music;
pub mod net;
pub mod osc;
pub mod oscio;
pub mod passengers;
pub mod picture;
pub mod pipe;
pub mod place;
pub mod procs;
pub mod relay;
pub mod shared;
pub mod sound;
pub mod spout;
pub mod tray;
pub mod ui;
pub mod wgc;

pub const VERSION: &str = env!("CARGO_PKG_VERSION");
/// Size and rate of what we send. The server's `hello` states the same numbers.
pub const W: usize = 1280;
pub const H: usize = 720;
pub const FPS: i64 = 30;
/// Rows that viewers see while a camera is on air (first, one past the last).
pub const BAND: (usize, usize) = (130, 590);
/// Where faces should be: x, y, width, height.
pub const GUIDE: (usize, usize, usize, usize) = (190, 220, 900, 280);
pub const RATE: i64 = 48000;
