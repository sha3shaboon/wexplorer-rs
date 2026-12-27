//! Small stand-in apps the self-test starts as separate processes, so the
//! tray and AppBar protocols are exercised through the real shell32 calls
//! (`Shell_NotifyIconW`, `SHAppBarMessage`), exactly as other apps use them.
//!
//! `wexplorer --test-client tray DIR` adds a notification icon, logs every
//! callback it gets to `DIR\tray-client.txt` and removes the icon on `WM_CLOSE`.
//! `wexplorer --test-client appbar DIR` docks a 100 px bar on the left and logs
//! what the shell gave it to `DIR\appbar-client.txt`.
//! `wexplorer --test-client uia DIR` is a UI Automation client: see [`super::uiaclient`].
//! `wexplorer --test-client popup DIR` shows a stand-in for one of Windows'
//! own shell pop-ups, and logs every second whether it is still visible.
//! `wexplorer --test-client tile DIR` is a plain resizable window with a
//! standard caption, for tiling to arrange and the mouse to drag.

use std::cell::RefCell;
use std::io::Write;
use std::path::{Path, PathBuf};

use windows::core::{w, PCWSTR};
use windows::Win32::Foundation::{COLORREF, HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows::Win32::Graphics::Gdi::{BeginPaint, CreateSolidBrush, DeleteObject, EndPaint, FillRect, PAINTSTRUCT};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Shell::{
    SHAppBarMessage, Shell_NotifyIconW, ABE_LEFT, ABM_GETTASKBARPOS, ABM_NEW, ABM_QUERYPOS, ABM_REMOVE, ABM_SETPOS, APPBARDATA, NIF_ICON,
    NIF_INFO, NIF_MESSAGE, NIF_SHOWTIP, NIF_TIP, NIIF_INFO, NIM_ADD, NIM_DELETE, NIM_MODIFY, NIM_SETVERSION, NOTIFYICONDATAW,
    NOTIFYICON_VERSION_4,
};
use windows::Win32::UI::WindowsAndMessaging::*;

use wex_core::tray::message_name;

const WM_TRAY: u32 = WM_APP + 1;
const WM_APPBAR: u32 = WM_APP + 2;
const BAR_W: i32 = 100;
pub const TRAY_TIP: &str = "Wex tray test";
pub const TRAY_TIP_SELECTED: &str = "Wex tray test: selected";

struct Client {
    log: PathBuf,
    taskbar_created: u32,
}

thread_local! {
    static CLIENT: RefCell<Option<Client>> = const { RefCell::new(None) };
}

fn log_line(line: &str) {
    CLIENT.with(|c| {
        if let Some(c) = c.borrow().as_ref() {
            if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(&c.log) {
                let _ = writeln!(f, "{line}");
            }
        }
    });
}

fn copy_wide(dst: &mut [u16], s: &str) {
    let units: Vec<u16> = s.encode_utf16().take(dst.len() - 1).collect();
    dst[..units.len()].copy_from_slice(&units);
    dst[units.len()] = 0;
}

fn icon_data(hwnd: HWND) -> NOTIFYICONDATAW {
    NOTIFYICONDATAW { cbSize: std::mem::size_of::<NOTIFYICONDATAW>() as u32, hWnd: hwnd, uID: 1, ..Default::default() }
}

fn add_icon(hwnd: HWND) -> bool {
    let mut nid = icon_data(hwnd);
    nid.uFlags = NIF_MESSAGE | NIF_ICON | NIF_TIP | NIF_SHOWTIP;
    nid.uCallbackMessage = WM_TRAY;
    nid.hIcon = unsafe { LoadIconW(None, IDI_INFORMATION) }.unwrap_or_default();
    copy_wide(&mut nid.szTip, TRAY_TIP);
    let added = unsafe { Shell_NotifyIconW(NIM_ADD, &nid) }.as_bool();
    nid.Anonymous.uVersion = NOTIFYICON_VERSION_4;
    let versioned = unsafe { Shell_NotifyIconW(NIM_SETVERSION, &nid) }.as_bool();
    log_line(&format!("add ok={added} setversion ok={versioned}"));
    added
}

fn show_balloon(hwnd: HWND) {
    let mut nid = icon_data(hwnd);
    nid.uFlags = NIF_INFO;
    nid.dwInfoFlags = NIIF_INFO;
    copy_wide(&mut nid.szInfoTitle, "Wex tray test");
    copy_wide(&mut nid.szInfo, "A balloon from the tray test client.");
    let ok = unsafe { Shell_NotifyIconW(NIM_MODIFY, &nid) }.as_bool();
    log_line(&format!("balloon ok={ok}"));
}

fn set_tip(hwnd: HWND, tip: &str) {
    let mut nid = icon_data(hwnd);
    nid.uFlags = NIF_TIP | NIF_SHOWTIP;
    copy_wide(&mut nid.szTip, tip);
    let ok = unsafe { Shell_NotifyIconW(NIM_MODIFY, &nid) }.as_bool();
    log_line(&format!("modify tip ok={ok}"));
}

unsafe extern "system" fn tray_proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    let taskbar_created = CLIENT.with(|c| c.borrow().as_ref().map(|c| c.taskbar_created).unwrap_or(0));
    match msg {
        WM_TRAY => {
            // Version 4: LOWORD(lParam) is the event, HIWORD the icon id; wParam holds the anchor point.
            let event = (lp.0 as u32) & 0xFFFF;
            let uid = ((lp.0 as u32) >> 16) & 0xFFFF;
            let (x, y) = ((wp.0 & 0xFFFF) as u16 as i16, ((wp.0 >> 16) & 0xFFFF) as u16 as i16);
            if event != WM_MOUSEMOVE {
                log_line(&format!("msg {} uid={uid} at={x},{y}", message_name(event)));
            }
            if event == wex_core::tray::NIN_SELECT {
                set_tip(hwnd, TRAY_TIP_SELECTED);
            }
            LRESULT(0)
        }
        WM_CLOSE => {
            let nid = icon_data(hwnd);
            let ok = unsafe { Shell_NotifyIconW(NIM_DELETE, &nid) }.as_bool();
            log_line(&format!("delete ok={ok}"));
            unsafe {
                let _ = DestroyWindow(hwnd);
            }
            LRESULT(0)
        }
        WM_DESTROY => {
            unsafe { PostQuitMessage(0) };
            LRESULT(0)
        }
        m if m == taskbar_created && m != 0 => {
            log_line("TaskbarCreated");
            add_icon(hwnd);
            LRESULT(0)
        }
        _ => unsafe { DefWindowProcW(hwnd, msg, wp, lp) },
    }
}

