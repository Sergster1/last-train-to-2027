//! Fallback picture: Windows Graphics Capture of the game's window (only the inside, without title bar).
use crate::gpu::Gpu;
use windows::Foundation::TypedEventHandler;
use windows::Graphics::Capture::*;
use windows::Graphics::DirectX::Direct3D11::IDirect3DDevice;
use windows::Graphics::DirectX::DirectXPixelFormat;
use windows::Graphics::SizeInt32;
use windows::Win32::Foundation::{HWND, POINT, RECT};
use windows::Win32::Graphics::Direct3D11::ID3D11Texture2D;
use windows::Win32::Graphics::Dwm::{DWMWA_EXTENDED_FRAME_BOUNDS, DwmGetWindowAttribute};
use windows::Win32::Graphics::Dxgi::IDXGIDevice;
use windows::Win32::Graphics::Gdi::ClientToScreen;
use windows::Win32::System::WinRT::Direct3D11::{CreateDirect3D11DeviceFromDXGIDevice, IDirect3DDxgiInterfaceAccess};
use windows::Win32::System::WinRT::Graphics::Capture::IGraphicsCaptureItemInterop;
use windows::Win32::UI::WindowsAndMessaging::{GetClientRect, IsWindow};
use windows::core::{Interface, Result, factory};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

pub struct WindowCapture { hwnd: HWND, dev: IDirect3DDevice, pool: Direct3D11CaptureFramePool, session: GraphicsCaptureSession, size: SizeInt32, closed: Arc<AtomicBool>, crop: Option<(f32, f32, f32, f32)>, _item: GraphicsCaptureItem }

impl Drop for WindowCapture {
    fn drop(&mut self) { let _ = self.session.Close(); let _ = self.pool.Close(); }
}

impl WindowCapture {
    pub fn open(hwnd: HWND, g: &Gpu) -> Result<WindowCapture> {
        unsafe {
            let dev: IDirect3DDevice = CreateDirect3D11DeviceFromDXGIDevice(&g.dev.cast::<IDXGIDevice>()?)?.cast()?;
            let item: GraphicsCaptureItem = factory::<GraphicsCaptureItem, IGraphicsCaptureItemInterop>()?.CreateForWindow(hwnd)?;
            let size = item.Size()?;
            let pool = Direct3D11CaptureFramePool::CreateFreeThreaded(&dev, DirectXPixelFormat::B8G8R8A8UIntNormalized, 2, size)?;
            let session = pool.CreateCaptureSession(&item)?;
            let _ = session.SetIsCursorCaptureEnabled(false);
            let _ = session.SetIsBorderRequired(false);
            let closed = Arc::new(AtomicBool::new(false));
            let c = closed.clone();
            item.Closed(&TypedEventHandler::new(move |_, _| { c.store(true, Ordering::Relaxed); Ok(()) }))?;
            session.StartCapture()?;
            Ok(WindowCapture { hwnd, dev, pool, session, size, closed, crop: None, _item: item })
        }
    }

    pub fn gone(&self) -> bool { self.closed.load(Ordering::Relaxed) || !unsafe { IsWindow(Some(self.hwnd)).as_bool() } }
    pub fn crop(&self) -> Option<(f32, f32, f32, f32)> { self.crop }

    /// Ok(true) when a new picture was taken.
    pub fn grab(&mut self, g: &mut Gpu) -> std::result::Result<bool, String> {
        let e = |e: windows::core::Error| e.to_string();
        let mut last = None;
        while let Ok(f) = self.pool.TryGetNextFrame() { last = Some(f); }
        let Some(f) = last else { return Ok(false) };
        let size = f.ContentSize().map_err(e)?;
        if size != self.size && size.Width > 0 && size.Height > 0 {
            self.size = size;
            drop(f);
            self.pool.Recreate(&self.dev, DirectXPixelFormat::B8G8R8A8UIntNormalized, 2, size).map_err(e)?;
            return Ok(false);
        }
        let a: IDirect3DDxgiInterfaceAccess = f.Surface().map_err(e)?.cast().map_err(e)?;
        let t: ID3D11Texture2D = unsafe { a.GetInterface().map_err(e)? };
        g.grab(&t)?;
        self.crop = self.inside();
        Ok(true)
    }

    fn inside(&self) -> Option<(f32, f32, f32, f32)> {
        unsafe {
            let (mut c, mut f, mut p) = (RECT::default(), RECT::default(), POINT::default());
            GetClientRect(self.hwnd, &mut c).ok()?;
            DwmGetWindowAttribute(self.hwnd, DWMWA_EXTENDED_FRAME_BOUNDS, &raw mut f as *mut _, size_of::<RECT>() as u32).ok()?;
            if !ClientToScreen(self.hwnd, &mut p).as_bool() { return None; }
            let (x, y) = ((p.x - f.left).max(0), (p.y - f.top).max(0));
            let (w, h) = (c.right.min(self.size.Width - x), c.bottom.min(self.size.Height - y));
            (w > 16 && h > 16).then_some((x as f32, y as f32, w as f32, h as f32))
        }
    }
}
