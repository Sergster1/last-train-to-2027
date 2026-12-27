//! Turns any texture into the 1280x720 NV12 frame we send, on the graphics card, so the game keeps its processor time.
use crate::{H, W};
use windows::Win32::Foundation::HMODULE;
use windows::Win32::Graphics::Direct3D::Fxc::D3DCompile;
use windows::Win32::Graphics::Direct3D::*;
use windows::Win32::Graphics::Direct3D11::*;
use windows::Win32::Graphics::Dxgi::Common::*;
use windows::Win32::Graphics::Dxgi::*;
use windows::core::{Interface, PCSTR, Result, s};

pub const FRAME_BYTES: usize = W * H * 3 / 2;
const RING: usize = 4;

pub fn adapters() -> Vec<IDXGIAdapter1> {
    unsafe {
        let Ok(f) = CreateDXGIFactory1::<IDXGIFactory1>() else { return vec![] };
        (0..).map_while(|i| f.EnumAdapters1(i).ok()).collect()
    }
}

/// Which formats we can take: (format of our copy, format to read it with, is it linear light).
pub fn format_plan(f: u32) -> Option<(DXGI_FORMAT, DXGI_FORMAT, bool)> {
    let d = |a, b, l| Some((DXGI_FORMAT(a), DXGI_FORMAT(b), l));
    match f {
        87 | 90 | 91 => d(90, 87, false),
        88 | 92 | 93 => d(92, 88, false),
        27..=29 => d(27, 28, false),
        23 | 24 => d(23, 24, false),
        11 => d(11, 11, false),
        9 | 10 => d(9, 10, true),
        1 | 2 => d(1, 2, true),
        _ => None,
    }
}

/// Largest 1280x720 fit without stretching: x, y, w, h.
pub fn letterbox(sw: f32, sh: f32) -> (f32, f32, f32, f32) {
    let k = (W as f32 / sw).min(H as f32 / sh);
    let (w, h) = ((sw * k).round(), (sh * k).round());
    (((W as f32 - w) / 2.0).floor(), ((H as f32 - h) / 2.0).floor(), w, h)
}

pub struct Gpu {
    pub dev: ID3D11Device,
    pub ctx: ID3D11DeviceContext,
    vs: ID3D11VertexShader,
    ps: ID3D11PixelShader,
    smp: ID3D11SamplerState,
    cb: ID3D11Buffer,
    rt: ID3D11Texture2D,
    rtv: ID3D11RenderTargetView,
    staging: Vec<ID3D11Texture2D>,
    pending: std::collections::VecDeque<(usize, i64)>,
    next: usize,
    copy: Option<Copy>,
}

struct Copy { tex: ID3D11Texture2D, srv: ID3D11ShaderResourceView, w: u32, h: u32, fmt: u32, linear: bool }

fn compile(entry: PCSTR, target: PCSTR) -> Result<Vec<u8>> {
    let src = include_str!("nv12.hlsl");
    let mut blob = None;
    unsafe {
        D3DCompile(src.as_ptr() as *const _, src.len(), None, None, None, entry, target, 0, 0, &mut blob, None)?;
        let b = blob.ok_or(windows::core::Error::from_hresult(windows::Win32::Foundation::E_FAIL))?;
        Ok(std::slice::from_raw_parts(b.GetBufferPointer() as *const u8, b.GetBufferSize()).to_vec())
    }
}

