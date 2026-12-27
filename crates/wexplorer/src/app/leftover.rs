//! Hides Windows' own shell pop-ups that are left over in shell mode (see
//! [`wex_core::leftovers`]): a WinEvent hook sees each window as it is
//! shown, and the ones the shell replaces are hidden at once.

use std::sync::atomic::{AtomicIsize, AtomicU32, AtomicU8, Ordering};

use windows::Win32::Foundation::{HWND, LPARAM, RECT};
use windows::Win32::UI::Accessibility::{SetWinEventHook, HWINEVENTHOOK};
use windows::Win32::UI::WindowsAndMessaging::{
    EnumWindows, GetAncestor, GetClassNameW, GetForegroundWindow, GetWindowRect, GetWindowThreadProcessId, IsWindow, IsWindowVisible,
    ShowWindow, EVENT_OBJECT_SHOW, GA_ROOT, OBJID_WINDOW, SW_HIDE, WINEVENT_OUTOFCONTEXT, WINEVENT_SKIPOWNPROCESS,
};
use windows_core::BOOL;

use wex_core::leftovers::{is_leftover, Shown};

use super::log;

/// 0: hide nothing; 2: every leftover.
static MODE: AtomicU8 = AtomicU8::new(0);
static HIDDEN: AtomicU32 = AtomicU32::new(0);
/// Whether Windows' toast banner is recognised and hidden (M26: off when
/// its guard is hidden).
static BANNERS: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(true);

pub fn banners_on() -> bool {
    BANNERS.load(Ordering::Relaxed)
}

pub fn set_banners(on: bool) {
    BANNERS.store(on, Ordering::Relaxed);
}

/// Its screen's scale, and whether its outer corner sits at the work
/// area's bottom corner (right, or left for a right-to-left banner).
fn corner_of(hwnd: HWND, r: &RECT) -> (f32, bool) {
    use windows::Win32::Graphics::Gdi::{GetMonitorInfoW, MonitorFromWindow, MONITORINFO, MONITOR_DEFAULTTONEAREST};
    use windows::Win32::UI::HiDpi::GetDpiForWindow;
    let scale = (unsafe { GetDpiForWindow(hwnd) } as f32 / 96.0).max(1.0);
    let mut mi = MONITORINFO { cbSize: std::mem::size_of::<MONITORINFO>() as u32, ..Default::default() };
    let ok = unsafe { GetMonitorInfoW(MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST), &mut mi) }.as_bool();
    if !ok {
        return (scale, false);
    }
    let w = mi.rcWork;
    let near = |a: i32, b: i32| (a - b).abs() as f32 <= 72.0 * scale;
    (scale, near(r.bottom, w.bottom) && (near(r.right, w.right) || near(r.left, w.left)))
}

/// Off, or every leftover.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Hide {
    Nothing,
    All,
}

/// Installs the hook (once; on the UI thread, whose message loop runs it)
/// and sets what it hides.
pub fn set(hide: Hide) {
    let was = MODE.swap(
        match hide {
            Hide::Nothing => 0,
            Hide::All => 2,
        },
        Ordering::Relaxed,
    );
    thread_local! {
        static HOOK: std::cell::Cell<Option<isize>> = const { std::cell::Cell::new(None) };
    }
    if hide != Hide::Nothing && HOOK.with(|h| h.get().is_none()) {
        let h = unsafe {
            SetWinEventHook(
                EVENT_OBJECT_SHOW,
                EVENT_OBJECT_SHOW,
                None,
                Some(on_show),
                0,
                0,
                WINEVENT_OUTOFCONTEXT | WINEVENT_SKIPOWNPROCESS,
            )
        };
        if h.is_invalid() {
            log::warn("leftover pop-ups: no WinEvent hook");
        } else {
            HOOK.with(|c| c.set(Some(h.0 as isize)));
        }
    }
    if was != MODE.load(Ordering::Relaxed) {
        log::info(&format!("leftover pop-ups: {hide:?}"));
        // Those already up when the shell starts (or the option is turned on).
        if hide != Hide::Nothing {
            unsafe {
                let _ = EnumWindows(Some(sweep_one), LPARAM(0));
                foreground(GetForegroundWindow());
            }
        }
    }
}

