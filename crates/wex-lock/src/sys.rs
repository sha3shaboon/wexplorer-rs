//! What the curtain reads from Windows: the time and date in Windows'
//! regional format, the battery and the network, and who is signed in.

use windows::core::PCWSTR;
use windows::Win32::Globalization::{GetDateFormatEx, GetTimeFormatEx, DATE_LONGDATE, TIME_NOSECONDS};
use windows::Win32::NetworkManagement::IpHelper::GetNetworkConnectivityHint;
use windows::Win32::Networking::WinSock::{
    NetworkConnectivityLevelHintConstrainedInternetAccess, NetworkConnectivityLevelHintInternetAccess,
    NetworkConnectivityLevelHintLocalAccess, NL_NETWORK_CONNECTIVITY_HINT,
};
use windows::Win32::System::Power::{GetSystemPowerStatus, SYSTEM_POWER_STATUS};

use wex_core::lock::{LockStatus, Net};
use wex_win::util::from_wide;

/// "1:18 PM" or "13:18", as Windows' region writes it, without seconds.
pub fn time_text() -> String {
    let mut buf = [0u16; 64];
    let n = unsafe { GetTimeFormatEx(PCWSTR::null(), TIME_NOSECONDS, None, PCWSTR::null(), Some(&mut buf)) };
    from_wide(&buf[..(n.max(0) as usize).min(buf.len())])
}

/// "Sunday, 27 December 2026", as Windows' region writes it.
pub fn date_text() -> String {
    let mut buf = [0u16; 128];
    let n = unsafe { GetDateFormatEx(PCWSTR::null(), DATE_LONGDATE, None, PCWSTR::null(), Some(&mut buf), PCWSTR::null()) };
    from_wide(&buf[..(n.max(0) as usize).min(buf.len())])
}

pub fn status() -> LockStatus {
    let mut s = SYSTEM_POWER_STATUS::default();
    let battery = if unsafe { GetSystemPowerStatus(&mut s) }.is_ok() && s.BatteryFlag & 128 == 0 && s.BatteryFlag != 255 {
        (s.BatteryLifePercent <= 100).then_some((s.BatteryLifePercent, s.ACLineStatus == 1))
    } else {
        None
    };
    let mut hint = NL_NETWORK_CONNECTIVITY_HINT::default();
    let net = if unsafe { GetNetworkConnectivityHint(&mut hint) }.0 == 0 {
        let l = hint.ConnectivityLevel;
        if l == NetworkConnectivityLevelHintInternetAccess || l == NetworkConnectivityLevelHintConstrainedInternetAccess {
            Net::Internet
        } else if l == NetworkConnectivityLevelHintLocalAccess {
            Net::Local
        } else {
            Net::Offline
        }
    } else {
        Net::Offline
    };
    LockStatus { battery, net }
}

/// The account's name as the sign-in shows it.
pub fn user_name() -> String {
    std::env::var("USERNAME").unwrap_or_default()
}

/// The wallpaper Windows is set to show for this account.
pub fn desktop_wallpaper() -> String {
    use windows::Win32::UI::WindowsAndMessaging::{SystemParametersInfoW, SPI_GETDESKWALLPAPER, SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS};
    let mut buf = [0u16; 520];
    unsafe {
        let _ = SystemParametersInfoW(
            SPI_GETDESKWALLPAPER,
            buf.len() as u32,
            Some(buf.as_mut_ptr() as *mut _),
            SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0),
        );
    }
    from_wide(&buf)
}
