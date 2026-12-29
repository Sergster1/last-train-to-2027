#![windows_subsystem = "windows"]
use eframe::egui;
use platform_camera::{config::{Args, Settings}, logln, logx, shared::Shared, ui};
use windows::Win32::Foundation::{ERROR_ALREADY_EXISTS, GetLastError};
use windows::Win32::System::Threading::CreateMutexW;
use windows::Win32::UI::WindowsAndMessaging::{MB_ICONINFORMATION, MessageBoxW};
use windows::core::{HSTRING, w};

fn say(text: &str) { unsafe { MessageBoxW(None, &HSTRING::from(text), w!("Platform Camera"), MB_ICONINFORMATION); } }

fn main() {
    // Started by the person's AI app: no window, no message, nothing of the rest. `mcp` without dashes, because some shells swallow `--`.
    let mut it = std::env::args().skip(1);
    if it.next().is_some_and(|a| a == "mcp" || a == "--mcp") {
        let other = if it.next().as_deref() == Some("--pipe") { it.next() } else { None };
        return platform_camera::mcp::main(platform_camera::pipe::name(other.as_deref()));
    }
    let args = match Args::parse(std::env::args().skip(1)) { Ok(a) => a, Err(e) => return say(&e) };
    // Tests have a name of their own, see tray.rs.
    let one = HSTRING::from(format!("PlatformCamera-running{}", args.pipe.as_deref().unwrap_or("")));
    let _one = unsafe { CreateMutexW(None, false, &one) };
    if unsafe { GetLastError() } == ERROR_ALREADY_EXISTS && (!args.local_server() || args.pipe.is_some()) {
        if !platform_camera::tray::call_first(args.pipe.as_deref()) { say("Platform Camera is already open."); }
        return;
    }
    logx::open(args.dir().join("log.txt"));
    logx::catch_panics();
    logln!("Platform Camera {} starts", platform_camera::VERSION);
    let settings = Settings::load(&args);
    logx::add_secret(&settings.me.key);
    let quiet = args.local_server(); // tests do not take the focus from anybody
    let hide = quiet && args.test.hide;
    let shared = Shared::new(args, settings);
    let icon = eframe::icon_data::from_png_bytes(include_bytes!("../assets/icon.png")).unwrap_or_default();
    let mut viewport = egui::ViewportBuilder::default().with_title("Platform Camera").with_inner_size(ui::BOARD).with_min_inner_size([530.0, 320.0]).with_icon(icon).with_active(!quiet);
    if hide { viewport = viewport.with_position([-20000.0, -20000.0]).with_taskbar(false); }
    let options = eframe::NativeOptions { viewport, ..Default::default() };
    if let Err(e) = eframe::run_native("Platform Camera", options, Box::new(move |cc| Ok(Box::new(ui::App::new(cc, shared))))) {
        logln!("window: {e}");
        say("The window could not be opened. Please update your graphics driver and try again.");
    }
}
