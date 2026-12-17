//! Tracks top-level windows for the taskbar.
//!
//! Out-of-context WinEvent hooks tell us when windows appear, change title,
//! minimize, get cloaked or come to the front. The hook callback only posts
//! a message to the controller window; all real work happens in the normal
//! message loop, so there is no polling and no reentrancy.

use std::sync::atomic::{AtomicIsize, Ordering};

use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::UI::Accessibility::{SetWinEventHook, UnhookWinEvent, HWINEVENTHOOK};
use windows::Win32::UI::WindowsAndMessaging::*;

use wex_core::taskbar::{wants_button, WindowId, WindowTraits};
use wex_win::backdrop::is_cloaked;
use wex_win::util::from_wide;

pub const WM_WEX_WINEVENT: u32 = WM_APP + 1;

static TARGET: AtomicIsize = AtomicIsize::new(0);

pub struct Hooks(Vec<HWINEVENTHOOK>);

impl Drop for Hooks {
    fn drop(&mut self) {
        for h in &self.0 {
            unsafe {
                let _ = UnhookWinEvent(*h);
            }
        }
    }
}

pub fn install_hooks(controller: HWND) -> Hooks {
    TARGET.store(controller.0 as isize, Ordering::SeqCst);
    let ranges = [
        (EVENT_SYSTEM_FOREGROUND, EVENT_SYSTEM_FOREGROUND),
        (EVENT_SYSTEM_MINIMIZESTART, EVENT_SYSTEM_MINIMIZEEND),
        (EVENT_OBJECT_CREATE, EVENT_OBJECT_HIDE),
        (EVENT_OBJECT_NAMECHANGE, EVENT_OBJECT_NAMECHANGE),
        (EVENT_OBJECT_CLOAKED, EVENT_OBJECT_UNCLOAKED),
    ];
    let hooks = ranges
        .iter()
        .filter_map(|&(lo, hi)| {
            let h = unsafe { SetWinEventHook(lo, hi, None, Some(on_event), 0, 0, WINEVENT_OUTOFCONTEXT | WINEVENT_SKIPOWNPROCESS) };
            (!h.is_invalid()).then_some(h)
        })
        .collect();
    Hooks(hooks)
}

unsafe extern "system" fn on_event(_: HWINEVENTHOOK, event: u32, hwnd: HWND, id_object: i32, id_child: i32, _: u32, _: u32) {
    if hwnd.is_invalid() || id_object != OBJID_WINDOW.0 || id_child != CHILDID_SELF as i32 {
        return;
    }
    let target = HWND(TARGET.load(Ordering::Relaxed) as *mut _);
    unsafe {
        let _ = PostMessageW(Some(target), WM_WEX_WINEVENT, WPARAM(event as usize), LPARAM(hwnd.0 as isize));
    }
}

pub fn id_of(hwnd: HWND) -> WindowId {
    hwnd.0 as usize as WindowId
}

pub fn hwnd_of(id: WindowId) -> HWND {
    HWND(id as usize as *mut _)
}

pub fn is_top_level(hwnd: HWND) -> bool {
    unsafe { GetAncestor(hwnd, GA_PARENT) == GetDesktopWindow() }
}

pub fn class_name(hwnd: HWND) -> String {
    let mut buf = [0u16; 256];
    let n = unsafe { GetClassNameW(hwnd, &mut buf) } as usize;
    from_wide(&buf[..n.min(buf.len())])
}

/// The caption. For other processes' windows this reads the cached caption
/// and never sends a message, so a hung app cannot block us.
pub fn title(hwnd: HWND) -> String {
    let mut buf = [0u16; 512];
    let n = unsafe { GetWindowTextW(hwnd, &mut buf) } as usize;
    from_wide(&buf[..n.min(buf.len())])
}

pub fn traits(hwnd: HWND, own_pid: u32) -> WindowTraits {
    unsafe {
        let ex = WINDOW_EX_STYLE(GetWindowLongPtrW(hwnd, GWL_EXSTYLE) as u32);
        let owner = GetWindow(hwnd, GW_OWNER).unwrap_or_default();
        let mut pid = 0;
        GetWindowThreadProcessId(hwnd, Some(&mut pid));
        WindowTraits {
            visible: IsWindowVisible(hwnd).as_bool(),
            cloaked: is_cloaked(hwnd),
            tool_window: ex.contains(WS_EX_TOOLWINDOW),
            app_window: ex.contains(WS_EX_APPWINDOW),
            no_activate: ex.contains(WS_EX_NOACTIVATE),
            has_owner: !owner.is_invalid(),
            own: pid == own_pid,
            class_name: class_name(hwnd),
        }
    }
}

pub fn is_minimized(hwnd: HWND) -> bool {
    unsafe { IsIconic(hwnd).as_bool() }
}

/// Whether `hwnd` should have a taskbar button right now.
pub fn eligible(hwnd: HWND, own_pid: u32) -> bool {
    (unsafe { IsWindow(Some(hwnd)).as_bool() }) && is_top_level(hwnd) && wants_button(&traits(hwnd, own_pid))
}

/// All windows that should have a button, in z-order (front first).
pub fn enumerate(own_pid: u32) -> Vec<(WindowId, String, bool)> {
    unsafe extern "system" fn cb(hwnd: HWND, lp: LPARAM) -> windows::core::BOOL {
        let v = unsafe { &mut *(lp.0 as *mut Vec<HWND>) };
        v.push(hwnd);
        true.into()
    }
    let mut all: Vec<HWND> = Vec::new();
    unsafe {
        let _ = EnumWindows(Some(cb), LPARAM(&mut all as *mut _ as isize));
    }
    all.into_iter().filter(|&h| wants_button(&traits(h, own_pid))).map(|h| (id_of(h), title(h), is_minimized(h))).collect()
}

/// The window whose button should light up when `hwnd` is in front: owned
/// dialogs light up their owner.
pub fn button_owner(hwnd: HWND) -> HWND {
    let root = unsafe { GetAncestor(hwnd, GA_ROOTOWNER) };
    if root.is_invalid() {
        hwnd
    } else {
        root
    }
}