impl Gpu {
    /// `adapter`: None takes the default one.
    pub fn new(adapter: Option<&IDXGIAdapter1>) -> Result<Gpu> {
        unsafe {
            let (mut dev, mut ctx) = (None, None);
            let a: Option<IDXGIAdapter> = adapter.map(|a| a.cast()).transpose()?;
            let kind = if a.is_some() { D3D_DRIVER_TYPE_UNKNOWN } else { D3D_DRIVER_TYPE_HARDWARE };
            D3D11CreateDevice(a.as_ref(), kind, HMODULE::default(), D3D11_CREATE_DEVICE_BGRA_SUPPORT, Some(&[D3D_FEATURE_LEVEL_11_0, D3D_FEATURE_LEVEL_10_1, D3D_FEATURE_LEVEL_10_0]), D3D11_SDK_VERSION, Some(&mut dev), None, Some(&mut ctx))?;
            let (dev, ctx) = (dev.unwrap(), ctx.unwrap());
            if let Ok(m) = ctx.cast::<ID3D11Multithread>() { let _ = m.SetMultithreadProtected(true); }

            let (v, p) = (compile(s!("vs"), s!("vs_4_0"))?, compile(s!("ps"), s!("ps_4_0"))?);
            let (mut vs, mut ps, mut smp, mut cb) = (None, None, None, None);
            dev.CreateVertexShader(&v, None, Some(&mut vs))?;
            dev.CreatePixelShader(&p, None, Some(&mut ps))?;
            let c = D3D11_TEXTURE_ADDRESS_CLAMP;
            dev.CreateSamplerState(&D3D11_SAMPLER_DESC { Filter: D3D11_FILTER_MIN_MAG_LINEAR_MIP_POINT, AddressU: c, AddressV: c, AddressW: c, ..Default::default() }, Some(&mut smp))?;
            dev.CreateBuffer(&D3D11_BUFFER_DESC { ByteWidth: 48, BindFlags: D3D11_BIND_CONSTANT_BUFFER.0 as u32, ..Default::default() }, None, Some(&mut cb))?;

            let mut d = D3D11_TEXTURE2D_DESC {
                Width: W as u32, Height: (H * 3 / 2) as u32, MipLevels: 1, ArraySize: 1, Format: DXGI_FORMAT_R8_UNORM,
                SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 }, BindFlags: D3D11_BIND_RENDER_TARGET.0 as u32, ..Default::default()
            };
            let rt = texture(&dev, &d)?;
            let mut rtv = None;
            dev.CreateRenderTargetView(&rt, None, Some(&mut rtv))?;
            d.BindFlags = 0;
            d.Usage = D3D11_USAGE_STAGING;
            d.CPUAccessFlags = D3D11_CPU_ACCESS_READ.0 as u32;
            let staging = (0..RING).map(|_| texture(&dev, &d)).collect::<Result<Vec<_>>>()?;
            Ok(Gpu { dev, ctx, vs: vs.unwrap(), ps: ps.unwrap(), smp: smp.unwrap(), cb: cb.unwrap(), rt, rtv: rtv.unwrap(), staging, pending: Default::default(), next: 0, copy: None })
        }
    }

    /// Copies the source into our own texture. Quick: the caller may hold the sender's lock meanwhile.
    pub fn grab(&mut self, src: &ID3D11Texture2D) -> std::result::Result<(), String> {
        unsafe {
            let mut d = D3D11_TEXTURE2D_DESC::default();
            src.GetDesc(&mut d);
            if !self.copy.as_ref().is_some_and(|c| c.w == d.Width && c.h == d.Height && c.fmt == d.Format.0 as u32) {
                let (tex_f, view_f, linear) = format_plan(d.Format.0 as u32).ok_or(format!("picture format {} is not supported", d.Format.0))?;
                let mk = || -> Result<Copy> {
                    let tex = texture(&self.dev, &D3D11_TEXTURE2D_DESC {
                        Width: d.Width, Height: d.Height, MipLevels: 1, ArraySize: 1, Format: tex_f, SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
                        BindFlags: D3D11_BIND_SHADER_RESOURCE.0 as u32, ..Default::default()
                    })?;
                    let mut srv = None;
                    let mut vd = D3D11_SHADER_RESOURCE_VIEW_DESC { Format: view_f, ViewDimension: D3D11_SRV_DIMENSION_TEXTURE2D, ..Default::default() };
                    vd.Anonymous.Texture2D = D3D11_TEX2D_SRV { MostDetailedMip: 0, MipLevels: 1 };
                    self.dev.CreateShaderResourceView(&tex, Some(&vd), Some(&mut srv))?;
                    Ok(Copy { tex, srv: srv.unwrap(), w: d.Width, h: d.Height, fmt: d.Format.0 as u32, linear })
                };
                self.copy = Some(mk().map_err(|e| e.to_string())?);
            }
            let c = self.copy.as_ref().unwrap();
            self.ctx.CopySubresourceRegion(&c.tex, 0, 0, 0, 0, src, 0, None);
            Ok(())
        }
    }

    /// Draws the last grabbed picture as NV12 and queues the way back to main memory. `crop`: x, y, w, h in source pixels.
    pub fn convert(&mut self, t: i64, crop: Option<(f32, f32, f32, f32)>) {
        let Some(c) = &self.copy else { return };
        if self.pending.len() >= RING { self.pending.pop_front(); }
        let (tw, th) = (c.w as f32, c.h as f32);
        let (cx, cy, cw, ch) = crop.unwrap_or((0.0, 0.0, tw, th));
        let b = letterbox(cw, ch);
        let taps = ((cw / b.2).max(ch / b.3) / 2.0).ceil().clamp(1.0, 4.0);
        let k: [f32; 12] = [b.0, b.1, b.2, b.3, cx / tw, cy / th, cw / tw, ch / th, taps, c.linear as u32 as f32, 0.0, 0.0];
        unsafe {
            let x = &self.ctx;
            x.UpdateSubresource(&self.cb, 0, None, k.as_ptr() as *const _, 0, 0);
            x.IASetPrimitiveTopology(D3D_PRIMITIVE_TOPOLOGY_TRIANGLELIST);
            x.VSSetShader(&self.vs, None);
            x.PSSetShader(&self.ps, None);
            x.PSSetConstantBuffers(0, Some(&[Some(self.cb.clone())]));
            x.PSSetSamplers(0, Some(&[Some(self.smp.clone())]));
            x.PSSetShaderResources(0, Some(&[Some(c.srv.clone())]));
            x.RSSetViewports(Some(&[D3D11_VIEWPORT { Width: W as f32, Height: (H * 3 / 2) as f32, MaxDepth: 1.0, ..Default::default() }]));
            x.OMSetRenderTargets(Some(&[Some(self.rtv.clone())]), None);
            x.Draw(3, 0);
            x.OMSetRenderTargets(None, None);
            x.PSSetShaderResources(0, Some(&[None]));
            x.CopyResource(&self.staging[self.next], &self.rt);
            x.Flush();
        }
        self.pending.push_back((self.next, t));
        self.next = (self.next + 1) % RING;
    }

    /// The oldest finished picture, if any, without waiting. Err means the graphics device is gone.
    pub fn fetch(&mut self, out: &mut Vec<u8>) -> Result<Option<i64>> {
        let Some(&(i, t)) = self.pending.front() else { return Ok(None) };
        unsafe {
            let mut m = D3D11_MAPPED_SUBRESOURCE::default();
            match self.ctx.Map(&self.staging[i], 0, D3D11_MAP_READ, D3D11_MAP_FLAG_DO_NOT_WAIT.0 as u32, Some(&mut m)) {
                Ok(()) => {}
                Err(e) if e.code() == DXGI_ERROR_WAS_STILL_DRAWING => return Ok(None),
                Err(e) => return Err(e),
            }
            out.resize(FRAME_BYTES, 0);
            for (y, row) in out.chunks_exact_mut(W).enumerate() {
                std::ptr::copy_nonoverlapping((m.pData as *const u8).add(y * m.RowPitch as usize), row.as_mut_ptr(), W);
            }
            self.ctx.Unmap(&self.staging[i], 0);
        }
        self.pending.pop_front();
        Ok(Some(t))
    }

    pub fn forget(&mut self) { self.pending.clear(); }
}

