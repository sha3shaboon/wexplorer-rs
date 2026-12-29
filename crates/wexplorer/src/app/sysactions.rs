//! Acting on other apps' windows and on the session (sign out, restart...).

use windows::Win32::Foundation::{CloseHandle, HANDLE, HWND, LPARAM, LUID, WPARAM};
use windows::Win32::Security::*;
use windows::Win32::System::Shutdown::*;
use windows::Win32::System::Threading::{GetCurrentProcess, OpenProcessToken};
use windows::Win32::UI::WindowsAndMessaging::*;

use super::log;

/// Bring `hwnd` to the front, restoring it if minimized. We are allowed to
/// take the foreground because the user just clicked one of our windows;
/// `SwitchToThisWindow` covers the cases where `SetForegroundWindow` is refused.
pub fn activate(hwnd: HWND) {
    unsafe {
        if IsIconic(hwnd).as_bool() {
            let _ = ShowWindowAsync(hwnd, SW_RESTORE);
        }
        if !SetForegroundWindow(hwnd).as_bool() || GetForegroundWindow() != hwnd {
            SwitchToThisWindow(hwnd, true);
        }
    }
}

/// Bring another app's window to the front from a keyboard shortcut (the
/// switcher, Task View). The foreground lock may refuse a plain
/// `SetForegroundWindow` because the keys went to our hook, not to us:
/// then share the input state of the window in front for a moment, which
/// lifts the lock, and fall back to `SwitchToThisWindow`.
pub fn bring_to_front(hwnd: HWND) {
    use windows::Win32::System::Threading::{AttachThreadInput, GetCurrentThreadId};
    unsafe {
        if IsIconic(hwnd).as_bool() {
            let _ = ShowWindow(hwnd, SW_RESTORE);
        }
        if SetForegroundWindow(hwnd).as_bool() && GetForegroundWindow() == hwnd {
            return;
        }
        let me = GetCurrentThreadId();
        let fg = GetForegroundWindow();
        let fg_thread = if fg.is_invalid() { 0 } else { GetWindowThreadProcessId(fg, None) };
        if fg_thread != 0 && fg_thread != me && AttachThreadInput(me, fg_thread, true).as_bool() {
            let _ = SetForegroundWindow(hwnd);
            let _ = BringWindowToTop(hwnd);
            let _ = AttachThreadInput(me, fg_thread, false);
        }
        // Nothing in front (Explorer just stopped, a window just closed),
        // or a hidden window holds it (Windows' own "New notification"
        // window, once its toast is gone): no input state to share there.
        let hidden = !fg.is_invalid() && !IsWindowVisible(fg).as_bool();
        if GetForegroundWindow() != hwnd && (fg.is_invalid() || hidden) {
            if hidden {
                static ONCE: std::sync::Once = std::sync::Once::new();
                ONCE.call_once(|| {
                    super::log::info(&format!(
                        "a hidden window holds the foreground: {:?} ({}, {}); taking it back with input of ours",
                        super::tracker::title(fg),
                        super::tracker::class_name(fg),
                        wex_win::icons::window_exe(fg).unwrap_or_default()
                    ))
                });
            }
            // Input of ours makes us the last to give input, which lets us
            // hand out the foreground. A mouse move of nothing reaches no
            // app (a key such as Alt would open a menu bar).
            use windows::Win32::UI::Input::KeyboardAndMouse::{SendInput, INPUT, INPUT_0, INPUT_MOUSE, MOUSEEVENTF_MOVE, MOUSEINPUT};
            let nudge = INPUT {
                r#type: INPUT_MOUSE,
                Anonymous: INPUT_0 { mi: MOUSEINPUT { dx: 0, dy: 0, mouseData: 0, dwFlags: MOUSEEVENTF_MOVE, time: 0, dwExtraInfo: 0 } },
            };
            SendInput(&[nudge], std::mem::size_of::<INPUT>() as i32);
            let _ = SetForegroundWindow(hwnd);
        }
        if GetForegroundWindow() != hwnd {
            SwitchToThisWindow(hwnd, true);
        }
    }
}

fn syscommand(hwnd: HWND, cmd: u32) {
    unsafe {
        let _ = PostMessageW(Some(hwnd), WM_SYSCOMMAND, WPARAM(cmd as usize), LPARAM(0));
    }
}

pub fn minimize(hwnd: HWND) {
    syscommand(hwnd, SC_MINIMIZE);
}

pub fn maximize(hwnd: HWND) {
    syscommand(hwnd, SC_MAXIMIZE);
    activate(hwnd);
}

pub fn restore(hwnd: HWND) {
    syscommand(hwnd, SC_RESTORE);
    activate(hwnd);
}

pub fn close(hwnd: HWND) {
    syscommand(hwnd, SC_CLOSE);
}

pub fn is_maximized(hwnd: HWND) -> bool {
    unsafe { IsZoomed(hwnd).as_bool() }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Power {
    Lock,
    SignOut,
    Restart,
    Shutdown,
}

fn enable_shutdown_privilege() -> bool {
    unsafe {
        let mut token = HANDLE::default();
        if OpenProcessToken(GetCurrentProcess(), TOKEN_ADJUST_PRIVILEGES | TOKEN_QUERY, &mut token).is_err() {
            return false;
        }
        let mut luid = LUID::default();
        let ok = LookupPrivilegeValueW(None, SE_SHUTDOWN_NAME, &mut luid).is_ok() && {
            let tp =
                TOKEN_PRIVILEGES { PrivilegeCount: 1, Privileges: [LUID_AND_ATTRIBUTES { Luid: luid, Attributes: SE_PRIVILEGE_ENABLED }] };
            AdjustTokenPrivileges(token, false, Some(&tp), 0, None, None).is_ok()
        };
        let _ = CloseHandle(token);
        ok
    }
}

pub fn power(action: Power) {
    log::info(&format!("power action {action:?}"));
    let flags = match action {
        Power::Lock => {
            if let Err(e) = unsafe { LockWorkStation() } {
                log::error(&format!("LockWorkStation failed: {e}"));
            }
            return;
        }
        Power::SignOut => EWX_LOGOFF,
        Power::Restart => {
            enable_shutdown_privilege();
            EWX_REBOOT
        }
        Power::Shutdown => {
            enable_shutdown_privilege();
            EWX_POWEROFF
        }
    };
    let reason = SHTDN_REASON_MAJOR_OTHER | SHTDN_REASON_MINOR_OTHER | SHTDN_REASON_FLAG_PLANNED;
    if let Err(e) = unsafe { ExitWindowsEx(flags, reason) } {
        log::error(&format!("ExitWindowsEx failed: {e}"));
    }
}

/// Sleep (suspend to RAM; hibernation if Windows is set to).
pub fn sleep() {
    log::info("power action sleep");
    let ok = unsafe { windows::Win32::System::Power::SetSuspendState(0, 0, 0) };
    if ok == 0 {
        log::error("SetSuspendState failed");
    }
}

/// Empty the Recycle Bin on every drive; Windows asks first.
pub fn empty_recycle_bin() {
    let r = unsafe { windows::Win32::UI::Shell::SHEmptyRecycleBinW(None, windows::core::PCWSTR::null(), 0) };
    log::info(&format!("empty recycle bin: {r:?}"));
}
