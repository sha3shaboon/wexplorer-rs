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
use std::sync::atomic::{AtomicBool, AtomicI32, AtomicIsize, AtomicU32, AtomicU64, Ordering};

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
/// Tiling is on: the hook's router hands Win+keys to i3's bindings.
static TILING: AtomicBool = AtomicBool::new(false);
static THREAD: AtomicU32 = AtomicU32::new(0);
/// The pointer moved: `WM_WEX_HOVER` goes to the shell once, until it
/// says it has looked ([`hover_done`]).
pub const WM_WEX_HOVER: u32 = WM_APP + 0x76;
static HOVER_ON: AtomicBool = AtomicBool::new(false);
static HOVER_ARMED: AtomicBool = AtomicBool::new(false);
static POINTER: AtomicU64 = AtomicU64::new(0);

/// The shell wants to hear the pointer move (layouts on the maximize button).
pub fn set_hover(on: bool) {
    HOVER_ON.store(on, Ordering::Relaxed);
}

/// The shell has looked: the next move tells it again.
pub fn hover_done() {
    HOVER_ARMED.store(false, Ordering::Relaxed);
}

/// Where the hook last saw the pointer.
pub fn pointer() -> (i32, i32) {
    let v = POINTER.load(Ordering::Relaxed);
    ((v >> 32) as u32 as i32, v as u32 as i32)
}

/// The shell took the keyboard back from the taskbar (Win+T, Win+B).
static END_NAV: AtomicBool = AtomicBool::new(false);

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

/// Press and release `vk` as the keyboard would: the hook sees it as
/// any other key (a media key's OSD, say).
pub fn press_key(vk: u32) {
    // Volume and media keys are extended keys.
    let ext = if (0xAD..=0xB7).contains(&vk) { KEYEVENTF_EXTENDEDKEY } else { KEYBD_EVENT_FLAGS(0) };
    let key = |flags: KEYBD_EVENT_FLAGS| INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 { ki: KEYBDINPUT { wVk: VIRTUAL_KEY(vk as u16), wScan: 0, dwFlags: flags | ext, time: 0, dwExtraInfo: 0 } },
    };
    unsafe {
        SendInput(&[key(KEYBD_EVENT_FLAGS(0)), key(KEYEVENTF_KEYUP)], std::mem::size_of::<INPUT>() as i32);
    }
}

/// The taskbar gave the keyboard back: the hook stops steering it.
pub fn end_nav() {
    END_NAV.store(true, Ordering::Relaxed);
}

