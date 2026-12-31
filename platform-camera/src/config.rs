//! Command line overrides (for tests) and the saved settings. The key is stored encrypted for this Windows user (DPAPI).
use crate::cameraman::Style;
use crate::join::Identity;
use serde::{Deserialize, Serialize};
use std::path::PathBuf;
use windows::Win32::Foundation::{HLOCAL, LocalFree};
use windows::Win32::Security::Cryptography::{CryptProtectData, CryptUnprotectData, CRYPT_INTEGER_BLOB, CRYPTPROTECT_UI_FORBIDDEN};
use windows::core::w;

pub const VRCHAT: &str = "VRChat.exe";

#[derive(Clone, Debug)]
pub struct Args {
    pub vrchat_exe: String,
    pub osc_in: u16,
    pub osc_out: u16,
    pub sender: Option<String>,
    /// Empty: from server.txt next to the program, or typed in.
    pub server: String,
    pub ffmpeg: Option<PathBuf>,
    pub appdata: Option<PathBuf>,
    /// Let ffmpeg log in to the server itself (its command line then holds the key).
    pub direct_rtsp: bool,
    /// Another name for the door of the person's AI app (for tests).
    pub pipe: Option<String>,
    /// Test help, honoured only together with a server on this PC.
    pub test: TestArgs,
}

#[derive(Clone, Debug, Default)]
pub struct TestArgs {
    pub autostart: bool,
    pub ticket: Option<String>,
    pub instance: Option<String>,
    pub shot: Option<PathBuf>,
    pub shot_after: f32,
    pub exit_after: f32,
    pub auto: Option<String>,
    pub consent: bool,
    pub window: bool,
    /// The window opens far outside the screen.
    pub hide: bool,
    pub encoder: Option<String>,
    /// Address of a fake AI service.
    pub ai: Option<String>,
    /// A little timetable: "5:stop,9:photo".
    pub todo: Vec<(f32, String)>,
    /// Another folder than VRChat's own for its log.
    pub log: Option<PathBuf>,
    /// Opens a card for a screenshot: consent, trust, more or ai.
    pub card: Option<String>,
    /// Copies really go into the clipboard. Otherwise tests leave it alone: it belongs to whoever sits at this PC.
    pub clipboard: bool,
}

impl Default for Args {
    fn default() -> Self {
        Args { vrchat_exe: VRCHAT.into(), osc_in: 9001, osc_out: 9000, sender: None, server: String::new(), ffmpeg: None, appdata: None, direct_rtsp: false, pipe: None, test: TestArgs::default() }
    }
}

impl Args {
    pub fn parse(it: impl Iterator<Item = String>) -> Result<Args, String> {
        let mut a = Args::default();
        let mut t = TestArgs::default();
        let mut it = it.peekable();
        while let Some(k) = it.next() {
            let mut v = || it.next().ok_or(format!("{k} needs a value"));
            let port = |s: String| s.parse::<u16>().map_err(|_| "a port is a number up to 65535".to_string());
            let secs = |s: String| s.parse::<f32>().map_err(|_| "seconds expected".to_string());
            match k.as_str() {
                "--vrchat-exe" => a.vrchat_exe = v()?,
                "--osc-in" => a.osc_in = port(v()?)?,
                "--osc-out" => a.osc_out = port(v()?)?,
                "--sender" => a.sender = Some(v()?),
                "--server" => a.server = v()?.trim_end_matches('/').to_string(),
                "--ffmpeg" => a.ffmpeg = Some(v()?.into()),
                "--appdata" => a.appdata = Some(v()?.into()),
                "--pipe" => a.pipe = Some(v()?),
                "--direct-rtsp" => a.direct_rtsp = true,
                "--test-autostart" => t.autostart = true,
                "--test-consent" => t.consent = true,
                "--test-window" => t.window = true,
                "--test-hide" => t.hide = true,
                "--test-clipboard" => t.clipboard = true,
                "--test-ticket" => t.ticket = Some(v()?),
                "--test-instance" => t.instance = Some(v()?),
                "--test-shot" => t.shot = Some(v()?.into()),
                "--test-shot-after" => t.shot_after = secs(v()?)?,
                "--test-exit-after" => t.exit_after = secs(v()?)?,
                "--test-auto" => t.auto = Some(v()?),
                "--test-encoder" => t.encoder = Some(v()?),
                "--test-ai" => t.ai = Some(v()?),
                "--test-do" => t.todo = v()?.split(',').filter_map(|p| p.split_once(':').and_then(|(a, b)| Some((a.parse().ok()?, b.to_string())))).collect(),
                "--test-log" => t.log = Some(v()?.into()),
                "--test-card" => t.card = Some(v()?),
                _ => return Err(format!("unknown option {k}")),
            }
        }
        if a.local_server() { a.test = t; }
        Ok(a)
    }

