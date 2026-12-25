//! Worker thread: capture -> generation -> click-through overlay on top of the game.
use crate::{capture::*, fg::Fg, gpu::*, hud::Hud};
use std::sync::{atomic::*, Arc, Mutex};
use std::time::{Duration, Instant};
use windows::core::{w, Interface, Result};
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Direct3D11::*;
use windows::Win32::Graphics::Dxgi::Common::*;
use windows::Win32::Graphics::Dxgi::*;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::Media::{timeBeginPeriod, timeEndPeriod};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Performance::*;
use windows::Win32::System::Threading::*;
use windows::Win32::System::WinRT::*;
use windows::Win32::UI::Magnification::*;
use windows::Win32::UI::WindowsAndMessaging::*;

pub fn now() -> f64 {
    let (mut c, mut f) = (0, 0);
    unsafe {
        let _ = QueryPerformanceCounter(&mut c);
        let _ = QueryPerformanceFrequency(&mut f);
    }
    c as f64 / f as f64
}

#[derive(Default, Clone)]
pub struct Stats {
    pub game: f64,
    pub out: f64,
    pub gen: f64,
    pub hz: u32,
    pub gpu_ms: f64,
    pub delay_ms: f64,
    pub state: String,
}
#[derive(Default)]
pub struct Shared {
    pub stop: AtomicBool,
    pub running: AtomicBool,
    pub gen: AtomicBool,
    pub split: AtomicBool,
    pub vectors: AtomicBool,
    pub hud: AtomicBool,
    pub upscale: AtomicBool,
    pub stats: Mutex<Stats>,
    pub gaps: Mutex<Vec<f64>>, // benchmarks only
}
impl Shared {
    fn say(&self, s: impl Into<String>) {
        self.stats.lock().unwrap().state = s.into();
    }
}

pub fn refresh(h: HWND) -> (u32, RECT) {
    unsafe {
        let m = MonitorFromWindow(h, MONITOR_DEFAULTTOPRIMARY);
        let mut i = MONITORINFOEXW::default();
        i.monitorInfo.cbSize = std::mem::size_of::<MONITORINFOEXW>() as u32;
        let _ = GetMonitorInfoW(m, &mut i as *mut _ as _);
        let mut d = DEVMODEW { dmSize: std::mem::size_of::<DEVMODEW>() as u16, ..Default::default() };
        let _ = EnumDisplaySettingsW(windows::core::PCWSTR(i.szDevice.as_ptr()), ENUM_CURRENT_SETTINGS, &mut d);
        (d.dmDisplayFrequency.max(30), i.monitorInfo.rcMonitor)
    }
}

extern "system" fn wndproc(h: HWND, m: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    unsafe {
        if m == WM_NCHITTEST {
            return LRESULT(-1); // HTTRANSPARENT
        }
        DefWindowProcW(h, m, w, l)
    }
}

