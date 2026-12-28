//! What Explorer did around a window's title bar: the snap layouts under
//! the maximize button when the pointer rests on it, the snap bar when a
//! window is dragged to the top of the screen, and title-bar shake.

use std::time::Instant;

use windows::Win32::Foundation::{HWND, LPARAM, POINT, WPARAM};
use windows::Win32::Graphics::Gdi::ScreenToClient;
use windows::Win32::UI::Input::KeyboardAndMouse::{GetAsyncKeyState, VK_LBUTTON, VK_RBUTTON};
use windows::Win32::UI::WindowsAndMessaging::*;

use wex_core::geom::PxRect;
use wex_core::shelf::Shake;
use wex_core::snap::bar_shown;
use wex_core::Point;
use wex_win::window;

use super::shell::{Mode, Shell};
use super::snapping::{flyout_size, zone_at, Opened};
use super::{log, tracker, winkey};

pub const TIMER_HOVER: usize = 50;
pub const TIMER_DRAG: usize = 51;
const HOVER_TICK_MS: u32 = 120;
/// Ticks the pointer must rest on the button (about a third of a second).
const REST_TICKS: u8 = 3;
/// Ticks off both the button and the flyout before a hover flyout goes.
const AWAY_TICKS: u8 = 3;
const DRAG_TICK_MS: u32 = 25;

/// A window being dragged by its title bar.
struct Drag {
    hwnd: HWND,
    start: PxRect,
    /// Its size changed: a border drag, which none of this is for.
    resizing: bool,
    /// Windows draws only an outline while dragging ("show window
    /// contents while dragging" off): the window stays put until it is let
    /// go, so the pointer tells where the drag is.
    outline: bool,
    /// Where the pointer was when the drag began.
    cursor0: (i32, i32),
    shake: Shake,
    t0: Instant,
    /// The pointer's nearest to the top of the work area (logical px),
    /// for the self-test's report.
    nearest: f32,
}

#[derive(Default)]
pub struct WinDrag {
    last: Option<(i32, i32)>,
    still: u8,
    away: u8,
    drag: Option<Drag>,
    /// How the last drag went, for the self-test's report.
    pub note: String,
}

/// The window whose maximize button is at `p`, if it is someone else's
/// (a message to one of our own would come straight back into the shell).
pub(super) fn max_button_at(p: (i32, i32), own_pid: u32) -> Option<HWND> {
    let under = unsafe { WindowFromPoint(POINT { x: p.0, y: p.1 }) };
    if under.is_invalid() {
        return None;
    }
    let root = unsafe { GetAncestor(under, GA_ROOT) };
    let mut pid = 0u32;
    unsafe { GetWindowThreadProcessId(root, Some(&mut pid)) };
    if pid == own_pid || pid == 0 {
        return None;
    }
    let style = unsafe { GetWindowLongW(root, GWL_STYLE) } as u32;
    if style & WS_MAXIMIZEBOX.0 == 0 || !tracker::is_top_level(root) {
        return None;
    }
    let lp = LPARAM(((p.1 as u16 as isize) << 16) | p.0 as u16 as isize);
    let hit = |h: HWND| {
        let mut res = 0usize;
        let ok = unsafe { SendMessageTimeoutW(h, WM_NCHITTEST, WPARAM(0), lp, SMTO_ABORTIFHUNG, 60, Some(&mut res)) };
        (ok.0 != 0).then_some(res as u32)
    };
    // The window under the pointer answers for its caption; else its top level.
    let found = hit(under) == Some(HTMAXBUTTON) || (under != root && hit(root) == Some(HTMAXBUTTON));
    found.then_some(root)
}

/// What is under `p` for the pointer: the top-level window there and, if
/// it is someone else's, what it answers to WM_NCHITTEST.
pub(super) fn hit_at(p: (i32, i32), own_pid: u32) -> Option<(HWND, Option<u32>)> {
    let under = unsafe { WindowFromPoint(POINT { x: p.0, y: p.1 }) };
    if under.is_invalid() {
        return None;
    }
    let root = unsafe { GetAncestor(under, GA_ROOT) };
    let mut pid = 0u32;
    unsafe { GetWindowThreadProcessId(root, Some(&mut pid)) };
    if pid == own_pid || pid == 0 {
        return Some((root, None));
    }
    let lp = LPARAM(((p.1 as u16 as isize) << 16) | p.0 as u16 as isize);
    let mut res = 0usize;
    let ok = unsafe { SendMessageTimeoutW(under, WM_NCHITTEST, WPARAM(0), lp, SMTO_ABORTIFHUNG, 60, Some(&mut res)) };
    Some((root, (ok.0 != 0).then_some(res as u32)))
}