    pub fn local_server(&self) -> bool {
        ["http://127.0.0.1:", "http://localhost:"].iter().any(|p| self.server.starts_with(p))
    }

    /// A stand-in for VRChat must never lead to OSC messages reaching the real one.
    pub fn osc_allowed(&self) -> bool {
        self.vrchat_exe.eq_ignore_ascii_case(VRCHAT) || (self.osc_out != 9000 && self.osc_out != 0)
    }

    pub fn dir(&self) -> PathBuf {
        self.appdata.clone().unwrap_or_else(|| PathBuf::from(std::env::var_os("APPDATA").unwrap_or_else(|| ".".into())).join("PlatformCamera"))
    }

    pub fn ffmpeg_path(&self) -> PathBuf {
        self.ffmpeg.clone().unwrap_or_else(|| {
            std::env::current_exe().ok().and_then(|p| p.parent().map(|d| d.join("ffmpeg.exe"))).unwrap_or_else(|| "ffmpeg.exe".into())
        })
    }
}

#[derive(Clone, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Settings {
    pub instance: String,
    /// `instance` was typed in by the person. Otherwise the name comes from VRChat's log, see `Shared::instance`.
    pub typed: bool,
    pub operator: String,
    /// The server, when it was typed in.
    pub server: String,
    pub me: Identity,
    /// Send VRChat's sound too. Off until the person switches it on.
    pub sound: bool,
    /// The director may ask for a photo.
    pub photos: bool,
    /// Count the people in the instance and send the number, also while no picture is sent.
    pub passengers: bool,
    /// Who films: the auto camera in one of its styles, or (Off) the person.
    pub style: Style,
    /// Moves the sound against the picture, in milliseconds (positive: sound later). Only by editing the file.
    pub sound_offset_ms: i32,
    /// Without VRC+: put the camera to a new place for every shot, see `Glide` in oscio.rs. Off: it stays where it hangs and only zooms. Only by editing the file.
    pub pose_fly: bool,
    /// Then so many seconds of each shot the camera flies. While it flies the person's thumbsticks steer the camera and they cannot walk, therefore 0: it is only put
    /// there, and zooms slowly. Only by editing the file, or by the host for a try (`/cam glide N`).
    pub pose_glide: f64,
    /// With VRC+: so many bytes of shots go to VRChat at once, never more than 3500, see `REEL_SIZE` in cameraman.rs. Only by editing the file.
    pub reel_size: usize,
    pub ai: crate::ai::AiSettings,
}

impl Default for Settings {
    fn default() -> Self {
        Settings { instance: String::new(), typed: false, operator: String::new(), server: String::new(), me: Identity::default(), sound: false, photos: true, passengers: true, style: Style::Gentle, sound_offset_ms: 0, pose_fly: true, pose_glide: 0.0, reel_size: crate::cameraman::REEL_SIZE, ai: Default::default() }
    }
}

impl Settings {
    pub fn load(args: &Args) -> Settings {
        let mut s: Settings = std::fs::read_to_string(args.dir().join("settings.json")).ok().and_then(|t| serde_json::from_str(&t).ok()).unwrap_or_default();
        s.me.key = unprotect(&s.me.key_protected).unwrap_or_default();
        if s.me.key.is_empty() { s.me = Identity::default(); }
        s.ai.key = unprotect(&s.ai.key_protected).unwrap_or_default();
        s.ai.tidy();
        s.sound_offset_ms = s.sound_offset_ms.clamp(-120, 500);
        s.pose_glide = if s.pose_glide.is_finite() { s.pose_glide.clamp(0.0, 99.0) } else { 0.0 };
        s
    }