struct Overlay {
    hwnd: HWND,
    chain: IDXGISwapChain2,
    wait: HANDLE,
    back: ID3D11Texture2D,
    canvas: Tex,
    shown: bool,
}
impl Overlay {
    fn new(g: &Gpu, r: RECT) -> Result<Overlay> {
        unsafe {
            let inst: HINSTANCE = GetModuleHandleW(None)?.into();
            let wc = WNDCLASSW { lpfnWndProc: Some(wndproc), hInstance: inst, lpszClassName: w!("DualGpuOverlay"), ..Default::default() };
            RegisterClassW(&wc);
            let (w, h) = ((r.right - r.left) as u32, (r.bottom - r.top) as u32);
            let hwnd = CreateWindowExW(
                WS_EX_LAYERED | WS_EX_TRANSPARENT | WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW, w!("DualGpuOverlay"), w!("DualGpu overlay"),
                WS_POPUP, r.left, r.top, w as i32, h as i32, None, None, Some(inst), None,
            )?;
            SetLayeredWindowAttributes(hwnd, COLORREF(0), 255, LWA_ALPHA)?;
            let d = DXGI_SWAP_CHAIN_DESC1 {
                Width: w, Height: h, Format: RGBA,
                SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
                BufferUsage: DXGI_USAGE_RENDER_TARGET_OUTPUT, BufferCount: 2,
                SwapEffect: DXGI_SWAP_EFFECT_FLIP_DISCARD,
                Flags: DXGI_SWAP_CHAIN_FLAG_FRAME_LATENCY_WAITABLE_OBJECT.0 as u32,
                ..Default::default()
            };
            let f: IDXGIFactory2 = g.dev.cast::<IDXGIDevice>()?.GetAdapter()?.GetParent()?;
            let chain: IDXGISwapChain2 = f.CreateSwapChainForHwnd(&g.dev, hwnd, &d, None, None)?.cast()?;
            chain.SetMaximumFrameLatency(1)?;
            let wait = chain.GetFrameLatencyWaitableObject();
            Ok(Overlay { hwnd, wait, back: chain.GetBuffer(0)?, chain, canvas: g.tex(w, h, RGBA, true)?, shown: false })
        }
    }
    /// The nearest visible window below the overlay: it must be the game.
    fn below(&self) -> Option<HWND> {
        unsafe {
            let mut h = GetWindow(self.hwnd, GW_HWNDNEXT).ok()?;
            while !IsWindowVisible(h).as_bool() { h = GetWindow(h, GW_HWNDNEXT).ok()?; }
            Some(h)
        }
    }
    /// Keep the overlay right above the game so other windows can still cover it.
    fn place(&mut self, target: HWND) {
        unsafe {
            let top = |h: HWND| GetWindowLongPtrW(h, GWL_EXSTYLE) as u32 & WS_EX_TOPMOST.0 != 0;
            let put = |after: Option<HWND>| {
                let f = SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_SHOWWINDOW | SWP_NOOWNERZORDER;
                let _ = SetWindowPos(self.hwnd, after, 0, 0, 0, 0, if after.is_none() { f | SWP_NOZORDER } else { f });
            };
            let front = GetForegroundWindow() == target;
            // Drop the temporary topmost state once the game leaves the foreground.
            if self.shown && top(self.hwnd) && !top(target) && !front { put(Some(HWND_NOTOPMOST)); }
            if !self.shown { put(None); }
            self.shown = true;
            if self.below() == Some(target) || (front && top(self.hwnd)) { return; }
            if top(target) { put(Some(HWND_TOPMOST)); return; }
            // Go right below the window that sits above the game.
            match GetWindow(target, GW_HWNDPREV) {
                Ok(p) if p != self.hwnd && !top(p) => put(Some(p)),
                // The game is above all normal windows. HWND_TOP is not always allowed for a background program,
                // but dropping the topmost state always puts a window on top of the normal ones.
                _ => { put(Some(HWND_TOPMOST)); put(Some(HWND_NOTOPMOST)); }
            }
            // Windows does not always let a background program move up: fall back to topmost for the active game.
            if self.below() != Some(target) && front { put(Some(HWND_TOPMOST)); }
        }
    }
    fn hide(&mut self) {
        if self.shown {
            unsafe { let _ = ShowWindow(self.hwnd, SW_HIDE); }
            self.shown = false;
        }
    }
}
impl Drop for Overlay {
    fn drop(&mut self) {
        unsafe {
            let _ = CloseHandle(self.wait);
            let _ = DestroyWindow(self.hwnd);
        }
    }
}

/// When upscaling, hide the real cursor (the capture draws it) and keep it inside the game window.
struct CursorGuard { on: bool, ready: bool }
impl CursorGuard {
    fn set(&mut self, on: bool, r: RECT) {
        unsafe {
            if on {
                if !self.ready { self.ready = MagInitialize().as_bool(); }
                let _ = ClipCursor(Some(&r));
            }
            if on != self.on {
                if self.ready { let _ = MagShowSystemCursor(!on); }
                if !on { let _ = ClipCursor(None); }
                self.on = on;
            }
        }
    }
}
impl Drop for CursorGuard {
    fn drop(&mut self) {
        self.set(false, RECT::default());
        if self.ready { unsafe { let _ = MagUninitialize(); } }
    }
}

