//! Text over the game: drawn with GDI, then uploaded to the GPU.
use crate::gpu::*;
use windows::core::{w, Result};
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Gdi::*;

pub const W: u32 = 1000;
pub const H: u32 = 260;

pub struct Hud {
    pub tex: Tex,
    pub rect: [f32; 2],
    dc: HDC,
    bmp: HBITMAP,
    font: HFONT,
    bits: *mut u8,
    text: String,
}
impl Hud {
    pub fn new(g: &Gpu) -> Result<Hud> {
        unsafe {
            let dc = CreateCompatibleDC(None);
            let info = BITMAPINFO {
                bmiHeader: BITMAPINFOHEADER {
                    biSize: 40, biWidth: W as i32, biHeight: -(H as i32), biPlanes: 1, biBitCount: 32, ..Default::default()
                },
                ..Default::default()
            };
            let mut bits = std::ptr::null_mut();
            let bmp = CreateDIBSection(Some(dc), &info, DIB_RGB_COLORS, &mut bits, None, 0)?;
            SelectObject(dc, bmp.into());
            let font = CreateFontW(26, 0, 0, 0, 600, 0, 0, 0, DEFAULT_CHARSET, OUT_DEFAULT_PRECIS, CLIP_DEFAULT_PRECIS, ANTIALIASED_QUALITY, 0, w!("Segoe UI"));
            SelectObject(dc, font.into());
            SetBkMode(dc, TRANSPARENT);
            Ok(Hud { tex: g.tex(W, H, BGRA, false)?, rect: [0.0; 2], dc, bmp, font, bits: bits as _, text: String::new() })
        }
    }
    pub fn set(&mut self, g: &Gpu, status: &str, extra: &str) {
        let all = format!("{status}\u{1}{extra}");
        if all == self.text {
            return;
        }
        self.text = all;
        unsafe {
            std::ptr::write_bytes(self.bits, 0, (W * H * 4) as usize);
            let (mut top, mut wide) = (8, 0);
            for (s, color) in [(status, 0x00c8ffc8u32), (extra, 0x0090d8ffu32)] {
                if s.is_empty() {
                    continue;
                }
                SetTextColor(self.dc, COLORREF(color));
                let mut u: Vec<u16> = s.encode_utf16().collect();
                let mut r = RECT { left: 12, top, right: W as i32 - 12, bottom: H as i32 - 6 };
                DrawTextW(self.dc, &mut u, &mut r, DT_WORDBREAK | DT_CALCRECT | DT_NOPREFIX);
                r.bottom = r.bottom.min(H as i32 - 6);
                DrawTextW(self.dc, &mut u, &mut r, DT_WORDBREAK | DT_NOPREFIX);
                top = r.bottom + 4;
                wide = wide.max(r.right + 12);
            }
            let _ = GdiFlush();
            self.rect = if wide == 0 { [0.0; 2] } else { [wide.min(W as i32) as f32, (top + 4).min(H as i32) as f32] };
            g.ctx.UpdateSubresource(&self.tex.tex, 0, None, self.bits as _, W * 4, 0);
        }
    }
}
impl Drop for Hud {
    fn drop(&mut self) {
        unsafe {
            let _ = DeleteDC(self.dc);
            let _ = DeleteObject(self.bmp.into());
            let _ = DeleteObject(self.font.into());
        }
    }
}