fn appbar_data(hwnd: HWND) -> APPBARDATA {
    APPBARDATA { cbSize: std::mem::size_of::<APPBARDATA>() as u32, hWnd: hwnd, ..Default::default() }
}

fn rect_text(r: RECT) -> String {
    format!("{} {} {} {}", r.left, r.top, r.right, r.bottom)
}

/// Negotiate the bar's place with the shell and move there.
fn dock(hwnd: HWND) {
    let screen_h = unsafe { GetSystemMetrics(SM_CYSCREEN) };
    let mut abd = appbar_data(hwnd);
    abd.uEdge = ABE_LEFT;
    abd.rc = RECT { left: 0, top: 0, right: BAR_W, bottom: screen_h };
    unsafe { SHAppBarMessage(ABM_QUERYPOS, &mut abd) };
    abd.rc.right = abd.rc.left + BAR_W;
    unsafe { SHAppBarMessage(ABM_SETPOS, &mut abd) };
    let r = abd.rc;
    unsafe {
        let _ = MoveWindow(hwnd, r.left, r.top, r.right - r.left, r.bottom - r.top, true);
    }
    log_line(&format!("rect {}", rect_text(r)));
}

unsafe extern "system" fn appbar_proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    match msg {
        WM_APPBAR => {
            log_line(&format!("notify {}", wp.0));
            if wp.0 as u32 == windows::Win32::UI::Shell::ABN_POSCHANGED {
                dock(hwnd);
            }
            LRESULT(0)
        }
        WM_PAINT => unsafe {
            let mut ps = PAINTSTRUCT::default();
            let dc = BeginPaint(hwnd, &mut ps);
            let brush = CreateSolidBrush(COLORREF(0x00804020));
            FillRect(dc, &ps.rcPaint, brush);
            let _ = DeleteObject(brush.into());
            let _ = EndPaint(hwnd, &ps);
            LRESULT(0)
        },
        WM_CLOSE => {
            let mut abd = appbar_data(hwnd);
            let ok = unsafe { SHAppBarMessage(ABM_REMOVE, &mut abd) };
            log_line(&format!("remove ok={ok}"));
            unsafe {
                let _ = DestroyWindow(hwnd);
            }
            LRESULT(0)
        }
        WM_DESTROY => {
            unsafe { PostQuitMessage(0) };
            LRESULT(0)
        }
        _ => unsafe { DefWindowProcW(hwnd, msg, wp, lp) },
    }
}

fn create(class: PCWSTR, proc_: WNDPROC, style: WINDOW_STYLE, ex: WINDOW_EX_STYLE) -> Option<HWND> {
    unsafe {
        let inst = GetModuleHandleW(None).ok()?;
        let wc = WNDCLASSW {
            lpfnWndProc: proc_,
            hInstance: inst.into(),
            lpszClassName: class,
            hCursor: LoadCursorW(None, IDC_ARROW).unwrap_or_default(),
            ..Default::default()
        };
        RegisterClassW(&wc);
        CreateWindowExW(ex, class, class, style, 0, 0, 0, 0, None, None, Some(inst.into()), None).ok()
    }
}