pub fn texture(dev: &ID3D11Device, d: &D3D11_TEXTURE2D_DESC) -> Result<ID3D11Texture2D> {
    let mut t = None;
    unsafe { dev.CreateTexture2D(d, None, Some(&mut t))?; }
    Ok(t.unwrap())
}

/// NV12 to packed RGB, shrunk by a whole factor (1 for photos, 2 for the window, 4 for the director's small picture).
pub fn rgb(nv12: &[u8], div: usize) -> (usize, usize, Vec<u8>) {
    let (w, h) = (W / div, H / div);
    let mut out = Vec::with_capacity(w * h * 3);
    for y in 0..h {
        for x in 0..w {
            let mut l = 0u32;
            for j in 0..div { for i in 0..div { l += nv12[(y * div + j) * W + x * div + i] as u32; } }
            let c = W * H + (y * div / 2) * W + (x * div / 2) * 2;
            let l = (l as f32 / (div * div) as f32 - 16.0) * (255.0 / 219.0);
            let (u, v) = ((nv12[c] as f32 - 128.0) * (255.0 / 224.0), (nv12[c + 1] as f32 - 128.0) * (255.0 / 224.0));
            for p in [l + 1.5748 * v, l - 0.1873 * u - 0.4681 * v, l + 1.8556 * u] { out.push((p + 0.5).clamp(0.0, 255.0) as u8); }
        }
    }
    (w, h, out)
}

