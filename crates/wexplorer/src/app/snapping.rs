//! Snapping the active window: Win+arrows to halves, quarters, maximized
//! and back (rules in `wex_core::snap`), Win+Shift+Left/Right to the next
//! monitor, and Win+Z's snap layouts flyout.
//!
//! Zones are measured on the window's visible frame (without the invisible
//! resize borders), so snapped windows meet edge to edge.

use std::collections::HashMap;

use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows::Win32::Graphics::Gdi::{MonitorFromWindow, MONITOR_DEFAULTTONEAREST};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    TrackMouseEvent, TME_LEAVE, TRACKMOUSEEVENT, VIRTUAL_KEY, VK_DOWN, VK_ESCAPE, VK_LEFT, VK_RETURN, VK_RIGHT, VK_SPACE, VK_UP,
};
use windows::Win32::UI::WindowsAndMessaging::*;

use wex_core::geom::PxRect;
use wex_core::i18n::tr;
use wex_core::keys::Arrow;
use wex_core::snap::{all_zones, detect, frac_rect, next, zone_frac, Frac, Snapped, Zone, LAYOUTS};
use wex_core::{Color, Point, Rect};
use wex_win::backdrop;
use wex_win::gfx::{Align, Surface, TextStyle};
use wex_win::util::{loword, x_of, y_of, WM_MOUSELEAVE};
use wex_win::window::{self, CreateSpec, MonitorInfo};

use super::shell::{self, Shell, CLASS_SNAP};
use super::startmenu::force_foreground;
use super::{log, sysactions, tracker};

const TILE_W: f32 = 96.0;
const TILE_H: f32 = 60.0;
const TILE_GAP: f32 = 8.0;
const PAD: f32 = 12.0;
const HEADER: f32 = 26.0;
const PER_ROW: usize = 3;

#[derive(Default)]
pub struct SnapState {
    /// Window rects from before a window was first snapped, to restore.
    restore: HashMap<isize, PxRect>,
    /// The window Win+Down minimized last, for Win+Up.
    minimized: Option<isize>,
    /// Snapped windows and the snap groups they form.
    pub snapped: Snapped,
}

/// How the layouts flyout came up.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Opened {
    /// Win+Z: under the window's top-right corner, with the keyboard.
    Keys,
    /// The pointer rested on the maximize button at this point: under it,
    /// and the window keeps the keyboard.
    Hover(i32, i32),
    /// A window dragged to the top of this work area: the snap bar.
    Bar(PxRect),
}

pub struct SnapFlyout {
    pub hwnd: HWND,
    surface: Surface,
    pub(super) target: HWND,
    pub(super) hover: Option<(usize, usize)>,
    pub opened: Opened,
    /// Keyboard selection (index into `all_zones()`).
    sel: Option<usize>,
    /// First digit typed (layout), waiting for the zone digit.
    digit: Option<usize>,
    tracking: bool,
    size: (f32, f32),
}

fn tile_rect(layout: usize) -> Rect {
    let (row, col) = (layout / PER_ROW, layout % PER_ROW);
    Rect::new(PAD + col as f32 * (TILE_W + TILE_GAP), PAD + HEADER + row as f32 * (TILE_H + TILE_GAP), TILE_W, TILE_H)
}

fn zone_in_tile(tile: Rect, f: Frac) -> Rect {
    let g = 2.0;
    Rect::new(tile.x + f.0 * tile.w + g, tile.y + f.1 * tile.h + g, (f.2 - f.0) * tile.w - 2.0 * g, (f.3 - f.1) * tile.h - 2.0 * g)
}

pub(super) fn flyout_size() -> (f32, f32) {
    let rows = LAYOUTS.len().div_ceil(PER_ROW);
    (
        2.0 * PAD + PER_ROW as f32 * TILE_W + (PER_ROW - 1) as f32 * TILE_GAP,
        2.0 * PAD + HEADER + rows as f32 * TILE_H + (rows - 1) as f32 * TILE_GAP,
    )
}

pub(super) fn zone_at(p: Point) -> Option<(usize, usize)> {
    for (l, zs) in LAYOUTS.iter().enumerate() {
        let tile = tile_rect(l);
        if tile.contains(p) {
            return zs.iter().position(|&f| zone_in_tile(tile, f).contains(p)).map(|z| (l, z));
        }
    }
    None
}

