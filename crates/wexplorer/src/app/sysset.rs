//! System settings behind quick settings tiles that are plain registry
//! state: dark mode, night light, energy saver.

use std::time::{SystemTime, UNIX_EPOCH};
use wex_core::i18n::tr;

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
    log::spawn("sysset", || unsafe {
        let _ = SendMessageTimeoutW(
            HWND_BROADCAST,
            WM_SETTINGCHANGE,
            WPARAM(0),
            LPARAM(w!("ImmersiveColorSet").as_ptr() as isize),
            SMTO_ABORTIFHUNG,
            1000,
            None,
        );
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

/// The start-up check of night light (M26): its stored state, if any, is
/// in the form this version reads and writes.
pub fn probe_night_light() -> Result<String, String> {
    match night_light_raw() {
        None => Ok("not used on this PC yet; first use writes its state".into()),
        Some(raw) => match nightlight::parse_state(&raw) {
            Some(s) => Ok(format!("reads its state ({})", if s.active { "on" } else { "off" })),
            None => Err(format!("its stored state ({} bytes) is in a form this version does not know", raw.len())),
        },
    }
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

/// How the displays are used (the Project page).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Topology {
    PcOnly,
    Duplicate,
    Extend,
    SecondOnly,
}

impl Topology {
    pub const ALL: [Topology; 4] = [Topology::PcOnly, Topology::Duplicate, Topology::Extend, Topology::SecondOnly];

    pub fn label(self) -> &'static str {
        match self {
            Topology::PcOnly => "PC screen only",
            Topology::Duplicate => tr("Duplicate"),
            Topology::Extend => tr("Extend"),
            Topology::SecondOnly => tr("Second screen only"),
        }
    }

    pub fn glyph(self) -> u32 {
        match self {
            Topology::PcOnly => 0xE7F4,
            Topology::Duplicate => 0xE7F9,
            Topology::Extend => 0xE7FB,
            Topology::SecondOnly => 0xE7FA,
        }
    }
}

/// The current display topology (None: unknown, or one display).
pub fn topology() -> Option<Topology> {
    use windows::Win32::Devices::Display::*;
    unsafe {
        let (mut np, mut nm) = (0u32, 0u32);
        if GetDisplayConfigBufferSizes(QDC_DATABASE_CURRENT, &mut np, &mut nm).is_err() {
            return None;
        }
        let mut paths = vec![DISPLAYCONFIG_PATH_INFO::default(); np as usize];
        let mut modes = vec![DISPLAYCONFIG_MODE_INFO::default(); nm as usize];
        let mut topo = DISPLAYCONFIG_TOPOLOGY_ID(0);
        if QueryDisplayConfig(QDC_DATABASE_CURRENT, &mut np, paths.as_mut_ptr(), &mut nm, modes.as_mut_ptr(), Some(&mut topo)).is_err() {
            return None;
        }
        match topo {
            DISPLAYCONFIG_TOPOLOGY_INTERNAL => Some(Topology::PcOnly),
            DISPLAYCONFIG_TOPOLOGY_CLONE => Some(Topology::Duplicate),
            DISPLAYCONFIG_TOPOLOGY_EXTEND => Some(Topology::Extend),
            DISPLAYCONFIG_TOPOLOGY_EXTERNAL => Some(Topology::SecondOnly),
            _ => None,
        }
    }
}

/// Switch the display topology (what Win+P does).
pub fn set_topology(t: Topology) -> bool {
    use windows::Win32::Devices::Display::*;
    let flag = match t {
        Topology::PcOnly => SDC_TOPOLOGY_INTERNAL,
        Topology::Duplicate => SDC_TOPOLOGY_CLONE,
        Topology::Extend => SDC_TOPOLOGY_EXTEND,
        Topology::SecondOnly => SDC_TOPOLOGY_EXTERNAL,
    };
    let rc = unsafe { SetDisplayConfig(None, None, SDC_APPLY | flag) };
    log::info(&format!("display topology {t:?}: {rc}"));
    rc == 0
}
