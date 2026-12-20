//! Becoming the shell: the registrations explorer.exe normally makes, plus
//! the AppBar protocol used when running next to explorer in dev mode.

use windows::core::{s, w, PCWSTR};
use windows::Win32::Foundation::{HWND, LPARAM, RECT};
use windows::Win32::System::LibraryLoader::{GetModuleHandleW, GetProcAddress};
use windows::Win32::System::Threading::GetCurrentProcessId;
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::Shell::*;
use windows::Win32::UI::WindowsAndMessaging::*;

use wex_core::config::Edge;
use wex_core::geom::PxRect;
use wex_win::window::{px_rect, win_rect};

use super::log;

type HwndFn = unsafe extern "system" fn(HWND) -> i32;

fn user32_fn(name: windows::core::PCSTR) -> Option<HwndFn> {
    unsafe {
        let m = GetModuleHandleW(w!("user32.dll")).ok()?;
        GetProcAddress(m, name).map(|f| std::mem::transmute::<_, HwndFn>(f))
    }
}

fn window_pid(hwnd: HWND) -> u32 {
    let mut pid = 0;
    unsafe { GetWindowThreadProcessId(hwnd, Some(&mut pid)) };
    pid
}

/// True when some other process (normally explorer.exe) is the shell. The
/// Store-app host (`ShellAppRuntime.exe`, see `apphost`) owns the shell
/// window when we run, but it is ours, not another shell.
pub fn another_shell_running() -> bool {
    let me = unsafe { GetCurrentProcessId() };
    let foreign = |hwnd: HWND| !hwnd.is_invalid() && window_pid(hwnd) != me && !super::apphost::is_host_window(hwnd);
    foreign(unsafe { GetShellWindow() }) || foreign(unsafe { FindWindowW(w!("Shell_TrayWnd"), PCWSTR::null()) }.unwrap_or_default())
}

/// Register `desktop` as the shell's desktop window and `controller` as the
/// task manager window, which makes Windows send us shell hook messages,
/// Ctrl+Esc (`SC_TASKLIST`) and the like. `SetShellWindow`,
/// `SetProgmanWindow` and `SetTaskmanWindow` are user32 exports that are
/// not in the SDK headers; every alternative shell uses them. With
/// `shell_window` false the Store-app host keeps the shell window.
pub fn claim_shell(desktop: HWND, controller: HWND, shell_window: bool) -> bool {
    let mut ok = true;
    let all = [(s!("SetShellWindow"), desktop), (s!("SetProgmanWindow"), desktop), (s!("SetTaskmanWindow"), controller)];
    for (name, hwnd) in all.into_iter().skip(if shell_window { 0 } else { 2 }) {
        let done = user32_fn(name).map(|f| unsafe { f(hwnd) } != 0).unwrap_or(false);
        if !done {
            log::warn(&format!("{} failed", unsafe { name.to_string() }.unwrap_or_default()));
            ok = false;
        }
    }
    ok
}

/// Minimized windows: without explorer, Windows parks them as tiny title bars
/// above the bottom-left corner. Tell it to hide them (the taskbar shows them).
pub fn hide_minimized_windows() {
    let mut mm = MINIMIZEDMETRICS { cbSize: std::mem::size_of::<MINIMIZEDMETRICS>() as u32, ..Default::default() };
    unsafe {
        let _ = SystemParametersInfoW(
            SPI_GETMINIMIZEDMETRICS,
            mm.cbSize,
            Some(&mut mm as *mut _ as *mut _),
            SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0),
        );
        mm.iArrange = MINIMIZEDMETRICS_ARRANGE(ARW_HIDE);
        let _ = SystemParametersInfoW(
            SPI_SETMINIMIZEDMETRICS,
            mm.cbSize,
            Some(&mut mm as *mut _ as *mut _),
            SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0),
        );
    }
}

pub fn work_area() -> PxRect {
    let mut r = RECT::default();
    unsafe {
        let _ = SystemParametersInfoW(SPI_GETWORKAREA, 0, Some(&mut r as *mut _ as *mut _), SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0));
    }
    px_rect(r)
}

/// Reserve screen space for the taskbar on the primary monitor. Maximized
/// windows are resized by the system because of `SPIF_SENDCHANGE`.
pub fn set_work_area(r: PxRect) {
    if work_area() == r {
        return;
    }
    let mut rc = win_rect(r);
    log::info(&format!("work area -> {r:?}"));
    unsafe {
        let _ = SystemParametersInfoW(SPI_SETWORKAREA, 0, Some(&mut rc as *mut _ as *mut _), SPIF_SENDCHANGE);
    }
}

/// Set the work area of a secondary monitor (the one `r` lies on).
/// `SPI_SETWORKAREA` picks the monitor from the rectangle.
pub fn set_monitor_work_area(r: PxRect) {
    let mut rc = win_rect(r);
    log::info(&format!("monitor work area -> {r:?}"));
    unsafe {
        let _ = SystemParametersInfoW(SPI_SETWORKAREA, 0, Some(&mut rc as *mut _ as *mut _), SPIF_SENDCHANGE);
    }
}

