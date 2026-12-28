//! Built-in status indicators next to the clock: keyboard layout, network,
//! volume and battery. Each one is driven by system notifications (no
//! polling) and rendered as a glyph from the Windows icon font.

use wex_core::i18n::{tr, tr_fmt};
use windows::core::PCWSTR;
use windows::Win32::Foundation::{HANDLE, HWND, LPARAM, WPARAM};
use windows::Win32::Globalization::{GetLocaleInfoEx, LCIDToLocaleName, LOCALE_SISO3166CTRYNAME, LOCALE_SISO639LANGNAME2};
use windows::Win32::NetworkManagement::IpHelper::{
    CancelMibChangeNotify2, GetAdaptersAddresses, GetNetworkConnectivityHint, NotifyNetworkConnectivityHintChange,
    GAA_FLAG_INCLUDE_GATEWAYS, GAA_FLAG_SKIP_ANYCAST, GAA_FLAG_SKIP_DNS_SERVER, GAA_FLAG_SKIP_MULTICAST, IP_ADAPTER_ADDRESSES_LH,
};
use windows::Win32::NetworkManagement::Ndis::IfOperStatusUp;
use windows::Win32::Networking::WinSock::{
    NetworkConnectivityLevelHintConstrainedInternetAccess, NetworkConnectivityLevelHintInternetAccess,
    NetworkConnectivityLevelHintLocalAccess, AF_UNSPEC, NL_NETWORK_CONNECTIVITY_HINT,
};
use windows::Win32::System::Power::{
    GetSystemPowerStatus, RegisterPowerSettingNotification, UnregisterPowerSettingNotification, HPOWERNOTIFY, SYSTEM_POWER_STATUS,
};
use windows::Win32::System::SystemServices::{GUID_ACDC_POWER_SOURCE, GUID_BATTERY_PERCENTAGE_REMAINING};
use windows::Win32::UI::Input::KeyboardAndMouse::{GetKeyboardLayout, GetKeyboardLayoutList, HKL};
use windows::Win32::UI::WindowsAndMessaging::{
    GetForegroundWindow, GetWindowThreadProcessId, PostMessageW, DEVICE_NOTIFY_WINDOW_HANDLE, WM_APP,
};

use wex_core::config::Indicator;
use wex_win::audio::{Audio, VolumeState};
use wex_win::gfx::Gfx;
use wex_win::util::from_wide;

use super::log;

pub const WM_WEX_AUDIO: u32 = WM_APP + 5;
pub const WM_WEX_NETWORK: u32 = WM_APP + 6;

