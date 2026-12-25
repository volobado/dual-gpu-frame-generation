//! Control without a window: hotkeys, tray, autostart, last profile.
use crate::{engine::*, gpu::*, prefs};
use std::path::PathBuf;
use std::sync::{atomic::*, Arc, Mutex, OnceLock};
use windows::core::{w, BOOL, HSTRING, PCWSTR};
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Dwm::*;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Registry::*;
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::Shell::*;
use windows::Win32::UI::WindowsAndMessaging::*;

pub const APP: &str = "DualGPU";

pub struct Win { pub h: isize, pub title: String }

extern "system" fn each(h: HWND, l: LPARAM) -> BOOL {
    unsafe {
        let v = &mut *(l.0 as *mut Vec<Win>);
        let ex = GetWindowLongPtrW(h, GWL_EXSTYLE) as u32;
        let (mut cloak, mut pid) = (0u32, 0u32);
        let _ = DwmGetWindowAttribute(h, DWMWA_CLOAKED, &mut cloak as *mut _ as _, 4);
        GetWindowThreadProcessId(h, Some(&mut pid));
        if IsWindowVisible(h).as_bool() && cloak == 0 && ex & WS_EX_TOOLWINDOW.0 == 0 && pid != std::process::id() {
            let mut b = [0u16; 200];
            let n = GetWindowTextW(h, &mut b);
            let t = String::from_utf16_lossy(&b[..n as usize]);
            if n > 0 && t != "Program Manager" { v.push(Win { h: h.0 as isize, title: t }); }
        }
    }
    true.into()
}
pub fn windows_list() -> Vec<Win> {
    let mut v = vec![];
    unsafe { let _ = EnumWindows(Some(each), LPARAM(&mut v as *mut _ as isize)); }
    v
}

pub struct Core {
    pub cards: Vec<Adapter>,
    pub game_card: usize,
    pub fg_card: usize,
    pub scene_card: usize,
    pub load: u32,
    pub wins: Vec<Win>,
    pub target: isize,
    pub game_exe: String, // game from the last profile
    pub auto: bool,       // turn on by itself when that game runs
    pub sh: Arc<Shared>,
    pub scene: Option<std::process::Child>,
    pub note: String,
    pub keys_bad: bool,
    thread: Option<std::thread::JoinHandle<()>>,
    off_for: isize, // turned off by hand for this window: do not turn on again
    saved: String,
    quit: bool,
}

pub fn data_dir() -> PathBuf {
    PathBuf::from(std::env::var("LOCALAPPDATA").unwrap_or_default()).join(APP)
}
fn card_id(a: &Adapter) -> String {
    format!("{:X}:{:X}:{:X}:{}", a.vendor, a.device, a.subsys, a.pci.map_or(0, |p| p[0]))
}

