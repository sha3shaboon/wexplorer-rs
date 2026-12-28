//! Taskbar auto-hide.
//!
//! With `[taskbar] auto_hide` on, every taskbar keeps out of sight and
//! reserves none of the screen, so windows get all of it. It comes back:
//! - when the pointer reaches the screen's edge under it (the low-level
//!   mouse hook watches a 2 px strip there, so no window covers the edge
//!   of a maximized app);
//! - with Win (Start), Win+T or Win+B, and whatever else opens from it
//!   (quick settings, the calendar, the notification center);
//! - by a swipe in from that edge on a touch screen;
//! - when an app asks for attention (its button flashes).
//!
//! It goes again a second after the pointer has left it and nothing it
//! opened is still up. Showing and hiding slide (unless animations are off,
//! or another monitor lies past that edge, where a sliding bar would show).
//! Surface mode's collapsing taskbar takes the main bar's place while it
//! is on.

use std::time::{Duration, Instant};

use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::UI::WindowsAndMessaging::*;

use wex_core::config::Edge;
use wex_core::geom::PxRect;

use super::log;
use super::shell::Shell;
use super::winkey;

/// Posted to a taskbar to bring it up; `wparam` says why (a [`Why`]).
pub const WM_WEX_AUTOHIDE: u32 = WM_APP + 31;
/// While up: is it time to go?
pub const TIMER_AUTOHIDE: usize = 48;
/// A slide in or out under way.
pub const TIMER_AUTOHIDE_SLIDE: usize = 49;

const POLL_MS: u32 = 200;
/// How long the pointer stays off the bar before it goes.
const HIDE_AFTER: Duration = Duration::from_millis(1000);
const SLIDE_MS: f32 = 170.0;
/// The strip at the screen's edge that brings the bar up, in pixels.
pub const CATCH_PX: i32 = 2;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Why {
    Pointer = 0,
    Attention = 1,
    Swipe = 2,
    Opened = 3,
}

impl Why {
    fn from(w: usize) -> Why {
        match w {
            1 => Why::Attention,
            2 => Why::Swipe,
            3 => Why::Opened,
            _ => Why::Pointer,
        }
    }
}

/// A taskbar's auto-hide state.
#[derive(Debug, Default, Clone, Copy)]
pub struct AutoHide {
    /// Auto-hide applies to this bar now.
    pub on: bool,
    /// Out of sight (or sliding out).
    pub hidden: bool,
    /// A slide under way: when it began, and whether it is coming in.
    pub slide: Option<(Instant, bool)>,
    /// Since when the pointer has been off the bar with nothing open.
    pub away_since: Option<Instant>,
    /// The monitor the bar is on.
    pub screen: PxRect,
    /// How often it came up and went (self-test).
    pub reveals: u32,
    pub hides: u32,
}

/// How far a bar at `rect` moves to be out of sight past `edge` of `screen`.
fn offset_out(rect: PxRect, edge: Edge, screen: PxRect) -> (i32, i32) {
    match edge {
        Edge::Bottom => (0, screen.bottom - rect.top),
        Edge::Top => (0, screen.top - rect.bottom),
        Edge::Left => (screen.left - rect.right, 0),
        Edge::Right => (screen.right - rect.left, 0),
    }
}

/// Whether another monitor lies past `edge` of `screen` (a bar sliding out
/// there would show on it).
fn monitor_beyond(screen: PxRect, edge: Edge) -> bool {
    let past = match edge {
        Edge::Bottom => PxRect::new(screen.left, screen.bottom, screen.right, screen.bottom + 1),
        Edge::Top => PxRect::new(screen.left, screen.top - 1, screen.right, screen.top),
        Edge::Left => PxRect::new(screen.left - 1, screen.top, screen.left, screen.bottom),
        Edge::Right => PxRect::new(screen.right, screen.top, screen.right + 1, screen.bottom),
    };
    wex_win::window::all_monitors()
        .iter()
        .any(|m| m.bounds.left < past.right && past.left < m.bounds.right && m.bounds.top < past.bottom && past.top < m.bounds.bottom)
}

/// Ease out: fast at first, settling at the end.
fn ease_out(t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    1.0 - (1.0 - t).powi(3)
}

impl Shell {
    /// Whether auto-hide applies to the bar in `self.taskbar`, given
    /// whether surface mode collapses it.
    pub(super) fn autohide_wanted(&self, collapsible: bool) -> bool {
        self.cfg.taskbar.auto_hide && !collapsible
    }

