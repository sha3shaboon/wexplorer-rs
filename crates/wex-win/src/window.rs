//! Window classes, creation, DPI helpers and deferred actions.
//!
//! The shell keeps all of its state in one place and window procedures
//! borrow it. Some Win32 calls (showing, moving or destroying our own
//! windows) send messages back to us synchronously, which would need a
//! second borrow. Such calls are queued with [`defer`] and run by
//! [`run_deferred`] once the current message is done.

use std::cell::RefCell;
use std::collections::{HashSet, VecDeque};

use windows::core::{Result, PCWSTR};
use windows::Win32::Foundation::{HWND, RECT};
use windows::Win32::Graphics::Gdi::{
    GetMonitorInfoW, MonitorFromPoint, MonitorFromWindow, HMONITOR, MONITORINFO, MONITOR_DEFAULTTONEAREST, MONITOR_DEFAULTTOPRIMARY,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::HiDpi::{GetDpiForMonitor, GetDpiForWindow, MDT_EFFECTIVE_DPI};
use windows::Win32::UI::WindowsAndMessaging::*;

use wex_core::geom::PxRect;

use crate::util::wide;

thread_local! {
    static REGISTERED: RefCell<HashSet<String>> = RefCell::new(HashSet::new());
    static DEFERRED: RefCell<VecDeque<Box<dyn FnOnce()>>> = RefCell::new(VecDeque::new());
}

/// Queue `f` to run after the current message has been handled.
pub fn defer(f: impl FnOnce() + 'static) {
    DEFERRED.with(|q| q.borrow_mut().push_back(Box::new(f)));
}

/// Run queued actions (including any they queue in turn).
pub fn run_deferred() {
    loop {
        let next = DEFERRED.with(|q| q.borrow_mut().pop_front());
        match next {
            Some(f) => f(),
            None => break,
        }
    }
}

pub struct ClassSpec<'a> {
    pub name: &'a str,
    pub wndproc: WNDPROC,
    /// Extra class styles (e.g. `CS_DROPSHADOW`). `CS_DBLCLKS` is always set.
    pub style: WNDCLASS_STYLES,
}

pub fn register_class(spec: &ClassSpec) -> Result<()> {
    if REGISTERED.with(|r| r.borrow().contains(spec.name)) {
        return Ok(());
    }
    let name = wide(spec.name);
    unsafe {
        let hinstance = GetModuleHandleW(None)?;
        let wc = WNDCLASSEXW {
            cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
            style: CS_DBLCLKS | spec.style,
            lpfnWndProc: spec.wndproc,
            hInstance: hinstance.into(),
            hCursor: LoadCursorW(None, IDC_ARROW)?,
            lpszClassName: PCWSTR(name.as_ptr()),
            ..Default::default()
        };
        if RegisterClassExW(&wc) == 0 {
            return Err(windows::core::Error::from_thread());
        }
    }
    REGISTERED.with(|r| r.borrow_mut().insert(spec.name.to_owned()));
    Ok(())
}

pub struct CreateSpec<'a> {
    pub class: &'a str,
    pub title: &'a str,
    pub style: WINDOW_STYLE,
    pub ex_style: WINDOW_EX_STYLE,
    pub rect: PxRect,
    pub owner: Option<HWND>,
}

/// Create a top-level window. Call this outside of any state borrow:
/// creation sends `WM_NCCREATE`/`WM_CREATE`/`WM_SIZE` synchronously.
pub fn create_window(spec: &CreateSpec) -> Result<HWND> {
    let class = wide(spec.class);
    let title = wide(spec.title);
    unsafe {
        let hinstance = GetModuleHandleW(None)?;
        CreateWindowExW(
            spec.ex_style,
            PCWSTR(class.as_ptr()),
            PCWSTR(title.as_ptr()),
            spec.style,
            spec.rect.left,
            spec.rect.top,
            spec.rect.width(),
            spec.rect.height(),
            spec.owner,
            None,
            Some(hinstance.into()),
            None,
        )
    }
}

pub fn dpi_of_window(hwnd: HWND) -> u32 {
    let d = unsafe { GetDpiForWindow(hwnd) };
    if d == 0 {
        96
    } else {
        d
    }
}

pub fn dpi_of_monitor(mon: HMONITOR) -> u32 {
    let (mut x, mut y) = (96u32, 96u32);
    unsafe {
        if GetDpiForMonitor(mon, MDT_EFFECTIVE_DPI, &mut x, &mut y).is_err() {
            return 96;
        }
    }
    x
}

pub fn px_rect(r: RECT) -> PxRect {
    PxRect::new(r.left, r.top, r.right, r.bottom)
}

pub fn win_rect(r: PxRect) -> RECT {
    RECT { left: r.left, top: r.top, right: r.right, bottom: r.bottom }
}

#[derive(Debug, Clone, Copy)]
pub struct MonitorInfo {
    pub handle: HMONITOR,
    pub bounds: PxRect,
    pub work: PxRect,
    pub dpi: u32,
    pub primary: bool,
}

pub fn monitor_info(mon: HMONITOR) -> Option<MonitorInfo> {
    let mut mi = MONITORINFO { cbSize: std::mem::size_of::<MONITORINFO>() as u32, ..Default::default() };
    unsafe {
        if !GetMonitorInfoW(mon, &mut mi).as_bool() {
            return None;
        }
    }
    Some(MonitorInfo {
        handle: mon,
        bounds: px_rect(mi.rcMonitor),
        work: px_rect(mi.rcWork),
        dpi: dpi_of_monitor(mon),
        primary: mi.dwFlags & 1 != 0, // MONITORINFOF_PRIMARY
    })
}

