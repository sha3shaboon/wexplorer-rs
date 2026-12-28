//! Surface mode: the touch-first shell for tablets and 2-in-1s.
//!
//! It turns on by itself when a touch PC goes into tablet posture (see
//! `wex_win::access::tablet_posture`), or from the quick settings tile and
//! Settings. While on, every surface draws larger (`wex_win::gfx::set_ui_zoom`,
//! applied in `Shell::apply_config`), and the main taskbar collapses to a
//! thin bar while an app is in front: it reserves only that strip, so apps
//! get the screen, and a tap brings the whole taskbar up over them (as on
//! Windows tablets). It goes back down when an app comes to the front, or a
//! few seconds after the pointer leaves it.

use windows::Win32::Foundation::HWND;
use windows::Win32::UI::WindowsAndMessaging::{
    GetCursorPos, GetForegroundWindow, GetWindowLongW, IsIconic, IsWindowVisible, IsZoomed, KillTimer, SetTimer, ShowWindowAsync,
    GWL_STYLE, SW_MAXIMIZE, WINDOW_STYLE, WS_MAXIMIZEBOX, WS_THICKFRAME,
};

use wex_core::config::Edge;
use wex_core::settings::{self as model, Value};
use wex_core::{Color, Rect};
use wex_win::gfx::{Align, Weight};

use super::log;
use super::mat;
use super::shell::{self, Shell};

/// The collapsed taskbar's height, in DIPs (before the zoom).
pub const COLLAPSED_H: f32 = 22.0;
/// The taskbar's timer: go back down once the pointer has left it.
pub const TIMER_COLLAPSE: usize = 40;
const COLLAPSE_AFTER_MS: u32 = 4000;

impl Shell {
    /// Whether the main taskbar collapses (surface mode, and the setting on).
    pub fn taskbar_collapsible(&self) -> bool {
        self.cfg.surface.collapsible()
    }

    /// The quick settings tile: surface mode on or off. Writes "auto" when
    /// that gives what was asked (so the posture keeps deciding), else on/off.
    pub fn toggle_surface_mode(&mut self) {
        let want = !self.cfg.surface.active;
        let value = if want == self.access.tablet {
            "auto"
        } else if want {
            "on"
        } else {
            "off"
        };
        let Some(s) = model::find("surface.mode") else { return };
        log::info(&format!("surface mode {} from quick settings (mode = {value})", if want { "on" } else { "off" }));
        self.set_setting(s, Value::Str(value.into()));
    }

    /// A window got its taskbar button: in surface mode it opens maximized,
    /// if it can be (it has a maximize button and a sizing border) and is
    /// not minimized or already maximized.
    pub fn surface_window_opened(&mut self, hwnd: HWND) {
        if !self.cfg.surface.active || !self.cfg.surface.maximize_apps {
            return;
        }
        let style = WINDOW_STYLE(unsafe { GetWindowLongW(hwnd, GWL_STYLE) } as u32);
        let sizable = style.contains(WS_MAXIMIZEBOX) && style.contains(WS_THICKFRAME);
        let shown = unsafe { IsWindowVisible(hwnd).as_bool() && !IsIconic(hwnd).as_bool() && !IsZoomed(hwnd).as_bool() };
        if sizable && shown {
            log::info(&format!("surface mode: opening {hwnd:?} maximized"));
            unsafe {
                let _ = ShowWindowAsync(hwnd, SW_MAXIMIZE);
            }
        }
    }

    /// Surface mode came or went: the taskbar starts collapsed when an app
    /// is in front.
    pub fn surface_mode_changed(&mut self) {
        let collapse = self.taskbar_collapsible() && self.app_in_front();
        self.taskbar.collapsed = collapse;
        self.position_taskbar();
        self.taskbar.invalidate();
        self.sync_edges();
    }

    /// An app window (one with a taskbar button) is in front.
    fn app_in_front(&self) -> bool {
        let fg = unsafe { GetForegroundWindow() };
        !fg.is_invalid() && self.model.get(super::tracker::id_of(fg)).is_some()
    }

