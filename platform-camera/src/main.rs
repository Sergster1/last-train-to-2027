#![windows_subsystem = "windows"]
use eframe::egui;
use platform_camera::{config::{Args, Settings}, logln, logx, shared::Shared, ui};
use windows::Win32::Foundation::{ERROR_ALREADY_EXISTS, GetLastError};
use windows::Win32::System::Threading::CreateMutexW;
use windows::Win32::UI::WindowsAndMessaging::{MB_ICONINFORMATION, MessageBoxW};
use windows::core::{HSTRING, w};

fn say(text: &str) { unsafe { MessageBoxW(None, &HSTRING::from(text), w!("Platform Camera"), MB_ICONINFORMATION); } }

fn main() {
    let args = match Args::parse(std::env::args().skip(1)) { Ok(a) => a, Err(e) => return say(&e) };
    let _one = unsafe { CreateMutexW(None, false, w!("PlatformCamera-running")) };
    if unsafe { GetLastError() } == ERROR_ALREADY_EXISTS && !args.local_server() { return say("Platform Camera is already open."); }
    logx::open(args.dir().join("log.txt"));
    logx::catch_panics();
    logln!("Platform Camera {} starts", platform_camera::VERSION);
    let settings = Settings::load(&args);
    logx::add_secret(&settings.me.key);
    let quiet = args.local_server(); // tests do not take the focus from anybody
    let shared = Shared::new(args, settings);
    let icon = eframe::icon_data::from_png_bytes(include_bytes!("../assets/icon.png")).unwrap_or_default();
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default().with_title("Platform Camera").with_inner_size(ui::BOARD).with_min_inner_size([530.0, 320.0]).with_icon(icon).with_active(!quiet),
        ..Default::default()
    };
    if let Err(e) = eframe::run_native("Platform Camera", options, Box::new(move |cc| Ok(Box::new(ui::App::new(cc, shared))))) {
        logln!("window: {e}");
        say("The window could not be opened. Please update your graphics driver and try again.");
    }
}
