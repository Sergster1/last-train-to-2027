//! Questions to Windows: which process, which ports it holds, which window it owns. Read only.
use windows::Win32::Foundation::{CloseHandle, FILETIME, HWND, LPARAM, STILL_ACTIVE};
use windows::core::BOOL;
use windows::Win32::NetworkManagement::IpHelper::*;
use windows::Win32::Networking::WinSock::AF_INET;
use windows::Win32::System::Diagnostics::ToolHelp::*;
use windows::Win32::System::Threading::{GetExitCodeProcess, GetProcessTimes, OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION};
use windows::Win32::UI::WindowsAndMessaging::*;

pub fn find(exe: &str) -> Option<u32> { all(exe).first().copied() }

pub fn all(exe: &str) -> Vec<u32> {
    unsafe {
        let Ok(snap) = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) else { return vec![] };
        let mut e = PROCESSENTRY32W { dwSize: size_of::<PROCESSENTRY32W>() as u32, ..Default::default() };
        let mut ok = Process32FirstW(snap, &mut e).is_ok();
        let mut found = vec![];
        while ok {
            let n = e.szExeFile.iter().position(|&c| c == 0).unwrap_or(0);
            if String::from_utf16_lossy(&e.szExeFile[..n]).eq_ignore_ascii_case(exe) { found.push(e.th32ProcessID); }
            ok = Process32NextW(snap, &mut e).is_ok();
        }
        let _ = CloseHandle(snap);
        found
    }
}

pub fn alive(pid: u32) -> bool {
    unsafe {
        let Ok(h) = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) else { return false };
        let mut code = 0;
        let r = GetExitCodeProcess(h, &mut code).is_ok() && code == STILL_ACTIVE.0 as u32;
        let _ = CloseHandle(h);
        r
    }
}

/// When this process started, in Windows' 100 ns, or 0.
pub fn started(pid: u32) -> u64 {
    unsafe {
        let Ok(h) = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) else { return 0 };
        let (mut t, mut x) = (FILETIME::default(), [FILETIME::default(); 3]);
        let [a, b, c] = &mut x;
        let _ = GetProcessTimes(h, &mut t, a, b, c);
        let _ = CloseHandle(h);
        (t.dwHighDateTime as u64) << 32 | t.dwLowDateTime as u64
    }
}

fn port(p: u32) -> u16 { u16::from_be(p as u16) }

/// Processes that hold this UDP port (IPv4).
pub fn udp_owners(want: u16) -> Vec<u32> {
    table(|buf, size| unsafe { GetExtendedUdpTable(buf, size, false, AF_INET.0 as u32, UDP_TABLE_OWNER_PID, 0) }, |b| unsafe {
        let t = b.as_ptr() as *const MIB_UDPTABLE_OWNER_PID;
        rows(&raw const (*t).table as *const MIB_UDPROW_OWNER_PID, (*t).dwNumEntries, b).iter().filter(|r| port(r.dwLocalPort) == want).map(|r| r.dwOwningPid).collect()
    })
}

/// TCP ports on which this process listens (IPv4), for its OSCQuery page.
pub fn tcp_listeners(pid: u32) -> Vec<u16> {
    table(|buf, size| unsafe { GetExtendedTcpTable(buf, size, false, AF_INET.0 as u32, TCP_TABLE_OWNER_PID_LISTENER, 0) }, |b| unsafe {
        let t = b.as_ptr() as *const MIB_TCPTABLE_OWNER_PID;
        rows(&raw const (*t).table as *const MIB_TCPROW_OWNER_PID, (*t).dwNumEntries, b).iter().filter(|r| r.dwOwningPid == pid).map(|r| port(r.dwLocalPort)).collect()
    })
}

unsafe fn rows<T>(p: *const T, n: u32, b: &[u64]) -> &[T] {
    let room = (b.len() * 8).saturating_sub(8) / size_of::<T>();
    unsafe { std::slice::from_raw_parts(p, (n as usize).min(room)) }
}

fn table<R>(get: impl Fn(Option<*mut core::ffi::c_void>, *mut u32) -> u32, read: impl Fn(&[u64]) -> Vec<R>) -> Vec<R> {
    let mut size = 65536u32;
    for _ in 0..4 {
        let mut b = vec![0u64; size as usize / 8 + 2];
        match get(Some(b.as_mut_ptr() as *mut _), &mut size) {
            0 => return read(&b),
            122 => size += 4096,
            _ => return vec![],
        }
    }
    vec![]
}

/// The biggest visible window of a process.
pub fn main_window(pid: u32) -> Option<HWND> {
    struct S { pid: u32, best: i64, w: HWND }
    unsafe extern "system" fn each(w: HWND, l: LPARAM) -> BOOL {
        unsafe {
            let s = &mut *(l.0 as *mut S);
            let mut pid = 0;
            GetWindowThreadProcessId(w, Some(&mut pid));
            if pid == s.pid && IsWindowVisible(w).as_bool() {
                let mut r = Default::default();
                let _ = GetClientRect(w, &mut r);
                let a = r.right as i64 * r.bottom as i64;
                if a > s.best { s.best = a; s.w = w; }
            }
            true.into()
        }
    }
    let mut s = S { pid, best: 0, w: HWND::default() };
    unsafe { let _ = EnumWindows(Some(each), LPARAM(&raw mut s as isize)); }
    (s.best > 0).then_some(s.w)
}

/// Brings the minimized windows of a process back, without taking the keyboard from the game.
pub fn restore(pid: u32) {
    unsafe extern "system" fn each(w: HWND, l: LPARAM) -> BOOL {
        unsafe {
            let mut pid = 0;
            GetWindowThreadProcessId(w, Some(&mut pid));
            if pid as isize == l.0 && IsWindowVisible(w).as_bool() && IsIconic(w).as_bool() { let _ = ShowWindow(w, SW_SHOWNOACTIVATE); }
            true.into()
        }
    }
    unsafe { let _ = EnumWindows(Some(each), LPARAM(pid as isize)); }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn sees_itself() {
        let me = std::process::id();
        assert!(alive(me) && !alive(0xFFFF_FFF0));
        assert!(started(me) > 134_000_000_000_000_000 && started(0xFFFF_FFF0) == 0);
        assert!(find("no-such-program-here.exe").is_none());
        let u = std::net::UdpSocket::bind("127.0.0.1:0").unwrap();
        assert_eq!(udp_owners(u.local_addr().unwrap().port()), vec![me]);
        let t = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        assert!(tcp_listeners(me).contains(&t.local_addr().unwrap().port()));
    }
}
