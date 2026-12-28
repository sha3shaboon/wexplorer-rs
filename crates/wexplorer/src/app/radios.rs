//! Wi-Fi, Bluetooth and airplane mode for quick settings.
//!
//! Wi-Fi and Bluetooth go through `Windows.Devices.Radios`, which works for
//! desktop apps. Airplane mode has no public API; it goes through the Radio
//! Management service's `IRadioManager` (🔬 undocumented, the interface
//! Windows' own quick settings use) and is reported unavailable if that
//! can't be created. Everything runs on one worker thread (the WinRT calls
//! block), which posts `WM_WEX_QUICK` when something changed.

use std::sync::mpsc::{channel, Sender};
use std::sync::{Arc, Mutex};

use windows::core::{interface, IUnknown, Interface, GUID, HRESULT};
use windows::Devices::Radios::{Radio, RadioKind, RadioState};
use windows::Foundation::TypedEventHandler;
use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::System::Com::{CoCreateInstance, CoInitializeEx, CLSCTX_ALL, COINIT_MULTITHREADED};
use windows::Win32::UI::WindowsAndMessaging::PostMessageW;

use super::log;
use super::quickhost::{CHANGED_RADIOS, WM_WEX_QUICK};

#[allow(non_snake_case, dead_code)]
mod rm {
    use std::ffi::c_void;
    use windows::core::{interface, IUnknown, HRESULT};

    pub const CLSID_RADIO_MANAGEMENT: windows::core::GUID = windows::core::GUID::from_u128(0x581333F6_28DB_41BE_BC7A_FF201F12F3F6);

    #[interface("DB3AFBFB-08E6-46C6-AA70-BF9A34C30AB7")]
    pub unsafe trait IRadioManager: IUnknown {
        pub fn IsRMSupported(&self, state: *mut u32) -> HRESULT;
        pub fn GetUIRadioInstances(&self, out: *mut *mut c_void) -> HRESULT;
        pub fn GetSystemRadioState(&self, enabled: *mut i32, hw: *mut i32, reason: *mut i32) -> HRESULT;
        pub fn SetSystemRadioState(&self, enabled: i32) -> HRESULT;
        pub fn Refresh(&self) -> HRESULT;
        pub fn OnHardwareSliderChange(&self, a: i32, b: i32) -> HRESULT;
    }
}

// Silence unused-import lints for the macro's needs at this level.
#[allow(unused_imports)]
use {interface as _, IUnknown as _, GUID as _, HRESULT as _};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct RadioSnapshot {
    /// None: no such radio.
    pub wifi: Option<bool>,
    pub bluetooth: Option<bool>,
    /// None: airplane mode can't be read here.
    pub airplane: Option<bool>,
    /// Windows' radio manager (undocumented) could be made.
    pub airplane_manager: bool,
    /// The worker has read the state at least once.
    pub ready: bool,
}

enum Cmd {
    Refresh,
    Set(RadioKind, bool),
    Airplane(bool),
}

pub struct Radios {
    tx: Sender<Cmd>,
    state: Arc<Mutex<RadioSnapshot>>,
}

impl Radios {
    pub fn start(notify: HWND) -> Radios {
        let (tx, rx) = channel::<Cmd>();
        let state = Arc::new(Mutex::new(RadioSnapshot::default()));
        let shared = state.clone();
        let target = notify.0 as isize;
        let events = tx.clone();
        log::spawn("radios", move || {
            let _ = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
            let post = || unsafe {
                let _ = PostMessageW(Some(HWND(target as *mut _)), WM_WEX_QUICK, WPARAM(CHANGED_RADIOS), LPARAM(0));
            };
            let access = Radio::RequestAccessAsync().and_then(|op| op.join());
            let radios: Vec<Radio> = match Radio::GetRadiosAsync().and_then(|op| op.join()) {
                Ok(list) => list.into_iter().collect(),
                Err(e) => {
                    log::warn(&format!("radios unavailable: {e}"));
                    Vec::new()
                }
            };
            for r in &radios {
                let tx = events.clone();
                let _ = r.StateChanged(&TypedEventHandler::new(move |_, _| {
                    let _ = tx.send(Cmd::Refresh);
                    Ok(())
                }));
            }
            let manager: Option<rm::IRadioManager> = unsafe { CoCreateInstance(&rm::CLSID_RADIO_MANAGEMENT, None, CLSCTX_ALL) }
                .map_err(|e| log::info(&format!("airplane mode unavailable: {e}")))
                .ok();
            let names: Vec<String> =
                radios.iter().map(|r| format!("{:?} {:?}", r.Kind().unwrap_or_default(), r.State().unwrap_or_default())).collect();
            log::info(&format!(
                "radios: access {access:?}; {names:?}; airplane mode {}",
                if manager.is_some() { "available" } else { "unavailable" }
            ));
            let read = |kind: RadioKind| -> Option<bool> {
                let mut found = None;
                for r in radios.iter().filter(|r| r.Kind().ok() == Some(kind)) {
                    let on = r.State().ok() == Some(RadioState::On);
                    found = Some(found.unwrap_or(false) || on);
                }
                found
            };
            let airplane = |m: &Option<rm::IRadioManager>| -> Option<bool> {
                let m = m.as_ref()?;
                let (mut enabled, mut hw, mut reason) = (0i32, 0i32, 0i32);
                unsafe { m.GetSystemRadioState(&mut enabled, &mut hw, &mut reason) }.ok().ok()?;
                Some(enabled == 0)
            };
            let snapshot = |m: &Option<rm::IRadioManager>| RadioSnapshot {
                wifi: read(RadioKind::WiFi),
                bluetooth: read(RadioKind::Bluetooth),
                airplane: airplane(m),
                airplane_manager: m.is_some(),
                ready: true,
            };
            *shared.lock().unwrap_or_else(|e| e.into_inner()) = snapshot(&manager);
            post();
            while let Ok(cmd) = rx.recv() {
                match cmd {
                    Cmd::Refresh => {}
                    Cmd::Set(kind, on) => {
                        let want = if on { RadioState::On } else { RadioState::Off };
                        for r in radios.iter().filter(|r| r.Kind().ok() == Some(kind)) {
                            let res = r.SetStateAsync(want).and_then(|op| op.join());
                            log::info(&format!("radio {kind:?} -> {want:?}: {res:?}"));
                        }
                    }
                    Cmd::Airplane(on) => {
                        if let Some(m) = &manager {
                            let r = unsafe { m.SetSystemRadioState(if on { 0 } else { 1 }) };
                            log::info(&format!("airplane mode {}: {r:?}", if on { "on" } else { "off" }));
                        }
                    }
                }
                let snap = snapshot(&manager);
                let changed = {
                    let mut s = shared.lock().unwrap_or_else(|e| e.into_inner());
                    std::mem::replace(&mut *s, snap) != snap
                };
                if changed {
                    post();
                }
            }
            let _ = manager.as_ref().map(|m| m.as_raw());
        });
        Radios { tx, state }
    }

    pub fn snapshot(&self) -> RadioSnapshot {
        *self.state.lock().unwrap_or_else(|e| e.into_inner())
    }

    pub fn refresh(&self) {
        let _ = self.tx.send(Cmd::Refresh);
    }

    pub fn set_wifi(&self, on: bool) {
        let _ = self.tx.send(Cmd::Set(RadioKind::WiFi, on));
    }

    pub fn set_bluetooth(&self, on: bool) {
        let _ = self.tx.send(Cmd::Set(RadioKind::Bluetooth, on));
    }

    pub fn set_airplane(&self, on: bool) {
        let _ = self.tx.send(Cmd::Airplane(on));
    }
}