/// The window snapping acts on: the active app window.
fn target_window(own_pid: u32) -> Option<HWND> {
    let fg = unsafe { GetForegroundWindow() };
    (!fg.is_invalid() && tracker::eligible(fg, own_pid)).then_some(fg)
}

fn window_rect(hwnd: HWND) -> Option<PxRect> {
    let mut r = RECT::default();
    unsafe { GetWindowRect(hwnd, &mut r) }.ok()?;
    Some(window::px_rect(r))
}

/// Move `hwnd` so that its visible frame is `visible`.
pub(super) fn place_visible(hwnd: HWND, visible: PxRect) {
    unsafe {
        if IsZoomed(hwnd).as_bool() || IsIconic(hwnd).as_bool() {
            let _ = ShowWindow(hwnd, SW_RESTORE);
        }
    }
    let (Some(outer), Some(seen)) = (window_rect(hwnd), backdrop::visible_bounds(hwnd)) else { return };
    let (l, t, r, b) = (seen.left - outer.left, seen.top - outer.top, outer.right - seen.right, outer.bottom - seen.bottom);
    unsafe {
        let _ = SetWindowPos(
            hwnd,
            None,
            visible.left - l,
            visible.top - t,
            visible.width() + l + r,
            visible.height() + t + b,
            SWP_NOZORDER | SWP_NOACTIVATE | SWP_FRAMECHANGED,
        );
    }
}

fn monitor_of(hwnd: HWND) -> Option<MonitorInfo> {
    window::monitor_info(unsafe { MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST) })
}

/// The monitor `delta` steps right (negative: left) of `mon`, by position.
fn neighbor_monitor(mon: &MonitorInfo, delta: i32) -> Option<MonitorInfo> {
    let mut all = window::all_monitors();
    all.sort_by_key(|m| (m.bounds.left, m.bounds.top));
    let i = all.iter().position(|m| m.bounds == mon.bounds)? as i32 + delta;
    (i >= 0).then(|| all.get(i as usize).copied()).flatten()
}

impl Shell {
    /// Win+arrow.
    pub fn snap_foreground(&mut self, a: Arrow) {
        if a == Arrow::Up {
            // Win+Down minimized it: Win+Up brings it back.
            if let Some(h) = self.snap.minimized.take().map(|h| HWND(h as *mut _)) {
                if unsafe { IsIconic(h).as_bool() } && unsafe { GetForegroundWindow() } != h && target_window(self.own_pid).is_none() {
                    sysactions::bring_to_front(h);
                    return;
                }
            }
        }
        // Snap assist open: the keys go on with the window just snapped.
        let Some(hwnd) = self.close_assist().filter(|h| unsafe { IsWindow(Some(*h)).as_bool() }).or_else(|| target_window(self.own_pid))
        else {
            return;
        };
        let Some(mon) = monitor_of(hwnd) else { return };
        let (zoomed, iconic) = unsafe { (IsZoomed(hwnd).as_bool(), IsIconic(hwnd).as_bool()) };
        let seen = backdrop::visible_bounds(hwnd).unwrap_or_default();
        let tolerance = (8.0 * mon.dpi as f32 / 96.0) as i32;
        let cur = detect(mon.work, seen, zoomed, iconic, tolerance);
        let step = next(cur, a);
        let work = if step.monitor == 0 {
            mon.work
        } else {
            match neighbor_monitor(&mon, step.monitor) {
                Some(m) => m.work,
                None => return,
            }
        };
        let key = hwnd.0 as isize;
        log::info(&format!(
            "snap {:?}: {cur:?} -> {:?}{}",
            tracker::title(hwnd),
            step.zone,
            if step.monitor != 0 { " (next monitor)" } else { "" }
        ));
        if !matches!(step.zone, Zone::Minimized) {
            self.snap.snapped.forget(key);
        }
        match step.zone {
            Zone::Restored => {
                unsafe {
                    let _ = ShowWindow(hwnd, SW_RESTORE);
                }
                if let Some(r) = self.snap.restore.remove(&key) {
                    unsafe {
                        let _ = SetWindowPos(hwnd, None, r.left, r.top, r.width(), r.height(), SWP_NOZORDER | SWP_NOACTIVATE);
                    }
                }
            }
            Zone::Maximized => unsafe {
                let _ = ShowWindow(hwnd, SW_MAXIMIZE);
            },
            Zone::Minimized => {
                self.snap.minimized = Some(key);
                unsafe {
                    let _ = ShowWindow(hwnd, SW_MINIMIZE);
                }
            }
            z => {
                if let Some(f) = zone_frac(z) {
                    self.remember_restore(hwnd, cur);
                    place_visible(hwnd, frac_rect(work, f));
                    self.after_snap(hwnd, work, f, true);
                }
            }
        }
    }

