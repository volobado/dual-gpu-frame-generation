#![windows_subsystem = "windows"]
mod capture;
mod core;
mod engine;
mod faq;
mod fg;
mod gpu;
mod hud;
mod prefs;
mod scene;
mod ui;

use engine::*;
use std::sync::{atomic::Ordering, Arc};
use windows::Win32::UI::HiDpi::*;
use windows::Win32::UI::WindowsAndMessaging::*;

/// Debugging: address and module of a crash.
unsafe extern "system" fn crashed(p: *const windows::Win32::System::Diagnostics::Debug::EXCEPTION_POINTERS) -> i32 {
    use windows::Win32::System::{LibraryLoader::*, Threading::GetCurrentThreadId};
    let r = &*(*p).ExceptionRecord;
    let mut frames = [std::ptr::null_mut(); 40];
    let n = windows::Win32::System::Diagnostics::Debug::RtlCaptureStackBackTrace(0, &mut frames, None);
    eprintln!("CRASH {:x} thread {} params {:x?}", r.ExceptionCode.0, GetCurrentThreadId(), &r.ExceptionInformation[..2]);
    for a in std::iter::once(r.ExceptionAddress).chain(frames[..n as usize].iter().copied()) {
        let mut m = Default::default();
        let _ = GetModuleHandleExW(GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS | GET_MODULE_HANDLE_EX_FLAG_UNCHANGED_REFCOUNT, windows::core::PCWSTR(a as _), &mut m);
        let mut b = [0u16; 260];
        let k = GetModuleFileNameW(Some(m), &mut b);
        eprintln!("  {}+{:x}", String::from_utf16_lossy(&b[..k as usize]).rsplit('\\').next().unwrap(), (a as usize).wrapping_sub(m.0 as usize));
    }
    1
}

fn main() {
    unsafe { windows::Win32::System::Diagnostics::Debug::SetUnhandledExceptionFilter(Some(crashed)) };
    unsafe { let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2); }
    let a: Vec<String> = std::env::args().skip(1).collect();
    let num = |i: usize, d: f64| a.get(i).and_then(|s| s.parse::<f64>().ok()).unwrap_or(d);
    match a.first().map(|s| s.as_str()) {
        // --scene <gpu|auto> <load> <FPS cap> <width> <height> [hidden] [seconds]
        Some("--scene") => {
            let gpu = a.get(1).and_then(|s| s.parse().ok());
            let r = scene::run(gpu, num(2, 1.0) as u32, num(3, 0.0), num(4, 1600.0) as i32, num(5, 900.0) as i32, a.get(6).is_some_and(|s| s == "hidden"), num(7, 0.0));
            if let Err(e) = r { eprintln!("scene: {e}"); std::process::exit(1); }
        }
        Some("--bench") => bench(&a),
        Some("--shots") => { if let Err(e) = shots() { eprintln!("shots: {e}"); std::process::exit(1); } }
        Some("--quality") => { if let Err(e) = quality() { eprintln!("quality: {e}"); std::process::exit(1); } }
        Some("--list") => for (i, a) in gpu::adapters().iter().enumerate() {
            println!("{i}: {} display={} {:04x}:{:04x} {:08x} pci={:?}", a.name, a.display, a.vendor, a.device, a.subsys, a.pci);
        },
        Some("--autostart") => println!("{:?} {}", core::set_autostart(a.get(1).is_some_and(|s| s == "on")), core::autostart()),
        // --which: which card Windows gives this program, asked in different ways
        Some("--which") => unsafe {
            use windows::{core::Interface, Win32::Graphics::{Direct3D::*, Direct3D11::*, Dxgi::*}};
            let id = |a: IDXGIAdapter1| a.GetDesc1().map(|d| format!("{:04x}", d.DeviceId)).unwrap_or_default();
            let f: IDXGIFactory6 = gpu::factory().unwrap().cast().unwrap();
            let mut d: Option<ID3D11Device> = None;
            let _ = D3D11CreateDevice(None, D3D_DRIVER_TYPE_HARDWARE, Default::default(), Default::default(), None, D3D11_SDK_VERSION, Some(&mut d), None, None);
            let def: IDXGIAdapter1 = d.unwrap().cast::<IDXGIDevice>().unwrap().GetAdapter().unwrap().cast().unwrap();
            println!("Enum0={} unspecified={} high={} default={}", id(f.EnumAdapters1(0).unwrap()),
                id(f.EnumAdapterByGpuPreference(0, DXGI_GPU_PREFERENCE_UNSPECIFIED).unwrap()), id(f.EnumAdapterByGpuPreference(0, DXGI_GPU_PREFERENCE_HIGH_PERFORMANCE).unwrap()), id(def));
        },
        // --raw <string>: write the preference as is (debugging)
        Some("--raw") => { let me = std::env::current_exe().unwrap().display().to_string(); println!("{me} {:?}", prefs::raw(&me, &a[1])); }
        // --prefer <gpu|off>: try the Windows preference on this program itself
        Some("--prefer") => {
            let me = std::env::current_exe().unwrap().display().to_string();
            let l = gpu::adapters();
            let r = prefs::set(&me, a.get(1).and_then(|s| s.parse::<usize>().ok()).and_then(|i| l.get(i)));
            println!("{r:?} {:?}", prefs::get(&me));
        }
        _ => ui::run(),
    }
}