fn pump() {
    let mut msg = MSG::default();
    unsafe {
        while GetMessageW(&mut msg, None, 0, 0).as_bool() {
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    }
}

pub fn run(kind: &str, dir: &Path) -> u32 {
    let _ = std::fs::create_dir_all(dir);
    if kind == "uia" {
        return super::uiaclient::run(dir);
    }
    if kind == "taskband" {
        return super::taskbandclient::run(dir);
    }
    if kind == "taskband-task" {
        return super::taskbandclient::run_task(dir);
    }
    if kind == "taskband-note" {
        return 0;
    }
    let log = dir.join(format!("{kind}-client.txt"));
    let _ = std::fs::remove_file(&log);
    let taskbar_created = unsafe { RegisterWindowMessageW(w!("TaskbarCreated")) };
    CLIENT.with(|c| *c.borrow_mut() = Some(Client { log, taskbar_created }));
    match kind {
        "tray" => {
            // A hidden top-level window (not message-only, so broadcasts reach it).
            let Some(hwnd) = create(w!("WexTestTray"), Some(tray_proc), WS_POPUP, WINDOW_EX_STYLE(0)) else { return 1 };
            log_line(&format!("hwnd {:#x}", hwnd.0 as usize));
            if add_icon(hwnd) {
                show_balloon(hwnd);
            }
        }
        "appbar" => {
            let ex = WS_EX_TOOLWINDOW | WS_EX_TOPMOST;
            let Some(hwnd) = create(w!("WexTestAppBar"), Some(appbar_proc), WS_POPUP, ex) else { return 1 };
            log_line(&format!("hwnd {:#x}", hwnd.0 as usize));
            let mut abd = appbar_data(hwnd);
            abd.uCallbackMessage = WM_APPBAR;
            let ok = unsafe { SHAppBarMessage(ABM_NEW, &mut abd) };
            log_line(&format!("new ok={ok}"));
            dock(hwnd);
            unsafe {
                let _ = ShowWindow(hwnd, SW_SHOWNOACTIVATE);
            }
            let mut tb = appbar_data(HWND::default());
            let ok = unsafe { SHAppBarMessage(ABM_GETTASKBARPOS, &mut tb) };
            log_line(&format!("taskbar ok={ok} edge={} rect {}", tb.uEdge, rect_text(tb.rc)));
        }
        "popup" => {
            let class = wex_win::util::wide(wex_core::leftovers::STAND_IN_CLASS);
            let ex = WS_EX_TOOLWINDOW | WS_EX_TOPMOST | WS_EX_NOACTIVATE;
            let Some(hwnd) = create(PCWSTR(class.as_ptr()), Some(popup_proc), WS_POPUP, ex) else { return 1 };
            log_line(&format!("hwnd {:#x}", hwnd.0 as usize));
            unsafe {
                let _ = SetWindowPos(hwnd, Some(HWND_TOPMOST), 100, 100, 320, 200, SWP_NOACTIVATE);
                let _ = ShowWindow(hwnd, SW_SHOWNOACTIVATE);
                SetTimer(Some(hwnd), 1, 1000, None);
            }
        }
        "tile" => {
            let Some(hwnd) = create(w!("WexTestTile"), Some(tile_proc), WS_OVERLAPPEDWINDOW, WINDOW_EX_STYLE(0)) else { return 1 };
            log_line(&format!("hwnd {:#x}", hwnd.0 as usize));
            let off = (std::process::id() % 7) as i32 * 40;
            unsafe {
                let _ = SetWindowTextW(hwnd, w!("Wex tile test"));
                let _ = SetWindowPos(hwnd, None, 120 + off, 90 + off, 520, 380, SWP_NOZORDER);
                let _ = ShowWindow(hwnd, SW_SHOW);
            }
        }
        _ => return 2,
    }
    pump();
    0
}

unsafe extern "system" fn tile_proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    unsafe {
        match msg {
            WM_PAINT => {
                let mut ps = PAINTSTRUCT::default();
                let dc = BeginPaint(hwnd, &mut ps);
                // A colour of its own, so a screenshot tells the windows apart.
                let c = 0x00_60_90_C0u32 ^ ((std::process::id() * 2_654_435_761) & 0x00_3F_3F_3F);
                let brush = CreateSolidBrush(COLORREF(c));
                FillRect(dc, &ps.rcPaint, brush);
                let _ = DeleteObject(brush.into());
                let _ = EndPaint(hwnd, &ps);
                LRESULT(0)
            }
            WM_CLOSE => {
                let _ = DestroyWindow(hwnd);
                LRESULT(0)
            }
            WM_DESTROY => {
                PostQuitMessage(0);
                LRESULT(0)
            }
            _ => DefWindowProcW(hwnd, msg, wp, lp),
        }
    }
}

unsafe extern "system" fn popup_proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    unsafe {
        match msg {
            WM_TIMER => {
                log_line(if IsWindowVisible(hwnd).as_bool() { "visible" } else { "hidden" });
                LRESULT(0)
            }
            WM_CLOSE => {
                let _ = DestroyWindow(hwnd);
                LRESULT(0)
            }
            WM_DESTROY => {
                PostQuitMessage(0);
                LRESULT(0)
            }
            _ => DefWindowProcW(hwnd, msg, wp, lp),
        }
    }
}