    /// Keep the rect a window had before it was first snapped.
    fn remember_restore(&mut self, hwnd: HWND, cur: Zone) {
        let key = hwnd.0 as isize;
        if self.snap.restore.contains_key(&key) && cur != Zone::Restored {
            return;
        }
        let r = if cur == Zone::Maximized || cur == Zone::Minimized {
            let mut wp = WINDOWPLACEMENT { length: std::mem::size_of::<WINDOWPLACEMENT>() as u32, ..Default::default() };
            unsafe { GetWindowPlacement(hwnd, &mut wp) }.ok().map(|_| window::px_rect(wp.rcNormalPosition))
        } else {
            window_rect(hwnd)
        };
        if let Some(r) = r {
            self.snap.restore.insert(key, r);
        }
        // Forget windows that are gone.
        self.snap.restore.retain(|h, _| unsafe { IsWindow(Some(HWND(*h as *mut _))).as_bool() });
    }

    /// Win+Shift+Left/Right: the same place on the next monitor.
    pub fn move_foreground_to_monitor(&mut self, a: Arrow) {
        let Some(hwnd) = self.close_assist().filter(|h| unsafe { IsWindow(Some(*h)).as_bool() }).or_else(|| target_window(self.own_pid))
        else {
            return;
        };
        self.snap.snapped.forget(hwnd.0 as isize);
        let Some(mon) = monitor_of(hwnd) else { return };
        let Some(to) = neighbor_monitor(&mon, if a == Arrow::Left { -1 } else { 1 }) else { return };
        let zoomed = unsafe { IsZoomed(hwnd).as_bool() };
        let Some(seen) = backdrop::visible_bounds(hwnd) else { return };
        let (fw, fh) = (mon.work.width().max(1) as f32, mon.work.height().max(1) as f32);
        let (tw, th) = (to.work.width() as f32, to.work.height() as f32);
        let x = to.work.left + ((seen.left - mon.work.left) as f32 / fw * tw) as i32;
        let y = to.work.top + ((seen.top - mon.work.top) as f32 / fh * th) as i32;
        let w = (seen.width() as f32).min(tw) as i32;
        let h = (seen.height() as f32).min(th) as i32;
        place_visible(hwnd, PxRect::new(x, y, x + w, y + h));
        if zoomed {
            unsafe {
                let _ = ShowWindow(hwnd, SW_MAXIMIZE);
            }
        }
        // Its button may move to the other monitor's taskbar.
        self.taskbar.invalidate();
        self.invalidate_bars();
    }

    pub fn snap_flyout_open(&self) -> bool {
        self.snap_flyout.is_some()
    }

    pub fn toggle_snap_layouts(&mut self) {
        if self.snap_flyout.is_some() {
            return self.close_snap_flyout();
        }
        let Some(target) = self.close_assist().filter(|h| unsafe { IsWindow(Some(*h)).as_bool() }).or_else(|| target_window(self.own_pid))
        else {
            return;
        };
        self.open_snap_layouts(target, Opened::Keys);
    }

