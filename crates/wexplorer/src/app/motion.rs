//! Surface motion. Opening and closing run in DirectComposition (the
//! compositor scales, moves and fades the surface with Material easing and
//! springs), so they never hold up the UI thread. They are skipped when
//! animation effects are off (reduce motion) or in high contrast.
//!
//! A closing surface keeps its window until its exit has played: Start just
//! hides afterwards; flyouts that are destroyed hand their window and
//! surface to [`Shell::retire`], which destroys them once the exit is over.

use std::cell::Cell;
use std::time::{Duration, Instant};

use wex_core::config::Edge;
use wex_core::motion::{dur, Easing, Pose};
use wex_win::gfx::Surface;
use windows::Win32::Foundation::HWND;
use windows::Win32::UI::WindowsAndMessaging::{DestroyWindow, KillTimer, SetTimer};

use super::log;
use super::shell::Shell;

/// Destroys retired windows once their exit animation is over.
pub const TIMER_RETIRE: usize = 12;

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum OpenMotion {
    /// Grow out of the taskbar (Start, quick settings, the notification
    /// center): a spring from 92% and a little below. `x` is where along the
    /// surface's width it grows from (0 left, 0.5 centre, 1 right).
    Rise { x: f32 },
    /// A short pop (menus).
    Pop,
    /// In from the screen's side (notification pop-ups).
    Slide,
    /// Fade only (task view, the OSD).
    Fade,
    /// Out of the island: from its rect (x, y, w, h in the surface's
    /// pixels, usually just outside it), growing to full size.
    Morph { x: f32, y: f32, w: f32, h: f32 },
}

/// What an animation needs from the shell, copied so the surface can stay borrowed.
#[derive(Debug, Clone, Copy)]
pub struct Motion {
    pub on: bool,
    /// +1 when the taskbar is at the bottom (things rise), -1 at the top.
    pub rise: f32,
    pub rtl: bool,
}

thread_local! {
    static PLAYED: Cell<u32> = const { Cell::new(0) };
    static CLOSED: Cell<u32> = const { Cell::new(0) };
}

/// How many open animations have played (self-test).
pub fn played() -> u32 {
    PLAYED.with(|p| p.get())
}

/// How many close animations have played (self-test).
pub fn closed() -> u32 {
    CLOSED.with(|p| p.get())
}

/// A window kept on screen while its exit animation plays.
pub struct Retired {
    hwnd: HWND,
    _surface: Surface,
    until: Instant,
}

impl Shell {
    pub fn motion(&self) -> Motion {
        Motion { on: self.animations, rise: if self.main_bar().edge == Edge::Top { -1.0 } else { 1.0 }, rtl: self.cfg.theme.rtl }
    }

    /// Close a window that is being destroyed: play `how`'s exit, then
    /// destroy it. Without animations it goes at once.
    pub fn retire(&mut self, hwnd: HWND, surface: Surface, how: OpenMotion) {
        match self.motion().close(&surface, how) {
            Some(wait) => {
                self.retired.push(Retired { hwnd, _surface: surface, until: Instant::now() + wait });
                unsafe {
                    SetTimer(Some(self.controller), TIMER_RETIRE, 40, None);
                }
            }
            None => unsafe {
                let _ = DestroyWindow(hwnd);
            },
        }
    }

    /// A surface is about to open over `rect` (screen pixels): windows
    /// still playing their exit there go at once, so the old copy never
    /// fades out on top of (or under) the new one.
    pub fn retire_overlapping(&mut self, rect: wex_core::geom::PxRect) {
        use windows::Win32::UI::WindowsAndMessaging::GetWindowRect;
        self.retired.retain(|r| {
            let mut w = windows::Win32::Foundation::RECT::default();
            let overlaps = unsafe { GetWindowRect(r.hwnd, &mut w) }.is_ok()
                && w.left < rect.right
                && rect.left < w.right
                && w.top < rect.bottom
                && rect.top < w.bottom;
            if overlaps {
                unsafe {
                    let _ = DestroyWindow(r.hwnd);
                }
            }
            !overlaps
        });
    }

