//! Test "game": a separate process with adjustable load.
use crate::{engine::now, gpu::*};
use windows::core::{w, Interface, Result};
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Direct3D::D3D11_PRIMITIVE_TOPOLOGY_TRIANGLELIST;
use windows::Win32::Graphics::Direct3D11::*;
use windows::Win32::Graphics::Dxgi::Common::*;
use windows::Win32::Graphics::Dxgi::*;
use windows::Win32::Media::timeBeginPeriod;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::WindowsAndMessaging::*;

pub const TITLE: windows::core::PCWSTR = w!("DualGPU: test scene");

extern "system" fn proc(h: HWND, m: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    unsafe {
        match m {
            WM_DESTROY => PostQuitMessage(0),
            WM_KEYDOWN if w.0 == 27 => { let _ = DestroyWindow(h); }
            _ => return DefWindowProcW(h, m, w, l),
        }
        LRESULT(0)
    }
}

/// gpu: card index; None = whatever Windows assigns to this program.
pub fn run(gpu: Option<usize>, load: u32, cap: f64, w: i32, h: i32, hidden: bool, secs: f64) -> Result<()> {
    let list = adapters();
    let ad = &list[gpu.unwrap_or(0).min(list.len() - 1)];
    println!("SCENE on {}", ad.name);
    let g = Gpu::new(ad)?;
    unsafe {
        timeBeginPeriod(1);
        let inst: HINSTANCE = GetModuleHandleW(None)?.into();
        let wc = WNDCLASSW { lpfnWndProc: Some(proc), hInstance: inst, lpszClassName: w!("DualGpuScene"), hCursor: LoadCursorW(None, IDC_ARROW)?, ..Default::default() };
        RegisterClassW(&wc);
        let (sw, sh) = (GetSystemMetrics(SM_CXSCREEN), GetSystemMetrics(SM_CYSCREEN));
        let (x, y) = if hidden { (GetSystemMetrics(SM_XVIRTUALSCREEN) - w - 300, 0) } else { ((sw - w) / 2, (sh - h) / 2) };
        let (ex, st) = if hidden { (WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW, WS_POPUP) } else { (WINDOW_EX_STYLE(0), WS_POPUP | WS_SYSMENU) };
        let hwnd = CreateWindowExW(ex, w!("DualGpuScene"), TITLE, st, x, y, w, h, None, None, Some(inst), None)?;
        let _ = ShowWindow(hwnd, if hidden { SW_SHOWNOACTIVATE } else { SW_SHOW });
        let d = DXGI_SWAP_CHAIN_DESC1 {
            Width: w as u32, Height: h as u32, Format: RGBA, SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
            BufferUsage: DXGI_USAGE_RENDER_TARGET_OUTPUT, BufferCount: 3, SwapEffect: DXGI_SWAP_EFFECT_FLIP_DISCARD, ..Default::default()
        };
        let dx: IDXGIDevice1 = g.dev.cast()?;
        dx.SetMaximumFrameLatency(1)?;
        let f: IDXGIFactory2 = dx.GetAdapter()?.GetParent()?;
        let chain = f.CreateSwapChainForHwnd(&g.dev, hwnd, &d, None, None)?;
        let back: ID3D11Texture2D = chain.GetBuffer(0)?;
        let mut rtv = None;
        g.dev.CreateRenderTargetView(&back, None, Some(&mut rtv))?;
        let src = include_str!("scene.hlsl");
        let (mut vs, mut ps) = (None, None);
        g.dev.CreateVertexShader(&compile(src, None, "vs", "vs_5_0")?, None, Some(&mut vs))?;
        g.dev.CreatePixelShader(&compile(src, None, "ps", "ps_5_0")?, None, Some(&mut ps))?;
        let c = &g.ctx;
        c.VSSetShader(vs.as_ref(), None);
        c.PSSetShader(ps.as_ref(), None);
        c.PSSetConstantBuffers(0, Some(&[Some(g.cb.clone())]));
        c.IASetPrimitiveTopology(D3D11_PRIMITIVE_TOPOLOGY_TRIANGLELIST);
        c.RSSetViewports(Some(&[D3D11_VIEWPORT { Width: w as f32, Height: h as f32, MaxDepth: 1.0, ..Default::default() }]));
        let start = now();
        let (mut due, mut n, mut mark) = (start, 0u32, start);
        loop {
            let mut m = MSG::default();
            while PeekMessageW(&mut m, None, 0, 0, PM_REMOVE).as_bool() {
                if m.message == WM_QUIT { return Ok(()); }
                let _ = TranslateMessage(&m);
                DispatchMessageW(&m);
            }
            let t = now();
            if secs > 0.0 && t - start > secs { return Ok(()); }
            if cap > 0.0 {
                if t < due { std::thread::sleep(std::time::Duration::from_micros(500)); continue; }
                due = (due + 1.0 / cap).max(t - 1.0 / cap);
            }
            #[repr(C)]
            struct K { res: [f32; 2], time: f32, load: u32, pad: [u32; 8] }
            let k = K { res: [w as f32, h as f32], time: (t - start) as f32, load, pad: [0; 8] };
            c.UpdateSubresource(&g.cb, 0, None, &k as *const _ as _, 0, 0);
            c.OMSetRenderTargets(Some(&[rtv.clone()]), None);
            c.Draw(3, 0);
            chain.Present(0, DXGI_PRESENT(0)).ok()?;
            n += 1;
            if t - mark >= 1.0 {
                println!("FPS {:.1}", n as f64 / (t - mark));
                n = 0;
                mark = t;
            }
        }
    }
}

