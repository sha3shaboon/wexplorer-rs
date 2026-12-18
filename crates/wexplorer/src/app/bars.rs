//! Taskbars on the other monitors.
//!
//! Each monitor but the primary one gets a taskbar of its own (class
//! `Shell_SecondaryTrayWnd` in shell mode, like explorer's): Start, window
//! buttons and the clock, but no tray or indicators. They are the same
//! [`Taskbar`] type as the main one. To handle one of their messages, the
//! shell swaps that bar into `self.taskbar` for the length of the call, so
//! every taskbar code path (painting, hit testing, menus, Start, the
//! notification center) works on the bar that was used, anchored to its
//! monitor.

use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows::Win32::UI::WindowsAndMessaging::*;

use wex_core::geom::PxRect;
use wex_core::taskbar::WindowId;

use super::log;
use super::shell::Shell;
use super::taskbar::{BarMonitor, Taskbar};
use super::tracker;

/// Where a window is: the middle of its frame (its restored frame when
/// minimized, which is where it comes back).
fn window_center(hwnd: HWND) -> Option<(i32, i32)> {
    unsafe {
        let r = if IsIconic(hwnd).as_bool() {
            let mut wp = WINDOWPLACEMENT { length: std::mem::size_of::<WINDOWPLACEMENT>() as u32, ..Default::default() };
            GetWindowPlacement(hwnd, &mut wp).ok()?;
            wp.rcNormalPosition
        } else {
            let mut r = RECT::default();
            GetWindowRect(hwnd, &mut r).ok()?;
            r
        };
        Some(((r.left + r.right) / 2, (r.top + r.bottom) / 2))
    }
}

impl Shell {
    pub fn has_secondary_bars(&self) -> bool {
        !self.bars.is_empty()
    }

    /// The monitor of the other taskbar a window is on (None: the main one's).
    pub fn window_bar_monitor(&self, id: WindowId) -> Option<PxRect> {
        let (x, y) = window_center(tracker::hwnd_of(id))?;
        std::iter::once(&self.taskbar).chain(self.bars.iter()).filter_map(|b| b.monitor).map(|m| m.bounds).find(|b| b.contains(x, y))
    }

    /// The main taskbar, wherever it is right now (it sits in `bars` while
    /// another bar is swapped in).
    pub fn main_bar(&self) -> &Taskbar {
        if self.taskbar.monitor.is_none() {
            &self.taskbar
        } else {
            self.bars.iter().find(|b| b.monitor.is_none()).unwrap_or(&self.taskbar)
        }
    }

    /// Run `f` with secondary bar `k` in `self.taskbar`.
    pub fn with_bar<R>(&mut self, k: usize, f: impl FnOnce(&mut Shell) -> R) -> R {
        std::mem::swap(&mut self.taskbar, &mut self.bars[k]);
        let r = f(self);
        std::mem::swap(&mut self.taskbar, &mut self.bars[k]);
        r
    }

    pub fn bar_index_of(&self, hwnd: HWND) -> Option<usize> {
        self.bars.iter().position(|b| b.hwnd == hwnd)
    }

    pub fn invalidate_bars(&self) {
        for b in &self.bars {
            b.invalidate();
        }
    }

