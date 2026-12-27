//! A named pipe on this PC, for the person's Windows account only: other accounts and other computers are refused by Windows itself.
//! Both ends never block, so one thread can serve everybody and nobody can make it hang. One JSON text per line.
use windows::Win32::Foundation::*;
use windows::Win32::Security::Authorization::*;
use windows::Win32::Security::*;
use windows::Win32::Storage::FileSystem::*;
use windows::Win32::System::Pipes::*;
use windows::Win32::System::Threading::{GetCurrentProcess, OpenProcessToken};
use windows::core::{BOOL, HSTRING, PWSTR};

/// At most so many AI apps connected at once.
pub const PLACES: u32 = 8;
const CHUNK: usize = 16 * 1024;

fn sid_text(sid: PSID) -> Option<String> {
    unsafe {
        let mut p = PWSTR::null();
        ConvertSidToStringSidW(sid, &mut p).ok()?;
        let s = p.to_string().ok();
        let _ = LocalFree(Some(HLOCAL(p.0 as *mut _)));
        s
    }
}

/// The Windows account this program runs as.
pub fn me() -> Option<String> {
    unsafe {
        let mut t = HANDLE::default();
        OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut t).ok()?;
        let mut b = [0u64; 32]; // aligned for TOKEN_USER
        let mut n = 0;
        let r = GetTokenInformation(t, TokenUser, Some(b.as_mut_ptr() as *mut _), 256, &mut n);
        let _ = CloseHandle(t);
        r.ok()?;
        sid_text((*(b.as_ptr() as *const TOKEN_USER)).User.Sid)
    }
}

/// The usual name holds the account, so two people on one PC do not meet. Another name is for tests.
pub fn name(other: Option<&str>) -> String {
    match other {
        Some(o) => format!(r"\\.\pipe\PlatformCamera-{}", o.chars().filter(|c| c.is_ascii_alphanumeric() || *c == '-').take(80).collect::<String>()),
        None => format!(r"\\.\pipe\PlatformCamera-app-{}", me().unwrap_or_default()),
    }
}

/// One end. Lines come in through `lines`, answers go out bit by bit through `push`.
pub struct End { h: HANDLE, buf: Vec<u8>, out: Vec<u8> }
unsafe impl Send for End {}
impl Drop for End { fn drop(&mut self) { unsafe { let _ = CloseHandle(self.h); } } }

/// The other end is gone, or sends nonsense.
#[derive(Debug, PartialEq)]
pub struct Gone;

impl End {
    fn new(h: HANDLE) -> End { End { h, buf: vec![], out: vec![] } }

    /// Whole lines that have arrived, none longer than `max`.
    pub fn lines(&mut self, max: usize) -> Result<Vec<String>, Gone> {
        let mut b = [0u8; CHUNK];
        for _ in 0..64 {
            let mut n = 0u32;
            if unsafe { ReadFile(self.h, Some(&mut b), Some(&mut n), None) }.is_err() {
                if unsafe { GetLastError() } == ERROR_NO_DATA { break; }
                return Err(Gone);
            }
            if n == 0 { break; }
            self.buf.extend_from_slice(&b[..n as usize]);
            if self.buf.len() > max + CHUNK { break; }
        }
        let mut v = vec![];
        while let Some(i) = self.buf.iter().position(|c| *c == b'\n') {
            let l: Vec<u8> = self.buf.drain(..=i).collect();
            v.push(String::from_utf8(l).map_err(|_| Gone)?);
        }
        if self.buf.len() > max || v.iter().any(|l| l.len() > max) { return Err(Gone); }
        Ok(v)
    }

    pub fn say(&mut self, v: &serde_json::Value) { self.out.extend_from_slice(v.to_string().as_bytes()); self.out.push(b'\n'); }

    /// Passes on what fits. True: all of it is out.
    pub fn push(&mut self) -> Result<bool, Gone> {
        while !self.out.is_empty() {
            let mut n = 0u32;
            unsafe { WriteFile(self.h, Some(&self.out[..self.out.len().min(CHUNK)]), Some(&mut n), None) }.map_err(|_| Gone)?;
            if n == 0 { return Ok(false); }
            self.out.drain(..n as usize);
        }
        Ok(true)
    }

    /// Server: has somebody come in?
    pub fn arrived(&self) -> bool {
        if unsafe { ConnectNamedPipe(self.h, None) }.is_ok() { return false; }
        match unsafe { GetLastError() } {
            ERROR_PIPE_CONNECTED => true,
            ERROR_NO_DATA => { unsafe { let _ = DisconnectNamedPipe(self.h); } false } // came and left
            _ => false,
        }
    }