    /// The layouts flyout for `target`, placed as `opened` says.
    pub fn open_snap_layouts(&mut self, target: HWND, opened: Opened) {
        self.close_snap_flyout();
        let mon = match opened {
            Opened::Bar(work) => window::all_monitors().into_iter().find(|m| m.work == work),
            _ => monitor_of(target),
        };
        let Some(mon) = mon else { return };
        let scale = wex_win::gfx::ui_scale(mon.dpi);
        let (w, h) = flyout_size();
        let (wp, hp) = ((w * scale).ceil() as i32, (h * scale).ceil() as i32);
        let gap = (8.0 * scale) as i32;
        let (x, y) = match opened {
            // Under the window's top-right corner, like Windows' flyout under the maximize button.
            Opened::Keys => {
                let seen = backdrop::visible_bounds(target).unwrap_or(mon.work);
                (seen.right - wp - gap, seen.top + (40.0 * scale) as i32)
            }
            Opened::Hover(px, py) => (px - wp / 2, py + (18.0 * scale) as i32),
            Opened::Bar(work) => ((work.left + work.right - wp) / 2, work.top + gap),
        };
        let x = x.clamp(mon.work.left + gap, (mon.work.right - wp - gap).max(mon.work.left));
        let y = y.clamp(mon.work.top + gap, (mon.work.bottom - hp - gap).max(mon.work.top));
        let hwnd = match window::create_window(&CreateSpec {
            class: CLASS_SNAP,
            title: tr("Snap layouts"),
            style: WS_POPUP,
            ex_style: WS_EX_TOOLWINDOW | WS_EX_TOPMOST | WS_EX_NOREDIRECTIONBITMAP,
            rect: PxRect::new(x, y, x + wp, y + hp),
            owner: None,
        }) {
            Ok(h) => h,
            Err(e) => {
                log::error(&format!("snap layouts window: {e}"));
                return;
            }
        };
        let surface = match Surface::new(&self.gfx, hwnd, wp as u32, hp as u32, mon.dpi) {
            Ok(mut s) => {
                s.set_label("snap_layouts");
                s
            }
            Err(e) => {
                log::error(&format!("snap layouts surface: {e}"));
                unsafe {
                    let _ = DestroyWindow(hwnd);
                }
                return;
            }
        };
        backdrop::round_corners(hwnd, false);
        backdrop::apply(hwnd, self.cfg.taskbar.backdrop, self.cfg.theme.menu_background, self.cfg.theme.tokens.dark);
        self.snap_flyout =
            Some(SnapFlyout { hwnd, surface, target, hover: None, opened, sel: None, digit: None, tracking: false, size: (w, h) });
        self.paint_snap_flyout();
        if opened == Opened::Keys {
            unsafe {
                let _ = ShowWindow(hwnd, SW_SHOW);
            }
            force_foreground(hwnd);
        } else {
            // The window being used keeps the keyboard (and a drag its capture).
            unsafe {
                let _ = ShowWindow(hwnd, SW_SHOWNOACTIVATE);
            }
        }
    }

    pub fn close_snap_flyout(&mut self) {
        if let Some(f) = self.snap_flyout.take() {
            let hwnd = f.hwnd;
            drop(f);
            unsafe {
                let _ = DestroyWindow(hwnd);
            }
        }
    }

    /// Put the flyout's window into zone `z` of layout `l`.
    pub(super) fn snap_to_layout(&mut self, l: usize, z: usize) {
        let Some(f) = self.snap_flyout.as_ref() else { return };
        let target = f.target;
        let Some(&frac) = LAYOUTS.get(l).and_then(|zs| zs.get(z)) else { return };
        self.close_snap_flyout();
        if unsafe { !IsWindow(Some(target)).as_bool() } {
            return;
        }
        let Some(mon) = monitor_of(target) else { return };
        let seen = backdrop::visible_bounds(target).unwrap_or_default();
        let cur = detect(mon.work, seen, unsafe { IsZoomed(target).as_bool() }, false, (8.0 * mon.dpi as f32 / 96.0) as i32);
        self.remember_restore(target, cur);
        place_visible(target, frac_rect(mon.work, frac));
        sysactions::bring_to_front(target);
        self.after_snap(target, mon.work, frac, true);
        log::info(&format!("snapped {:?} to layout {} zone {}", tracker::title(target), l + 1, z + 1));
    }

    pub(super) fn paint_snap_flyout(&mut self) {
        let theme = self.cfg.theme.clone();
        let Some(f) = &mut self.snap_flyout else { return };
        shell::validate_paint(f.hwnd);
        let (w, h) = f.size;
        let hover = f.hover.or_else(|| f.sel.and_then(|i| all_zones().get(i).copied()));
        let digit = f.digit;
        let header = TextStyle::new(&theme.font_family, theme.font_size);
        let small = TextStyle::new(&theme.font_family, wex_core::design::ty::snap(theme.font_size * 0.85)).align(Align::Center);
        let r = f.surface.draw(|p| {
            p.clear(Color::TRANSPARENT);
            p.glass_surface(Rect::new(0.0, 0.0, w, h), &theme);
            p.text(tr("Snap layouts"), Rect::new(PAD, PAD - 4.0, w - 2.0 * PAD, HEADER), &header, theme.foreground_dim);
            for (l, zs) in LAYOUTS.iter().enumerate() {
                let tile = tile_rect(l);
                if digit == Some(l) {
                    p.stroke_round(tile.inset(-2.0, -2.0), 6.0, theme.accent, 1.5);
                }
                for (z, &frac) in zs.iter().enumerate() {
                    let r = zone_in_tile(tile, frac);
                    let hot = hover == Some((l, z));
                    p.fill_round(r, 3.0, if hot { theme.accent } else { theme.input_background });
                    p.stroke_round(r, 3.0, theme.input_border, 1.0);
                    if digit == Some(l) {
                        p.text(&(z + 1).to_string(), r, &small, theme.foreground);
                    }
                }
            }
        });
        if let Err(e) = r {
            self.render_failed("snap layouts", &e);
        }
    }

