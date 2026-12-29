//! Translucent backdrops behind our windows (blur, acrylic, Mica) and other
//! DWM window attributes.

use windows::core::{s, w};
use windows::Win32::Foundation::HWND;
use windows::Win32::Graphics::Dwm::*;
use windows::Win32::System::LibraryLoader::{GetModuleHandleW, GetProcAddress};
use windows::Win32::UI::Controls::MARGINS;

use wex_core::config::Backdrop;
use wex_core::Color;

#[repr(C)]
struct AccentPolicy {
    accent_state: u32,
    accent_flags: u32,
    gradient_color: u32,
    animation_id: u32,
}

#[repr(C)]
struct CompositionAttribData {
    attrib: u32,
    data: *mut core::ffi::c_void,
    size: usize,
}

const WCA_ACCENT_POLICY: u32 = 19;
const ACCENT_DISABLED: u32 = 0;
const ACCENT_ENABLE_BLURBEHIND: u32 = 3;
const ACCENT_ENABLE_ACRYLICBLURBEHIND: u32 = 4;

type SetWindowCompositionAttribute = unsafe extern "system" fn(HWND, *mut CompositionAttribData) -> i32;

static BLUR_ALLOWED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(true);

/// Whether blur may be asked of the undocumented call (M26: off when its
/// check failed, or a test forces it off). Windows then keep plain alpha.
pub fn set_blur_allowed(on: bool) {
    BLUR_ALLOWED.store(on, std::sync::atomic::Ordering::Relaxed);
}

pub fn blur_allowed() -> bool {
    BLUR_ALLOWED.load(std::sync::atomic::Ordering::Relaxed)
}

/// The start-up check of blur (M26): user32 still exports the call.
pub fn probe_blur() -> Result<String, String> {
    unsafe {
        let user32 = GetModuleHandleW(w!("user32.dll")).map_err(|e| format!("user32: {e}"))?;
        GetProcAddress(user32, s!("SetWindowCompositionAttribute"))
            .map(|_| "user32 exports SetWindowCompositionAttribute".to_owned())
            .ok_or_else(|| "user32 no longer exports SetWindowCompositionAttribute".to_owned())
    }
}

/// `SetWindowCompositionAttribute` is undocumented but stable since Windows
/// 10 1803 and is what every third-party taskbar uses for blur on popups.
fn set_accent(hwnd: HWND, state: u32, tint: Color) -> bool {
    if state != ACCENT_DISABLED && !BLUR_ALLOWED.load(std::sync::atomic::Ordering::Relaxed) {
        return false;
    }
    unsafe {
        let Ok(user32) = GetModuleHandleW(w!("user32.dll")) else { return false };
        let Some(f) = GetProcAddress(user32, s!("SetWindowCompositionAttribute")) else { return false };
        let f: SetWindowCompositionAttribute = std::mem::transmute(f);
        // Acrylic with a fully transparent tint renders black on some builds.
        let tint = tint.with_alpha(tint.a.max(1.0 / 255.0));
        let mut policy = AccentPolicy { accent_state: state, accent_flags: 0, gradient_color: tint.to_abgr_u32(), animation_id: 0 };
        let mut data = CompositionAttribData {
            attrib: WCA_ACCENT_POLICY,
            data: &mut policy as *mut _ as *mut _,
            size: std::mem::size_of::<AccentPolicy>(),
        };
        f(hwnd, &mut data) != 0
    }
}

fn set_dwm_u32(hwnd: HWND, attr: DWMWINDOWATTRIBUTE, value: u32) -> bool {
    unsafe { DwmSetWindowAttribute(hwnd, attr, &value as *const u32 as *const _, 4).is_ok() }
}

/// Apply `kind` behind `hwnd`. `tint` is mixed into blur/acrylic (our own
/// content draws the main background color on top). Returns false when the
/// system does not support it; the window then just uses plain alpha.
/// `dark` picks the dark variant of system-drawn parts and of the Mica tint.
pub fn apply(hwnd: HWND, kind: Backdrop, tint: Color, dark: bool) -> bool {
    set_dwm_u32(hwnd, DWMWA_USE_IMMERSIVE_DARK_MODE, dark as u32);
    match kind {
        Backdrop::None => {
            set_accent(hwnd, ACCENT_DISABLED, tint);
            true
        }
        Backdrop::Blur => set_accent(hwnd, ACCENT_ENABLE_BLURBEHIND, tint.with_alpha(0.0)),
        Backdrop::Acrylic => set_accent(hwnd, ACCENT_ENABLE_ACRYLICBLURBEHIND, tint.with_alpha(0.01)),
        Backdrop::Mica => system_backdrop(hwnd, 2),    // DWMSBT_MAINWINDOW
        Backdrop::MicaAlt => system_backdrop(hwnd, 4), // DWMSBT_TABBEDWINDOW
    }
}

fn system_backdrop(hwnd: HWND, kind: u32) -> bool {
    let m = MARGINS { cxLeftWidth: -1, cxRightWidth: -1, cyTopHeight: -1, cyBottomHeight: -1 };
    unsafe {
        let _ = DwmExtendFrameIntoClientArea(hwnd, &m);
    }
    set_dwm_u32(hwnd, DWMWA_SYSTEMBACKDROP_TYPE, kind)
}