    /// Collapse (true) or expand the main taskbar.
    pub fn set_taskbar_collapsed(&mut self, collapsed: bool) {
        let collapsed = collapsed && self.taskbar_collapsible();
        if self.taskbar.collapsed == collapsed {
            return;
        }
        log::info(&format!("taskbar {}", if collapsed { "collapsed" } else { "expanded" }));
        self.taskbar.collapsed = collapsed;
        let hwnd = self.taskbar.hwnd;
        unsafe {
            if collapsed {
                let _ = KillTimer(Some(hwnd), TIMER_COLLAPSE);
            } else if self.app_in_front() {
                // Up over an app: down again once left alone.
                SetTimer(Some(hwnd), TIMER_COLLAPSE, COLLAPSE_AFTER_MS, None);
            }
        }
        // Its strip of the screen stays the same: only the window changes.
        self.place_taskbar(false);
        self.taskbar.invalidate();
        wex_win::uia::invalidate(hwnd);
    }

    /// Something came to the front: an app collapses the taskbar, the
    /// desktop (nothing open) brings it up.
    pub fn surface_foreground(&mut self, hwnd: HWND) {
        if !self.taskbar_collapsible() {
            return;
        }
        let desktop = self.desktop.as_ref().is_some_and(|d| d.hwnd == hwnd);
        if hwnd.is_invalid() || desktop {
            self.set_taskbar_collapsed(false);
        } else if self.model.get(super::tracker::id_of(hwnd)).is_some() {
            self.set_taskbar_collapsed(true);
        }
    }

    /// The collapse timer: down, unless the pointer is on the taskbar or
    /// something it opened is up.
    pub fn taskbar_collapse_timer(&mut self) {
        if !self.taskbar_collapsible() || self.taskbar.collapsed || !self.app_in_front() {
            // Nothing to send down (or the desktop is in front): stop asking.
            unsafe {
                let _ = KillTimer(Some(self.taskbar.hwnd), TIMER_COLLAPSE);
            }
            return;
        }
        let mut pt = Default::default();
        let _ = unsafe { GetCursorPos(&mut pt) };
        let r = self.taskbar.rect;
        let over = pt.x >= r.left && pt.x < r.right && pt.y >= r.top && pt.y < r.bottom;
        let busy = self.start_visible() || self.menu.is_some() || self.flyout.is_some() || self.quick.center.is_some();
        if over || busy {
            return;
        }
        self.set_taskbar_collapsed(true);
    }

    /// The collapsed taskbar: a handle in the middle and the time.
    pub fn paint_collapsed_taskbar(&mut self) {
        shell::validate_paint(self.taskbar.hwnd);
        let m = self.cfg.theme.tokens.m;
        let family = self.cfg.theme.font_family.clone();
        let dark = self.cfg.theme.tokens.dark;
        let time = self.taskbar.clock.0.clone();
        let top = self.taskbar.edge == Edge::Top;
        let mut surface = self.taskbar.surface.clone();
        let (w, h) = surface.size_dip();
        let result = surface.draw(|p| {
            let full = Rect::new(0.0, 0.0, w, h);
            p.clear(Color::TRANSPARENT);
            let bg = if dark { m.surface_container_low } else { m.surface_container };
            if p.backdrop(full, 0.0) {
                p.fill_rect(full, bg.with_alpha(0.82));
            } else {
                p.fill_rect(full, bg);
            }
            // A hairline towards the apps.
            let y = if top { h - 0.5 } else { 0.5 };
            p.line(0.0, y, w, y, m.outline_variant.with_alpha(0.6), 1.0);
            let hw = 120.0f32.min(w * 0.3);
            p.fill_round(Rect::new((w - hw) / 2.0, (h - 5.0) / 2.0, hw, 5.0), 2.5, m.on_surface_variant.with_alpha(0.7));
            let style = mat::text(&family, wex_core::design::ty::CAPTION, Weight::Medium).align(Align::Trailing);
            p.text(&time, Rect::new(w - 132.0, 0.0, 120.0, h), &style, m.on_surface_variant);
        });
        if let Err(e) = result {
            self.render_failed("collapsed taskbar", &e);
        }
    }

    /// The collapsed taskbar's accessibility tree: one button that expands it.
    pub fn collapsed_taskbar_a11y(&self) -> wex_core::a11y::Tree {
        use wex_core::a11y::{id, Node, Role, Tree};
        let r = self.taskbar.rect;
        let mut t = Tree::new(Role::Pane, "Taskbar (collapsed)", r);
        t.add(0, Node::button(id(1, 0), "Show the taskbar", r).with_expanded(false));
        t
    }
}