    pub fn retire_timer(&mut self) {
        let now = Instant::now();
        self.retired.retain(|r| {
            let keep = r.until > now;
            if !keep {
                unsafe {
                    let _ = DestroyWindow(r.hwnd);
                }
            }
            keep
        });
        if self.retired.is_empty() {
            unsafe {
                let _ = KillTimer(Some(self.controller), TIMER_RETIRE);
            }
        }
    }
}

impl Motion {
    /// Where `how` starts from (and a close goes to), and how it moves.
    fn away(self, surface: &Surface, how: OpenMotion, closing: bool) -> (Pose, (f32, f32), f32, Easing) {
        let s = surface.scale();
        let (w, h) = surface.size_px();
        let (w, h) = (w as f32, h as f32);
        let side = if self.rtl { -1.0 } else { 1.0 };
        // The edge nearest the taskbar.
        let base = if self.rise > 0.0 { h } else { 0.0 };
        let (open_ease, open_secs) = (Easing::SPRING, dur::ENTER);
        match how {
            OpenMotion::Rise { x } => {
                let x = if self.rtl { 1.0 - x } else { x };
                let far = if closing { 12.0 } else { 24.0 };
                let pose = Pose { dx: 0.0, dy: far * s * self.rise, scale: if closing { 0.96 } else { 0.92 }, opacity: 0.0 };
                (pose, (w * x, base), open_secs, open_ease)
            }
            OpenMotion::Pop => {
                let pose = Pose { dx: 0.0, dy: 6.0 * s * self.rise, scale: 0.96, opacity: 0.0 };
                (pose, (w / 2.0, base), 0.22, Easing::EmphasizedDecelerate)
            }
            OpenMotion::Slide => {
                let pose = Pose { dx: 56.0 * s * side, dy: 0.0, scale: 1.0, opacity: 0.0 };
                (pose, (w / 2.0, h / 2.0), 0.0, Easing::SPRING)
            }
            OpenMotion::Fade => (Pose::hidden(), (w / 2.0, h / 2.0), 0.18, Easing::Standard),
            OpenMotion::Morph { x, y, w: iw, h: ih } => {
                // Scaled about the island's middle, the surface starts as
                // wide as the island, where the island is.
                let scale = (iw / w.max(1.0)).clamp(0.15, 1.0);
                let pose = Pose { dx: 0.0, dy: 0.0, scale: if closing { scale.max(0.5) } else { scale }, opacity: 0.0 };
                (pose, (x + iw / 2.0, y + ih / 2.0), open_secs, Easing::Spring { damping: 0.78, stiffness: 340.0 })
            }
        }
    }

    /// Put a surface that is still on screen (reopened during its exit)
    /// where `how` starts, at once: its next frame is then never shown in
    /// the pose the exit left it in.
    pub fn prime(self, surface: &Surface, how: OpenMotion) {
        if !self.on {
            return;
        }
        let (from, origin, _, easing) = self.away(surface, how, false);
        if let Err(e) = surface.animate(from, from, origin, 0.0, easing) {
            log::warn(&format!("surface prime: {e}"));
        }
    }

    /// Play `how` on a surface that has just drawn its first frame.
    pub fn open(self, surface: &Surface, how: OpenMotion) {
        if !self.on {
            if let Err(e) = surface.rest() {
                log::warn(&format!("surface rest: {e}"));
            }
            return;
        }
        let (from, origin, secs, easing) = self.away(surface, how, false);
        match surface.animate(from, Pose::REST, origin, secs, easing) {
            Ok(_) => PLAYED.with(|p| p.set(p.get() + 1)),
            Err(e) => log::warn(&format!("open animation: {e}")),
        }
    }

    /// Play `how`'s exit. Returns how long to keep the window, or `None`
    /// when nothing plays (hide or destroy it now).
    pub fn close(self, surface: &Surface, how: OpenMotion) -> Option<Duration> {
        if !self.on {
            return None;
        }
        let (to, origin, _, _) = self.away(surface, how, true);
        match surface.animate(Pose::REST, to, origin, dur::EXIT, Easing::EmphasizedAccelerate) {
            Ok(secs) => {
                CLOSED.with(|p| p.set(p.get() + 1));
                Some(Duration::from_secs_f32(secs + 0.02))
            }
            Err(e) => {
                log::warn(&format!("close animation: {e}"));
                None
            }
        }
    }
}