/// A monitor's device name (`\\\\.\\DISPLAY2`).
pub fn monitor_device(mon: HMONITOR) -> String {
    use windows::Win32::Graphics::Gdi::MONITORINFOEXW;
    let mut mi = MONITORINFOEXW::default();
    mi.monitorInfo.cbSize = std::mem::size_of::<MONITORINFOEXW>() as u32;
    unsafe {
        if !GetMonitorInfoW(mon, &mut mi as *mut MONITORINFOEXW as *mut MONITORINFO).as_bool() {
            return String::new();
        }
    }
    let n = mi.szDevice.iter().position(|&c| c == 0).unwrap_or(mi.szDevice.len());
    String::from_utf16_lossy(&mi.szDevice[..n])
}

/// The device name of the monitor with these bounds.
pub fn device_at(bounds: PxRect) -> Option<String> {
    all_monitors().into_iter().find(|m| m.bounds == bounds).map(|m| monitor_device(m.handle))
}

pub fn primary_monitor() -> Option<MonitorInfo> {
    monitor_info(unsafe { MonitorFromPoint(Default::default(), MONITOR_DEFAULTTOPRIMARY) })
}

pub fn monitor_of_window(hwnd: HWND) -> Option<MonitorInfo> {
    monitor_info(unsafe { MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST) })
}

pub fn all_monitors() -> Vec<MonitorInfo> {
    use windows::Win32::Foundation::{LPARAM, TRUE};
    use windows::Win32::Graphics::Gdi::{EnumDisplayMonitors, HDC};
    unsafe extern "system" fn cb(mon: HMONITOR, _: HDC, _: *mut RECT, lp: LPARAM) -> windows::core::BOOL {
        let v = unsafe { &mut *(lp.0 as *mut Vec<MonitorInfo>) };
        if let Some(mi) = monitor_info(mon) {
            v.push(mi);
        }
        TRUE
    }
    let mut v: Vec<MonitorInfo> = Vec::new();
    unsafe {
        let _ = EnumDisplayMonitors(None, None, Some(cb), LPARAM(&mut v as *mut _ as isize));
    }
    v
}

/// The bounding box of all monitors (`SM_*VIRTUALSCREEN`).
pub fn virtual_screen() -> PxRect {
    unsafe {
        let x = GetSystemMetrics(SM_XVIRTUALSCREEN);
        let y = GetSystemMetrics(SM_YVIRTUALSCREEN);
        let w = GetSystemMetrics(SM_CXVIRTUALSCREEN);
        let h = GetSystemMetrics(SM_CYVIRTUALSCREEN);
        PxRect::new(x, y, x + w, y + h)
    }
}

pub fn client_size(hwnd: HWND) -> (u32, u32) {
    let mut r = RECT::default();
    unsafe {
        let _ = GetClientRect(hwnd, &mut r);
    }
    ((r.right - r.left).max(1) as u32, (r.bottom - r.top).max(1) as u32)
}

pub fn window_rect(hwnd: HWND) -> PxRect {
    let mut r = RECT::default();
    unsafe {
        let _ = GetWindowRect(hwnd, &mut r);
    }
    px_rect(r)
}

/// Set a window's title (the taskbar button and Alt+Tab show it).
pub fn set_title(hwnd: HWND, title: &str) {
    let w = wide(title);
    unsafe {
        let _ = SetWindowTextW(hwnd, PCWSTR(w.as_ptr()));
    }
}

/// Ask other wexplorer programs' windows (by class) to read their settings
/// again, as Windows' WM_SETTINGCHANGE does: for a change only wexplorer
/// makes, such as its language.
pub fn nudge_windows(class: &str) {
    let c = wide(class);
    let mut after: Option<HWND> = None;
    unsafe {
        while let Ok(h) = FindWindowExW(None, after, PCWSTR(c.as_ptr()), PCWSTR::null()) {
            if h.0.is_null() {
                break;
            }
            let _ = PostMessageW(Some(h), WM_SETTINGCHANGE, windows::Win32::Foundation::WPARAM(0), windows::Win32::Foundation::LPARAM(0));
            after = Some(h);
        }
    }
}

/// Show a window whose first frame was drawn while it was hidden. DWM then
/// opens it with its content: shown first and drawn after, its opening
/// animation plays an empty frame (border and shadow without the inside).
pub fn show_drawn(hwnd: HWND, cmd: SHOW_WINDOW_CMD) {
    unsafe {
        // The frame drawn is with the compositor before the window shows.
        let _ = windows::Win32::Graphics::Dwm::DwmFlush();
        let _ = ShowWindow(hwnd, cmd);
    }
}

/// Hide a window of ours at once, before its content goes with its
/// surface: DWM's closing animation would play its frame alone (a ghost
/// border).
pub fn hide_at_once(hwnd: HWND) {
    crate::backdrop::transitions_off(hwnd, true);
    unsafe {
        let _ = ShowWindow(hwnd, SW_HIDE);
    }
}

/// [`hide_at_once`], then destroy it.
pub fn destroy_at_once(hwnd: HWND) {
    hide_at_once(hwnd);
    unsafe {
        let _ = DestroyWindow(hwnd);
    }
}
