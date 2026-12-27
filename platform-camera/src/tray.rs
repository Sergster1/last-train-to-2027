//! The little lamp next to the clock: hollow when nothing is sent, mint while sending, cream when next, full melon on air.
//! Left click shows the window; right click offers STOP.
use crate::clock::now;
use crate::shared::{Shared, Tally};
use crate::ui::tally;
use eframe::egui;
use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering};
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, WPARAM};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Shell::{NIF_ICON, NIF_MESSAGE, NIF_TIP, NIM_ADD, NIM_DELETE, NIM_MODIFY, NOTIFYICONDATAW, Shell_NotifyIconW};
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::w;

const CLICK: u32 = WM_APP + 1;
static CLICKED: AtomicU32 = AtomicU32::new(0);

/// 32 x 32, drawn here: a disc or a ring on nothing.
fn icon(lamp: Tally, wants: bool) -> Option<HICON> {
    let (rgb, hole) = match lamp { Tally::Live => ([0xFF, 0x50, 0x40], 0.0), Tally::Next => ([0xFF, 0xF1, 0xD7], 5.0), Tally::Ready => ([0x76, 0xE2, 0xD1], 6.5), Tally::Off if wants => ([0x76, 0xE2, 0xD1], 10.0), Tally::Off => ([0x9A, 0x9E, 0xB8], 10.0) };
    let mut px = Vec::with_capacity(32 * 32 * 4);
    for y in 0..32 { for x in 0..32 {
        let d = (x as f32 - 15.5).hypot(y as f32 - 15.5);
        let edge = |r: f32| (r - d + 0.5).clamp(0.0, 1.0);
        let a = edge(14.5) * (1.0 - if hole > 0.0 { edge(hole) } else { 0.0 });
        px.extend([rgb[2], rgb[1], rgb[0]].map(|c: u8| (c as f32 * a) as u8));
        px.push((a * 255.0) as u8);
    } }
    unsafe { CreateIcon(None, 32, 32, 1, 32, [0u8; 128].as_ptr(), px.as_ptr()).ok() }
}

unsafe extern "system" fn on(h: HWND, m: u32, a: WPARAM, b: LPARAM) -> LRESULT {
    if m == CLICK { CLICKED.store(b.0 as u32 & 0xFFFF, Ordering::Relaxed); return LRESULT(0); }
    unsafe { DefWindowProcW(h, m, a, b) }
}

fn show(ctx: &egui::Context) {
    for c in [egui::ViewportCommand::Visible(true), egui::ViewportCommand::Minimized(false), egui::ViewportCommand::Focus] { ctx.send_viewport_cmd(c); }
    ctx.request_repaint();
}

pub fn run(s: Arc<Shared>) { unsafe {
    let me = GetModuleHandleW(None).unwrap_or_default();
    let class = WNDCLASSW { lpfnWndProc: Some(on), hInstance: me.into(), lpszClassName: w!("PlatformCameraTray"), ..Default::default() };
    RegisterClassW(&class);
    let Ok(h) = CreateWindowExW(Default::default(), class.lpszClassName, w!("Platform Camera tray"), Default::default(), 0, 0, 0, 0, None, None, Some(me.into()), None) else { return };
    let back = RegisterWindowMessageW(w!("TaskbarCreated")); // the taskbar was started anew
    let mut d = NOTIFYICONDATAW { cbSize: size_of::<NOTIFYICONDATAW>() as u32, hWnd: h, uID: 1, uFlags: NIF_ICON | NIF_MESSAGE | NIF_TIP, uCallbackMessage: CLICK, ..Default::default() };
    let mut shown = None;
    let mut added = false;
    while !s.stopping() {
        let mut m = MSG::default();
        while PeekMessageW(&mut m, Some(h), 0, 0, PM_REMOVE).as_bool() { if m.message == back { added = false; shown = None; } DispatchMessageW(&m); }
        let wants = s.wants();
        let lamp = tally(&s.st(), wants, now()).0;
        if shown != Some((lamp, wants)) || !added {
            shown = Some((lamp, wants));
            let tip = match lamp { Tally::Live => "ON AIR: everybody watching sees your instance", Tally::Next => "You are NEXT", Tally::Ready => "Sending to the director, not on air", Tally::Off if wants => "Trying to send", Tally::Off => "Nothing is sent" };
            let old = d.hIcon;
            d.hIcon = icon(lamp, wants).unwrap_or_default();
            d.szTip = [0; 128];
            for (a, b) in d.szTip.iter_mut().zip(format!("Platform Camera\n{tip}").encode_utf16().take(127)) { *a = b; }
            added = Shell_NotifyIconW(if added { NIM_MODIFY } else { NIM_ADD }, &d).as_bool();
            if !old.is_invalid() { let _ = DestroyIcon(old); }
        }
        match CLICKED.swap(0, Ordering::Relaxed) {
            WM_LBUTTONUP => if let Some(c) = s.ctx.get() { show(c); },
            WM_RBUTTONUP => if let Ok(menu) = CreatePopupMenu() {
                let _ = AppendMenuW(menu, if wants { MF_STRING } else { MF_STRING | MF_GRAYED }, 1, w!("STOP sending"));
                let _ = AppendMenuW(menu, MF_STRING, 2, w!("Show the window"));
                let _ = AppendMenuW(menu, MF_STRING, 3, w!("Stop and close the program"));
                let mut p = POINT::default();
                let _ = GetCursorPos(&mut p);
                let _ = SetForegroundWindow(h); // otherwise the menu does not go away
                let k = TrackPopupMenu(menu, TPM_RETURNCMD | TPM_NONOTIFY | TPM_RIGHTBUTTON, p.x, p.y, None, h, None);
                let _ = DestroyMenu(menu);
                match k.0 { 1 => s.halt(""), 2 => if let Some(c) = s.ctx.get() { show(c); }, 3 => { s.halt(""); if let Some(c) = s.ctx.get() { c.send_viewport_cmd(egui::ViewportCommand::Close); c.request_repaint(); } } _ => {} }
            },
            _ => {}
        }
        std::thread::sleep(std::time::Duration::from_millis(60));
    }
    let _ = Shell_NotifyIconW(NIM_DELETE, &d);
    if !d.hIcon.is_invalid() { let _ = DestroyIcon(d.hIcon); }
    let _ = DestroyWindow(h);
} }