    /// A message for a secondary taskbar.
    pub fn secondary_bar_message(&mut self, k: usize, hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> Option<LRESULT> {
        let r = self.with_bar(k, |sh| sh.taskbar_message(hwnd, msg, wp, lp));
        // A click there can change what the main taskbar shows (activation, closing).
        if matches!(msg, WM_LBUTTONUP | WM_MBUTTONUP | WM_RBUTTONUP) {
            self.taskbar.invalidate();
        }
        r
    }

    /// Make the set of secondary taskbars match the monitors.
    pub fn sync_bars(&mut self) {
        let want: Vec<BarMonitor> = if self.cfg.taskbar.all_monitors {
            wex_win::window::all_monitors()
                .into_iter()
                .filter(|m| !m.primary)
                .map(|m| BarMonitor { bounds: m.bounds, work: m.work, simulated: false })
                .collect()
        } else {
            Vec::new()
        };
        let mut removed = 0;
        self.bars.retain(|b| {
            let keep = b.monitor.is_some_and(|m| m.simulated || want.iter().any(|w| w.bounds == m.bounds));
            if !keep {
                unsafe {
                    let _ = DestroyWindow(b.hwnd);
                }
                removed += 1;
            }
            keep
        });
        let mut added = 0;
        for m in want {
            let exists = self.bars.iter().any(|b| b.monitor.is_some_and(|bm| bm.bounds == m.bounds));
            if !exists && self.add_bar(m).is_some() {
                added += 1;
            }
        }
        for k in 0..self.bars.len() {
            self.with_bar(k, |sh| sh.position_taskbar());
        }
        if added + removed > 0 {
            log::info(&format!("taskbars on other monitors: {} ({added} added, {removed} removed)", self.bars.len()));
        }
        self.apply_work_areas();
    }

    fn add_bar(&mut self, m: BarMonitor) -> Option<usize> {
        match Taskbar::create(&self.gfx, &self.cfg, self.mode, Some(m)) {
            Ok(tb) => {
                self.bars.push(tb);
                let k = self.bars.len() - 1;
                self.with_bar(k, |sh| {
                    sh.position_taskbar();
                    sh.schedule_clock();
                });
                Some(k)
            }
            Err(e) => {
                log::error(&format!("taskbar for monitor {:?}: {e}", m.bounds));
                None
            }
        }
    }

    /// A taskbar for a stand-in monitor: a region of a real one (self-test).
    pub fn add_simulated_bar(&mut self, bounds: PxRect) -> Option<HWND> {
        let k = self.add_bar(BarMonitor { bounds, work: bounds, simulated: true })?;
        Some(self.bars[k].hwnd)
    }

    pub fn remove_simulated_bars(&mut self) {
        self.bars.retain(|b| {
            let sim = b.monitor.is_some_and(|m| m.simulated);
            if sim {
                unsafe {
                    let _ = DestroyWindow(b.hwnd);
                }
            }
            !sim
        });
    }

    /// Bar `k`'s current buttons, as its last frame showed them (self-test).
    pub fn bar_groups(&mut self, k: usize) -> Vec<wex_core::taskbar::Group> {
        self.with_bar(k, |sh| sh.groups())
    }

    /// A secondary bar's monitor's area outside that bar (real monitors).
    pub fn secondary_free_area(&self, bounds: PxRect) -> Option<PxRect> {
        let b = self
            .bars
            .iter()
            .chain(std::iter::once(&self.taskbar))
            .find(|b| b.monitor.is_some_and(|m| !m.simulated && m.bounds == bounds))?;
        let r = b.rect;
        Some(match self.cfg.taskbar.position {
            wex_core::config::Edge::Bottom => PxRect::new(bounds.left, bounds.top, bounds.right, r.top.max(bounds.top)),
            wex_core::config::Edge::Top => PxRect::new(bounds.left, r.bottom.min(bounds.bottom), bounds.right, bounds.bottom),
        })
    }

    /// Fullscreen apps: each taskbar steps back only on its own monitor.
    pub fn yield_bars_to_fullscreen(&mut self, fullscreen_on: Option<PxRect>) {
        for b in &mut self.bars {
            let here =
                fullscreen_on.is_some_and(|f| b.monitor.is_some_and(|m| m.bounds.contains((f.left + f.right) / 2, (f.top + f.bottom) / 2)));
            b.set_topmost(!here);
        }
    }

    /// The bounds of the monitor a window is on.
    pub fn monitor_bounds_of(hwnd: HWND) -> Option<PxRect> {
        let (x, y) = window_center(hwnd)?;
        let m = unsafe {
            windows::Win32::Graphics::Gdi::MonitorFromPoint(POINT { x, y }, windows::Win32::Graphics::Gdi::MONITOR_DEFAULTTONEAREST)
        };
        wex_win::window::monitor_info(m).map(|i| i.bounds)
    }

    /// Something every taskbar shows changed (windows, the active one).
    pub fn bars_model_changed(&mut self) {
        if self.bars.is_empty() {
            return;
        }
        if self.bars_model.as_ref() != Some(&self.model) {
            self.bars_model = Some(self.model.clone());
            self.invalidate_bars();
        }
    }
}