/// Width of a glyph indicator, in DIPs.
pub const GLYPH_W: f32 = 30.0;
const LANG_W: f32 = 38.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NetKind {
    Ethernet,
    Wifi,
    Unknown,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Reach {
    Internet,
    LocalOnly,
    None,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct NetState {
    pub reach: Reach,
    pub kind: NetKind,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BatteryState {
    /// 0..=100, or `None` when the system cannot tell.
    pub percent: Option<u8>,
    pub plugged_in: bool,
}

/// What one indicator shows right now.
#[derive(Debug, Clone, PartialEq)]
pub struct IndicatorView {
    pub kind: Indicator,
    /// An icon-font glyph, or two short text lines (language).
    pub content: Content,
    pub tooltip: String,
    /// Drawn dimmed (muted, no internet).
    pub dim: bool,
    pub width: f32,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Content {
    Glyph(char),
    /// A glyph of the shell's symbol font.
    Symbol(char),
    Lines(String, String),
}

pub struct Indicators {
    pub audio: Option<Audio>,
    pub volume: Option<VolumeState>,
    pub net: NetState,
    net_notify: HANDLE,
    pub battery: Option<BatteryState>,
    power_notify: Vec<HPOWERNOTIFY>,
    /// Installed keyboard layouts and the one in use.
    pub layouts: Vec<HKL>,
    pub layout: HKL,
    /// "Segoe Fluent Icons" on Windows 11, "Segoe MDL2 Assets" on Windows 10.
    pub glyph_font: String,
}

unsafe extern "system" fn on_network(ctx: *const core::ffi::c_void, _hint: NL_NETWORK_CONNECTIVITY_HINT) {
    unsafe {
        let _ = PostMessageW(Some(HWND(ctx as *mut _)), WM_WEX_NETWORK, WPARAM(0), LPARAM(0));
    }
}

impl Indicators {
    pub fn new(gfx: &Gfx, controller: HWND) -> Indicators {
        let glyph_font = if gfx.font_exists("Segoe Fluent Icons") { "Segoe Fluent Icons" } else { "Segoe MDL2 Assets" }.to_owned();
        let audio = match Audio::new(controller, WM_WEX_AUDIO) {
            Ok(a) => Some(a),
            Err(e) => {
                log::warn(&format!("audio endpoint notifications unavailable: {e}"));
                None
            }
        };
        let mut net_notify = HANDLE::default();
        let err = unsafe { NotifyNetworkConnectivityHintChange(Some(on_network), Some(controller.0 as *const _), 0, &mut net_notify) };
        if err.0 != 0 {
            log::warn(&format!("network change notifications unavailable: error {}", err.0));
        }
        let mut ind = Indicators {
            volume: audio.as_ref().and_then(|a| a.state()),
            audio,
            net: query_network(),
            net_notify,
            battery: query_battery(),
            power_notify: Vec::new(),
            layouts: Vec::new(),
            layout: HKL::default(),
            glyph_font,
        };
        if ind.battery.is_some() {
            for guid in [GUID_BATTERY_PERCENTAGE_REMAINING, GUID_ACDC_POWER_SOURCE] {
                if let Ok(h) = unsafe { RegisterPowerSettingNotification(HANDLE(controller.0), &guid, DEVICE_NOTIFY_WINDOW_HANDLE) } {
                    ind.power_notify.push(h);
                }
            }
        }
        ind.refresh_layouts(None);
        ind
    }

    /// Returns true when the shown state changed.
    pub fn on_audio(&mut self, what: usize) -> bool {
        if what == wex_win::audio::CHANGED_DEVICE {
            if let Some(a) = &mut self.audio {
                a.reattach();
            }
        }
        let v = self.audio.as_ref().and_then(|a| a.state());
        std::mem::replace(&mut self.volume, v) != v
    }

    pub fn on_network(&mut self) -> bool {
        let n = query_network();
        std::mem::replace(&mut self.net, n) != n
    }

    pub fn on_power(&mut self) -> bool {
        let b = query_battery();
        std::mem::replace(&mut self.battery, b) != b
    }

    /// Re-read the layout list and the active layout (of `hkl` when the
    /// shell hook told us, else of the foreground window's thread).
    pub fn refresh_layouts(&mut self, hkl: Option<HKL>) -> bool {
        let n = unsafe { GetKeyboardLayoutList(None) }.max(0) as usize;
        let mut list = vec![HKL::default(); n];
        let got = unsafe { GetKeyboardLayoutList(Some(&mut list)) }.max(0) as usize;
        list.truncate(got);
        let current = hkl.unwrap_or_else(|| unsafe {
            let fg = GetForegroundWindow();
            GetKeyboardLayout(GetWindowThreadProcessId(fg, None))
        });
        let changed = list != self.layouts || current != self.layout;
        self.layouts = list;
        self.layout = current;
        changed
    }

    pub fn set_volume(&mut self, level: f32) {
        if let Some(a) = &self.audio {
            a.set_level(level);
        }
        self.volume = self.audio.as_ref().and_then(|a| a.state());
    }

    pub fn set_muted(&mut self, muted: bool) {
        if let Some(a) = &self.audio {
            a.set_muted(muted);
        }
        self.volume = self.audio.as_ref().and_then(|a| a.state());
    }

    /// The indicators to draw, in the configured order.
    pub fn views(&self, order: &[Indicator]) -> Vec<IndicatorView> {
        order.iter().filter_map(|&k| self.view(k)).collect()
    }

    fn view(&self, kind: Indicator) -> Option<IndicatorView> {
        let glyph = |c: u32, tooltip: String, dim: bool| {
            Some(IndicatorView { kind, content: Content::Glyph(char::from_u32(c).unwrap_or('?')), tooltip, dim, width: GLYPH_W })
        };
        match kind {
            Indicator::Language => {
                if self.layouts.len() < 2 {
                    return None;
                }
                let (lang, region) = layout_names(self.layout);
                Some(IndicatorView {
                    kind,
                    tooltip: tr_fmt("Keyboard layout: {lang} ({region})", &[("lang", &lang), ("region", &region)]),
                    content: Content::Lines(lang, region),
                    dim: false,
                    width: LANG_W,
                })
            }
            Indicator::Volume => match self.volume {
                None => glyph(0xE74F, tr("No audio device").into(), true),
                Some(v) if v.muted => glyph(0xE74F, tr_fmt("Volume: muted ({n}%)", &[("n", &pct(v.level))]), false),
                Some(v) => glyph(volume_glyph(v.level), tr_fmt("Volume: {n}%", &[("n", &pct(v.level))]), false),
            },
            Indicator::Network => {
                let (c, what) = match self.net.kind {
                    NetKind::Wifi => (0xE701, tr("Wi-Fi")),
                    _ => (0xE839, tr("Ethernet")),
                };
                match self.net.reach {
                    Reach::Internet => glyph(c, tr_fmt("Network: {what}, internet access", &[("what", &what)]), false),
                    Reach::LocalOnly => glyph(c, tr_fmt("Network: {what}, no internet", &[("what", &what)]), true),
                    Reach::None => glyph(0xE774, tr("Network: not connected").into(), true),
                }
            }
            Indicator::Battery => {
                let b = self.battery?;
                let text = match (b.percent, b.plugged_in) {
                    (Some(p), true) => tr_fmt("Battery: {p}% (plugged in)", &[("p", &p)]),
                    (Some(p), false) => tr_fmt("Battery: {p}% remaining", &[("p", &p)]),
                    (None, _) => tr("Battery: unknown").into(),
                };
                glyph(battery_glyph(b), text, false)
            }
            Indicator::Shelf | Indicator::Microphone | Indicator::Camera | Indicator::Location | Indicator::Eject => None,
        }
    }
}

impl Drop for Indicators {
    fn drop(&mut self) {
        unsafe {
            if !self.net_notify.is_invalid() {
                let _ = CancelMibChangeNotify2(self.net_notify);
            }
            for h in self.power_notify.drain(..) {
                let _ = UnregisterPowerSettingNotification(h);
            }
        }
    }
}

fn pct(level: f32) -> u32 {
    (level * 100.0).round() as u32
}

/// Volume0..Volume3 glyphs by level.
pub fn volume_glyph(level: f32) -> u32 {
    if level <= 0.005 {
        0xE992
    } else if level < 0.34 {
        0xE993
    } else if level < 0.67 {
        0xE994
    } else {
        0xE995
    }
}

/// Battery0..Battery10 / BatteryCharging0..9 glyphs.
pub fn battery_glyph(b: BatteryState) -> u32 {
    let Some(p) = b.percent else { return 0xE996 };
    let tenth = ((p as u32 + 5) / 10).min(10);
    match (b.plugged_in, tenth) {
        (false, 10) => 0xE83F,
        (false, t) => 0xE850 + t,
        (true, t) if t >= 9 => 0xE83E,
        (true, t) => 0xE85A + t,
    }
}

fn query_battery() -> Option<BatteryState> {
    let mut s = SYSTEM_POWER_STATUS::default();
    unsafe { GetSystemPowerStatus(&mut s) }.ok()?;
    // 128: no system battery; 255: unknown status.
    if s.BatteryFlag & 128 != 0 || s.BatteryFlag == 255 {
        return None;
    }
    Some(BatteryState { percent: (s.BatteryLifePercent <= 100).then_some(s.BatteryLifePercent), plugged_in: s.ACLineStatus == 1 })
}

pub fn query_network() -> NetState {
    let mut hint = NL_NETWORK_CONNECTIVITY_HINT::default();
    let reach = if unsafe { GetNetworkConnectivityHint(&mut hint) }.0 == 0 {
        let l = hint.ConnectivityLevel;
        if l == NetworkConnectivityLevelHintInternetAccess || l == NetworkConnectivityLevelHintConstrainedInternetAccess {
            Reach::Internet
        } else if l == NetworkConnectivityLevelHintLocalAccess {
            Reach::LocalOnly
        } else {
            Reach::None
        }
    } else {
        Reach::None
    };
    NetState { reach, kind: primary_adapter_kind() }
}

/// Wi-Fi or wired, judged by the first connected adapter with a gateway.
fn primary_adapter_kind() -> NetKind {
    const IF_TYPE_IEEE80211: u32 = 71;
    const IF_TYPE_SOFTWARE_LOOPBACK: u32 = 24;
    unsafe {
        let flags = GAA_FLAG_INCLUDE_GATEWAYS | GAA_FLAG_SKIP_ANYCAST | GAA_FLAG_SKIP_MULTICAST | GAA_FLAG_SKIP_DNS_SERVER;
        let mut size = 16 * 1024u32;
        let mut buf: Vec<u64> = Vec::new();
        for _ in 0..3 {
            buf = vec![0u64; size as usize / 8 + 1];
            let r =
                GetAdaptersAddresses(AF_UNSPEC.0 as u32, flags, None, Some(buf.as_mut_ptr() as *mut IP_ADAPTER_ADDRESSES_LH), &mut size);
            match r {
                0 => break,
                111 => continue, // ERROR_BUFFER_OVERFLOW: `size` now holds what is needed
                _ => return NetKind::Unknown,
            }
        }
        let mut p = buf.as_ptr() as *const IP_ADAPTER_ADDRESSES_LH;
        while !p.is_null() {
            let a = &*p;
            if a.OperStatus == IfOperStatusUp && a.IfType != IF_TYPE_SOFTWARE_LOOPBACK && !a.FirstGatewayAddress.is_null() {
                return if a.IfType == IF_TYPE_IEEE80211 { NetKind::Wifi } else { NetKind::Ethernet };
            }
            p = a.Next;
        }
        NetKind::Unknown
    }
}

/// ("ENG", "US") for a keyboard layout.
pub fn layout_names(hkl: HKL) -> (String, String) {
    let lcid = (hkl.0 as usize & 0xFFFF) as u32;
    let mut name = [0u16; 85];
    let n = unsafe { LCIDToLocaleName(lcid, Some(&mut name), 0) };
    if n <= 0 {
        return (format!("{lcid:04X}"), String::new());
    }
    let info = |kind: u32| {
        let mut buf = [0u16; 16];
        let n = unsafe { GetLocaleInfoEx(PCWSTR(name.as_ptr()), kind, Some(&mut buf)) };
        from_wide(&buf[..(n.max(0) as usize).min(buf.len())]).to_uppercase()
    };
    (info(LOCALE_SISO639LANGNAME2), info(LOCALE_SISO3166CTRYNAME))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn glyph_tables() {
        assert_eq!(volume_glyph(0.0), 0xE992);
        assert_eq!(volume_glyph(0.2), 0xE993);
        assert_eq!(volume_glyph(0.5), 0xE994);
        assert_eq!(volume_glyph(1.0), 0xE995);
        let b = |p, plugged_in| BatteryState { percent: Some(p), plugged_in };
        assert_eq!(battery_glyph(b(100, false)), 0xE83F);
        assert_eq!(battery_glyph(b(0, false)), 0xE850);
        assert_eq!(battery_glyph(b(54, false)), 0xE855);
        assert_eq!(battery_glyph(b(30, true)), 0xE85D);
        assert_eq!(battery_glyph(b(97, true)), 0xE83E);
        assert_eq!(battery_glyph(BatteryState { percent: None, plugged_in: false }), 0xE996);
    }
}