/// Scene frames at given moments, no window: ground truth for the quality test.
pub fn frames(g: &Gpu, w: u32, h: u32, times: &[f32]) -> Result<Vec<Vec<u8>>> {
    unsafe {
        let src = include_str!("scene.hlsl");
        let (mut vs, mut ps, mut rtv, mut tex) = (None, None, None, None);
        g.dev.CreateVertexShader(&compile(src, None, "vs", "vs_5_0")?, None, Some(&mut vs))?;
        g.dev.CreatePixelShader(&compile(src, None, "ps", "ps_5_0")?, None, Some(&mut ps))?;
        g.dev.CreateTexture2D(&D3D11_TEXTURE2D_DESC { Width: w, Height: h, MipLevels: 1, ArraySize: 1, Format: RGBA,
            SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 }, BindFlags: (D3D11_BIND_RENDER_TARGET.0 | D3D11_BIND_SHADER_RESOURCE.0) as u32, ..Default::default() }, None, Some(&mut tex))?;
        let tex: ID3D11Texture2D = tex.unwrap();
        g.dev.CreateRenderTargetView(&tex, None, Some(&mut rtv))?;
        let mut srv = None;
        g.dev.CreateShaderResourceView(&tex, None, Some(&mut srv))?;
        let t = Tex { tex, srv: srv.unwrap(), uav: None, w, h };
        let c = &g.ctx;
        c.VSSetShader(vs.as_ref(), None);
        c.PSSetShader(ps.as_ref(), None);
        c.PSSetConstantBuffers(0, Some(&[Some(g.cb.clone())]));
        c.IASetPrimitiveTopology(D3D11_PRIMITIVE_TOPOLOGY_TRIANGLELIST);
        c.RSSetViewports(Some(&[D3D11_VIEWPORT { Width: w as f32, Height: h as f32, MaxDepth: 1.0, ..Default::default() }]));
        times.iter().map(|&time| {
            let k: [u32; 12] = [(w as f32).to_bits(), (h as f32).to_bits(), time.to_bits(), 1, 0, 0, 0, 0, 0, 0, 0, 0];
            c.UpdateSubresource(&g.cb, 0, None, k.as_ptr() as _, 0, 0);
            c.OMSetRenderTargets(Some(&[rtv.clone()]), None);
            c.Draw(3, 0);
            c.OMSetRenderTargets(Some(&[None]), None);
            g.read(&t)
        }).collect()
    }
}