    pub fn save(&self, args: &Args) -> std::io::Result<()> {
        let mut s = self.clone();
        s.me.key_protected = if s.me.key.is_empty() { String::new() } else { protect(&s.me.key).unwrap_or_default() };
        s.ai.key_protected = if s.ai.key.is_empty() { String::new() } else { protect(&s.ai.key).unwrap_or_default() };
        let d = args.dir();
        std::fs::create_dir_all(&d)?;
        let tmp = d.join("settings.tmp");
        std::fs::write(&tmp, serde_json::to_string_pretty(&s)?)?;
        std::fs::rename(tmp, d.join("settings.json"))
    }
}

fn blob(b: &[u8]) -> CRYPT_INTEGER_BLOB { CRYPT_INTEGER_BLOB { cbData: b.len() as u32, pbData: b.as_ptr() as *mut u8 } }

fn take(out: CRYPT_INTEGER_BLOB) -> Vec<u8> {
    unsafe {
        let v = std::slice::from_raw_parts(out.pbData, out.cbData as usize).to_vec();
        let _ = LocalFree(Some(HLOCAL(out.pbData as *mut _)));
        v
    }
}

pub fn protect(s: &str) -> Option<String> {
    let mut out = CRYPT_INTEGER_BLOB::default();
    unsafe { CryptProtectData(&blob(s.as_bytes()), w!("PlatformCamera"), None, None, None, CRYPTPROTECT_UI_FORBIDDEN, &mut out).ok()? };
    Some(take(out).iter().map(|b| format!("{b:02x}")).collect())
}

pub fn unprotect(h: &str) -> Option<String> {
    if h.is_empty() || h.len() % 2 != 0 || !h.is_ascii() { return None; }
    let b: Option<Vec<u8>> = (0..h.len()).step_by(2).map(|i| u8::from_str_radix(&h[i..i + 2], 16).ok()).collect();
    let mut out = CRYPT_INTEGER_BLOB::default();
    unsafe { CryptUnprotectData(&blob(&b?), None, None, None, None, CRYPTPROTECT_UI_FORBIDDEN, &mut out).ok()? };
    String::from_utf8(take(out)).ok()
}

/// An address as written by a person or in server.txt, tidied. HTTPS, or plain HTTP to this PC only.
pub fn server_address(s: &str) -> Option<String> {
    let s = s.trim().trim_end_matches('/');
    let s = s.strip_suffix("/cam").unwrap_or(s);
    let s = if s.contains(":/") || s.ends_with(':') || s.is_empty() { s.to_string() } else { format!("https://{s}") };
    let host = |p: &str| s.strip_prefix(p).filter(|h| !h.is_empty() && h.chars().all(|c| c.is_ascii_alphanumeric() || ".-:".contains(c)) && h.contains(['.', ':']) && h.starts_with(|c: char| c.is_ascii_alphanumeric()));
    let here = host("http://").is_some_and(|h| h.split(':').next().is_some_and(|h| h == "127.0.0.1" || h == "localhost"));
    (host("https://").is_some() || here).then_some(s)
}

/// The first useful line of server.txt next to the program.
pub fn server_file() -> Option<String> {
    let t = std::fs::read_to_string(std::env::current_exe().ok()?.with_file_name("server.txt")).ok()?;
    t.trim_start_matches('\u{feff}').lines().map(str::trim).find(|l| !l.is_empty() && !l.starts_with('#')).and_then(server_address)
}

/// For a short test in the real game: `# test reel 25` in server.txt next to the program (or PLATCAM_TEST_REEL=25) makes the first two reels about so many seconds long. Nobody else has that line.
pub fn trial() -> Option<f64> {
    let line = || { let t = std::fs::read_to_string(std::env::current_exe().ok()?.with_file_name("server.txt")).ok()?; t.lines().find_map(|l| l.trim().strip_prefix("# test reel ").map(str::to_string)) };
    std::env::var("PLATCAM_TEST_REEL").ok().or_else(line)?.trim().parse().ok().filter(|x| (10.0..=600.0).contains(x))
}

/// The address given when this program was built (build.ps1 -Server). For a program that was moved away from its server.txt. None in a build of your own.
pub fn built_in() -> Option<String> { option_env!("PLATFORM_CAMERA_SERVER").and_then(server_address) }

