//! Which app a window belongs to, for grouping its taskbar button, and
//! what that app is called.

use std::collections::HashMap;

use windows::core::{PCWSTR, PWSTR};
use windows::Win32::Foundation::{CloseHandle, HWND};
use windows::Win32::Storage::EnhancedStorage::PKEY_AppUserModel_ID;
use windows::Win32::Storage::FileSystem::{GetFileVersionInfoSizeW, GetFileVersionInfoW, VerQueryValueW};
use windows::Win32::Storage::Packaging::Appx::GetApplicationUserModelId;
use windows::Win32::System::Com::CoTaskMemFree;
use windows::Win32::System::Com::StructuredStorage::{PropVariantClear, PropVariantToStringAlloc};
use windows::Win32::System::Threading::{OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION};
use windows::Win32::UI::Shell::PropertiesSystem::{IPropertyStore, SHGetPropertyStoreForWindow};
use windows::Win32::UI::WindowsAndMessaging::GetWindowThreadProcessId;

use wex_core::config::PinnedApp;
use wex_core::taskbar::app_key;
use wex_win::icons::{resolve_program, window_exe};
use wex_win::util::{expand_env, wide};

/// The AppUserModelID a window declares, or that its packaged process has.
/// Reading the property store does not send the window any message.
pub fn window_app_id(hwnd: HWND) -> Option<String> {
    unsafe {
        if let Ok(store) = SHGetPropertyStoreForWindow::<IPropertyStore>(hwnd) {
            if let Ok(mut pv) = store.GetValue(&PKEY_AppUserModel_ID) {
                let s = PropVariantToStringAlloc(&pv).ok().map(|p| {
                    let s = p.to_string().unwrap_or_default();
                    CoTaskMemFree(Some(p.0 as *const _));
                    s
                });
                let _ = PropVariantClear(&mut pv);
                if let Some(s) = s.filter(|s| !s.is_empty()) {
                    return Some(s);
                }
            }
        }
        let mut pid = 0u32;
        GetWindowThreadProcessId(hwnd, Some(&mut pid));
        let process = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid).ok()?;
        let mut buf = [0u16; 256];
        let mut len = buf.len() as u32;
        let err = GetApplicationUserModelId(process, &mut len, Some(PWSTR(buf.as_mut_ptr())));
        let _ = CloseHandle(process);
        if err.0 != 0 || len == 0 {
            return None;
        }
        Some(String::from_utf16_lossy(&buf[..(len as usize).saturating_sub(1).min(buf.len())]))
    }
}

/// Which app a window belongs to.
#[derive(Debug, Clone, Default)]
pub struct AppInfo {
    /// Grouping key (see [`app_key`]).
    pub key: String,
    pub exe: Option<String>,
    pub aumid: Option<String>,
}

/// The app a window belongs to: its AppUserModelID and executable.
pub fn window_identity(hwnd: HWND) -> AppInfo {
    let exe = window_exe(hwnd);
    let aumid = window_app_id(hwnd);
    AppInfo { key: app_key(aumid.as_deref(), exe.as_deref()), exe, aumid }
}

/// What a pinned entry's button holds: its app, a group's apps, or (a
/// folder stack) no windows.
pub fn pin_of(app: &PinnedApp) -> wex_core::taskbar::Pin {
    use wex_core::config::PinKind;
    use wex_core::taskbar::Pin;
    match app.kind() {
        PinKind::App => Pin::app(&pinned_key(app)),
        PinKind::Stack => Pin::stack(),
        PinKind::Group => Pin::group(app.group.iter().map(pinned_key).collect()),
    }
}

/// The grouping key a pinned app's windows will have.
pub fn pinned_key(app: &PinnedApp) -> String {
    if let Some(id) = app.app_id.as_deref().filter(|s| !s.trim().is_empty()) {
        return app_key(Some(id), None);
    }
    let cmd = expand_env(app.command.trim());
    let path = if cmd.contains('\\') || cmd.contains('/') { Some(cmd) } else { resolve_program(&cmd) };
    match path {
        Some(p) if p.to_ascii_lowercase().ends_with(".exe") => app_key(None, Some(&p)),
        _ => String::new(),
    }
}

/// `FileDescription` from an executable's version resource ("Notepad").
pub fn exe_description(path: &str) -> Option<String> {
    unsafe {
        let p = wide(path);
        let size = GetFileVersionInfoSizeW(PCWSTR(p.as_ptr()), None);
        if size == 0 {
            return None;
        }
        let mut data = vec![0u8; size as usize];
        GetFileVersionInfoW(PCWSTR(p.as_ptr()), None, size, data.as_mut_ptr() as *mut _).ok()?;
        // The first language/codepage pair.
        let mut ptr = std::ptr::null_mut();
        let mut len = 0u32;
        let q = wide("\\VarFileInfo\\Translation");
        let (lang, cp) = if VerQueryValueW(data.as_ptr() as *const _, PCWSTR(q.as_ptr()), &mut ptr, &mut len).as_bool() && len >= 4 {
            let pair = std::slice::from_raw_parts(ptr as *const u16, 2);
            (pair[0], pair[1])
        } else {
            (0x0409, 0x04B0)
        };
        let q = wide(&format!("\\StringFileInfo\\{lang:04x}{cp:04x}\\FileDescription"));
        if !VerQueryValueW(data.as_ptr() as *const _, PCWSTR(q.as_ptr()), &mut ptr, &mut len).as_bool() || len == 0 {
            return None;
        }
        let s = std::slice::from_raw_parts(ptr as *const u16, len as usize);
        let s = String::from_utf16_lossy(s).trim_end_matches('\0').trim().to_owned();
        (!s.is_empty()).then_some(s)
    }
}

/// Display names of apps, looked up once per executable.
#[derive(Default)]
pub struct AppNames {
    by_exe: HashMap<String, Option<String>>,
}

impl AppNames {
    /// "Notepad" for `C:\Windows\System32\notepad.exe`; falls back to the file stem.
    pub fn name_for_exe(&mut self, exe: &str) -> String {
        let key = exe.to_ascii_lowercase();
        let desc = self.by_exe.entry(key).or_insert_with(|| exe_description(exe)).clone();
        desc.unwrap_or_else(|| std::path::Path::new(exe).file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default())
    }
}