    /// `place_taskbar` decided where the bar goes: take auto-hide's part.
    /// Returns whether the window should be shown where it was placed.
    pub(super) fn autohide_placed(&mut self, on: bool, screen: PxRect) -> bool {
        let tb = &mut self.taskbar;
        let was = tb.autohide.on;
        tb.autohide.on = on;
        tb.autohide.screen = screen;
        let hwnd = tb.hwnd;
        if !on {
            if was {
                tb.autohide.hidden = false;
                tb.autohide.slide = None;
                tb.autohide.away_since = None;
                unsafe {
                    let _ = KillTimer(Some(hwnd), TIMER_AUTOHIDE);
                    let _ = KillTimer(Some(hwnd), TIMER_AUTOHIDE_SLIDE);
                }
                log::info("taskbar auto-hide off");
                self.autohide_sync_strips();
                self.autohide_state_changed();
            }
            return true;
        }
        if !was {
            // Up for now: it goes once the pointer has been off it a moment.
            tb.autohide.hidden = false;
            tb.autohide.away_since = None;
            unsafe { SetTimer(Some(hwnd), TIMER_AUTOHIDE, POLL_MS, None) };
            log::info("taskbar auto-hide on");
            self.autohide_state_changed();
        }
        !self.taskbar.autohide.hidden
    }

    /// Docked appbars hear that the taskbar's state changed (the main bar's).
    fn autohide_state_changed(&self) {
        if self.taskbar.monitor.is_none() && !self.appbars.bars().is_empty() {
            self.notify_appbars(wex_core::appbar::ABN_STATECHANGE, 0, None);
        }
    }

    /// Whether the bar in `self.taskbar` is sliding (`place_taskbar` then
    /// leaves the window where the slide has it).
    pub(super) fn autohide_sliding(&self) -> bool {
        self.taskbar.autohide.slide.is_some()
    }

    /// Bring the bar in `self.taskbar` up.
    pub fn autohide_reveal(&mut self, why: Why) {
        let tb = &mut self.taskbar;
        if !tb.autohide.on {
            return;
        }
        tb.autohide.away_since = None;
        if !tb.autohide.hidden {
            return;
        }
        tb.autohide.hidden = false;
        tb.autohide.reveals += 1;
        log::info(&format!("taskbar up ({why:?})"));
        self.autohide_start_slide(true);
        unsafe { SetTimer(Some(self.taskbar.hwnd), TIMER_AUTOHIDE, POLL_MS, None) };
        self.autohide_sync_strips();
        self.taskbar.invalidate();
        wex_win::uia::invalidate(self.taskbar.hwnd);
    }

    /// Send the bar in `self.taskbar` out of sight.
    pub fn autohide_hide(&mut self) {
        let tb = &mut self.taskbar;
        if !tb.autohide.on || tb.autohide.hidden {
            return;
        }
        tb.autohide.hidden = true;
        tb.autohide.away_since = None;
        tb.autohide.hides += 1;
        tb.hover_off();
        unsafe {
            let _ = KillTimer(Some(tb.hwnd), TIMER_AUTOHIDE);
        }
        log::info("taskbar out of sight");
        self.autohide_start_slide(false);
        self.autohide_sync_strips();
        wex_win::uia::invalidate(self.taskbar.hwnd);
    }

    /// Begin sliding in or out; without a slide, show or hide at once.
    fn autohide_start_slide(&mut self, inward: bool) {
        let animate = self.animations && !monitor_beyond(self.taskbar.autohide.screen, self.taskbar.edge);
        let tb = &mut self.taskbar;
        let (hwnd, rect) = (tb.hwnd, tb.rect);
        let after = if tb.is_topmost() { HWND_TOPMOST } else { HWND_NOTOPMOST };
        if !animate {
            tb.autohide.slide = None;
            let show = if inward { SWP_SHOWWINDOW } else { SWP_HIDEWINDOW };
            unsafe {
                let _ = SetWindowPos(hwnd, Some(after), rect.left, rect.top, rect.width(), rect.height(), SWP_NOACTIVATE | show);
            }
            return;
        }
        // Reversing a slide carries on from where it is.
        let now = Instant::now();
        let start = match tb.autohide.slide {
            Some((t0, dir)) if dir != inward => {
                let done = (t0.elapsed().as_secs_f32() * 1000.0 / SLIDE_MS).min(1.0);
                now - Duration::from_secs_f32((1.0 - done) * SLIDE_MS / 1000.0)
            }
            Some((t0, _)) => t0,
            None => now,
        };
        tb.autohide.slide = Some((start, inward));
        if inward {
            // In from just out of sight.
            let (dx, dy) = offset_out(rect, tb.edge, tb.autohide.screen);
            let p = 1.0 - ease_out((now - start).as_secs_f32() * 1000.0 / SLIDE_MS);
            let (x, y) = (rect.left + (dx as f32 * p) as i32, rect.top + (dy as f32 * p) as i32);
            unsafe {
                let _ = SetWindowPos(hwnd, Some(after), x, y, rect.width(), rect.height(), SWP_NOACTIVATE | SWP_SHOWWINDOW);
            }
        }
        unsafe { SetTimer(Some(hwnd), TIMER_AUTOHIDE_SLIDE, 10, None) };
    }