/// --bench <game gpu> <generation gpu|none> <load> <FPS cap> <seconds> [width height] [show]
fn bench(a: &[String]) {
    use std::io::{BufRead, BufReader};
    let num = |i: usize, d: f64| a.get(i).and_then(|s| s.parse::<f64>().ok()).unwrap_or(d);
    let (secs, w, h) = (num(5, 8.0), num(6, 2560.0), num(7, 1440.0));
    let vis = if a.get(8).is_some_and(|s| s == "show") { "show" } else { "hidden" };
    let mut ch = std::process::Command::new(std::env::current_exe().unwrap())
        .args(["--scene", &a[1], &a[3], &a[4], &w.to_string(), &h.to_string(), vis, &(secs + 5.0).to_string()])
        .stdout(std::process::Stdio::piped()).spawn().unwrap();
    let out = BufReader::new(ch.stdout.take().unwrap());
    let fps = std::thread::spawn(move || out.lines().map_while(Result::ok).filter_map(|l| l.strip_prefix("FPS ")?.parse::<f64>().ok()).collect::<Vec<_>>());
    std::thread::sleep(std::time::Duration::from_millis(1500));
    let t0 = std::time::Instant::now();
    gpu::flow_code();
    println!("shaders in {:.2} s", t0.elapsed().as_secs_f32());
    let list = gpu::adapters();
    let sh = Arc::new(Shared::default());
    let gen = a[2].parse::<usize>().ok();
    let mut st = Stats::default();
    let mut z = String::new();
    if let Some(i) = gen {
        let hwnd = unsafe { FindWindowW(windows::core::w!("DualGpuScene"), None) }.unwrap_or_default();
        sh.gen.store(true, Ordering::Relaxed);
        sh.hud.store(true, Ordering::Relaxed);
        let flag = |f: &str| a.iter().any(|x| x == f);
        sh.upscale.store(flag("upscale"), Ordering::Relaxed);
        sh.split.store(flag("split"), Ordering::Relaxed);
        let t = engine::start(hwnd.0 as isize, list[i].clone(), sh.clone(), true);
        std::thread::sleep(std::time::Duration::from_secs_f64(secs));
        st = sh.stats.lock().unwrap().clone();
        unsafe {
            if let Ok(o) = FindWindowW(windows::core::w!("DualGpuOverlay"), None) {
                // The overlay must be above the game; count visible windows between them.
                let (mut n, mut c) = (0, GetWindow(o, GW_HWNDNEXT).ok());
                while let Some(x) = c {
                    if x == hwnd { break; }
                    if IsWindowVisible(x).as_bool() { n += 1; }
                    c = GetWindow(x, GW_HWNDNEXT).ok();
                }
                z = format!("  overlay above game={} visible windows between={n}", c.is_some());
            }
        }
        sh.stop.store(true, Ordering::SeqCst);
        let _ = t.join();
    }
    let _ = ch.wait();
    let v = fps.join().unwrap();
    let v = &v[v.len().min(3)..];
    let game = v.iter().sum::<f64>() / v.len().max(1) as f64;
    let mut g = sh.gaps.lock().unwrap().clone();
    g.drain(..g.len().min(60));
    g.sort_by(|a, b| a.total_cmp(b));
    let q = |p: f64| g.get(((g.len() as f64 - 1.0) * p).max(0.0) as usize).copied().unwrap_or(0.0) * 1000.0;
    println!(
        "RESULT game={} generation={} | game {game:.1} fps, captured {:.1}, screen {:.1} (generated {:.1}) at {} Hz | GPU {:.2} ms, latency {:.1} ms, interval p50 {:.1} p99 {:.1} ms | {}{z}",
        list[a[1].parse::<usize>().unwrap_or(0)].name, gen.map(|i| list[i].name.as_str()).unwrap_or("none"), st.game, st.out, st.gen, st.hz, st.gpu_ms, st.delay_ms, q(0.5), q(0.99), st.state
    );
}

