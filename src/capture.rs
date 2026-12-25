//! Captures the game window with Windows Graphics Capture. Nothing is injected into the game.
use crate::gpu::*;
use windows::core::{Interface, Result};
use windows::Foundation::TimeSpan;
use windows::Graphics::Capture::*;
use windows::Graphics::DirectX::Direct3D11::IDirect3DDevice;
use windows::Graphics::DirectX::DirectXPixelFormat;
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Direct3D11::*;
use windows::Win32::Graphics::Dwm::*;
use windows::Win32::Graphics::Dxgi::IDXGIDevice;
use windows::Win32::Graphics::Gdi::ClientToScreen;
use windows::Win32::System::WinRT::Direct3D11::*;
use windows::Win32::System::WinRT::Graphics::Capture::IGraphicsCaptureItemInterop;
use windows::Win32::UI::WindowsAndMessaging::*;

/// Client area without frame and title bar, in screen coordinates.
pub fn client_rect(h: HWND) -> Option<RECT> {
    unsafe {
        let mut r = RECT::default();
        GetClientRect(h, &mut r).ok()?;
        let mut p = POINT::default();
        if !ClientToScreen(h, &mut p).as_bool() || r.right < 64 || r.bottom < 64 {
            return None;
        }
        Some(RECT { left: p.x, top: p.y, right: p.x + r.right, bottom: p.y + r.bottom })
    }
}

pub struct Capture {
    pool: Direct3D11CaptureFramePool,
    session: GraphicsCaptureSession,
    pub w: u32,
    pub h: u32,
    off: (i32, i32),
}
impl Capture {
    pub fn new(g: &Gpu, hwnd: HWND, cursor: bool) -> Result<Capture> {
        unsafe {
            let interop = windows::core::factory::<GraphicsCaptureItem, IGraphicsCaptureItemInterop>()?;
            let item: GraphicsCaptureItem = interop.CreateForWindow(hwnd)?;
            let dx: IDXGIDevice = g.dev.cast()?;
            let dev: IDirect3DDevice = CreateDirect3D11DeviceFromDXGIDevice(&dx)?.cast()?;
            let pool = Direct3D11CaptureFramePool::CreateFreeThreaded(&dev, DirectXPixelFormat::B8G8R8A8UIntNormalized, 3, item.Size()?)?;
            let session = pool.CreateCaptureSession(&item)?;
            let _ = session.SetIsCursorCaptureEnabled(cursor);
            let _ = session.SetIsBorderRequired(false);
            let _ = session.SetMinUpdateInterval(TimeSpan { Duration: 10_000 });
            let c = client_rect(hwnd).ok_or_else(|| windows::core::Error::new(E_FAIL, "The window is minimized or too small"))?;
            let mut f = RECT::default();
            DwmGetWindowAttribute(hwnd, DWMWA_EXTENDED_FRAME_BOUNDS, &mut f as *mut _ as _, 16)?;
            session.StartCapture()?;
            Ok(Capture {
                pool, session,
                w: (c.right - c.left) as u32, h: (c.bottom - c.top) as u32,
                off: ((c.left - f.left).max(0), (c.top - f.top).max(0)),
            })
        }
    }
    /// The newest frame, if any. Returns its time in seconds (QPC scale).
    pub fn take(&self, g: &Gpu, dst: &Tex) -> Result<Option<f64>> {
        let mut last: Option<Direct3D11CaptureFrame> = None;
        while let Ok(f) = self.pool.TryGetNextFrame() {
            if let Some(old) = last.replace(f) {
                let _ = old.Close();
            }
        }
        let Some(f) = last else { return Ok(None) };
        let time = f.SystemRelativeTime()?.Duration as f64 / 1e7;
        unsafe {
            let a: IDirect3DDxgiInterfaceAccess = f.Surface()?.cast()?;
            let t: ID3D11Texture2D = a.GetInterface()?;
            let mut d = D3D11_TEXTURE2D_DESC::default();
            t.GetDesc(&mut d);
            let (x, y) = (self.off.0 as u32, self.off.1 as u32);
            let b = D3D11_BOX { left: x, top: y, front: 0, right: (x + dst.w).min(d.Width), bottom: (y + dst.h).min(d.Height), back: 1 };
            g.ctx.CopySubresourceRegion(&dst.tex, 0, 0, 0, 0, &t, 0, Some(&b));
        }
        let _ = f.Close();
        Ok(Some(time))
    }
}
impl Drop for Capture {
    fn drop(&mut self) {
        let _ = self.session.Close();
        let _ = self.pool.Close();
    }
}
