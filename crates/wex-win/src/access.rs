//! The system's accessibility settings: high contrast and its colors,
//! animation effects, and the display language's reading direction.

use wex_core::access::{HcPalette, SystemAccess, SystemLook};
use wex_core::design::AccentPalette;
use wex_core::Color;
use windows::core::BOOL;
use windows::core::PCWSTR;
use windows::Win32::Globalization::{GetLocaleInfoEx, LOCALE_IREADINGLAYOUT};
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::System::Registry::{RegGetValueW, HKEY_CURRENT_USER, RRF_RT_REG_BINARY, RRF_RT_REG_DWORD};
use windows::Win32::UI::Accessibility::{HCF_HIGHCONTRASTON, HIGHCONTRASTW};
use windows::Win32::UI::WindowsAndMessaging::{
    SystemParametersInfoW, SPI_GETCLIENTAREAANIMATION, SPI_GETHIGHCONTRAST, SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS,
};

fn sys_color(i: SYS_COLOR_INDEX) -> Color {
    // COLORREF is 0x00BBGGRR.
    let v = unsafe { GetSysColor(i) };
    let (r, g, b) = (v & 0xFF, (v >> 8) & 0xFF, (v >> 16) & 0xFF);
    Color::rgba(r as f32 / 255.0, g as f32 / 255.0, b as f32 / 255.0, 1.0)
}

/// Whether high contrast is on.
pub fn high_contrast_on() -> bool {
    let mut hc = HIGHCONTRASTW { cbSize: std::mem::size_of::<HIGHCONTRASTW>() as u32, ..Default::default() };
    let ok = unsafe {
        SystemParametersInfoW(
            SPI_GETHIGHCONTRAST,
            hc.cbSize,
            Some((&mut hc as *mut HIGHCONTRASTW).cast()),
            SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0),
        )
    };
    ok.is_ok() && hc.dwFlags.contains(HCF_HIGHCONTRASTON)
}

/// The current system colors (the high contrast theme's when it is on).
pub fn palette() -> HcPalette {
    HcPalette {
        window: sys_color(COLOR_WINDOW),
        window_text: sys_color(COLOR_WINDOWTEXT),
        highlight: sys_color(COLOR_HIGHLIGHT),
        highlight_text: sys_color(COLOR_HIGHLIGHTTEXT),
        button_face: sys_color(COLOR_BTNFACE),
        button_text: sys_color(COLOR_BTNTEXT),
        gray_text: sys_color(COLOR_GRAYTEXT),
        hotlight: sys_color(COLOR_HOTLIGHT),
    }
}

/// "Animation effects" in Settings (off means reduce motion).
pub fn animations_on() -> bool {
    let mut on = BOOL(1);
    let ok = unsafe {
        SystemParametersInfoW(SPI_GETCLIENTAREAANIMATION, 0, Some((&mut on as *mut BOOL).cast()), SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0))
    };
    ok.is_err() || on.as_bool()
}

/// The user's display language reads right to left (Arabic, Hebrew...).
pub fn ui_rtl() -> bool {
    let mut buf = [0u16; 4];
    let n = unsafe { GetLocaleInfoEx(PCWSTR::null(), LOCALE_IREADINGLAYOUT, Some(&mut buf)) };
    n > 1 && buf[0] == u16::from(b'1')
}

fn hkcu_dword(key: &str, name: &str) -> Option<u32> {
    let k = crate::util::wide(key);
    let n = crate::util::wide(name);
    let mut v = 0u32;
    let mut len = 4u32;
    let r = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            PCWSTR(k.as_ptr()),
            PCWSTR(n.as_ptr()),
            RRF_RT_REG_DWORD,
            None,
            Some((&mut v as *mut u32).cast()),
            Some(&mut len),
        )
    };
    r.is_ok().then_some(v)
}

fn hkcu_binary(key: &str, name: &str) -> Option<Vec<u8>> {
    let k = crate::util::wide(key);
    let n = crate::util::wide(name);
    let mut buf = vec![0u8; 64];
    let mut len = buf.len() as u32;
    let r = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            PCWSTR(k.as_ptr()),
            PCWSTR(n.as_ptr()),
            RRF_RT_REG_BINARY,
            None,
            Some(buf.as_mut_ptr().cast()),
            Some(&mut len),
        )
    };
    r.is_ok().then(|| {
        buf.truncate(len as usize);
        buf
    })
}

const PERSONALIZE: &str = r"Software\Microsoft\Windows\CurrentVersion\Themes\Personalize";
const ACCENT: &str = r"Software\Microsoft\Windows\CurrentVersion\Explorer\Accent";

/// Settings > Personalization > Colors: light or dark mode for Windows and
/// for apps, the accent color, transparency effects.
pub fn look() -> SystemLook {
    // A missing value means Windows' default: dark Windows mode, light apps,
    // transparency on.
    SystemLook {
        light_system: hkcu_dword(PERSONALIZE, "SystemUsesLightTheme").unwrap_or(0) != 0,
        light_apps: hkcu_dword(PERSONALIZE, "AppsUseLightTheme").unwrap_or(1) != 0,
        accent: hkcu_binary(ACCENT, "AccentPalette").and_then(|b| AccentPalette::from_registry(&b)),
        no_transparency: hkcu_dword(PERSONALIZE, "EnableTransparency").unwrap_or(1) == 0,
        // The shell reads the wallpaper itself (see its glass picture).
        wallpaper_color: None,
        wallpaper_light: false,
    }
}

pub fn system() -> SystemAccess {
    SystemAccess {
        high_contrast: high_contrast_on().then(palette),
        animations: animations_on(),
        rtl: ui_rtl(),
        look: look(),
        tablet: tablet_posture(),
    }
}

/// A PC with a built-in touch screen, in tablet posture: a convertible
/// folded back or a detachable without its keyboard (Windows sends
/// `WM_SETTINGCHANGE("ConvertibleSlateMode")` when that changes).
pub fn tablet_posture() -> bool {
    use windows::Win32::UI::WindowsAndMessaging::{GetSystemMetrics, SM_CONVERTIBLESLATEMODE, SM_DIGITIZER};
    const NID_INTEGRATED_TOUCH: i32 = 0x01;
    const NID_READY: i32 = 0x80;
    let digitizer = unsafe { GetSystemMetrics(SM_DIGITIZER) };
    let touch = digitizer & NID_INTEGRATED_TOUCH != 0 && digitizer & NID_READY != 0;
    // Zero means slate (tablet) mode.
    touch && unsafe { GetSystemMetrics(SM_CONVERTIBLESLATEMODE) } == 0
}
