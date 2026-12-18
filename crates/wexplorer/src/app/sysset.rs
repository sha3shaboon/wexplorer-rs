//! System settings behind quick settings tiles that are plain registry
//! state: dark mode, night light, energy saver.

use std::time::{SystemTime, UNIX_EPOCH};

use windows::core::w;
use windows::Win32::Foundation::{LPARAM, WPARAM};
use windows::Win32::System::Power::{GetSystemPowerStatus, SYSTEM_POWER_STATUS};
use windows::Win32::System::Registry::{HKEY_CURRENT_USER, KEY_READ};
use windows::Win32::UI::WindowsAndMessaging::{SendMessageTimeoutW, HWND_BROADCAST, SMTO_ABORTIFHUNG, WM_SETTINGCHANGE};

use wex_core::nightlight;

use super::{log, reg};

const PERSONALIZE: &str = r"Software\Microsoft\Windows\CurrentVersion\Themes\Personalize";

/// Apps in dark mode (None: unknown).
pub fn dark_mode() -> Option<bool> {
    reg::open(HKEY_CURRENT_USER, PERSONALIZE, KEY_READ)?.dword("AppsUseLightTheme").map(|v| v == 0)
}

/// Switch apps and the system between dark and light, and tell every window.
pub fn set_dark_mode(on: bool) -> bool {
    let Some((k, _)) = reg::create(HKEY_CURRENT_USER, PERSONALIZE, false) else { return false };
    let v = if on { 0 } else { 1 };
    let ok = k.set_dword("AppsUseLightTheme", v) && k.set_dword("SystemUsesLightTheme", v);
    // Broadcast off the UI thread: a hung window would hold it for the timeout.
    std::thread::spawn(|| unsafe {
        let _ = SendMessageTimeoutW(HWND_BROADCAST, WM_SETTINGCHANGE, WPARAM(0), LPARAM(w!("ImmersiveColorSet").as_ptr() as isize), SMTO_ABORTIFHUNG, 1000, None);
    });
    log::info(&format!("dark mode {}: {ok}", if on { "on" } else { "off" }));
    ok
}

fn night_light_raw() -> Option<Vec<u8>> {
    reg::open(HKEY_CURRENT_USER, nightlight::STATE_KEY, KEY_READ)?.get("Data")
}

/// Night light on (None: this PC has never had it, so likely no support).
pub fn night_light() -> Option<bool> {
    nightlight::parse_state(&night_light_raw()?).map(|s| s.active)
}

pub fn set_night_light(on: bool) -> bool {
    let cur = night_light_raw();
    let now = SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0);
    let data = nightlight::toggled(cur.as_deref(), on, now);
    let ok = reg::create(HKEY_CURRENT_USER, nightlight::STATE_KEY, false).is_some_and(|(k, _)| k.set_binary("Data", &data));
    log::info(&format!("night light {}: {ok}", if on { "on" } else { "off" }));
    ok
}

/// (battery saver on, has a battery).
pub fn energy_saver() -> (bool, bool) {
    let mut s = SYSTEM_POWER_STATUS::default();
    if unsafe { GetSystemPowerStatus(&mut s) }.is_err() {
        return (false, false);
    }
    (s.SystemStatusFlag == 1, s.BatteryFlag != 128 && s.BatteryFlag != 255)
}