unsafe extern "system" fn sweep_one(hwnd: HWND, _: LPARAM) -> BOOL {
    unsafe {
        if IsWindowVisible(hwnd).as_bool() {
            consider(hwnd);
        }
    }
    true.into()
}

/// How many windows were hidden so far (for the self-test).
pub fn hidden() -> u32 {
    HIDDEN.load(Ordering::Relaxed)
}

fn class_of(hwnd: HWND) -> String {
    let mut buf = [0u16; 128];
    let n = unsafe { GetClassNameW(hwnd, &mut buf) };
    String::from_utf16_lossy(&buf[..n.max(0) as usize])
}

unsafe extern "system" fn on_show(_hook: HWINEVENTHOOK, _event: u32, hwnd: HWND, id_object: i32, id_child: i32, _thread: u32, _time: u32) {
    if id_object != OBJID_WINDOW.0 || id_child != 0 || hwnd.is_invalid() {
        return;
    }
    consider(hwnd);
}

/// What `hwnd` is, if it is a leftover: (process file name, class, size).
fn leftover(hwnd: HWND) -> Option<(String, String, i32, i32)> {
    if MODE.load(Ordering::Relaxed) == 0 || hwnd.is_invalid() {
        return None;
    }
    let mut pid = 0u32;
    unsafe { GetWindowThreadProcessId(hwnd, Some(&mut pid)) };
    if pid == std::process::id() {
        return None;
    }
    let top_level = unsafe { GetAncestor(hwnd, GA_ROOT) } == hwnd;
    if !top_level {
        return None;
    }
    let class = class_of(hwnd);
    let process = wex_win::icons::window_exe(hwnd).unwrap_or_default();
    let mut r = RECT::default();
    unsafe {
        let _ = GetWindowRect(hwnd, &mut r);
    }
    let title = super::tracker::title(hwnd);
    let (scale, at_corner) = corner_of(hwnd, &r);
    let shown = Shown {
        process: &process,
        class: &class,
        title: &title,
        top_level,
        width: r.right - r.left,
        height: r.bottom - r.top,
        scale,
        at_corner,
    };
    if !is_leftover(&shown, true, BANNERS.load(Ordering::Relaxed)) {
        // Windows' own pop-ups that stay, named, so a new host can be added.
        if class == "Windows.UI.Core.CoreWindow" && shown.width > 1 && shown.height > 1 {
            log::info(&format!("pop-up kept: {process} {class} {title:?} ({}x{})", shown.width, shown.height));
        }
        return None;
    }
    let name = process.rsplit('\\').next().unwrap_or(&process).to_owned();
    let (w, h) = (shown.width, shown.height);
    Some((name, class, w, h))
}

/// Hides `hwnd` if it is a leftover.
fn consider(hwnd: HWND) {
    let Some((name, class, w, h)) = leftover(hwnd) else { return };
    unsafe {
        let _ = ShowWindow(hwnd, SW_HIDE);
    }
    let n = HIDDEN.fetch_add(1, Ordering::Relaxed) + 1;
    log::info(&format!("leftover pop-up hidden: {name} {class} ({w}x{h}), {n} so far"));
}

/// The last window in front that was not a leftover.
static LAST_FRONT: AtomicIsize = AtomicIsize::new(0);

/// A window came to the front. Windows' banner can keep the foreground
/// (and with it the keyboard) after it is hidden: give it back to the
/// window that had it.
pub fn foreground(hwnd: HWND) {
    if leftover(hwnd).is_none() {
        if !hwnd.is_invalid() {
            LAST_FRONT.store(hwnd.0 as isize, Ordering::Relaxed);
        }
        return;
    }
    if unsafe { IsWindowVisible(hwnd) }.as_bool() {
        consider(hwnd);
    }
    let prev = HWND(LAST_FRONT.load(Ordering::Relaxed) as *mut _);
    if !prev.is_invalid() && unsafe { IsWindow(Some(prev)) }.as_bool() {
        log::info("leftover pop-up had the foreground: given back");
        super::startmenu::force_foreground(prev);
    }
}