/// A backdrop for an ordinary (movable, resizable) window: DWM's own
/// materials only, which keep up while the window moves (the blur-behind
/// accent of [`apply`] lags behind a dragged window).
///
/// `Blur` is plain blur-behind: glass that stays glass while the window is
/// inactive (DWM's own acrylic and Mica turn solid then) and keeps up with
/// a dragged window (acrylic blur-behind does not).
pub fn apply_window(hwnd: HWND, kind: Backdrop, dark: bool) -> bool {
    set_dwm_u32(hwnd, DWMWA_USE_IMMERSIVE_DARK_MODE, dark as u32);
    let blur = kind == Backdrop::Blur;
    let accent_ok = set_accent(hwnd, if blur { ACCENT_ENABLE_BLURBEHIND } else { ACCENT_DISABLED }, Color::TRANSPARENT);
    let sbt = match kind {
        Backdrop::None | Backdrop::Blur => 1, // DWMSBT_NONE
        Backdrop::Acrylic => 3,               // DWMSBT_TRANSIENTWINDOW
        Backdrop::Mica => 2,
        Backdrop::MicaAlt => 4,
    };
    let sbt_ok = system_backdrop(hwnd, sbt);
    if blur {
        accent_ok
    } else {
        sbt_ok
    }
}

/// Ask DWM to round a frameless window's corners (Windows 11; ignored
/// elsewhere). DWM draws no border round it: a rounded window otherwise
/// gets a 1-pixel system border, which DWM shows at full strength while our
/// content fades in or out (a ghost outline), and round the see-through
/// parts of a window as well. The window draws its own rim.
pub fn round_corners(hwnd: HWND, small: bool) {
    let pref = if small { DWMWCP_ROUNDSMALL } else { DWMWCP_ROUND };
    set_dwm_u32(hwnd, DWMWA_WINDOW_CORNER_PREFERENCE, pref.0 as u32);
    no_border(hwnd);
}

/// Square corners and no system border, for a frameless window that fills
/// a strip of the screen (a taskbar across the screen, whose see-through
/// parts must show nothing of the window).
pub fn square_corners(hwnd: HWND) {
    set_dwm_u32(hwnd, DWMWA_WINDOW_CORNER_PREFERENCE, DWMWCP_DONOTROUND.0 as u32);
    no_border(hwnd);
}

/// The border colour DWM draws round `hwnd` (0xFFFFFFFE: none), if it says.
pub fn border_color(hwnd: HWND) -> Option<u32> {
    let mut v = 0u32;
    unsafe { DwmGetWindowAttribute(hwnd, DWMWA_BORDER_COLOR, &mut v as *mut u32 as *mut _, 4).ok().map(|_| v) }
}

/// DWM's corner preference for `hwnd` (0 default, 1 square, 2 round, 3 small).
pub fn corner_preference(hwnd: HWND) -> Option<u32> {
    let mut v = 0u32;
    unsafe { DwmGetWindowAttribute(hwnd, DWMWA_WINDOW_CORNER_PREFERENCE, &mut v as *mut u32 as *mut _, 4).ok().map(|_| v) }
}

/// Turn DWM's own open, close, minimize and restore animations for `hwnd`
/// off (`true`) or back on.
pub fn transitions_off(hwnd: HWND, off: bool) {
    let v: u32 = off.into();
    unsafe {
        let _ = DwmSetWindowAttribute(hwnd, DWMWA_TRANSITIONS_FORCEDISABLED, &v as *const u32 as *const _, 4);
    }
}

/// Keep DWM from drawing any border color on our frameless windows.
pub fn no_border(hwnd: HWND) {
    set_dwm_u32(hwnd, DWMWA_BORDER_COLOR, 0xFFFF_FFFE); // DWMWA_COLOR_NONE
}

/// Have DWM keep a shown window out of sight (`on`), or put it back. A
/// window shown cloaked is composed already, live previews and all, so
/// taking the cloak off shows it on DWM's next frame, sooner than
/// `ShowWindow` would.
pub fn cloak(hwnd: HWND, on: bool) {
    let v: u32 = on.into();
    unsafe {
        let _ = DwmSetWindowAttribute(hwnd, DWMWA_CLOAK, &v as *const u32 as *const _, 4);
    }
}

/// True when DWM hides the window (other virtual desktop, suspended app...).
pub fn is_cloaked(hwnd: HWND) -> bool {
    let mut v = 0u32;
    unsafe { DwmGetWindowAttribute(hwnd, DWMWA_CLOAKED, &mut v as *mut u32 as *mut _, 4).is_ok() && v != 0 }
}

/// Window bounds without the invisible resize borders.
pub fn visible_bounds(hwnd: HWND) -> Option<wex_core::geom::PxRect> {
    let mut r = windows::Win32::Foundation::RECT::default();
    unsafe {
        DwmGetWindowAttribute(hwnd, DWMWA_EXTENDED_FRAME_BOUNDS, &mut r as *mut _ as *mut _, std::mem::size_of_val(&r) as u32).ok()?;
    }
    Some(crate::window::px_rect(r))
}