impl Core {
    pub fn new() -> Core {
        let cards = adapters();
        let show = cards.iter().position(|a| a.display).unwrap_or(0);
        let other = (0..cards.len()).find(|&i| i != show && cards[i].vendor == cards[show].vendor)
            .or_else(|| (0..cards.len()).find(|&i| i != show)).unwrap_or(show);
        let sh = Arc::new(Shared::default());
        sh.gen.store(true, Ordering::Relaxed);
        sh.hud.store(true, Ordering::Relaxed);
        let mut c = Core {
            cards, game_card: other, fg_card: show, scene_card: other, load: 48, wins: windows_list(), target: 0,
            game_exe: String::new(), auto: false, sh,
            scene: None, note: String::new(), keys_bad: false, thread: None, off_for: 0, saved: String::new(), quit: false,
        };
        c.load_profile();
        c
    }
    fn flags(&self) -> [(&'static str, &AtomicBool); 5] {
        [("generation", &self.sh.gen), ("compare", &self.sh.split), ("upscale", &self.sh.upscale), ("counter", &self.sh.hud), ("motion", &self.sh.vectors)]
    }
    fn load_profile(&mut self) {
        let Ok(s) = std::fs::read_to_string(data_dir().join("settings.json")) else { return };
        let Ok(v) = serde_json::from_str::<serde_json::Value>(&s) else { return };
        for (k, a) in self.flags() {
            if let Some(b) = v[k].as_bool() { a.store(b, Ordering::Relaxed); }
        }
        let card = |k: &str, old: usize| self.cards.iter().position(|a| v[k] == card_id(a)).unwrap_or(old);
        (self.fg_card, self.game_card, self.scene_card) = (card("fg_card", self.fg_card), card("game_card", self.game_card), card("scene_card", self.scene_card));
        self.load = v["scene_load"].as_u64().unwrap_or(48).clamp(1, 90) as u32;
        self.game_exe = v["game"].as_str().unwrap_or("").into();
        self.auto = v["auto"].as_bool().unwrap_or(false);
    }
    /// Write the file only when something changed.
    pub fn save(&mut self) {
        let mut v = serde_json::json!({
            "fg_card": card_id(&self.cards[self.fg_card]), "game_card": card_id(&self.cards[self.game_card]), "scene_card": card_id(&self.cards[self.scene_card]),
            "scene_load": self.load, "game": self.game_exe, "auto": self.auto,
        });
        for (k, a) in self.flags() { v[k] = a.load(Ordering::Relaxed).into(); }
        let s = serde_json::to_string_pretty(&v).unwrap();
        if s != self.saved && std::fs::create_dir_all(data_dir()).is_ok() && std::fs::write(data_dir().join("settings.json"), &s).is_ok() {
            self.saved = s;
        }
    }
    pub fn running(&self) -> bool {
        self.sh.running.load(Ordering::SeqCst)
    }
    fn off(&mut self) {
        self.sh.stop.store(true, Ordering::SeqCst);
        if let Some(t) = self.thread.take() { let _ = t.join(); }
    }
    fn on(&mut self) {
        self.off();
        self.note.clear();
        self.thread = Some(start(self.target, self.cards[self.fg_card].clone(), self.sh.clone(), false));
    }
    pub fn toggle(&mut self) {
        if self.running() {
            self.off_for = self.target;
            self.off();
        } else if self.target != 0 {
            self.off_for = 0;
            self.on();
        } else {
            self.note = "Select the game window first".into();
        }
    }
    pub fn run_scene(&mut self) {
        let r = std::process::Command::new(std::env::current_exe().unwrap())
            .args(["--scene", &self.scene_card.to_string(), &self.load.to_string(), "0", "1600", "900"]).spawn();
        match r { Ok(c) => self.scene = Some(c), Err(e) => self.note = e.to_string() }
    }
    /// Once a second, even while the panel is hidden.
    fn tick(&mut self) {
        if self.quit { return; }
        self.wins = windows_list();
        let on = self.running();
        if !on && !self.wins.iter().any(|w| w.h == self.target) { self.target = 0; }
        if self.scene.as_mut().is_some_and(|c| !matches!(c.try_wait(), Ok(None))) { self.scene = None; }
        if self.target == 0 && self.scene.is_some() {
            if let Ok(h) = unsafe { FindWindowW(w!("DualGpuScene"), None) } { self.target = h.0 as isize; }
        }
        if self.target == 0 && !self.game_exe.is_empty() {
            if let Some(w) = self.wins.iter().find(|w| prefs::exe_of(w.h).is_some_and(|e| e.eq_ignore_ascii_case(&self.game_exe))) { self.target = w.h; }
        }
        if self.target != 0 {
            if let Some(e) = prefs::exe_of(self.target) {
                let me = std::env::current_exe().map(|p| p.display().to_string()).unwrap_or_default();
                if !e.eq_ignore_ascii_case(&me) { self.game_exe = e; }
            }
        }
        let front = unsafe { GetForegroundWindow() }.0 as isize;
        if self.auto && !on && self.target != 0 && front == self.target && self.off_for != self.target
            && self.scene.is_none() && covers_monitor(self.target) {
            self.on();
        }
        self.save();
    }
    pub fn shutdown(&mut self) {
        self.quit = true;
        self.off();
        self.save();
        if let Some(c) = &mut self.scene { let _ = c.kill(); }
        unsafe { let _ = Shell_NotifyIconW(NIM_DELETE, &icon_data("")); }
    }
}

/// Turn on automatically only over a full-screen game, not over its launcher.
fn covers_monitor(h: isize) -> bool {
    let h = HWND(h as _);
    let m = refresh(h).1;
    crate::capture::client_rect(h).is_some_and(|r| r.left <= m.left && r.top <= m.top && r.right >= m.right && r.bottom >= m.bottom)
}

const RUN: PCWSTR = w!("Software\\Microsoft\\Windows\\CurrentVersion\\Run");
fn run_line() -> String {
    format!("\"{}\" --tray", std::env::current_exe().map(|p| p.display().to_string()).unwrap_or_default())
}
pub fn autostart() -> bool {
    let (mut b, mut n) = ([0u16; 1024], 2048u32);
    let r = unsafe { RegGetValueW(HKEY_CURRENT_USER, RUN, &HSTRING::from(APP), RRF_RT_REG_SZ, None, Some(b.as_mut_ptr() as _), Some(&mut n)) };
    r.is_ok() && String::from_utf16_lossy(&b[..(n as usize / 2).saturating_sub(1)]).eq_ignore_ascii_case(&run_line())
}
pub fn set_autostart(on: bool) -> windows::core::Result<()> {
    unsafe {
        if on {
            let u: Vec<u16> = run_line().encode_utf16().chain([0]).collect();
            RegSetKeyValueW(HKEY_CURRENT_USER, RUN, &HSTRING::from(APP), REG_SZ.0, Some(u.as_ptr() as _), u.len() as u32 * 2).ok()
        } else {
            let r = RegDeleteKeyValueW(HKEY_CURRENT_USER, RUN, &HSTRING::from(APP));
            if r == ERROR_FILE_NOT_FOUND { Ok(()) } else { r.ok() }
        }
    }
}

// ---- Control thread. Never touch the panel window while holding the Core lock: that would deadlock.
static CORE: OnceLock<Arc<Mutex<Core>>> = OnceLock::new();
static REPAINT: OnceLock<Box<dyn Fn() + Send + Sync>> = OnceLock::new();
pub static HIDE_ONCE: AtomicBool = AtomicBool::new(false); // start in the tray
static TRAY: AtomicIsize = AtomicIsize::new(0);
static RESTART: AtomicU32 = AtomicU32::new(0);
const WM_TRAY: u32 = WM_APP + 1;
const OPEN: usize = 1;
const POWER: usize = 2;
const BOOT: usize = 3;
const EXIT: usize = 4;

fn panel() -> Option<HWND> {
    unsafe extern "system" fn f(h: HWND, l: LPARAM) -> BOOL {
        let (mut pid, mut b) = (0, [0u16; 32]);
        GetWindowThreadProcessId(h, Some(&mut pid));
        let n = GetClassNameW(h, &mut b);
        if pid == std::process::id() && String::from_utf16_lossy(&b[..n as usize]) == "Window Class" {
            *(l.0 as *mut Option<HWND>) = Some(h);
            return false.into();
        }
        true.into()
    }
    let mut r: Option<HWND> = None;
    unsafe { let _ = EnumWindows(Some(f), LPARAM(&mut r as *mut _ as isize)); }
    r
}
pub fn reveal(h: HWND) {
    unsafe {
        let _ = ShowWindow(h, SW_SHOW);
        if IsIconic(h).as_bool() { let _ = ShowWindow(h, SW_RESTORE); }
        let _ = SetForegroundWindow(h);
    }
}
fn repaint() {
    if let Some(f) = REPAINT.get() { f(); }
}

fn icon_data(tip: &str) -> NOTIFYICONDATAW {
    let mut d = NOTIFYICONDATAW {
        cbSize: std::mem::size_of::<NOTIFYICONDATAW>() as u32, hWnd: HWND(TRAY.load(Ordering::SeqCst) as _), uID: 1,
        uFlags: NIF_ICON | NIF_MESSAGE | NIF_TIP, uCallbackMessage: WM_TRAY, ..Default::default()
    };
    for (a, b) in d.szTip.iter_mut().zip(tip.encode_utf16().take(127)) { *a = b; }
    unsafe {
        if let Ok(i) = GetModuleHandleW(None) {
            let s = GetSystemMetrics(SM_CXSMICON);
            if let Ok(h) = LoadImageW(Some(i.into()), PCWSTR(1 as _), IMAGE_ICON, s, s, LR_SHARED) { d.hIcon = HICON(h.0); }
        }
    }
    d
}

unsafe extern "system" fn tray_proc(h: HWND, m: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    let Some(core) = CORE.get() else { return DefWindowProcW(h, m, w, l) };
    let power = || { core.lock().unwrap().toggle(); repaint(); };
    match m {
        WM_TIMER if w.0 == 1 => {
            // The minimize button sends the panel to the tray.
            if let Some(p) = panel() {
                if IsWindowVisible(p).as_bool() && (IsIconic(p).as_bool() || HIDE_ONCE.swap(false, Ordering::SeqCst)) { let _ = ShowWindow(p, SW_HIDE); }
            }
        }
        WM_TIMER => {
            let on = { let mut c = core.lock().unwrap(); c.tick(); c.running() };
            static LAST: AtomicU32 = AtomicU32::new(9);
            if LAST.swap(on as u32, Ordering::Relaxed) != on as u32 {
                let _ = Shell_NotifyIconW(NIM_MODIFY, &icon_data(if on { "DualGPU: on" } else { "DualGPU: off" }));
            }
            repaint();
        }
        WM_HOTKEY => {
            match w.0 {
                1 => {
                    // The hotkey picks the active window by itself.
                    let f = GetForegroundWindow();
                    let mut pid = 0;
                    GetWindowThreadProcessId(f, Some(&mut pid));
                    let mut c = core.lock().unwrap();
                    if !c.running() && pid != 0 && pid != std::process::id() { c.target = f.0 as isize; }
                    c.toggle();
                }
                2 => { core.lock().unwrap().sh.split.fetch_xor(true, Ordering::Relaxed); }
                _ => {}
            }
            repaint();
        }
        WM_TRAY if l.0 as u32 == WM_LBUTTONUP => { if let Some(p) = panel() { reveal(p); } }
        WM_TRAY if l.0 as u32 == WM_RBUTTONUP => {
            let on = core.lock().unwrap().running();
            let Ok(menu) = CreatePopupMenu() else { return LRESULT(0) };
            let add = |id: usize, t: &str, on: bool| { let _ = AppendMenuW(menu, if on { MF_STRING | MF_CHECKED } else { MF_STRING }, id, &HSTRING::from(t)); };
            add(OPEN, "Open", false);
            add(POWER, if on { "Turn off" } else { "Turn on" }, false);
            add(BOOT, "Start with Windows", autostart());
            add(EXIT, "Exit", false);
            let _ = SetMenuDefaultItem(menu, OPEN as u32, 0);
            let mut p = POINT::default();
            let _ = GetCursorPos(&mut p);
            let _ = SetForegroundWindow(h);
            let id = TrackPopupMenu(menu, TPM_RETURNCMD | TPM_NONOTIFY | TPM_RIGHTBUTTON, p.x, p.y, None, h, None).0 as usize;
            let _ = DestroyMenu(menu);
            match id {
                OPEN => if let Some(p) = panel() { reveal(p); },
                POWER => power(),
                BOOT => { let _ = set_autostart(!autostart()); }
                EXIT => { core.lock().unwrap().shutdown(); std::process::exit(0); }
                _ => {}
            }
        }
        _ if m != 0 && m == RESTART.load(Ordering::Relaxed) => { let _ = Shell_NotifyIconW(NIM_ADD, &icon_data(APP)); } // Explorer was restarted
        _ => return DefWindowProcW(h, m, w, l),
    }
    LRESULT(0)
}

pub fn spawn_control(core: Arc<Mutex<Core>>, paint: impl Fn() + Send + Sync + 'static) {
    let _ = CORE.set(core.clone());
    let _ = REPAINT.set(Box::new(paint));
    std::thread::spawn(move || unsafe {
        let Ok(inst) = GetModuleHandleW(None) else { return };
        let wc = WNDCLASSW { lpfnWndProc: Some(tray_proc), hInstance: inst.into(), lpszClassName: w!("DualGpuTray"), ..Default::default() };
        RegisterClassW(&wc);
        let Ok(h) = CreateWindowExW(WS_EX_TOOLWINDOW, w!("DualGpuTray"), w!(""), WS_POPUP, 0, 0, 0, 0, None, None, Some(inst.into()), None) else { return };
        TRAY.store(h.0 as isize, Ordering::SeqCst);
        RESTART.store(RegisterWindowMessageW(w!("TaskbarCreated")), Ordering::Relaxed);
        let _ = Shell_NotifyIconW(NIM_ADD, &icon_data(APP));
        let keys = [
            (1, 'G'), (2, 'B'),
        ];
        for (i, c) in keys {
            if RegisterHotKey(Some(h), i, MOD_CONTROL | MOD_ALT | MOD_NOREPEAT, c as u32).is_err() { core.lock().unwrap().keys_bad = true; }
        }
        SetTimer(Some(h), 1, 50, None);
        SetTimer(Some(h), 2, 1000, None);
        let mut m = MSG::default();
        while GetMessageW(&mut m, None, 0, 0).as_bool() {
            let _ = TranslateMessage(&m);
            DispatchMessageW(&m);
        }
    });
}
