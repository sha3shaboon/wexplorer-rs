//! The Win key on its own opens Start. Explorer gets this from the system;
//! a replacement shell has to watch the keyboard itself, with a low-level
//! keyboard hook on a thread of its own (so a busy UI thread can never make
//! typing lag: the system skips hooks that take too long).
//!
//! The hook only observes. A press and release of LWin or RWin with no other
//! key in between posts [`WM_WEX_WINKEY`] to the controller window.

use std::sync::atomic::{AtomicBool, AtomicIsize, AtomicU32, Ordering};

use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Threading::GetCurrentThreadId;
use windows::Win32::UI::Input::KeyboardAndMouse::{VK_LWIN, VK_RWIN};
use windows::Win32::UI::WindowsAndMessaging::*;

use super::log;

pub const WM_WEX_WINKEY: u32 = WM_APP + 13;

static TARGET: AtomicIsize = AtomicIsize::new(0);
/// The Win key is down and nothing else was pressed since.
static ALONE: AtomicBool = AtomicBool::new(false);
static WIN_DOWN: AtomicBool = AtomicBool::new(false);
static THREAD: AtomicU32 = AtomicU32::new(0);

unsafe extern "system" fn hook(code: i32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    if code == HC_ACTION as i32 {
        let k = unsafe { &*(lp.0 as *const KBDLLHOOKSTRUCT) };
        let is_win = k.vkCode == VK_LWIN.0 as u32 || k.vkCode == VK_RWIN.0 as u32;
        let down = matches!(wp.0 as u32, WM_KEYDOWN | WM_SYSKEYDOWN);
        // Keys we type ourselves (SendInput from the self-test excepted) do not count.
        let injected_by_other = (k.flags.0 & LLKHF_INJECTED.0) != 0 && k.dwExtraInfo != 0;
        if !injected_by_other {
            match (is_win, down) {
                (true, true) => {
                    // Auto-repeat keeps the state.
                    if !WIN_DOWN.swap(true, Ordering::Relaxed) {
                        ALONE.store(true, Ordering::Relaxed);
                    }
                }
                (true, false) => {
                    WIN_DOWN.store(false, Ordering::Relaxed);
                    if ALONE.swap(false, Ordering::Relaxed) {
                        let target = TARGET.load(Ordering::Relaxed);
                        unsafe {
                            let _ = PostMessageW(Some(HWND(target as *mut _)), WM_WEX_WINKEY, WPARAM(0), LPARAM(0));
                        }
                    }
                }
                (false, true) => ALONE.store(false, Ordering::Relaxed),
                (false, false) => {}
            }
        }
    }
    unsafe { CallNextHookEx(None, code, wp, lp) }
}

/// Mouse clicks while Win is held (Win+click) also cancel "alone".
unsafe extern "system" fn mouse_hook(code: i32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    if code == HC_ACTION as i32 && WIN_DOWN.load(Ordering::Relaxed) && wp.0 as u32 != WM_MOUSEMOVE {
        ALONE.store(false, Ordering::Relaxed);
    }
    unsafe { CallNextHookEx(None, code, wp, lp) }
}

/// Keeps the hook thread alive; dropping it removes the hook.
pub struct WinKey;

impl Drop for WinKey {
    fn drop(&mut self) {
        let t = THREAD.swap(0, Ordering::Relaxed);
        if t != 0 {
            unsafe {
                let _ = PostThreadMessageW(t, WM_QUIT, WPARAM(0), LPARAM(0));
            }
        }
    }
}

pub fn install(target: HWND) -> Option<WinKey> {
    if THREAD.load(Ordering::Relaxed) != 0 {
        return None;
    }
    TARGET.store(target.0 as isize, Ordering::Relaxed);
    let (tx, rx) = std::sync::mpsc::channel();
    let spawned = std::thread::Builder::new().name("winkey".into()).spawn(move || unsafe {
        let module = GetModuleHandleW(None).ok().map(|m| windows::Win32::Foundation::HINSTANCE(m.0));
        let kb = SetWindowsHookExW(WH_KEYBOARD_LL, Some(hook), module, 0);
        let mouse = SetWindowsHookExW(WH_MOUSE_LL, Some(mouse_hook), module, 0);
        let ok = kb.is_ok();
        if let Err(e) = &kb {
            log::warn(&format!("keyboard hook: {e}"));
        }
        THREAD.store(if ok { GetCurrentThreadId() } else { 0 }, Ordering::Relaxed);
        let _ = tx.send(ok);
        if ok {
            let mut msg = MSG::default();
            while GetMessageW(&mut msg, None, 0, 0).0 > 0 {
                DispatchMessageW(&msg);
            }
        }
        if let Ok(h) = kb {
            let _ = UnhookWindowsHookEx(h);
        }
        if let Ok(h) = mouse {
            let _ = UnhookWindowsHookEx(h);
        }
    });
    if let Err(e) = spawned {
        log::warn(&format!("winkey thread: {e}"));
        return None;
    }
    match rx.recv() {
        Ok(true) => {
            log::info("Win key hook installed");
            Some(WinKey)
        }
        _ => None,
    }
}