    /// Server: sends the other end away and frees the place.
    pub fn free(&mut self) {
        self.buf.clear();
        self.out.clear();
        unsafe { let _ = DisconnectNamedPipe(self.h); }
    }

    /// Who may use this pipe, in Windows' own short form (for the test).
    pub fn rights(&self) -> String {
        unsafe {
            let mut sd = PSECURITY_DESCRIPTOR::default();
            if GetSecurityInfo(self.h, SE_KERNEL_OBJECT, OWNER_SECURITY_INFORMATION | DACL_SECURITY_INFORMATION, None, None, None, None, Some(&mut sd)).is_err() { return String::new(); }
            let mut p = PWSTR::null();
            let ok = ConvertSecurityDescriptorToStringSecurityDescriptorW(sd, SDDL_REVISION_1, OWNER_SECURITY_INFORMATION | DACL_SECURITY_INFORMATION, &mut p, None).is_ok();
            let s = if ok { p.to_string().unwrap_or_default() } else { String::new() };
            let _ = LocalFree(Some(HLOCAL(p.0 as *mut _)));
            let _ = LocalFree(Some(HLOCAL(sd.0)));
            s
        }
    }
}

/// All places of the server at once, so the name stays ours as long as the program runs. Fails if somebody else has the name already.
pub fn serve(name: &str) -> Result<Vec<End>, String> {
    let me = me().ok_or("Windows does not say which account this is")?;
    // Full access for this account, none for anybody who comes over the network, nothing for others.
    let sddl = HSTRING::from(format!("O:{me}D:P(D;;GA;;;NU)(A;;GA;;;{me})"));
    unsafe {
        let mut sd = PSECURITY_DESCRIPTOR::default();
        ConvertStringSecurityDescriptorToSecurityDescriptorW(&sddl, SDDL_REVISION_1, &mut sd, None).map_err(|e| e.message())?;
        let sa = SECURITY_ATTRIBUTES { nLength: size_of::<SECURITY_ATTRIBUTES>() as u32, lpSecurityDescriptor: sd.0, bInheritHandle: BOOL(0) };
        let mut v = vec![];
        let mut e = None;
        for i in 0..PLACES {
            let first = if i == 0 { FILE_FLAG_FIRST_PIPE_INSTANCE } else { FILE_FLAGS_AND_ATTRIBUTES(0) };
            let h = CreateNamedPipeW(&HSTRING::from(name), PIPE_ACCESS_DUPLEX | first, PIPE_TYPE_BYTE | PIPE_READMODE_BYTE | PIPE_NOWAIT | PIPE_REJECT_REMOTE_CLIENTS, PLACES, 256 * 1024, 16 * 1024, 0, Some(&sa));
            if h.is_invalid() { e = Some(windows::core::Error::from_thread().message()); break; }
            v.push(End::new(h));
        }
        let _ = LocalFree(Some(HLOCAL(sd.0)));
        match e { None => Ok(v), Some(e) => Err(e) }
    }
}

/// Why there is no connection.
#[derive(Debug, PartialEq, Clone, Copy)]
pub enum No { NotThere, Full, Stranger }

/// The AI app's end. Only to a pipe that belongs to the same account, and without lending it our rights.
pub fn connect(name: &str) -> Result<End, No> {
    unsafe {
        let h = CreateFileW(&HSTRING::from(name), (GENERIC_READ | GENERIC_WRITE).0, FILE_SHARE_NONE, None, OPEN_EXISTING, SECURITY_SQOS_PRESENT | SECURITY_IDENTIFICATION, None)
            .map_err(|_| if GetLastError() == ERROR_PIPE_BUSY { No::Full } else { No::NotThere })?;
        let e = End::new(h);
        let (mut owner, mut sd) = (PSID::default(), PSECURITY_DESCRIPTOR::default());
        let r = GetSecurityInfo(h, SE_KERNEL_OBJECT, OWNER_SECURITY_INFORMATION, Some(&mut owner), None, None, None, Some(&mut sd));
        let theirs = if r.is_ok() { sid_text(owner) } else { None };
        let _ = LocalFree(Some(HLOCAL(sd.0)));
        if theirs.is_none() || theirs != me() { return Err(No::Stranger); }
        SetNamedPipeHandleState(h, Some(&(PIPE_READMODE_BYTE | PIPE_NOWAIT)), None, None).map_err(|_| No::NotThere)?;
        Ok(e)
    }
}

