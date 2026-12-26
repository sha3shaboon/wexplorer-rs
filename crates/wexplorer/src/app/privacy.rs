//! Microphone and camera in use, for the island.
//!
//! Windows records each app's use of the microphone and camera under
//! `CapabilityAccessManager\ConsentStore` (what its own privacy indicator
//! reads): an app using one has a `LastUsedTimeStart` and a
//! `LastUsedTimeStop` of 0. A thread waits for changes under that key and
//! posts [`WM_WEX_PRIVACY`] when what is in use changes.

use std::sync::{Arc, Mutex};

use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::System::Registry::*;
use windows::Win32::System::Threading::{CreateEventW, WaitForSingleObject, INFINITE};
use windows::Win32::UI::WindowsAndMessaging::{PostMessageW, WM_APP};

use super::log;
use super::reg;

/// What is in use changed (posted to the controller).
pub const WM_WEX_PRIVACY: u32 = WM_APP + 0x70;

const STORE: &str = r"Software\Microsoft\Windows\CurrentVersion\CapabilityAccessManager\ConsentStore";

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct InUse {
    pub mic: bool,
    pub camera: bool,
    /// The app using one ("Teams", "obs64").
    pub app: String,
}

pub struct Privacy {
    state: Arc<Mutex<InUse>>,
}

impl Privacy {
    pub fn start(notify: HWND) -> Privacy {
        let state = Arc::new(Mutex::new(InUse::default()));
        let shared = state.clone();
        let target = notify.0 as usize;
        let spawned = std::thread::Builder::new().name("wex-privacy".into()).spawn(move || {
            let Some(key) = reg::open(HKEY_CURRENT_USER, STORE, KEY_READ | KEY_NOTIFY) else {
                log::info("privacy: no consent store to watch");
                return;
            };
            let Ok(event) = (unsafe { CreateEventW(None, false, false, None) }) else { return };
            loop {
                let now = read();
                let changed = {
                    let mut s = shared.lock().unwrap_or_else(|e| e.into_inner());
                    std::mem::replace(&mut *s, now.clone()) != now
                };
                if changed {
                    unsafe {
                        let _ = PostMessageW(Some(HWND(target as *mut _)), WM_WEX_PRIVACY, WPARAM(0), LPARAM(0));
                    }
                }
                let r =
                    unsafe { RegNotifyChangeKeyValue(key.0, true, REG_NOTIFY_CHANGE_LAST_SET | REG_NOTIFY_CHANGE_NAME, Some(event), true) };
                if r.is_err() {
                    log::warn(&format!("privacy: watching the consent store: {r:?}"));
                    return;
                }
                unsafe { WaitForSingleObject(event, INFINITE) };
            }
        });
        if let Err(e) = spawned {
            log::warn(&format!("privacy: thread: {e}"));
        }
        Privacy { state }
    }

    pub fn snapshot(&self) -> InUse {
        self.state.lock().unwrap_or_else(|e| e.into_inner()).clone()
    }
}

/// A friendly name from a consent store key: a package family name
/// ("Microsoft.WindowsCamera_8wekyb3d8bbwe") or a path with `#` for `\`.
fn app_name(key: &str) -> String {
    if key.contains('#') {
        let file = key.rsplit('#').next().unwrap_or(key);
        return file.trim_end_matches(".exe").trim_end_matches(".EXE").to_string();
    }
    let family = key.split('_').next().unwrap_or(key);
    family.rsplit('.').next().unwrap_or(family).to_string()
}

fn qword(k: &reg::Key, name: &str) -> Option<u64> {
    let d = k.get(name)?;
    (d.len() >= 8).then(|| u64::from_le_bytes([d[0], d[1], d[2], d[3], d[4], d[5], d[6], d[7]]))
}

/// Whether an app under `cap` uses it now, and which.
fn in_use(cap: &str) -> Option<String> {
    let base = format!(r"{STORE}\{cap}");
    let mut found = None;
    for (path, nested) in [(base.clone(), false), (format!(r"{base}\NonPackaged"), true)] {
        let Some(k) = reg::open(HKEY_CURRENT_USER, &path, KEY_READ) else { continue };
        for sub in k.subkeys() {
            if !nested && sub == "NonPackaged" {
                continue;
            }
            let Some(app) = reg::open(HKEY_CURRENT_USER, &format!(r"{path}\{sub}"), KEY_READ) else { continue };
            let start = qword(&app, "LastUsedTimeStart").unwrap_or(0);
            let stop = qword(&app, "LastUsedTimeStop").unwrap_or(1);
            if start != 0 && stop == 0 {
                found = Some(app_name(&sub));
            }
        }
    }
    found
}

fn read() -> InUse {
    let mic = in_use("microphone");
    let cam = in_use("webcam");
    InUse { mic: mic.is_some(), camera: cam.is_some(), app: cam.or(mic).unwrap_or_default() }
}

#[cfg(test)]
mod tests {
    use super::app_name;

    #[test]
    fn names() {
        assert_eq!(app_name("Microsoft.WindowsCamera_8wekyb3d8bbwe"), "WindowsCamera");
        assert_eq!(app_name(r"C:#Program Files#obs-studio#bin#64bit#obs64.exe"), "obs64");
    }
}