/// Subscribe `hwnd` to shell hook messages; returns the message id they arrive with.
pub fn register_shell_hook(hwnd: HWND) -> u32 {
    unsafe {
        if !RegisterShellHookWindow(hwnd).as_bool() {
            log::warn("RegisterShellHookWindow failed");
        }
        RegisterWindowMessageW(w!("SHELLHOOK"))
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Hotkey {
    Run = 1,
    Explorer = 2,
    ShowDesktop = 3,
    /// Win+S: Start, ready to search.
    Search = 4,
    /// Win+X: the power-user menu.
    PowerMenu = 5,
}

impl Hotkey {
    pub fn from_id(id: usize) -> Option<Hotkey> {
        [Hotkey::Run, Hotkey::Explorer, Hotkey::ShowDesktop, Hotkey::Search, Hotkey::PowerMenu].into_iter().find(|h| *h as usize == id)
    }
}

/// Global hotkeys. These only succeed while explorer.exe is not running,
/// since it owns them otherwise.
pub fn register_hotkeys(hwnd: HWND) {
    let keys = [
        (Hotkey::Run, MOD_WIN, VK_R),
        (Hotkey::Explorer, MOD_WIN, VK_E),
        (Hotkey::ShowDesktop, MOD_WIN, VK_D),
        (Hotkey::Search, MOD_WIN, VK_S),
        (Hotkey::PowerMenu, MOD_WIN, VK_X),
    ];
    for (id, m, vk) in keys {
        if unsafe { RegisterHotKey(Some(hwnd), id as i32, m | MOD_NOREPEAT, vk.0 as u32) }.is_err() {
            log::warn(&format!("hotkey {id:?} is taken"));
        }
    }
}

/// Dev mode: ask explorer to reserve space for us as an application desktop
/// toolbar (AppBar). Returns the rect we were given.
pub struct AppBar {
    hwnd: HWND,
}

/// The `ABE_*` value of an edge.
pub fn abe_of(edge: Edge) -> u32 {
    match edge {
        Edge::Bottom => ABE_BOTTOM,
        Edge::Top => ABE_TOP,
        Edge::Left => ABE_LEFT,
        Edge::Right => ABE_RIGHT,
    }
}

impl AppBar {
    pub fn register(hwnd: HWND, callback: u32) -> AppBar {
        let mut abd =
            APPBARDATA { cbSize: std::mem::size_of::<APPBARDATA>() as u32, hWnd: hwnd, uCallbackMessage: callback, ..Default::default() };
        unsafe { SHAppBarMessage(ABM_NEW, &mut abd) };
        AppBar { hwnd }
    }

    /// Negotiate a `thickness`-pixel bar along `edge` of `monitor`.
    pub fn place(&self, edge: Edge, monitor: PxRect, thickness: i32) -> PxRect {
        let uedge = abe_of(edge);
        let mut abd = APPBARDATA {
            cbSize: std::mem::size_of::<APPBARDATA>() as u32,
            hWnd: self.hwnd,
            uEdge: uedge,
            rc: win_rect(monitor),
            ..Default::default()
        };
        unsafe {
            SHAppBarMessage(ABM_QUERYPOS, &mut abd);
            match edge {
                Edge::Bottom => abd.rc.top = abd.rc.bottom - thickness,
                Edge::Top => abd.rc.bottom = abd.rc.top + thickness,
                Edge::Left => abd.rc.right = abd.rc.left + thickness,
                Edge::Right => abd.rc.left = abd.rc.right - thickness,
            }
            SHAppBarMessage(ABM_SETPOS, &mut abd);
        }
        px_rect(abd.rc)
    }

    pub fn activated(&self) {
        let mut abd =
            APPBARDATA { cbSize: std::mem::size_of::<APPBARDATA>() as u32, hWnd: self.hwnd, lParam: LPARAM(0), ..Default::default() };
        unsafe { SHAppBarMessage(ABM_ACTIVATE, &mut abd) };
    }
}

impl Drop for AppBar {
    fn drop(&mut self) {
        let mut abd = APPBARDATA { cbSize: std::mem::size_of::<APPBARDATA>() as u32, hWnd: self.hwnd, ..Default::default() };
        unsafe { SHAppBarMessage(ABM_REMOVE, &mut abd) };
    }
}

/// The named events through which explorer tells the sign-in that the shell
/// is up. Winlogon keeps the Welcome screen (and the first sign-in's
/// animation) until one is set, or until its timeout runs out.
const SHELL_READY_EVENTS: &[&str] = &[
    "ShellDesktopSwitchEvent",
    "Global\\ShellDesktopSwitchEvent",
    "msgina: ShellReadyEvent",
    "Global\\msgina: ShellReadyEvent",
    "ShellReadyEvent",
];

/// Tell the sign-in that the shell is on screen (shell mode, after the first
/// frame). Returns the events that were there to set.
pub fn signal_shell_ready() -> Vec<&'static str> {
    use windows::Win32::Foundation::CloseHandle;
    use windows::Win32::System::Threading::{OpenEventW, SetEvent, EVENT_MODIFY_STATE};
    let mut set = Vec::new();
    for &name in SHELL_READY_EVENTS {
        let w = wex_win::util::wide(name);
        if let Ok(h) = unsafe { OpenEventW(EVENT_MODIFY_STATE, false, PCWSTR(w.as_ptr())) } {
            if unsafe { SetEvent(h) }.is_ok() {
                set.push(name);
            }
            unsafe {
                let _ = CloseHandle(h);
            }
        }
    }
    log::info(&format!("shell ready signalled: {set:?}"));
    set
}
