//! Windows platform helpers: local time, registry theme/autostart, ShellExecute launch,
//! T3 thread URI resolution, Smooth version probing, and desktop Z-order helpers.

use smooth_life_core::compat::SemVer;
use smooth_life_core::date::{Date, DAY};
use std::ffi::OsStr;
use std::os::windows::ffi::OsStrExt;
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use windows::core::{PCWSTR, PWSTR};
use windows::Win32::Foundation::{HWND, RECT};
use windows::Win32::Graphics::Gdi::{
    GetMonitorInfoW, MonitorFromPoint, MONITORINFO, MONITOR_DEFAULTTOPRIMARY,
};
use windows::Win32::System::Registry::{
    RegCloseKey, RegDeleteValueW, RegOpenKeyExW, RegQueryValueExW, RegSetValueExW, HKEY,
    HKEY_CURRENT_USER, KEY_READ, KEY_WRITE, REG_DWORD, REG_SZ,
};
use windows::Win32::System::SystemInformation::GetLocalTime;
use windows::Win32::System::Threading::CREATE_NO_WINDOW;
use windows::Win32::UI::Shell::ShellExecuteW;
use windows::Win32::UI::WindowsAndMessaging::{GetClassNameW, SW_SHOWNORMAL};

const RUN_KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
const RUN_VALUE: &str = "SmoothLife";

pub fn wide(s: &str) -> Vec<u16> {
    OsStr::new(s)
        .encode_wide()
        .chain(std::iter::once(0))
        .collect()
}

pub fn local_now() -> i64 {
    unsafe {
        let st = GetLocalTime();
        let d = Date::new(st.wYear as i32, st.wMonth as u8, st.wDay as u8);
        d.days() * DAY + st.wHour as i64 * 3600 + st.wMinute as i64 * 60 + st.wSecond as i64
    }
}

pub fn local_app_data() -> Option<PathBuf> {
    std::env::var_os("LOCALAPPDATA").map(PathBuf::from)
}

pub fn life_json_path() -> PathBuf {
    let lad = local_app_data();
    let env_over = std::env::var_os("SMOOTH_LIFE_DATA").map(PathBuf::from);
    smooth_life_core::resolve_life_path(lad.as_deref(), env_over.as_deref())
}

pub fn settings_toml_path() -> PathBuf {
    smooth_life_core::resolve_settings_path(local_app_data().as_deref())
}

pub fn smooth_config_path() -> Option<PathBuf> {
    smooth_life_core::smooth_config_path(local_app_data().as_deref())
}

/// Returns `true` when Windows AppsUseLightTheme is 0 (dark mode).
pub fn system_is_dark() -> bool {
    unsafe {
        let sub = wide(r"Software\Microsoft\Windows\CurrentVersion\Themes\Personalize");
        let val = wide("AppsUseLightTheme");
        let mut hkey = HKEY::default();
        if RegOpenKeyExW(
            HKEY_CURRENT_USER,
            PCWSTR(sub.as_ptr()),
            Some(0),
            KEY_READ,
            &mut hkey,
        )
        .is_err()
        {
            return true;
        }
        let mut data: u32 = 0;
        let mut size = std::mem::size_of::<u32>() as u32;
        let mut kind = REG_DWORD;
        let ok = RegQueryValueExW(
            hkey,
            PCWSTR(val.as_ptr()),
            None,
            Some(&mut kind),
            Some(&mut data as *mut u32 as *mut u8),
            Some(&mut size),
        )
        .is_ok();
        let _ = RegCloseKey(hkey);
        if ok {
            data == 0
        } else {
            true
        }
    }
}

/// Probes `%LOCALAPPDATA%\Programs\Smooth\smooth.exe --version` without creating a console window.
pub fn detect_smooth_version() -> Option<SemVer> {
    let exe = local_app_data()?
        .join("Programs")
        .join("Smooth")
        .join("smooth.exe");
    if !exe.exists() {
        return None;
    }
    let out = std::process::Command::new(exe)
        .arg("--version")
        .creation_flags(CREATE_NO_WINDOW.0)
        .output()
        .ok()?;
    let text = String::from_utf8_lossy(&out.stdout);
    SemVer::parse(&text)
}

/// Launches any URL, protocol URI (`vscode://`, `t3code://`, `mailto:`, `obsidian://`), or local path.
pub fn open_target(target: &str) {
    let target = target.trim().to_string();
    if target.is_empty() {
        return;
    }
    std::thread::spawn(move || unsafe {
        let op = wide("open");
        let file = wide(&target);
        let _ = ShellExecuteW(
            None,
            PCWSTR(op.as_ptr()),
            PCWSTR(file.as_ptr()),
            PCWSTR::null(),
            PCWSTR::null(),
            SW_SHOWNORMAL,
        );
    });
}

/// Builds a `t3code://threads/{env}/{thread}` link when T3 Code's local `environment-id` exists.
pub fn t3_thread_uri(thread_id: &str) -> Option<String> {
    let root = std::env::var_os("T3CODE_HOME")
        .map(PathBuf::from)
        .or_else(|| Some(PathBuf::from(std::env::var_os("USERPROFILE")?).join(".t3")))?;
    let env_id = std::fs::read_to_string(root.join("userdata").join("environment-id")).ok()?;
    let env_id = env_id.trim();
    if env_id.is_empty() {
        return None;
    }
    Some(format!(
        "t3code://threads/{}/{}",
        encode_seg(env_id),
        encode_seg(thread_id.trim())
    ))
}

