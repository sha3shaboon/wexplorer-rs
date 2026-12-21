//! The shell's keyboard shortcuts. Explorer gets these from the system; a
//! replacement shell has to watch the keyboard itself, with a low-level
//! keyboard hook on a thread of its own (so a busy UI thread can never make
//! typing lag: the system skips hooks that take too long).
//!
//! [`wex_core::keys::Router`] decides each key: Win alone posts
//! [`WM_WEX_WINKEY`]; Alt+Tab, Win+Tab, Win+Ctrl+arrows and the like post
//! [`WM_WEX_KEYCMD`] with the command's code. Keys we act on are swallowed,
//! and the release of Win or Alt after them is replayed behind an
//! unassigned key, so Windows sees "Win + key" rather than Win alone (and
//! does not open its own Start, which the Store-app host would) or Alt
//! alone (which would open the app's menu bar).

use std::cell::RefCell;
use std::sync::atomic::{AtomicIsize, AtomicU32, Ordering};

use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Threading::GetCurrentThreadId;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    SendInput, INPUT, INPUT_0, INPUT_KEYBOARD, KEYBDINPUT, KEYBD_EVENT_FLAGS, KEYEVENTF_EXTENDEDKEY, KEYEVENTF_KEYUP, KEYEVENTF_UNICODE,
    VIRTUAL_KEY,
};
use windows::Win32::UI::WindowsAndMessaging::*;

use wex_core::keys::{self, Command, KeyFlags, Router, Verdict};

use super::log;

pub const WM_WEX_WINKEY: u32 = WM_APP + 13;
/// A shortcut other than Win alone: `wParam` is [`Command::code`].
pub const WM_WEX_KEYCMD: u32 = WM_APP + 23;

static TARGET: AtomicIsize = AtomicIsize::new(0);
static THREAD: AtomicU32 = AtomicU32::new(0);

thread_local! {
    /// The hook thread's router (both hooks run on that thread).
    static ROUTER: RefCell<Option<Router>> = const { RefCell::new(None) };
}

/// Tags the keys we send ourselves, so the hook lets them through untouched.
const OWN_INPUT: usize = 0x5745_4B59;
/// Thread message: replay the release of the key in `wParam` behind the mask key.
const WM_MASK_RELEASE: u32 = WM_APP + 1;

fn key_input(vk: u32, up: bool) -> INPUT {
    let mut flags = if up { KEYEVENTF_KEYUP } else { KEYBD_EVENT_FLAGS(0) };
    if matches!(vk, keys::VK_LWIN | keys::VK_RWIN | keys::VK_RMENU | keys::VK_RCONTROL) {
        flags |= KEYEVENTF_EXTENDEDKEY;
    }
    INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 { ki: KEYBDINPUT { wVk: VIRTUAL_KEY(vk as u16), wScan: 0, dwFlags: flags, time: 0, dwExtraInfo: OWN_INPUT } },
    }
}

/// Type `text` into the window with the keyboard (Unicode keystrokes).
pub fn send_text(text: &str) {
    let mut inputs = Vec::new();
    for unit in text.encode_utf16() {
        for up in [false, true] {
            let flags = if up { KEYEVENTF_UNICODE | KEYEVENTF_KEYUP } else { KEYEVENTF_UNICODE };
            inputs.push(INPUT {
                r#type: INPUT_KEYBOARD,
                Anonymous: INPUT_0 { ki: KEYBDINPUT { wVk: VIRTUAL_KEY(0), wScan: unit, dwFlags: flags, time: 0, dwExtraInfo: OWN_INPUT } },
            });
        }
    }
    if !inputs.is_empty() {
        unsafe { SendInput(&inputs, std::mem::size_of::<INPUT>() as i32) };
    }
}

/// Ctrl+V into the window with the keyboard.
pub fn send_paste() {
    const VK_V: u32 = 0x56;
    let inputs = [key_input(keys::VK_CONTROL, false), key_input(VK_V, false), key_input(VK_V, true), key_input(keys::VK_CONTROL, true)];
    unsafe { SendInput(&inputs, std::mem::size_of::<INPUT>() as i32) };
}

fn mask_release(vk: u32) {
    let inputs = [key_input(keys::VK_MASK, false), key_input(keys::VK_MASK, true), key_input(vk, true)];
    unsafe { SendInput(&inputs, std::mem::size_of::<INPUT>() as i32) };
}

fn post(cmd: Command) {
    let target = HWND(TARGET.load(Ordering::Relaxed) as *mut _);
    let (msg, wp) = if cmd == Command::WinAlone { (WM_WEX_WINKEY, 0) } else { (WM_WEX_KEYCMD, cmd.code()) };
    unsafe {
        let _ = PostMessageW(Some(target), msg, WPARAM(wp), LPARAM(0));
    }
}

unsafe extern "system" fn hook(code: i32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    if code == HC_ACTION as i32 {
        let k = unsafe { &*(lp.0 as *const KBDLLHOOKSTRUCT) };
        let down = matches!(wp.0 as u32, WM_KEYDOWN | WM_SYSKEYDOWN);
        // Keys other programs type, and our own replays, pass untouched (the self-test's count).
        let injected_by_other = (k.flags.0 & LLKHF_INJECTED.0) != 0 && k.dwExtraInfo != 0;
        if !injected_by_other {
            let decided = ROUTER.with(|r| r.borrow_mut().as_mut().map(|r| r.key(k.vkCode, down)));
            if let Some((verdict, cmd)) = decided {
                if let Some(cmd) = cmd {
                    post(cmd);
                }
                match verdict {
                    Verdict::Pass => {}
                    Verdict::Swallow => return LRESULT(1),
                    Verdict::ReplayMasked => {
                        // Swallow this release; the hook thread replays it once we return.
                        let t = THREAD.load(Ordering::Relaxed);
                        if t != 0 && unsafe { PostThreadMessageW(t, WM_MASK_RELEASE, WPARAM(k.vkCode as usize), LPARAM(0)) }.is_ok() {
                            return LRESULT(1);
                        }
                    }
                }
            }
        }
    }
    unsafe { CallNextHookEx(None, code, wp, lp) }
}

/// Mouse clicks while Win is held (Win+click) cancel "Win alone".
unsafe extern "system" fn mouse_hook(code: i32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    if code == HC_ACTION as i32 && wp.0 as u32 != WM_MOUSEMOVE {
        ROUTER.with(|r| {
            if let Some(r) = r.borrow_mut().as_mut() {
                r.mouse_click();
            }
        });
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

pub fn install(target: HWND, flags: KeyFlags) -> Option<WinKey> {
    if THREAD.load(Ordering::Relaxed) != 0 {
        return None;
    }
    TARGET.store(target.0 as isize, Ordering::Relaxed);
    let (tx, rx) = std::sync::mpsc::channel();
    let spawned = std::thread::Builder::new().name("winkey".into()).spawn(move || unsafe {
        ROUTER.with(|r| *r.borrow_mut() = Some(Router::new(flags)));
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
                if msg.message == WM_MASK_RELEASE {
                    mask_release(msg.wParam.0 as u32);
                    continue;
                }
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
            log::info(&format!("keyboard hook installed: {flags:?}"));
            Some(WinKey)
        }
        _ => None,
    }
}
