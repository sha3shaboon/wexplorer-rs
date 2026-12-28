//! Microphone, camera and location in use, for the island and the
//! notification area.
//!
//! Windows records each app's use of the microphone and camera under
//! `CapabilityAccessManager\ConsentStore` (what its own privacy indicator
//! reads): an app using one has a `LastUsedTimeStart` and a
//! `LastUsedTimeStop` of 0. A thread waits for changes under the
//! microphone, webcam and location keys alone (the store's other
//! capabilities are written to often) and posts [`WM_WEX_PRIVACY`] when what is in use
//! changes. Dropping the [`Privacy`] stops the thread.

use std::sync::{Arc, Mutex};

use windows::Win32::Foundation::{CloseHandle, HANDLE, HWND, LPARAM, WAIT_OBJECT_0, WPARAM};
use windows::Win32::System::Registry::*;
use windows::Win32::System::Threading::{CreateEventW, SetEvent, WaitForMultipleObjects, INFINITE};
use windows::Win32::UI::WindowsAndMessaging::{PostMessageW, WM_APP};

use super::log;
use super::reg;

/// What is in use changed (posted to the controller).
pub const WM_WEX_PRIVACY: u32 = WM_APP + 0x70;

pub(super) const STORE: &str = r"Software\Microsoft\Windows\CurrentVersion\CapabilityAccessManager\ConsentStore";

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct InUse {
    pub mic: bool,
    pub camera: bool,
    pub location: bool,
    /// The app using the camera or microphone ("Teams", "obs64").
    pub app: String,
    /// Which app uses each.
    pub mic_app: String,
    pub camera_app: String,
    pub location_app: String,
}

pub struct Privacy {
    state: Arc<Mutex<InUse>>,
    /// Set to end the thread (the thread closes it).
    stop: Option<HANDLE>,
}

impl Drop for Privacy {
    fn drop(&mut self) {
        if let Some(h) = self.stop {
            unsafe {
                let _ = SetEvent(h);
            }
        }
    }
}

impl Privacy {
    pub fn start(notify: HWND) -> Privacy {
        let state = Arc::new(Mutex::new(InUse::default()));
        let shared = state.clone();
        let target = notify.0 as usize;
        let Ok(stop) = (unsafe { CreateEventW(None, true, false, None) }) else {
            return Privacy { state, stop: None };
        };
        let stop_raw = stop.0 as usize;
        let spawned = std::thread::Builder::new().name("wex-privacy".into()).spawn(move || {
            let stop = HANDLE(stop_raw as *mut _);
            watch(stop, &shared, target);
            unsafe {
                let _ = CloseHandle(stop);
            }
        });
        if let Err(e) = spawned {
            log::warn(&format!("privacy: thread: {e}"));
            unsafe {
                let _ = CloseHandle(stop);
            }
            return Privacy { state, stop: None };
        }
        Privacy { state, stop: Some(stop) }
    }

    pub fn snapshot(&self) -> InUse {
        self.state.lock().unwrap_or_else(|e| e.into_inner()).clone()
    }
}

/// Read, post on a change, and wait for the next write to the
/// microphone or webcam keys, until `stop` is set.
fn watch(stop: HANDLE, shared: &Mutex<InUse>, target: usize) {
    let keys: Vec<reg::Key> = ["microphone", "webcam", "location"]
        .iter()
        .filter_map(|cap| reg::open(HKEY_CURRENT_USER, &format!(r"{STORE}\{cap}"), KEY_READ | KEY_NOTIFY))
        .collect();
    if keys.is_empty() {
        log::info("privacy: no consent store to watch");
        return;
    }
    let events: Vec<HANDLE> = keys.iter().filter_map(|_| unsafe { CreateEventW(None, false, false, None) }.ok()).collect();
    if events.len() != keys.len() {
        return;
    }
    // A notification fires once; a key is re-armed after its own fires.
    let mut armed = vec![false; keys.len()];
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
        for ((k, e), on) in keys.iter().zip(&events).zip(armed.iter_mut()).filter(|(_, on)| !**on) {
            let r = unsafe { RegNotifyChangeKeyValue(k.0, true, REG_NOTIFY_CHANGE_LAST_SET | REG_NOTIFY_CHANGE_NAME, Some(*e), true) };
            if r.is_err() {
                log::warn(&format!("privacy: watching the consent store: {r:?}"));
                return;
            }
            *on = true;
        }
        let mut wait = vec![stop];
        wait.extend(events.iter().copied());
        let r = unsafe { WaitForMultipleObjects(&wait, false, INFINITE) }.0.wrapping_sub(WAIT_OBJECT_0.0) as usize;
        match r {
            // A key changed: it needs arming again.
            i if (1..wait.len()).contains(&i) => armed[i - 1] = false,
            // Stopped, or the wait failed.
            _ => break,
        }
    }
    for e in events {
        unsafe {
            let _ = CloseHandle(e);
        }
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
    let loc = in_use("location");
    InUse {
        mic: mic.is_some(),
        camera: cam.is_some(),
        location: loc.is_some(),
        app: cam.clone().or(mic.clone()).unwrap_or_default(),
        mic_app: mic.unwrap_or_default(),
        camera_app: cam.unwrap_or_default(),
        location_app: loc.unwrap_or_default(),
    }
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
