//! Receiving a Spout sender (VRChat's Stream camera is one) straight from its shared memory and shared texture. We only read.
use crate::gpu::{self, Gpu};
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Direct3D11::*;
use windows::Win32::Graphics::Dxgi::IDXGIKeyedMutex;
use windows::Win32::System::Memory::*;
use windows::Win32::System::Threading::{OpenMutexW, ReleaseMutex, SYNCHRONIZATION_ACCESS_RIGHTS, WaitForSingleObject};
use windows::core::{HSTRING, Interface};

pub const NAMES: &str = "SpoutSenderNames";
pub const NAME_LEN: usize = 256;
pub const INFO_LEN: usize = 280;

#[derive(Clone, Debug, PartialEq, Default)]
pub struct Info { pub handle: u32, pub w: u32, pub h: u32, pub format: u32 }

fn read_map(name: &str, least: usize) -> Option<Vec<u8>> {
    unsafe {
        let m = OpenFileMappingW(FILE_MAP_READ.0, false, &HSTRING::from(name)).ok()?;
        let v = MapViewOfFile(m, FILE_MAP_READ, 0, 0, 0);
        let mut out = None;
        if !v.Value.is_null() {
            let mut i = MEMORY_BASIC_INFORMATION::default();
            VirtualQuery(Some(v.Value), &mut i, size_of::<MEMORY_BASIC_INFORMATION>());
            if i.RegionSize >= least { out = Some(std::slice::from_raw_parts(v.Value as *const u8, i.RegionSize.min(256 * 1024)).to_vec()); }
            let _ = UnmapViewOfFile(v);
        }
        let _ = CloseHandle(m);
        out
    }
}

/// Splits the name table: fixed slots of 256 bytes, zero-terminated.
pub fn parse_names(b: &[u8]) -> Vec<String> {
    b.chunks_exact(NAME_LEN).map(|s| String::from_utf8_lossy(&s[..s.iter().position(|&c| c == 0).unwrap_or(NAME_LEN)]).into_owned()).filter(|s| !s.is_empty()).collect()
}

pub fn parse_info(b: &[u8]) -> Option<Info> {
    let u = |i: usize| b.get(i..i + 4).map(|x| u32::from_le_bytes([x[0], x[1], x[2], x[3]]));
    let i = Info { handle: u(0)?, w: u(4)?, h: u(8)?, format: u(12)? };
    (i.handle != 0 && (1..=16384).contains(&i.w) && (1..=16384).contains(&i.h)).then_some(i)
}

pub fn info(name: &str) -> Option<Info> { parse_info(&read_map(name, INFO_LEN)?) }

/// Senders that are really there (a crashed program can leave its name in the table).
pub fn list() -> Vec<String> {
    let mut v: Vec<String> = read_map(NAMES, NAME_LEN).map(|b| parse_names(&b)).unwrap_or_default().into_iter().filter(|n| info(n).is_some()).collect();
    v.dedup();
    v
}

/// VRChat names its sender like `VRCSender1`. Anything else is left for the person to choose, never taken by itself.
pub fn choose(all: &[String], fixed: Option<&str>, picked: Option<&str>) -> Option<String> {
    if let Some(f) = fixed { return all.iter().find(|n| *n == f).cloned(); }
    if let Some(p) = picked { if let Some(n) = all.iter().find(|n| *n == p) { return Some(n.clone()); } }
    // The camera itself is number 1. The dolly's extra cameras are 2 to 4, and VRChat's mirror can share a picture too.
    all.iter().find(|n| n.eq_ignore_ascii_case("VRCSender1")).or(all.iter().find(|n| n.to_ascii_lowercase().starts_with("vrcsender"))).cloned()
}

enum Lock { Keyed(IDXGIKeyedMutex), Named(HANDLE), None }

pub struct Receiver { pub name: String, info: Info, tex: ID3D11Texture2D, lock: Lock }

impl Drop for Receiver {
    fn drop(&mut self) { if let Lock::Named(h) = self.lock { unsafe { let _ = CloseHandle(h); } } }
}