pub fn nv12_from_rgb(rgb: &[u8]) -> Vec<u8> {
    let mut o = vec![0u8; FRAME_BYTES];
    let yuv = |p: usize| {
        let c = [rgb[p] as f32, rgb[p + 1] as f32, rgb[p + 2] as f32];
        let y = 0.2126 * c[0] + 0.7152 * c[1] + 0.0722 * c[2];
        (16.5 + y * 219.0 / 255.0, 128.5 + (c[2] - y) / 1.8556 * 224.0 / 255.0, 128.5 + (c[0] - y) / 1.5748 * 224.0 / 255.0)
    };
    for y in 0..H { for x in 0..W {
        let (l, u, v) = yuv((y * W + x) * 3);
        o[y * W + x] = l as u8;
        if x % 2 == 0 && y % 2 == 0 { let c = W * H + y / 2 * W + x; o[c] = u as u8; o[c + 1] = v as u8; }
    } }
    o
}

pub fn jpeg(rgb: &[u8], w: usize, h: usize, quality: u8) -> Vec<u8> {
    let mut o = Vec::new();
    let _ = image::codecs::jpeg::JpegEncoder::new_with_quality(&mut o, quality).encode(rgb, w as u32, h as u32, image::ExtendedColorType::Rgb8);
    o
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn letterbox_fits() {
        assert_eq!(letterbox(1920.0, 1080.0), (0.0, 0.0, 1280.0, 720.0));
        assert_eq!(letterbox(1080.0, 1920.0), (437.0, 0.0, 405.0, 720.0));
        assert_eq!(letterbox(2560.0, 1080.0), (0.0, 90.0, 1280.0, 540.0));
    }

    /// Real graphics card test: colours survive every format, bars are where they should be.
    #[test]
    fn colours_through_the_card() {
        let Ok(mut g) = Gpu::new(None) else { eprintln!("no graphics card, skipped"); return };
        let want = [200u8, 80, 40];
        let lin = |c: u8| { let c = c as f32 / 255.0; if c <= 0.04045 { c / 12.92 } else { ((c + 0.055) / 1.055).powf(2.4) } };
        for (fmt, w, h) in [(87, 1920u32, 1080u32), (28, 640, 360), (91, 3840, 2160), (10, 1000, 1000), (2, 300, 900)] {
            let px: Vec<u8> = match fmt {
                28 => vec![want[0], want[1], want[2], 0],
                10 => want.iter().map(|&c| half(lin(c))).chain([half(1.0)]).flat_map(|h| h.to_le_bytes()).collect(),
                2 => want.iter().map(|&c| lin(c)).chain([1.0]).flat_map(|h| h.to_le_bytes()).collect(),
                _ => vec![want[2], want[1], want[0], 0],
            };
            let data = px.repeat((w * h) as usize);
            let init = D3D11_SUBRESOURCE_DATA { pSysMem: data.as_ptr() as *const _, SysMemPitch: w * px.len() as u32, SysMemSlicePitch: 0 };
            let mut t = None;
            unsafe {
                g.dev.CreateTexture2D(&D3D11_TEXTURE2D_DESC { Width: w, Height: h, MipLevels: 1, ArraySize: 1, Format: DXGI_FORMAT(fmt), SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 }, BindFlags: D3D11_BIND_SHADER_RESOURCE.0 as u32, ..Default::default() }, Some(&init), Some(&mut t)).unwrap();
            }
            g.grab(&t.unwrap()).unwrap();
            g.convert(7, None);
            let mut out = vec![];
            let t0 = std::time::Instant::now();
            while g.fetch(&mut out).unwrap().is_none() { assert!(t0.elapsed().as_secs() < 5); std::thread::sleep(std::time::Duration::from_millis(1)); }
            let (_, _, rgb) = rgb(&out, 1);
            let p = (360 * W + 640) * 3;
            for i in 0..3 { assert!((rgb[p + i] as i32 - want[i] as i32).abs() <= 3, "format {fmt}: {:?}", &rgb[p..p + 3]); }
            let b = letterbox(w as f32, h as f32);
            if b.0 > 4.0 { let q = 360 * W * 3 + 6; assert!((rgb[q + 2] as i32 - 43).abs() <= 3, "bar {:?}", &rgb[q..q + 3]); }
        }
    }
    fn half(f: f32) -> u16 { // enough for 0.001..1
        let b = f.to_bits(); let e = ((b >> 23) & 255) as i32 - 112;
        if e <= 0 { 0 } else { ((e as u16) << 10) | ((b >> 13) & 0x3FF) as u16 }
    }
}