/// `N-KEY`: a camera's number and its key, 24 characters of A-Z2-9 (made by the owner) or 64 of 0-9a-f (made by this program).
#[derive(Clone, PartialEq, Eq)]
pub struct Ticket { pub n: u8, pub key: String }

impl Ticket {
    pub fn parse(s: &str) -> Option<Ticket> {
        let (n, key) = s.trim().split_once('-')?;
        let n: u8 = n.parse().ok()?;
        let owner = key.len() == 24 && key.bytes().all(|c| c.is_ascii_uppercase() || (b'2'..=b'9').contains(&c));
        let own = key.len() == 64 && key.bytes().all(|c| c.is_ascii_digit() || (b'a'..=b'f').contains(&c));
        ((1..=20).contains(&n) && (owner || own)).then(|| Ticket { n, key: key.into() })
    }
    pub fn full(&self) -> String { format!("{}-{}", self.n, self.key) }
}

/// Trims a name to what the server takes, without control characters.
pub fn name(s: &str, max: usize) -> String {
    s.chars().filter(|c| !c.is_control()).collect::<String>().trim().chars().take(max).collect::<String>().trim().to_string()
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn tickets() {
        let (k, own) = ("ABCDEFGHJKLMNPQRSTUVWX23", "0123456789abcdef".repeat(4));
        assert!(Ticket::parse(&format!("3-{k}")).unwrap().full() == format!("3-{k}"));
        assert!(Ticket::parse(&format!("20-{own}")).unwrap().n == 20);
        for bad in ["".into(), "3".into(), "3-ABC".into(), format!("0-{k}"), format!("21-{own}"), format!("x-{k}"), format!("3-{}", own.to_uppercase())] { assert!(Ticket::parse(&bad).is_none(), "{bad}"); }
    }
    #[test]
    fn servers() {
        for (a, b) in [("radio.example.org", "https://radio.example.org"), (" https://radio.example.org/cam/ ", "https://radio.example.org"), ("http://127.0.0.1:1/", "http://127.0.0.1:1")] { assert_eq!(server_address(a).as_deref(), Some(b)); }
        for bad in ["", "http://radio.example.org", "https://", "https://a@b.org", "hello", "https://x.org/y z", "file://x.y"] { assert!(server_address(bad).is_none(), "{bad}"); }
    }
    #[test]
    fn keys_are_encrypted_on_disk() {
        let d = std::env::temp_dir().join(format!("platcam-test-{}", std::process::id()));
        let a = Args { appdata: Some(d.clone()), ..Default::default() };
        let me = Identity { key: "ab12".repeat(16), code: "NEON-OWL-42".into(), n: 3, ..Default::default() };
        let s = Settings { instance: "Rooftop 03".into(), typed: true, me, ai: crate::ai::AiSettings { key: "sk-very-private".into(), ..Default::default() }, ..Default::default() };
        s.save(&a).unwrap();
        let raw = std::fs::read_to_string(d.join("settings.json")).unwrap();
        assert!(!raw.contains("ab12ab12") && !raw.contains("very-private") && raw.contains("Rooftop 03"));
        assert!(Settings::load(&a).me.ticket() == s.me.ticket() && Settings::load(&a).ai.key == s.ai.key);
        assert!(!Settings::default().sound, "sound is off until somebody wants it");
        assert!(Settings::default().pose_glide == 0.0, "nobody loses their thumbsticks without wanting it");
        let _ = std::fs::remove_file(d.join("settings.json"));
        let _ = std::fs::remove_dir(d);
    }
    #[test]
    fn fakes_cannot_talk_to_the_real_game() {
        let p = |v: &[&str]| Args::parse(v.iter().map(|s| s.to_string())).unwrap();
        assert!(!p(&["--vrchat-exe", "fake_vrchat.exe"]).osc_allowed());
        assert!(p(&["--vrchat-exe", "fake_vrchat.exe", "--osc-out", "19000"]).osc_allowed());
        assert!(!p(&["--test-autostart"]).test.autostart, "test switches need a local server");
        assert!(p(&["--test-autostart", "--server", "http://127.0.0.1:1/"]).test.autostart);
    }
}