    /// The slide's timer: the next step, or the end.
    pub fn autohide_slide_step(&mut self) {
        let tb = &mut self.taskbar;
        let hwnd = tb.hwnd;
        let Some((t0, inward)) = tb.autohide.slide else {
            unsafe {
                let _ = KillTimer(Some(hwnd), TIMER_AUTOHIDE_SLIDE);
            }
            return;
        };
        let t = t0.elapsed().as_secs_f32() * 1000.0 / SLIDE_MS;
        let rect = tb.rect;
        let (dx, dy) = offset_out(rect, tb.edge, tb.autohide.screen);
        let after = if tb.is_topmost() { HWND_TOPMOST } else { HWND_NOTOPMOST };
        if t >= 1.0 {
            tb.autohide.slide = None;
            unsafe {
                let _ = KillTimer(Some(hwnd), TIMER_AUTOHIDE_SLIDE);
                let show = if inward { SWP_SHOWWINDOW } else { SWP_HIDEWINDOW };
                let _ = SetWindowPos(hwnd, Some(after), rect.left, rect.top, rect.width(), rect.height(), SWP_NOACTIVATE | show);
            }
            return;
        }
        let p = if inward { 1.0 - ease_out(t) } else { ease_out(t) };
        let (x, y) = (rect.left + (dx as f32 * p) as i32, rect.top + (dy as f32 * p) as i32);
        unsafe {
            let _ = SetWindowPos(hwnd, None, x, y, 0, 0, SWP_NOACTIVATE | SWP_NOSIZE | SWP_NOZORDER);
        }
    }

    /// While up: go once the pointer has been off the bar a moment and
    /// nothing the bar opened is up.
    pub fn autohide_poll(&mut self) {
        let tb = &self.taskbar;
        if !tb.autohide.on || tb.autohide.hidden {
            unsafe {
                let _ = KillTimer(Some(tb.hwnd), TIMER_AUTOHIDE);
            }
            return;
        }
        let mut pt = Default::default();
        let _ = unsafe { GetCursorPos(&mut pt) };
        let r = tb.rect;
        let strip = wex_core::taskbar::band_of(tb.autohide.screen, tb.edge, CATCH_PX);
        let over = (pt.x >= r.left - 1 && pt.x <= r.right && pt.y >= r.top - 1 && pt.y <= r.bottom) || strip.contains(pt.x, pt.y);
        if over || self.autohide_busy() {
            self.taskbar.autohide.away_since = None;
            return;
        }
        let since = *self.taskbar.autohide.away_since.get_or_insert_with(Instant::now);
        if since.elapsed() >= HIDE_AFTER {
            self.autohide_hide();
        }
    }

    /// Something the bar in `self.taskbar` opened or holds is up.
    fn autohide_busy(&self) -> bool {
        let tb = &self.taskbar;
        tb.nav.is_some()
            || tb.drag.is_some()
            || tb.is_pressed()
            || self.start_visible()
            || self.menu.is_some()
            || self.flyout.is_some()
            || self.quick.center.is_some()
            || self.tbpop.is_some()
            || tb.last_groups.iter().any(|g| g.is_flashing(&self.model))
    }

    /// After each message: what opened from the main bar while it was out
    /// of sight (Start from the Win key, a flyout, the keyboard on it)
    /// brings it up.
    pub(super) fn autohide_after_message(&mut self) {
        let tb = &self.taskbar;
        if !tb.autohide.on || !tb.autohide.hidden || tb.monitor.is_some() {
            return;
        }
        if tb.nav.is_some() || self.start_visible() || self.flyout.is_some() || self.quick.center.is_some() {
            self.autohide_reveal(Why::Opened);
        }
    }

    /// The message that brings a bar up (the mouse hook, an app asking for
    /// attention, a swipe).
    pub(super) fn autohide_message(&mut self, wp: WPARAM) {
        self.autohide_reveal(Why::from(wp.0));
    }

    /// An app asks for attention: the bar that shows its button comes up.
    pub fn autohide_attention(&self, id: wex_core::taskbar::WindowId) {
        let target = match self.window_bar_monitor(id) {
            Some(b) => std::iter::once(&self.taskbar)
                .chain(self.bars.iter())
                .find(|t| t.monitor.is_some_and(|m| m.bounds == b))
                .map(|t| (t.hwnd, t.autohide.on && t.autohide.hidden)),
            None => Some(self.main_bar()).map(|t| (t.hwnd, t.autohide.on && t.autohide.hidden)),
        };
        if let Some((hwnd, true)) = target {
            unsafe {
                let _ = PostMessageW(Some(hwnd), WM_WEX_AUTOHIDE, WPARAM(Why::Attention as usize), LPARAM(0));
            }
        }
    }

    /// Tell the mouse hook where each hidden bar's edge is (none while a
    /// fullscreen app has the bar step back), and put the touch strip on
    /// the main bar's edge while it is out of sight.
    pub fn autohide_sync_strips(&mut self) {
        let strips: Vec<(PxRect, HWND)> = std::iter::once(&self.taskbar)
            .chain(self.bars.iter())
            .filter(|t| t.autohide.on && t.autohide.hidden && t.is_topmost() && !t.monitor.is_some_and(|m| m.simulated))
            .map(|t| (wex_core::taskbar::band_of(t.autohide.screen, t.edge, CATCH_PX), t.hwnd))
            .collect();
        winkey::set_autohide_strips(&strips);
        let main = self.main_bar();
        let touch = (main.autohide.on && main.autohide.hidden).then_some((main.autohide.screen, main.edge));
        self.sync_autohide_edge(touch);
    }
}