impl Receiver {
    /// The texture opens only on the graphics card that made it, so try them all.
    pub fn open(name: &str, gpu: &mut Option<Gpu>) -> Result<Receiver, String> {
        let info = info(name).ok_or("the stream camera is not there")?;
        if gpu::format_plan(info.format).is_none() && info.format != 0 { return Err(format!("picture format {} is not supported", info.format)); }
        if let Some(g) = gpu { if let Some(r) = Self::open_on(name, &info, g) { return Ok(r); } }
        for a in gpu::adapters() {
            let Ok(g) = Gpu::new(Some(&a)) else { continue };
            if let Some(r) = Self::open_on(name, &info, &g) { *gpu = Some(g); return Ok(r); }
        }
        Err("the picture could not be opened on any graphics card".into())
    }

    fn open_on(name: &str, info: &Info, g: &Gpu) -> Option<Receiver> {
        unsafe {
            let mut t: Option<ID3D11Texture2D> = None;
            g.dev.OpenSharedResource(HANDLE(info.handle as usize as *mut _), &mut t).ok()?;
            let tex = t?;
            let mut d = D3D11_TEXTURE2D_DESC::default();
            tex.GetDesc(&mut d);
            if d.SampleDesc.Count != 1 { return None; }
            let lock = if d.MiscFlags & D3D11_RESOURCE_MISC_SHARED_KEYEDMUTEX.0 as u32 != 0 {
                Lock::Keyed(tex.cast().ok()?)
            } else {
                OpenMutexW(SYNCHRONIZATION_ACCESS_RIGHTS(0x0010_0001), false, &HSTRING::from(format!("{name}_SpoutAccessMutex"))).map(Lock::Named).unwrap_or(Lock::None)
            };
            Some(Receiver { name: name.into(), info: info.clone(), tex, lock })
        }
    }

    /// False when the sender is gone or has made a new texture: open it again.
    pub fn current(&self) -> bool { info(&self.name).is_some_and(|i| i == self.info) }

    pub fn size(&self) -> (u32, u32) { (self.info.w, self.info.h) }

    /// Ok(false): the sender was busy, use the last picture.
    pub fn grab(&self, g: &mut Gpu) -> Result<bool, String> {
        unsafe {
            match &self.lock {
                Lock::Keyed(m) => {
                    // Raw call: "timed out" (0x102) counts as success in the wrapper.
                    let r = (Interface::vtable(m).AcquireSync)(Interface::as_raw(m), 0, 67);
                    if r.0 == 0x102 { return Ok(false); }
                    if r.0 != 0 && r.0 != 0x80 { return Err(format!("lock failed {:#x}", r.0)); }
                    let done = g.grab(&self.tex);
                    let _ = m.ReleaseSync(0);
                    done?;
                }
                Lock::Named(h) => {
                    let r = WaitForSingleObject(*h, 67);
                    if r == WAIT_TIMEOUT { return Ok(false); }
                    let done = g.grab(&self.tex);
                    g.ctx.Flush();
                    if r == WAIT_OBJECT_0 || r == WAIT_ABANDONED { let _ = ReleaseMutex(*h); }
                    done?;
                }
                Lock::None => g.grab(&self.tex)?,
            }
        }
        Ok(true)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn tables() {
        let mut b = vec![0u8; 256 * 64];
        b[0..10].copy_from_slice(b"VRCSender1");
        b[512..515].copy_from_slice(b"OBS");
        let n = parse_names(&b);
        assert_eq!(n, ["VRCSender1", "OBS"]);
        assert_eq!(choose(&n, None, None).as_deref(), Some("VRCSender1"));
        assert_eq!(choose(&["VRCSender3", "VRCSender1"].map(String::from), None, None).as_deref(), Some("VRCSender1"));
        assert_eq!(choose(&n[1..], None, None), None, "never take a stranger's picture by itself");
        assert_eq!(choose(&n, None, Some("OBS")).as_deref(), Some("OBS"));
        assert_eq!(choose(&n, Some("fake"), Some("OBS")), None);
        let mut i = vec![0u8; 280];
        assert!(parse_info(&i).is_none());
        for (k, v) in [(0, 0x4000_0002u32), (4, 1920), (8, 1080), (12, 87)] { i[k..k + 4].copy_from_slice(&v.to_le_bytes()); }
        assert_eq!(parse_info(&i), Some(Info { handle: 0x4000_0002, w: 1920, h: 1080, format: 87 }));
        assert!(parse_info(&i[..10]).is_none());
    }
}