pub fn start(hwnd: isize, adapter: Adapter, sh: Arc<Shared>, bench: bool) -> std::thread::JoinHandle<()> {
    sh.stop.store(false, Ordering::SeqCst);
    sh.running.store(true, Ordering::SeqCst);
    std::thread::spawn(move || {
        unsafe {
            // Keep COM alive until exit, otherwise unloading the capture library crashes the process.
            static MTA: std::sync::Once = std::sync::Once::new();
            MTA.call_once(|| { let _ = windows::Win32::System::Com::CoIncrementMTAUsage(); });
            let _ = RoInitialize(RO_INIT_MULTITHREADED);
            timeBeginPeriod(1);
            let _ = SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_HIGHEST);
        }
        let h = HWND(hwnd as _);
        let mut fails = 0;
        let mut msg = "Off".to_string();
        while !sh.stop.load(Ordering::SeqCst) {
            if !unsafe { IsWindow(Some(h)) }.as_bool() {
                msg = "The game window was closed".into();
                break;
            }
            let t = Instant::now();
            match session(h, &adapter, &sh, bench) {
                Ok(()) => fails = 0, // size or mode changed: just start over
                Err(e) => {
                    if t.elapsed() > Duration::from_secs(10) { fails = 0 }
                    fails += 1;
                    if fails > 5 {
                        msg = format!("Error: {}", e.message());
                        break;
                    }
                    sh.say(format!("Restarting: {}", e.message()));
                    std::thread::sleep(Duration::from_millis(300));
                }
            }
        }
        *sh.stats.lock().unwrap() = Stats { state: msg, ..Default::default() };
        sh.running.store(false, Ordering::SeqCst);
        unsafe { timeEndPeriod(1); }
    })
}