/// Tiling turned on or off.
pub fn set_tiling(on: bool) {
    TILING.store(on, Ordering::Relaxed);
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
            let tiling = TILING.load(Ordering::Relaxed);
            let decided = ROUTER.with(|r| {
                r.borrow_mut().as_mut().map(|r| {
                    r.set_tiling(tiling);
                    if END_NAV.swap(false, Ordering::Relaxed) {
                        r.end_nav();
                    }
                    r.key(k.vkCode, down)
                })
            });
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

/// Where and when (the input's own clock, ms) the left button last went down.
static LEFT_DOWN: AtomicU64 = AtomicU64::new(0);
static LEFT_DOWN_AT: AtomicU32 = AtomicU32::new(0);

/// Where the left button went down, if it was within `ms` (a window drag
/// starts there; the pointer has moved on by the time Windows says so).
pub fn left_down_within(ms: u32) -> Option<(i32, i32)> {
    let at = LEFT_DOWN_AT.load(Ordering::Relaxed);
    if at == 0 {
        return None;
    }
    let now = unsafe { windows::Win32::System::SystemInformation::GetTickCount() };
    if now.wrapping_sub(at) > ms {
        return None;
    }
    let v = LEFT_DOWN.load(Ordering::Relaxed);
    Some(((v >> 32) as u32 as i32, v as u32 as i32))
}

/// Mouse clicks while Win is held (Win+click) cancel "Win alone"; a
/// shake or the screen's edge while dragging calls the drop shelf.
/// Hidden taskbars' screen edges (left, top, right, bottom) and the bar
/// each brings up; see `autohide`.
static AUTOHIDE: std::sync::Mutex<Vec<([i32; 4], isize)>> = std::sync::Mutex::new(Vec::new());
static AUTOHIDE_ANY: AtomicBool = AtomicBool::new(false);

/// Where the hidden taskbars' edges are (empty: none hidden).
pub fn set_autohide_strips(strips: &[(wex_core::geom::PxRect, HWND)]) {
    let v: Vec<([i32; 4], isize)> = strips.iter().map(|(r, h)| ([r.left, r.top, r.right, r.bottom], h.0 as isize)).collect();
    AUTOHIDE_ANY.store(!v.is_empty(), Ordering::Relaxed);
    if let Ok(mut a) = AUTOHIDE.lock() {
        *a = v;
    }
}

/// The pointer reached a hidden taskbar's edge: that bar comes up (once
/// per hide).
fn autohide_check(x: i32, y: i32) {
    let Ok(mut a) = AUTOHIDE.lock() else { return };
    let Some(i) = a.iter().position(|(r, _)| x >= r[0] && x < r[2] && y >= r[1] && y < r[3]) else { return };
    let (_, h) = a.remove(i);
    AUTOHIDE_ANY.store(!a.is_empty(), Ordering::Relaxed);
    unsafe {
        let _ = PostMessageW(Some(HWND(h as *mut _)), super::autohide::WM_WEX_AUTOHIDE, WPARAM(0), LPARAM(0));
    }
}

unsafe extern "system" fn mouse_hook(code: i32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    if code == HC_ACTION as i32 {
        let m = wp.0 as u32;
        if m != WM_MOUSEMOVE {
            let left_nav = ROUTER.with(|r| {
                let mut r = r.borrow_mut();
                let r = r.as_mut()?;
                r.mouse_click();
                // A click anywhere: the taskbar lets the keyboard go.
                let nav = r.navigating() && matches!(m, WM_LBUTTONDOWN | WM_RBUTTONDOWN | WM_MBUTTONDOWN);
                if nav {
                    r.end_nav();
                }
                Some(nav)
            });
            if left_nav == Some(true) {
                post(Command::TaskbarNav(wex_core::taskbar::NavKey::Leave));
            }
        }
        let info = unsafe { &*(lp.0 as *const MSLLHOOKSTRUCT) };
        if m == WM_LBUTTONDOWN {
            LEFT_DOWN.store(((info.pt.x as u32 as u64) << 32) | info.pt.y as u32 as u64, Ordering::Relaxed);
            LEFT_DOWN_AT.store(info.time, Ordering::Relaxed);
        }
        if m == WM_MOUSEMOVE && AUTOHIDE_ANY.load(Ordering::Relaxed) {
            autohide_check(info.pt.x, info.pt.y);
        }
        if m == WM_MOUSEMOVE && HOVER_ON.load(Ordering::Relaxed) {
            POINTER.store(((info.pt.x as u32 as u64) << 32) | info.pt.y as u32 as u64, Ordering::Relaxed);
            if !HOVER_ARMED.swap(true, Ordering::Relaxed) {
                let target = HWND(TARGET.load(Ordering::Relaxed) as *mut _);
                unsafe {
                    let _ = PostMessageW(Some(target), WM_WEX_HOVER, WPARAM(0), LPARAM(0));
                }
            }
        }
        // Win+wheel while tiling: the column strip scrolls (the shell
        // decides what it does), and the app under the pointer never sees it.
        if (m == WM_MOUSEWHEEL || m == WM_MOUSEHWHEEL) && TILING.load(Ordering::Relaxed) {
            let win = ROUTER.with(|r| r.borrow().as_ref().is_some_and(|r| r.win_held()));
            if win {
                ROUTER.with(|r| {
                    if let Some(r) = r.borrow_mut().as_mut() {
                        r.wheel_taken();
                    }
                });
                let delta = (info.mouseData >> 16) as u16 as usize;
                let horizontal = if m == WM_MOUSEHWHEEL { 0x1_0000 } else { 0 };
                let target = HWND(TARGET.load(Ordering::Relaxed) as *mut _);
                let pt = ((info.pt.y as u16 as isize) << 16) | info.pt.x as u16 as isize;
                unsafe {
                    let _ = PostMessageW(Some(target), super::tileview::WM_WEX_TILE_WHEEL, WPARAM(delta | horizontal), LPARAM(pt));
                }
                return LRESULT(1);
            }
        }
        if info.flags & LLMHF_INJECTED == 0 || SHELF_INJECTED.load(Ordering::Relaxed) {
            DRAG.with(|d| d.borrow_mut().event(m, info.pt.x, info.pt.y, info.time));
        }
    }
    unsafe { CallNextHookEx(None, code, wp, lp) }
}

/// The drop shelf: posted to the controller when the pointer shakes (1)
/// or rests at the screen's right edge (2) during a drag; `lParam` holds
/// the point.
pub const WM_WEX_SHELF: u32 = WM_APP + 0x72;
static SHELF_SHAKE: AtomicBool = AtomicBool::new(true);
static SHELF_EDGE: AtomicBool = AtomicBool::new(true);
/// Synthetic input counts too (the self-test drags with SendInput).
static SHELF_INJECTED: AtomicBool = AtomicBool::new(false);

/// Which drag gestures call the shelf (from the settings).
pub fn set_shelf_triggers(shake: bool, edge: bool) {
    SHELF_SHAKE.store(shake, Ordering::Relaxed);
    SHELF_EDGE.store(edge, Ordering::Relaxed);
}

pub fn shelf_sees_injected(on: bool) {
    SHELF_INJECTED.store(on, Ordering::Relaxed);
}

/// Where a drag calls the island's drop targets (screen pixels: left,
/// top, right, bottom); empty when they are off.
static ISLAND_ZONE: [AtomicI32; 4] = [AtomicI32::new(0), AtomicI32::new(0), AtomicI32::new(0), AtomicI32::new(0)];

pub fn set_island_zone(r: Option<(i32, i32, i32, i32)>) {
    let (l, t, rr, b) = r.unwrap_or((0, 0, 0, 0));
    for (a, v) in ISLAND_ZONE.iter().zip([l, t, rr, b]) {
        a.store(v, Ordering::Relaxed);
    }
}

fn in_island_zone(x: i32, y: i32) -> bool {
    let [l, t, r, b] = [0, 1, 2, 3].map(|i| ISLAND_ZONE[i].load(Ordering::Relaxed));
    r > l && x >= l && x < r && y >= t && y < b
}

/// The pointer moves before a press is a drag (pixels).
const DRAG_SLOP: i32 = 10;
/// How long the pointer rests at the edge (ms).
const EDGE_MS: u32 = 250;

#[derive(Default)]
struct DragWatch {
    down: Option<(i32, i32)>,
    dragging: bool,
    shake: wex_core::shelf::Shake,
    edge_since: Option<u32>,
    /// Called once per drag.
    fired: bool,
    /// The island was told this drag came near it.
    island: bool,
}

impl DragWatch {
    fn event(&mut self, m: u32, x: i32, y: i32, t: u32) {
        match m {
            WM_LBUTTONDOWN => *self = DragWatch { down: Some((x, y)), ..Default::default() },
            WM_LBUTTONUP => {
                if self.island {
                    self.post(4, x, y);
                }
                *self = DragWatch::default();
            }
            WM_MOUSEMOVE => {
                let Some((dx, dy)) = self.down else { return };
                if !self.dragging {
                    if (x - dx).abs() < DRAG_SLOP && (y - dy).abs() < DRAG_SLOP {
                        return;
                    }
                    self.dragging = true;
                }
                if !self.island && in_island_zone(x, y) {
                    self.island = true;
                    self.post(3, x, y);
                }
                if self.fired {
                    return;
                }
                if SHELF_SHAKE.load(Ordering::Relaxed) && self.shake.moved(x, t) {
                    self.fire(1, x, y);
                    return;
                }
                if SHELF_EDGE.load(Ordering::Relaxed) && at_right_edge(x, y) {
                    let since = *self.edge_since.get_or_insert(t);
                    if t.wrapping_sub(since) >= EDGE_MS {
                        self.fire(2, x, y);
                    }
                } else {
                    self.edge_since = None;
                }
            }
            _ => {}
        }
    }

    fn fire(&mut self, how: usize, x: i32, y: i32) {
        self.fired = true;
        self.post(how, x, y);
    }

    /// `WM_WEX_SHELF`: 1 shaken, 2 at the right edge, 3 near the island,
    /// 4 let go after coming near the island.
    fn post(&self, how: usize, x: i32, y: i32) {
        let target = HWND(TARGET.load(Ordering::Relaxed) as *mut _);
        if target.0.is_null() {
            return;
        }
        let lp = ((y as i16 as u16 as u32) << 16) | (x as i16 as u16 as u32);
        unsafe {
            let _ = PostMessageW(Some(target), WM_WEX_SHELF, WPARAM(how), LPARAM(lp as isize));
        }
    }
}

thread_local! {
    static DRAG: RefCell<DragWatch> = RefCell::new(DragWatch::default());
}

/// The pointer is at the right edge of its monitor (and no monitor is to
/// the right of it there).
fn at_right_edge(x: i32, y: i32) -> bool {
    use windows::Win32::Foundation::POINT;
    use windows::Win32::Graphics::Gdi::{MonitorFromPoint, MONITOR_DEFAULTTONULL};
    let p = POINT { x, y };
    let mon = unsafe { MonitorFromPoint(p, MONITOR_DEFAULTTONULL) };
    if mon.is_invalid() {
        return false;
    }
    let Some(mi) = wex_win::window::monitor_info(mon) else { return false };
    x >= mi.bounds.right - 2 && unsafe { MonitorFromPoint(POINT { x: x + 4, y }, MONITOR_DEFAULTTONULL) }.is_invalid()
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
