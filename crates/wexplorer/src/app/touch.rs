//! Touch gestures on the shell's own windows.
//!
//! A finger on a window arrives as `WM_POINTER*` messages. On the windows
//! with things to scroll (folders, Settings, Start, the notification
//! center, quick settings, toasts) and on the taskbar, the contacts are
//! turned into gestures by
//! [`Recognizer`]: a drag scrolls (and glides on after a flick), a tap or
//! a long press becomes a click or a right-click, a sideways swipe throws a
//! toast or a notification away, a pinch changes a folder's view size, and
//! a swipe up from the taskbar brings it up, then opens Start.
//! Not calling `DefWindowProc` for those messages keeps Windows from also
//! turning the touch into mouse input.
//!
//! Everything else is left as it was: a touch on the other windows, or on a
//! slider, scroll bar or column edge (things meant to be dragged), goes on to
//! Windows, which turns it into mouse input the window already handles.

use std::collections::HashMap;

use wex_core::config::Edge;
use wex_core::touch::{self as gest, Axis, Fling, Gesture, Recognizer};
use wex_core::Point;
use wex_win::util::WM_MOUSELEAVE;
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows::Win32::Graphics::Gdi::ScreenToClient;
use windows::Win32::System::SystemInformation::GetTickCount;
use windows::Win32::UI::HiDpi::GetDpiForWindow;
use windows::Win32::UI::WindowsAndMessaging::*;

use super::shell::{Kind, Shell};

/// The glide's and the long press's clock (on the touched window).
pub const TIMER_TOUCH: usize = 0x7E01;
const FRAME_MS: u32 = 16;

const WM_POINTERUPDATE: u32 = 0x0245;
const WM_POINTERDOWN: u32 = 0x0246;
const WM_POINTERUP: u32 = 0x0247;
const WM_POINTERACTIVATE: u32 = 0x024B;
const WM_POINTERCAPTURECHANGED: u32 = 0x024C;
const PA_NOACTIVATE: isize = 3;
const MK_LBUTTON: usize = 0x0001;
const MK_RBUTTON: usize = 0x0002;

/// What a pan moves.
#[derive(Debug, Clone, Copy, Default)]
enum Drag {
    #[default]
    None,
    /// Scrolls what is under where the finger went down.
    Scroll(Point),
    /// Moves a toast (its window's top-left, and how far so far in DIPs).
    Toast { left: i32, top: i32, dx: f32, w: f32 },
    /// Moves a notification card.
    Card { id: i64, w: f32, dx: f32 },
    /// A finger on the taskbar going up (away from its edge); `done` once
    /// it went far enough to count.
    BarSwipe { done: bool },
}

/// One window's fingers.
#[derive(Default)]
pub struct Touch {
    rec: Recognizer,
    /// Contacts handled here.
    owned: Vec<u32>,
    /// Contacts left to Windows (they started on something to drag).
    passed: Vec<u32>,
    drag: Drag,
    /// A glide after a flick: where it scrolls, and its offset so far.
    fling: Option<(Fling, Point, Point)>,
    /// View-size steps a pinch has made so far.
    pinch: i32,
}

/// The windows whose touches are gestures here.
fn owns(kind: Kind) -> bool {
    matches!(kind, Kind::Folder | Kind::Settings | Kind::Start | Kind::Center | Kind::Toast | Kind::Flyout | Kind::Taskbar)
}

pub fn is_touch_message(msg: u32, wp: WPARAM) -> bool {
    matches!(msg, WM_POINTERDOWN | WM_POINTERUPDATE | WM_POINTERUP | WM_POINTERCAPTURECHANGED | WM_POINTERACTIVATE | WM_NCDESTROY)
        || (msg == WM_TIMER && wp.0 == TIMER_TOUCH)
}

/// Log the pointer messages a window gets (all but the moves), to follow
/// where a touch went.
pub fn trace(kind: Kind, hwnd: HWND, msg: u32, wp: WPARAM) {
    if (0x0241..=0x0251).contains(&msg) && msg != WM_POINTERUPDATE && msg != 0x0241 {
        let id = (wp.0 & 0xFFFF) as u32;
        super::log::info(&format!("pointer {id}: message {msg:#06x} on a {kind:?} window {:#x}", hwnd.0 as usize));
    }
}

/// Seconds on the input clock (`GetMessageTime` and `GetTickCount` agree).
fn secs(ms: u32) -> f64 {
    ms as f64 / 1000.0
}

/// A window's pixels per DIP.
fn scale_of(hwnd: HWND) -> f32 {
    wex_win::gfx::ui_scale(unsafe { GetDpiForWindow(hwnd) }.max(96))
}