fn session(target: HWND, adapter: &Adapter, sh: &Shared, bench: bool) -> Result<()> {
    let on = |a: &AtomicBool| a.load(Ordering::Relaxed);
    if unsafe { IsIconic(target) }.as_bool() {
        sh.say("The game is minimized");
        std::thread::sleep(Duration::from_millis(200));
        return Ok(());
    }
    sh.say("Starting...");
    let g = Gpu::new(adapter)?;
    let upscale = on(&sh.upscale);
    let cap = Capture::new(&g, target, upscale)?;
    let base = client_rect(target).ok_or_else(|| windows::core::Error::from(E_FAIL))?;
    let (hz, mon) = refresh(target);
    let mut place = base;
    if upscale {
        let (mw, mh) = ((mon.right - mon.left) as f64, (mon.bottom - mon.top) as f64);
        let k = (mw / cap.w as f64).min(mh / cap.h as f64);
        let (w, h) = ((cap.w as f64 * k) as i32, (cap.h as f64 * k) as i32);
        let (x, y) = (mon.left + (mw as i32 - w) / 2, mon.top + (mh as i32 - h) / 2);
        // Benchmarks keep the overlay off-screen.
        let x = if bench { mon.left - w - 300 } else { x };
        place = RECT { left: x, top: y, right: x + w, bottom: y + h };
    }
    let mut fg = Fg::new(&g, cap.w, cap.h)?;
    let mut over = Overlay::new(&g, place)?;
    let mut hud = Hud::new(&g)?;
    let mut timer = GpuTimer::new(&g)?;
    let mut cursor = CursorGuard { on: false, ready: false };

    let vs = 1.0 / hz as f64;
    let (mut period, mut est, mut age) = (0.0f64, 0.0f64, vs);
    let mut tick = now();
    let mut full = false; // the game already fills the refresh rate
    let (mut n_in, mut n_out, mut n_gen, mut t0) = (0, 0, 0, now());
    let mut check = 0u32;
    let mut last_frame = now();
    let mut last_present = 0.0;
    while !sh.stop.load(Ordering::Relaxed) {
        unsafe {
            let mut m = MSG::default();
            while PeekMessageW(&mut m, Some(over.hwnd), 0, 0, PM_REMOVE).as_bool() {
                DispatchMessageW(&m);
            }
            WaitForSingleObject(over.wait, 100);
        }
        check += 1;
        if check % 8 == 0 {
            if !unsafe { IsWindow(Some(target)) }.as_bool() || unsafe { IsIconic(target) }.as_bool() || on(&sh.upscale) != upscale {
                return Ok(());
            }
            match client_rect(target) {
                Some(r) if r == base => {}
                _ => return Ok(()),
            }
            if over.shown { over.place(target); }
            if upscale {
                cursor.set(unsafe { GetForegroundWindow() } == target, base);
            }
        }
        timer.begin(&g);
        let gen = on(&sh.gen);
        if let Some(ts) = cap.take(&g, fg.input())? {
            let n = now();
            last_frame = n;
            n_in += 1;
            // Timestamps snap to the monitor refresh, so smooth them.
            let raw = ts - est;
            if fg.n == 0 || raw > 0.25 || raw < -0.05 {
                est = ts;
                period = if period > 0.0 { period } else { 1.0 / 40.0 };
            } else {
                if fg.n > 1 { period += (raw - period) * 0.06; }
                let guess = est + period;
                est = if (ts - guess).abs() > 1.5 * period { ts } else { guess + (ts - guess) * 0.15 };
            }
            age += ((n - est).clamp(0.0, 0.1) - age) * 0.05;
            fg.commit(&g, est, gen && !full);
        }
        if fg.n == 0 {
            timer.end(&g);
            if now() - last_frame > 2.0 {
                sh.say("No frames: switch the game to borderless windowed mode");
            }
            // Nothing to show yet.
            unsafe { WaitForSingleObject(GetCurrentThread(), 4) };
            continue;
        }
        let n = now();
        tick += vs;
        let err = n - tick;
        tick = if err.abs() > vs { n } else { tick + err * 0.1 };
        full = if full { period < vs * 1.18 } else { period < vs * 1.08 };
        let delay = if gen && !full { period + age + 0.001 } else { 0.0 };
        let split = if on(&sh.split) { cap.w as f32 * 0.5 } else { -1.0 };
        let t = if delay > 0.0 { fg.render(&g, tick - delay, split, on(&sh.vectors)) } else { 1.0 };
        if t > 0.0 && t < 1.0 {
            n_gen += 1;
        }
        let src = if delay > 0.0 { &fg.mid } else { fg.latest() };
        let scale = place.right as f32 - place.left as f32;
        let hr = [16.0, 16.0, hud.rect[0], hud.rect[1]];
        let split_out = if split >= 0.0 && delay > 0.0 { scale * 0.5 } else { -1.0 };
        fg.finish(&g, src, &over.canvas, split_out, 0.6, &hud.tex, hr);
        timer.end(&g);
        unsafe {
            g.ctx.CopyResource(&over.back, &over.canvas.tex);
            over.chain.Present(1, DXGI_PRESENT(0)).ok()?;
        }
        if !over.shown {
            over.place(target);
        }
        n_out += 1;
        if bench {
            let p = now();
            if last_present > 0.0 { sh.gaps.lock().unwrap().push(p - last_present); }
            last_present = p;
        }
        let dt = n - t0;
        if dt >= 0.5 {
            let s = Stats {
                game: n_in as f64 / dt, out: n_out as f64 / dt, gen: n_gen as f64 / dt, hz,
                gpu_ms: timer.ms, delay_ms: delay * 1000.0,
                state: if !gen { "Frame generation is off".into() } else if full { "The game already fills the refresh rate, generation is idle".into() } else { "Running".into() },
            };
            let line = if on(&sh.hud) {
                let smooth = if gen && !full { s.out } else { s.game.min(s.out) };
                let mut l = format!("Game {:.0}  →  screen {:.0} FPS", s.game, smooth);
                if split_out >= 0.0 { l += "   |   left: original, right: generated"; }
                l
            } else { String::new() };
            hud.set(&g, &line, "");
            *sh.stats.lock().unwrap() = s;
            (n_in, n_out, n_gen, t0) = (0, 0, 0, n);
        }
    }
    over.hide();
    Ok(())
}
