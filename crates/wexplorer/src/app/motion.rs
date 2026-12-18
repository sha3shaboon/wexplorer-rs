//! Open animations. They run in DirectComposition (the compositor moves and
//! fades the surface), so they never hold up the UI thread, and they are
//! skipped when animation effects are off (reduce motion) or in high contrast.

use std::cell::Cell;

use wex_core::config::Edge;
use wex_win::gfx::Surface;

use super::log;
use super::shell::Shell;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OpenMotion {
    /// Rise out of the taskbar (Start, quick settings, the notification center).
    Rise,
    /// A short rise (menus).
    Pop,
    /// In from the screen's side (notification pop-ups).
    Slide,
    /// Fade only (task view, the OSD).
    Fade,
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
}

/// How many open animations have played (self-test).
pub fn played() -> u32 {
    PLAYED.with(|p| p.get())
}

impl Shell {
    pub fn motion(&self) -> Motion {
        Motion { on: self.animations, rise: if self.cfg.taskbar.position == Edge::Top { -1.0 } else { 1.0 }, rtl: self.cfg.theme.rtl }
    }
}

impl Motion {
    /// Play `how` on a surface that has just drawn its first frame.
    pub fn open(self, surface: &Surface, how: OpenMotion) {
        if !self.on {
            return;
        }
        let s = surface.scale();
        let side = if self.rtl { -1.0 } else { 1.0 };
        let (dx, dy, ms) = match how {
            OpenMotion::Rise => (0.0, 28.0 * s * self.rise, 230),
            OpenMotion::Pop => (0.0, 10.0 * s * self.rise, 150),
            OpenMotion::Slide => (56.0 * s * side, 0.0, 260),
            OpenMotion::Fade => (0.0, 0.0, 140),
        };
        match surface.animate_open(dx, dy, ms) {
            Ok(()) => PLAYED.with(|p| p.set(p.get() + 1)),
            Err(e) => log::warn(&format!("open animation: {e}")),
        }
    }
}
