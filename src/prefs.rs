//! "Run this game on that card": the same setting as Settings > Display > Graphics.
use crate::gpu::Adapter;
use windows::core::{w, Result, HSTRING};
use windows::Win32::Foundation::*;
use windows::Win32::System::Registry::*;
use windows::Win32::System::Threading::*;
use windows::Win32::UI::WindowsAndMessaging::GetWindowThreadProcessId;

const KEY: windows::core::PCWSTR = w!("Software\\Microsoft\\DirectX\\UserGpuPreferences");

pub fn exe_of(h: isize) -> Option<String> {
    unsafe {
        let mut pid = 0;
        GetWindowThreadProcessId(HWND(h as _), Some(&mut pid));
        let p = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid).ok()?;
        let (mut b, mut n) = ([0u16; 1024], 1024u32);
        let r = QueryFullProcessImageNameW(p, PROCESS_NAME_WIN32, windows::core::PWSTR(b.as_mut_ptr()), &mut n);
        let _ = CloseHandle(p);
        r.ok()?;
        Some(String::from_utf16_lossy(&b[..n as usize]))
    }
}
pub fn get(exe: &str) -> Option<String> {
    let (mut b, mut n) = ([0u16; 512], 1024u32);
    let r = unsafe { RegGetValueW(HKEY_CURRENT_USER, KEY, &HSTRING::from(exe), RRF_RT_REG_SZ, None, Some(b.as_mut_ptr() as _), Some(&mut n)) };
    r.is_ok().then(|| String::from_utf16_lossy(&b[..(n as usize / 2).saturating_sub(1)]))
}
/// None = let Windows choose again. Other keys in the value (AppStatus and so on) are kept.
pub fn set(exe: &str, a: Option<&Adapter>) -> Result<()> {
    let old = get(exe).unwrap_or_default();
    let mut v: String = old.split(';').filter(|s| !s.is_empty() && !s.starts_with("SpecificAdapter=") && !s.starts_with("GpuPreference="))
        .map(|s| format!("{s};")).collect();
    if let Some(a) = a {
        v = format!("SpecificAdapter={:X}&{:X}&{:X};GpuPreference=1073741824;{v}", a.vendor, a.device, a.subsys);
    }
    raw(exe, &v)
}
pub fn raw(exe: &str, v: &str) -> Result<()> {
    let name = HSTRING::from(exe);
    unsafe {
        if v.is_empty() {
            let _ = RegDeleteKeyValueW(HKEY_CURRENT_USER, KEY, &name);
            return Ok(());
        }
        let u: Vec<u16> = v.encode_utf16().chain([0]).collect();
        RegSetKeyValueW(HKEY_CURRENT_USER, KEY, &name, REG_SZ.0, Some(u.as_ptr() as _), u.len() as u32 * 2).ok()
    }
}
/// Two cards with the same IDs: this Windows setting cannot tell them apart.
pub fn twins(l: &[Adapter]) -> bool {
    l.iter().enumerate().any(|(i, a)| l[..i].iter().any(|b| (a.vendor, a.device, a.subsys) == (b.vendor, b.device, b.subsys)))
}
