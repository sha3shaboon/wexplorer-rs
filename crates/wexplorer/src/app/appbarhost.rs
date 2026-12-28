//! AppBar host: answers `SHAppBarMessage` for docks and toolbars once we
//! are the shell, and keeps each monitor's work area clear of them.

use windows::Win32::Foundation::{HANDLE, LPARAM, LRESULT, WPARAM};
use windows::Win32::UI::Shell::{SHLockShared, SHUnlockShared};
use windows::Win32::UI::WindowsAndMessaging::{IsWindow, SendNotifyMessageW};

use wex_core::appbar::*;
use wex_core::geom::PxRect;
use wex_win::window;

use super::shell::{Mode, Shell};
use super::trayhost::hwnd_from_u32;
use super::{log, shellreg};

/// Run `f` on the caller's shared `APPBARDATA`. Returns false when it cannot be mapped.
fn with_shared(m: &AppBarMsg, f: impl FnOnce(&mut [u8])) -> bool {
    if m.shared == 0 {
        return false;
    }
    unsafe {
        let p = SHLockShared(HANDLE(m.shared as isize as *mut _), m.pid);
        if p.is_null() {
            return false;
        }
        f(std::slice::from_raw_parts_mut(p as *mut u8, APPBARDATA_SIZE));
        let _ = SHUnlockShared(p);
    }
    true
}

impl Shell {
    pub fn appbar_copydata(&mut self, bytes: &[u8]) -> LRESULT {
        if self.mode != Mode::Shell {
            return LRESULT(0);
        }
        let Some(m) = parse_appbar(bytes) else { return LRESULT(0) };
        let r = self.appbar_message(&m);
        LRESULT(r)
    }

    pub(super) fn appbar_message(&mut self, m: &AppBarMsg) -> isize {
        match m.message {
            ABM_NEW => {
                let ok = self.appbars.register(m.hwnd, m.callback);
                log::info(&format!("appbar {:#x} registered: {ok}", m.hwnd));
                ok as isize
            }
            ABM_REMOVE => {
                if self.appbars.remove(m.hwnd) {
                    log::info(&format!("appbar {:#x} removed", m.hwnd));
                    self.apply_work_areas();
                    self.notify_appbars(ABN_POSCHANGED, 0, Some(m.hwnd));
                }
                1
            }
            ABM_QUERYPOS | ABM_SETPOS => {
                let (mon, base) = self.appbar_monitor(m.rect);
                let granted = if m.message == ABM_SETPOS {
                    self.appbars.set_pos(m.hwnd, m.edge, m.rect, mon, base)
                } else {
                    self.appbars.get(m.hwnd).map(|_| self.appbars.query_pos(m.hwnd, m.edge, m.rect, mon, base))
                };
                let Some(r) = granted else { return 0 };
                with_shared(m, |abd| write_rect(abd, r));
                if m.message == ABM_SETPOS {
                    log::info(&format!("appbar {:#x} docked at edge {} in {r:?}", m.hwnd, m.edge));
                    self.apply_work_areas();
                    self.notify_appbars(ABN_POSCHANGED, 0, Some(m.hwnd));
                }
                1
            }
            // (Auto-hide is set in wexplorer's settings, not by apps.)
            ABM_GETSTATE | ABM_SETSTATE => (ABS_ALWAYSONTOP | if self.main_bar().autohide.on { ABS_AUTOHIDE } else { 0 }) as isize,
            ABM_GETTASKBARPOS => {
                let rect = self.taskbar.band;
                let edge = super::shellreg::abe_of(self.main_bar().edge);
                with_shared(m, |abd| {
                    write_rect(abd, rect);
                    write_edge(abd, edge);
                }) as isize
            }
            ABM_ACTIVATE | ABM_WINDOWPOSCHANGED => 1,
            // The auto-hidden taskbar is the one auto-hide bar there is
            // (fullscreen apps then leave its edge free to reach): on the
            // edge asked about, of the monitor asked about (the main one
            // without EX). Apps cannot register their own.
            ABM_GETAUTOHIDEBAR | ABM_GETAUTOHIDEBAREX => {
                let monitor = (m.message == ABM_GETAUTOHIDEBAREX).then_some(m.rect);
                std::iter::once(&self.taskbar)
                    .chain(self.bars.iter())
                    .find(|t| {
                        let here = match monitor {
                            Some(r) => t.autohide.screen.contains((r.left + r.right) / 2, (r.top + r.bottom) / 2),
                            None => t.monitor.is_none(),
                        };
                        t.autohide.on && here && super::shellreg::abe_of(t.edge) == m.edge
                    })
                    .map(|t| t.hwnd.0 as isize)
                    .unwrap_or(0)
            }
            ABM_SETAUTOHIDEBAR | ABM_SETAUTOHIDEBAREX => 0,
            _ => 0,
        }
    }

    /// The monitor a bar is on, and that monitor's area outside the taskbar.
    fn appbar_monitor(&self, rect: PxRect) -> (PxRect, PxRect) {
        let mons = window::all_monitors();
        let (cx, cy) = ((rect.left + rect.right) / 2, (rect.top + rect.bottom) / 2);
        let mon = mons
            .iter()
            .find(|m| m.bounds.contains(cx, cy))
            .or_else(|| mons.iter().find(|m| m.primary))
            .map(|m| (m.bounds, m.primary))
            .unwrap_or((rect, true));
        (mon.0, if mon.1 { self.taskbar_free_area(mon.0) } else { self.secondary_free_area(mon.0).unwrap_or(mon.0) })
    }

    /// The primary monitor minus the taskbar.
    pub fn taskbar_free_area(&self, b: PxRect) -> PxRect {
        let tb = self.main_bar();
        wex_core::taskbar::free_area(b, tb.band, tb.edge)
    }

    /// Set every monitor's work area: minus the taskbar and docked appbars.
    pub fn apply_work_areas(&mut self) {
        if self.mode != Mode::Shell {
            return;
        }
        let alive = |h: u32| unsafe { IsWindow(Some(hwnd_from_u32(h))).as_bool() };
        self.appbars.prune(alive);
        for m in window::all_monitors() {
            let base = if m.primary { self.taskbar_free_area(m.bounds) } else { self.secondary_free_area(m.bounds).unwrap_or(m.bounds) };
            let area = self.appbars.work_area(m.bounds, base, None);
            if m.primary {
                shellreg::set_work_area(area);
            } else if m.work != area {
                shellreg::set_monitor_work_area(area);
            }
        }
        // Tiles follow the work area.
        if self.tiling_on() {
            self.tile_arrange_all();
        }
    }

    /// Tell registered bars (except `skip`) about a change.
    pub fn notify_appbars(&self, code: u32, lparam: isize, skip: Option<u32>) {
        for b in self.appbars.bars().iter().filter(|b| Some(b.hwnd) != skip && b.callback != 0) {
            unsafe {
                let _ = SendNotifyMessageW(hwnd_from_u32(b.hwnd), b.callback, WPARAM(code as usize), LPARAM(lparam));
            }
        }
    }
}