/// The point a pointer message is at, in DIPs of the screen (not of the
/// window: a toast moves with the finger).
fn point_of(hwnd: HWND, lp: LPARAM) -> Point {
    let s = scale_of(hwnd);
    let (x, y) = ((lp.0 & 0xFFFF) as u16 as i16 as f32, ((lp.0 >> 16) & 0xFFFF) as u16 as i16 as f32);
    Point::new(x / s, y / s)
}

/// A point in screen DIPs, in the window's.
fn client_of(hwnd: HWND, p: Point) -> Point {
    let s = scale_of(hwnd);
    let mut q = POINT { x: (p.x * s).round() as i32, y: (p.y * s).round() as i32 };
    unsafe {
        let _ = ScreenToClient(hwnd, &mut q);
    }
    Point::new(q.x as f32 / s, q.y as f32 / s)
}

fn client_lp(hwnd: HWND, at: Point) -> LPARAM {
    let s = scale_of(hwnd);
    let (x, y) = ((at.x * s).round() as i32, (at.y * s).round() as i32);
    LPARAM(((y as u16 as isize) << 16) | (x as u16 as isize))
}

/// Click at `at` the way the mouse would. Posted, not handled at once, so
/// the window sees it as it would see the mouse: through its whole message
/// handling (`DefWindowProc` included), after this message is done.
fn post_click(hwnd: HWND, at: Point, right: bool, double: bool) {
    let lp = client_lp(hwnd, at);
    let (down, up, held) = match (right, double) {
        (true, _) => (WM_RBUTTONDOWN, WM_RBUTTONUP, MK_RBUTTON),
        (false, true) => (WM_LBUTTONDBLCLK, WM_LBUTTONUP, MK_LBUTTON),
        (false, false) => (WM_LBUTTONDOWN, WM_LBUTTONUP, MK_LBUTTON),
    };
    unsafe {
        let _ = PostMessageW(Some(hwnd), WM_MOUSEMOVE, WPARAM(0), lp);
        let _ = PostMessageW(Some(hwnd), down, WPARAM(held), lp);
        let _ = PostMessageW(Some(hwnd), up, WPARAM(0), lp);
        // A finger leaves no hover behind.
        let _ = PostMessageW(Some(hwnd), WM_MOUSELEAVE, WPARAM(0), LPARAM(0));
    }
}

