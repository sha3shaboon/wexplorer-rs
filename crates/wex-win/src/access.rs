//! The system's accessibility settings: high contrast and its colors,
//! animation effects, and the display language's reading direction.

use wex_core::access::{HcPalette, SystemAccess};
use wex_core::Color;
use windows::core::BOOL;
use windows::core::PCWSTR;
use windows::Win32::Globalization::{GetLocaleInfoEx, LOCALE_IREADINGLAYOUT};
use windows::Win32::Graphics::Gdi::*;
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

pub fn system() -> SystemAccess {
    SystemAccess { high_contrast: high_contrast_on().then(palette), animations: animations_on(), rtl: ui_rtl() }
}