/// Off-screen quality: shift a known picture and compare the generated midpoint with the real one.
fn shots() -> windows::core::Result<()> {
    use gpu::*;
    let (w, h) = (1280u32, 720u32);
    std::fs::create_dir_all("shots").ok();
    for a in adapters() {
        let g = Gpu::new(&a)?;
        for (name, dx, dy) in [("still", 0i32, 0i32), ("slow", 8, 2), ("fast", 48, 12), ("jump", 120, 0)] {
            let img = |k: f32| -> Vec<u8> {
                let (ox, oy) = (dx as f32 * k, dy as f32 * k);
                let mut v = Vec::with_capacity((w * h * 4) as usize);
                for y in 0..h { for x in 0..w {
                    let hud = (30..330).contains(&x) && (30..80).contains(&y);
                    let (px, py) = if hud { (x as f32 * 3.0, y as f32 * 3.0) } else { (x as f32 - ox + 500.0, y as f32 - oy + 500.0) };
                    let f = |a: f32, b: f32, s: f32| ((px * a + s).sin() * (py * b + s * 2.0).sin() * 0.5 + 0.5) * 0.4;
                    let cell = (((px / 37.0).floor() * 12.9 + (py / 29.0).floor() * 78.2).sin() * 43758.5).fract().abs() * 0.6;
                    v.extend([((cell + f(0.05, 0.07, 1.0)) * 255.0) as u8, ((cell * 0.8 + f(0.03, 0.02, 2.0)) * 255.0) as u8, ((cell * 0.5 + f(0.09, 0.04, 3.0)) * 255.0) as u8, 255]);
                } }
                v
            };
            let mut f = fg::Fg::new(&g, w, h)?;
            for (k, t) in [(0.0, 1.0), (1.0, 1.02)] {
                let d = img(k);
                unsafe { g.ctx.UpdateSubresource(&f.input().tex, 0, None, d.as_ptr() as _, w * 4, 0) };
                f.commit(&g, t, true);
            }
            f.render(&g, 1.01, -1.0, false);
            let got = g.read(&f.mid)?;
            let (want, i0) = (img(0.5), img(0.0));
            // BGRA in, RGBA out; measure the error in the middle and separately on the "UI".
            let err = |p: &dyn Fn(usize, usize) -> u8, x0: u32, x1: u32, y0: u32, y1: u32| {
                let (mut s, mut n) = (0.0, 0.0);
                for y in y0..y1 { for x in x0..x1 { let i = ((y * w + x) * 4) as usize; for c in 0..3 { s += (p(i, c) as f64 - want[i + c] as f64).abs(); n += 1.0; } } }
                s / n
            };
            let gen = |i: usize, c: usize| got[i + 2 - c];
            let rep = |i: usize, c: usize| i0[i + c];
            println!("{} {name} ({dx},{dy}): generation error {:.2} of 255, repeating the frame {:.2}; UI {:.2}",
                a.name, err(&gen, 160, 1120, 120, 600), err(&rep, 160, 1120, 120, 600), err(&gen, 34, 326, 34, 76));
            if a.display { let _ = image::save_buffer(format!("shots/{dx}.png"), &got, w, h, image::ExtendedColorType::Rgba8); }
        }
    }
    Ok(())
}

/// 3D scene with occlusions: generated midpoint against the real frame.
fn quality() -> windows::core::Result<()> {
    use gpu::*;
    let (w, h) = (2560u32, 1440u32);
    std::fs::create_dir_all("shots").ok();
    let l = adapters();
    let g = Gpu::new(l.iter().find(|a| a.display).unwrap_or(&l[0]))?;
    let psnr = |a: &[u8], b: &[u8]| {
        let s: f64 = a.chunks_exact(4).zip(b.chunks_exact(4)).map(|(x, y)| (0..3).map(|c| (x[c] as f64 - y[c] as f64).powi(2)).sum::<f64>()).sum();
        10.0 * (255.0 * 255.0 / (s / (a.len() as f64 * 0.75)).max(1e-9)).log10()
    };
    for (i, at) in [1.0f32, 2.0, 3.3, 5.1].into_iter().enumerate() {
        let dt = 1.0 / 37.0;
        let v = scene::frames(&g, w, h, &[at, at + dt / 2.0, at + dt])?;
        let mut f = fg::Fg::new(&g, w, h)?;
        for (k, t) in [(0, 1.0), (2, 1.02)] {
            let d: Vec<u8> = v[k].chunks_exact(4).flat_map(|p| [p[2], p[1], p[0], 255]).collect();
            unsafe { g.ctx.UpdateSubresource(&f.input().tex, 0, None, d.as_ptr() as _, w * 4, 0) };
            f.commit(&g, t, true);
        }
        f.render(&g, 1.01, -1.0, false);
        let got = g.read(&f.mid)?;
        let blend: Vec<u8> = v[0].iter().zip(&v[2]).map(|(a, b)| ((*a as u16 + *b as u16) / 2) as u8).collect();
        println!("t={at}: generated {:.1} dB, repeated frame {:.1} dB, plain blend {:.1} dB", psnr(&got, &v[1]), psnr(&v[0], &v[1]), psnr(&blend, &v[1]));
        let _ = image::save_buffer(format!("shots/scene{i}_gen.png"), &got, w, h, image::ExtendedColorType::Rgba8);
        let _ = image::save_buffer(format!("shots/scene{i}_real.png"), &v[1], w, h, image::ExtendedColorType::Rgba8);
    }
    Ok(())
}