    fn snap_flyout_key(&mut self, vk: VIRTUAL_KEY) {
        let zones = all_zones();
        let Some(f) = &mut self.snap_flyout else { return };
        let digit = (0x31..=0x39)
            .contains(&vk.0)
            .then(|| (vk.0 - 0x31) as usize)
            .or_else(|| (0x61..=0x69).contains(&vk.0).then(|| (vk.0 - 0x61) as usize));
        if let Some(d) = digit {
            match f.digit {
                None if d < LAYOUTS.len() => f.digit = Some(d),
                Some(l) if d < LAYOUTS[l].len() => return self.snap_to_layout(l, d),
                _ => {}
            }
            return self.paint_snap_flyout();
        }
        let cur = f.sel.unwrap_or(0);
        match vk {
            VK_RIGHT => f.sel = Some(if f.sel.is_none() { 0 } else { (cur + 1) % zones.len() }),
            VK_LEFT => f.sel = Some((cur + zones.len() - 1) % zones.len()),
            VK_DOWN | VK_UP => {
                let (l, _) = zones[cur];
                let rows = LAYOUTS.len();
                let nl = if vk == VK_DOWN { (l + PER_ROW) % rows.max(1) } else { (l + rows - PER_ROW % rows) % rows };
                f.sel = zones.iter().position(|&(ll, _)| ll == nl);
            }
            VK_RETURN | VK_SPACE => {
                if let Some(&(l, z)) = f.sel.and_then(|i| zones.get(i)) {
                    return self.snap_to_layout(l, z);
                }
            }
            VK_ESCAPE => return self.close_snap_flyout(),
            _ => return,
        }
        self.paint_snap_flyout();
    }

    pub fn snap_message(&mut self, hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> Option<LRESULT> {
        let point = |f: &SnapFlyout| {
            let s = f.surface.scale();
            Point::new(x_of(lp) as f32 / s, y_of(lp) as f32 / s)
        };
        match msg {
            WM_PAINT => {
                self.paint_snap_flyout();
                Some(LRESULT(0))
            }
            WM_ACTIVATE => {
                if loword(wp) == WA_INACTIVE {
                    unsafe {
                        let _ = PostMessageW(Some(hwnd), WM_CLOSE, WPARAM(0), LPARAM(0));
                    }
                }
                None
            }
            WM_CLOSE => {
                self.close_snap_flyout();
                Some(LRESULT(0))
            }
            WM_KEYDOWN | WM_SYSKEYDOWN => {
                self.snap_flyout_key(VIRTUAL_KEY(wp.0 as u16));
                Some(LRESULT(0))
            }
            WM_MOUSEMOVE => {
                let Some(f) = &mut self.snap_flyout else { return Some(LRESULT(0)) };
                if !f.tracking {
                    let mut t = TRACKMOUSEEVENT {
                        cbSize: std::mem::size_of::<TRACKMOUSEEVENT>() as u32,
                        dwFlags: TME_LEAVE,
                        hwndTrack: hwnd,
                        dwHoverTime: 0,
                    };
                    unsafe {
                        let _ = TrackMouseEvent(&mut t);
                    }
                    f.tracking = true;
                }
                let hover = zone_at(point(f));
                if hover != f.hover {
                    f.hover = hover;
                    self.paint_snap_flyout();
                }
                Some(LRESULT(0))
            }
            WM_MOUSELEAVE => {
                if let Some(f) = &mut self.snap_flyout {
                    f.tracking = false;
                    f.hover = None;
                }
                self.paint_snap_flyout();
                Some(LRESULT(0))
            }
            WM_LBUTTONUP => {
                let Some(f) = &self.snap_flyout else { return Some(LRESULT(0)) };
                if let Some((l, z)) = zone_at(point(f)) {
                    self.snap_to_layout(l, z);
                }
                Some(LRESULT(0))
            }
            _ => None,
        }
    }
}