fn buttons_down() -> bool {
    unsafe { GetAsyncKeyState(VK_LBUTTON.0 as i32) < 0 || GetAsyncKeyState(VK_RBUTTON.0 as i32) < 0 }
}

fn screen_rect(hwnd: HWND) -> Option<PxRect> {
    let mut r = windows::Win32::Foundation::RECT::default();
    unsafe { GetWindowRect(hwnd, &mut r) }.ok()?;
    Some(PxRect::new(r.left, r.top, r.right, r.bottom))
}

impl Shell {
    /// The config changed (or the shell started): tell the hook whether
    /// pointer moves are wanted.
    pub fn windrag_config(&mut self) {
        winkey::set_hover(self.mode == Mode::Shell && self.cfg.switcher.snap && self.cfg.switcher.snap_hover);
    }

    /// The pointer moved (once, until we look).
    pub fn hover_moved(&mut self) {
        unsafe {
            let _ = SetTimer(Some(self.controller), TIMER_HOVER, HOVER_TICK_MS, None);
        }
    }

    fn hover_stop(&mut self) {
        unsafe {
            let _ = KillTimer(Some(self.controller), TIMER_HOVER);
        }
        self.windrag.still = 0;
        winkey::hover_done();
    }

    pub fn hover_timer(&mut self) {
        let p = winkey::pointer();
        // A flyout from hovering goes once the pointer has left it and the button.
        let hovered = self.snap_flyout.as_ref().and_then(|f| matches!(f.opened, Opened::Hover(..)).then_some((f.hwnd, f.target)));
        if let Some((fly, target)) = hovered {
            let on_flyout = screen_rect(fly).is_some_and(|r| p.0 >= r.left && p.0 < r.right && p.1 >= r.top && p.1 < r.bottom);
            if on_flyout || max_button_at(p, self.own_pid) == Some(target) {
                self.windrag.away = 0;
            } else {
                self.windrag.away += 1;
                if self.windrag.away >= AWAY_TICKS {
                    self.windrag.away = 0;
                    self.close_snap_flyout();
                }
            }
        }
        if self.windrag.last != Some(p) {
            self.windrag.last = Some(p);
            self.windrag.still = 0;
            return;
        }
        self.windrag.still = self.windrag.still.saturating_add(1);
        if self.windrag.still == REST_TICKS && self.snap_flyout.is_none() && self.windrag.drag.is_none() && !buttons_down() {
            if let Some(target) = max_button_at(p, self.own_pid) {
                log::info("snap layouts: from the maximize button");
                self.open_snap_layouts(target, Opened::Hover(p.0, p.1));
            }
        }
        // Resting and nothing to watch: wait for the next move.
        let watching = self.snap_flyout.as_ref().is_some_and(|f| matches!(f.opened, Opened::Hover(..)));
        if self.windrag.still >= REST_TICKS && !watching {
            self.hover_stop();
        }
    }