impl Shell {
    /// A touch message for one of the shell's windows; `None` sends it on to
    /// Windows (which makes mouse input of it).
    pub(super) fn touch_message(&mut self, kind: Kind, hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> Option<LRESULT> {
        let key = hwnd.0 as isize;
        match msg {
            WM_NCDESTROY => {
                self.touch.remove(&key);
                return None;
            }
            // A touch activates a window only if a click would: the taskbar, a
            // toast or a submenu leave the focus where it was (else Start would
            // close as a finger lifts off the taskbar).
            WM_POINTERACTIVATE => {
                let r = self.handle(kind, hwnd, WM_MOUSEACTIVATE, WPARAM(0), LPARAM(0));
                return match r {
                    Some(LRESULT(v)) if v == MA_NOACTIVATE as isize || v == MA_NOACTIVATEANDEAT as isize => Some(LRESULT(PA_NOACTIVATE)),
                    _ => None,
                };
            }
            WM_TIMER => {
                self.touch_tick(kind, hwnd);
                return Some(LRESULT(0));
            }
            _ => {}
        }
        if !owns(kind) {
            return None;
        }
        let id = (wp.0 & 0xFFFF) as u32;
        if msg == WM_POINTERCAPTURECHANGED {
            self.touch_cancel(hwnd);
            return None;
        }
        let at = point_of(hwnd, lp);
        let t = secs(unsafe { GetMessageTime() } as u32);
        let gestures = {
            let tc = self.touch.entry(key).or_default();
            if tc.passed.contains(&id) {
                if msg == WM_POINTERUP {
                    tc.passed.retain(|&p| p != id);
                }
                return None;
            }
            match msg {
                WM_POINTERDOWN => {
                    if !wex_win::touch::is_touch(id) {
                        super::log::info(&format!("pointer {id} down on a {kind:?} window: not a finger"));
                        return None;
                    }
                    // A finger on something to drag (or while one is), or a second finger
                    // that came after one left to Windows: Windows' own handling.
                    let fresh = tc.owned.is_empty();
                    if !tc.passed.is_empty() {
                        tc.passed.push(id);
                        return None;
                    }
                    if fresh && self.touch_drags(kind, hwnd, client_of(hwnd, at)) {
                        super::log::info(&format!("touch on a {kind:?} window at {:?}: left to Windows (a drag)", client_of(hwnd, at)));
                        let tc = self.touch.entry(key).or_default();
                        tc.passed.push(id);
                        return None;
                    }
                    if fresh {
                        super::log::info(&format!("touch on a {kind:?} window at {:?}", client_of(hwnd, at)));
                    }
                    let tc = self.touch.entry(key).or_default();
                    if fresh {
                        // A finger down stops a glide where it is.
                        tc.fling = None;
                        tc.drag = Drag::None;
                    }
                    tc.owned.push(id);
                    let g = tc.rec.down(id, at, t);
                    unsafe { SetTimer(Some(hwnd), TIMER_TOUCH, FRAME_MS, None) };
                    g
                }
                WM_POINTERUPDATE => {
                    if !tc.owned.contains(&id) {
                        return None;
                    }
                    tc.rec.moved(id, at, t)
                }
                WM_POINTERUP => {
                    if !tc.owned.contains(&id) {
                        return None;
                    }
                    tc.owned.retain(|&p| p != id);
                    tc.rec.up(id, at, t)
                }
                _ => return None,
            }
        };
        for g in gestures {
            self.touch_gesture(kind, hwnd, g);
        }
        Some(LRESULT(0))
    }

    /// The finger at `at` is on something meant to be dragged.
    fn touch_drags(&self, kind: Kind, hwnd: HWND, at: Point) -> bool {
        match kind {
            Kind::Folder => self.fm_touch_drags(hwnd, at),
            Kind::Settings => self.settings_touch_drags(hwnd, at),
            Kind::Flyout => self.flyout_touch_drags(at),
            _ => false,
        }
    }

    /// The finger at `at` tapped a text box: the touch keyboard's cue.
    fn touch_text(&self, kind: Kind, hwnd: HWND, at: Point) -> bool {
        match kind {
            Kind::Folder => self.fm_touch_text(hwnd, at),
            Kind::Settings => self.settings_touch_text(hwnd, at),
            Kind::Start => self.start_target(at) == Some(super::startmenu::Target::Search),
            _ => false,
        }
    }

    /// Scroll what is at `at` by a finger's `dy` (DIPs). False if nothing moved.
    fn touch_scroll(&mut self, kind: Kind, hwnd: HWND, at: Point, dy: f32) -> bool {
        match kind {
            Kind::Folder => self.fm_touch_scroll(hwnd, at, dy),
            Kind::Settings => self.settings_touch_scroll(hwnd, at, dy),
            Kind::Start => self.start_touch_scroll(dy),
            Kind::Center => self.center_touch_scroll(at, dy),
            Kind::Flyout => self.flyout_touch_scroll(dy),
            _ => false,
        }
    }

    fn touch_gesture(&mut self, kind: Kind, hwnd: HWND, g: Gesture) {
        let key = hwnd.0 as isize;
        match g {
            Gesture::Press(_) => {}
            Gesture::Tap { at, double } => {
                let at = client_of(hwnd, at);
                post_click(hwnd, at, false, double);
                if self.cfg.surface.active && self.cfg.surface.touch_keyboard && self.touch_text(kind, hwnd, at) {
                    if let Err(e) = wex_win::touch::show_keyboard() {
                        super::log::warn(&format!("touch keyboard: {e}"));
                    }
                }
            }
            Gesture::LongPress(at) => {
                super::log::info(&format!("long press on a {kind:?} window"));
                post_click(hwnd, client_of(hwnd, at), true, false)
            }
            Gesture::PanStart { at, axis } => {
                let at = client_of(hwnd, at);
                let drag = match (axis, kind) {
                    (Axis::Horizontal, Kind::Toast) => {
                        let mut r = RECT::default();
                        unsafe {
                            let _ = GetWindowRect(hwnd, &mut r);
                        }
                        let w = (r.right - r.left) as f32 / scale_of(hwnd);
                        Drag::Toast { left: r.left, top: r.top, dx: 0.0, w }
                    }
                    (Axis::Horizontal, Kind::Center) => match self.center_card_at(at) {
                        Some((id, w)) => Drag::Card { id, w, dx: 0.0 },
                        None => Drag::None,
                    },
                    (Axis::Horizontal, _) => Drag::None,
                    (Axis::Vertical, Kind::Taskbar) => Drag::BarSwipe { done: false },
                    (Axis::Vertical, _) => Drag::Scroll(at),
                };
                if let Some(tc) = self.touch.get_mut(&key) {
                    tc.drag = drag;
                }
            }
            Gesture::Pan { delta, total } => {
                let drag = self.touch.get(&key).map(|t| t.drag).unwrap_or_default();
                let drag = match drag {
                    Drag::Scroll(at) => {
                        self.touch_scroll(kind, hwnd, at, delta.y);
                        drag
                    }
                    Drag::Toast { left, top, w, .. } => {
                        let x = left + (total.x * scale_of(hwnd)).round() as i32;
                        unsafe {
                            let _ = SetWindowPos(hwnd, None, x, top, 0, 0, SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE);
                        }
                        Drag::Toast { left, top, dx: total.x, w }
                    }
                    Drag::Card { id, w, .. } => {
                        self.center_swipe(id, total.x);
                        Drag::Card { id, w, dx: total.x }
                    }
                    Drag::BarSwipe { done: false } => {
                        let inward = match self.cfg.taskbar.position {
                            Edge::Bottom => -total.y,
                            Edge::Top => total.y,
                        };
                        if inward >= super::edge::SWIPE && inward > total.x.abs() {
                            self.edge_swiped(super::edge::Side::Taskbar);
                            Drag::BarSwipe { done: true }
                        } else {
                            drag
                        }
                    }
                    Drag::BarSwipe { .. } | Drag::None => drag,
                };
                if let Some(tc) = self.touch.get_mut(&key) {
                    tc.drag = drag;
                }
            }
            Gesture::PanEnd { velocity } => {
                let drag = self.touch.get_mut(&key).map(|t| std::mem::take(&mut t.drag)).unwrap_or_default();
                match drag {
                    Drag::Scroll(at) => {
                        let fling = Fling::new(Point::new(0.0, velocity.y), secs(unsafe { GetTickCount() }));
                        if let (Some(f), Some(tc)) = (fling, self.touch.get_mut(&key)) {
                            tc.fling = Some((f, at, Point::default()));
                            unsafe { SetTimer(Some(hwnd), TIMER_TOUCH, FRAME_MS, None) };
                        }
                    }
                    Drag::Toast { dx, w, .. } => {
                        if gest::dismisses(dx, velocity.x, w) {
                            self.close_toast(hwnd);
                        } else {
                            self.position_toasts();
                        }
                    }
                    Drag::Card { dx, w, .. } => self.center_swipe_end(gest::dismisses(dx, velocity.x, w)),
                    Drag::BarSwipe { .. } | Drag::None => {}
                }
            }
            Gesture::PinchStart { .. } => {
                if let Some(tc) = self.touch.get_mut(&key) {
                    tc.pinch = 0;
                }
            }
            Gesture::Pinch { scale, .. } => {
                if kind != Kind::Folder {
                    return;
                }
                let want = gest::pinch_steps(scale);
                let mut done = self.touch.get(&key).map(|t| t.pinch).unwrap_or(0);
                while done != want {
                    let bigger = want > done;
                    self.fm_touch_zoom(hwnd, bigger);
                    done += if bigger { 1 } else { -1 };
                }
                if let Some(tc) = self.touch.get_mut(&key) {
                    tc.pinch = done;
                }
            }
            Gesture::PinchEnd { .. } => {}
        }
    }

    /// The touch clock: a held press becomes a long press; a glide moves on.
    fn touch_tick(&mut self, kind: Kind, hwnd: HWND) {
        let key = hwnd.0 as isize;
        let now = secs(unsafe { GetTickCount() });
        let Some(tc) = self.touch.get_mut(&key) else {
            unsafe {
                let _ = KillTimer(Some(hwnd), TIMER_TOUCH);
            }
            return;
        };
        let gestures = tc.rec.tick(now);
        let step = tc.fling.as_mut().map(|(f, at, last)| {
            let off = f.offset(now);
            let dy = off.y - last.y;
            *last = off;
            (*at, dy, f.done(now))
        });
        for g in gestures {
            self.touch_gesture(kind, hwnd, g);
        }
        if let Some((at, dy, done)) = step {
            let moved = self.touch_scroll(kind, hwnd, at, dy);
            if done || !moved {
                if let Some(tc) = self.touch.get_mut(&key) {
                    tc.fling = None;
                }
            }
        }
        let idle = self.touch.get(&key).is_none_or(|tc| tc.fling.is_none() && tc.rec.long_press_due().is_none());
        if idle {
            unsafe {
                let _ = KillTimer(Some(hwnd), TIMER_TOUCH);
            }
        }
    }

    /// The window lost its fingers (another window took them): undo a swipe
    /// half done and forget the rest.
    fn touch_cancel(&mut self, hwnd: HWND) {
        let key = hwnd.0 as isize;
        let Some(tc) = self.touch.get_mut(&key) else { return };
        if tc.rec.active() {
            super::log::info("touch cancelled (the window lost the pointer)");
        }
        tc.rec.cancel();
        tc.owned.clear();
        tc.passed.clear();
        match std::mem::take(&mut tc.drag) {
            Drag::Toast { .. } => self.position_toasts(),
            Drag::Card { .. } => self.center_swipe_end(false),
            _ => {}
        }
    }
}

/// Touch state by window.
pub type TouchMap = HashMap<isize, Touch>;