fn encode_seg(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for b in s.bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                out.push(b as char)
            }
            _ => out.push_str(&format!("%{b:02X}")),
        }
    }
    out
}

/// Checks whether a window handle belongs to the Windows desktop shell (`Progman` or `WorkerW`),
/// used to keep the desktop widget visible immediately after `Win+D` / Show Desktop.
pub fn is_desktop_window(hwnd: HWND) -> bool {
    if hwnd.0.is_null() {
        return false;
    }
    unsafe {
        let mut buf = [0u16; 64];
        let n = GetClassNameW(hwnd, &mut buf) as usize;
        if n == 0 {
            return false;
        }
        let name = String::from_utf16_lossy(&buf[..n]);
        name == "Progman" || name == "WorkerW"
    }
}

/// Returns the monitor work area containing `(x, y)` (falling back to the primary monitor).
pub fn monitor_work_area(x: i32, y: i32) -> RECT {
    unsafe {
        let pt = windows::Win32::Foundation::POINT { x, y };
        let hmon = MonitorFromPoint(pt, MONITOR_DEFAULTTOPRIMARY);
        let mut info = MONITORINFO {
            cbSize: std::mem::size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        if GetMonitorInfoW(hmon, &mut info).as_bool() {
            info.rcWork
        } else {
            RECT {
                left: 0,
                top: 0,
                right: 1920,
                bottom: 1040,
            }
        }
    }
}

/// Clamps a `(x, y)` top-left window coordinate so the panel stays inside its monitor's work area.
pub fn clamp_to_monitor(x: i32, y: i32, w: i32, h: i32) -> (i32, i32) {
    let work = monitor_work_area(x + w / 2, y + h / 2);
    let margin = 12;
    let min_x = work.left + margin;
    let max_x = (work.right - w - margin).max(min_x);
    let min_y = work.top + margin;
    let max_y = (work.bottom - h - margin).max(min_y);
    (x.clamp(min_x, max_x), y.clamp(min_y, max_y))
}

pub fn default_dock_pos(w: i32, h: i32) -> (i32, i32) {
    let work = monitor_work_area(0, 0);
    let x = (work.right - w - 28).max(work.left + 16);
    let y = work.top + 28;
    clamp_to_monitor(x, y, w, h)
}

pub fn autostart_enabled() -> bool {
    unsafe {
        let sub = wide(RUN_KEY);
        let val = wide(RUN_VALUE);
        let mut hkey = HKEY::default();
        if RegOpenKeyExW(
            HKEY_CURRENT_USER,
            PCWSTR(sub.as_ptr()),
            Some(0),
            KEY_READ,
            &mut hkey,
        )
        .is_err()
        {
            return false;
        }
        let ok = RegQueryValueExW(hkey, PCWSTR(val.as_ptr()), None, None, None, None).is_ok();
        let _ = RegCloseKey(hkey);
        ok
    }
}

pub fn set_autostart(enable: bool, exe_path: &Path) -> bool {
    unsafe {
        let sub = wide(RUN_KEY);
        let val = wide(RUN_VALUE);
        let mut hkey = HKEY::default();
        if RegOpenKeyExW(
            HKEY_CURRENT_USER,
            PCWSTR(sub.as_ptr()),
            Some(0),
            KEY_WRITE,
            &mut hkey,
        )
        .is_err()
        {
            return false;
        }
        let res = if enable {
            let cmd = format!("\"{}\"", exe_path.display());
            let w = wide(&cmd);
            let bytes = std::slice::from_raw_parts(w.as_ptr() as *const u8, w.len() * 2);
            RegSetValueExW(hkey, PCWSTR(val.as_ptr()), Some(0), REG_SZ, Some(bytes)).is_ok()
        } else {
            RegDeleteValueW(hkey, PCWSTR(val.as_ptr())).is_ok()
        };
        let _ = RegCloseKey(hkey);
        res
    }
}

pub fn copy_clipboard_text() -> Option<String> {
    use windows::Win32::Foundation::HGLOBAL;
    use windows::Win32::System::DataExchange::{CloseClipboard, GetClipboardData, OpenClipboard};
    use windows::Win32::System::Memory::{GlobalLock, GlobalUnlock};
    const CF_UNICODETEXT: u32 = 13;
    unsafe {
        if OpenClipboard(None).is_err() {
            return None;
        }
        let mut out = None;
        if let Ok(h) = GetClipboardData(CF_UNICODETEXT) {
            let ptr = GlobalLock(HGLOBAL(h.0)) as *const u16;
            if !ptr.is_null() {
                let mut len = 0usize;
                while *ptr.add(len) != 0 && len < 4096 {
                    len += 1;
                }
                let slice = std::slice::from_raw_parts(ptr, len);
                out = Some(String::from_utf16_lossy(slice));
                let _ = GlobalUnlock(HGLOBAL(h.0));
            }
        }
        let _ = CloseClipboard();
        out
    }
}

/// Helper to read `PWSTR` safely if needed.
#[allow(dead_code)]
pub fn pwstr_null() -> PWSTR {
    PWSTR::null()
}