    /// A window's move or size loop began.
    pub fn windrag_start(&mut self, hwnd: HWND) {
        let sw = &self.cfg.switcher;
        let bar = sw.snap && sw.snap_bar && !self.cfg.tiling.enabled;
        if self.mode != Mode::Shell || !(bar || sw.shake) {
            return;
        }
        if self.snap_flyout.as_ref().is_some_and(|f| !matches!(f.opened, Opened::Keys)) {
            self.close_snap_flyout();
        }
        let Some(start) = screen_rect(hwnd) else { return };
        let mut cur = POINT::default();
        let mut full = windows::core::BOOL(1);
        unsafe {
            let _ = GetCursorPos(&mut cur);
            let _ = SystemParametersInfoW(
                SPI_GETDRAGFULLWINDOWS,
                0,
                Some(&mut full as *mut _ as *mut _),
                SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0),
            );
        }
        let outline = !full.as_bool();
        // Windows says a drag began only once the pointer has moved on,
        // and with an outline the window stays where it was: where the
        // button went down is what was grabbed.
        if let Some((x, y)) = winkey::left_down_within(3000).filter(|_| buttons_down()) {
            cur = POINT { x, y };
        }
        // With only an outline, the size cannot tell a border drag: ask
        // the window what is under the pointer (a window of our own, which
        // must not be sent a message from here, counts as its title bar).
        // Only a sizing border of the dragged window itself counts: another
        // window under the pointer, or no answer, is no border drag.
        let root = unsafe { GetAncestor(hwnd, GA_ROOT) };
        let hit = if outline { hit_at((cur.x, cur.y), std::process::id()) } else { None };
        let resizing = hit.is_some_and(|(w, h)| w == root && h.is_some_and(|h| (HTLEFT..=HTBOTTOMRIGHT).contains(&h)));
        self.windrag.note = format!("began: outline {outline}, hit {:?}, resizing {resizing}", hit.map(|(w, h)| (w == root, h)));
        self.windrag.drag = Some(Drag {
            hwnd,
            start,
            resizing,
            outline,
            cursor0: (cur.x, cur.y),
            shake: Shake::default(),
            t0: Instant::now(),
            nearest: f32::MAX,
        });
        unsafe {
            let _ = SetTimer(Some(self.controller), TIMER_DRAG, DRAG_TICK_MS, None);
        }
    }

    pub fn drag_timer(&mut self) {
        let Some(d) = &mut self.windrag.drag else {
            unsafe {
                let _ = KillTimer(Some(self.controller), TIMER_DRAG);
            }
            return;
        };
        let (hwnd, t) = (d.hwnd, d.t0.elapsed().as_millis() as u32);
        let Some(now) = screen_rect(hwnd) else { return };
        if now.width() != d.start.width() || now.height() != d.start.height() {
            d.resizing = true;
        }
        let mut cur = POINT::default();
        unsafe {
            let _ = GetCursorPos(&mut cur);
        }
        let moved = if d.outline { (cur.x, cur.y) != d.cursor0 } else { now != d.start };
        if d.resizing || !moved {
            return;
        }
        if self.cfg.switcher.shake && d.shake.moved(cur.x, t) {
            log::info("title bar shake");
            self.shake_others(hwnd);
        }
        let sw = &self.cfg.switcher;
        if !(sw.snap && sw.snap_bar) || self.cfg.tiling.enabled {
            return;
        }
        let Some(mon) = window::all_monitors().into_iter().find(|m| m.bounds.contains(cur.x, cur.y)) else { return };
        let scale = wex_win::gfx::ui_scale(mon.dpi);
        let from_top = (cur.y - mon.work.top) as f32 / scale;
        if let Some(d) = &mut self.windrag.drag {
            d.nearest = d.nearest.min(from_top);
        }
        let bar = self.snap_flyout.as_ref().and_then(|f| match f.opened {
            Opened::Bar(work) => Some((f.hwnd, work)),
            _ => None,
        });
        let shown = bar.is_some_and(|(_, work)| work == mon.work);
        let want = bar_shown(shown, from_top, 8.0 + flyout_size().1);
        if want && !shown {
            self.open_snap_layouts(hwnd, Opened::Bar(mon.work));
        } else if !want && bar.is_some() {
            self.close_snap_flyout();
            return;
        }
        // The drag holds the mouse: the flyout learns where the pointer is from us.
        let Some(f) = &mut self.snap_flyout else { return };
        let mut local = cur;
        unsafe {
            let _ = ScreenToClient(f.hwnd, &mut local);
        }
        let hover = zone_at(Point::new(local.x as f32 / scale, local.y as f32 / scale));
        if hover != f.hover {
            f.hover = hover;
            self.paint_snap_flyout();
        }
    }

    /// The window was let go: dropped on a zone of the bar, it goes there.
    pub fn windrag_end(&mut self, hwnd: HWND) {
        let Some(d) = self.windrag.drag.take() else { return };
        unsafe {
            let _ = KillTimer(Some(self.controller), TIMER_DRAG);
        }
        let near = if d.nearest == f32::MAX { "not moved".to_owned() } else { format!("{:.0} px from the top at nearest", d.nearest) };
        self.windrag.note.push_str(&format!("; ended: {near}, resizing {}", d.resizing));
        if d.hwnd != hwnd {
            return;
        }
        let Some(f) = &self.snap_flyout else { return };
        if !matches!(f.opened, Opened::Bar(_)) {
            return;
        }
        match f.hover {
            Some((l, z)) => {
                log::info(&format!("snap bar: layout {l} zone {z}"));
                self.snap_to_layout(l, z);
            }
            None => self.close_snap_flyout(),
        }
    }

    /// Shaken by its title bar: every other window goes down; shaken
    /// again, they come back.
    fn shake_others(&mut self, keep: HWND) {
        if self.restore_shown() {
            return;
        }
        let keep = tracker::id_of(keep);
        self.desktop_shown = self.model.items().iter().filter(|i| !i.minimized && i.id != keep).map(|i| i.id).collect();
        for &id in &self.desktop_shown {
            unsafe {
                let _ = ShowWindowAsync(tracker::hwnd_of(id), SW_MINIMIZE);
            }
        }
    }
}
