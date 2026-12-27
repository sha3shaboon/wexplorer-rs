//! What tiling shows and how it answers the mouse (M30c): the outline
//! round the focused window, the title bars of tabbed and stacked
//! containers, animated moves, drag to swap, drag a border to resize, and
//! Win+wheel to scroll the column strip.
//!
//! The overlays are tool windows of ours (on every virtual desktop, never
//! in Alt+Tab), placed in the z-order just above the window they belong
//! to, so a window brought up over them covers them as it would any frame.

use std::collections::HashMap;
use std::time::{Duration, Instant};

use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, WPARAM};
use windows::Win32::Graphics::Direct2D::ID2D1Bitmap1;
use windows::Win32::Graphics::Gdi::{MonitorFromPoint, MONITOR_DEFAULTTONEAREST};
use windows::Win32::UI::WindowsAndMessaging::*;

use wex_core::geom::PxRect;
use wex_core::tiling::{Deco, Dir, LayoutKind, Space, WinId};
use wex_core::Rect;
use wex_win::backdrop;
use wex_win::gfx::{Surface, TextStyle, Weight};
use wex_win::window::{self, CreateSpec};

use super::log;
use super::shell::{self, Shell, CLASS_TILE};
use super::tiler::{self, SpaceKey};
use super::{sysactions, tracker};

/// Frames of a tiling move.
pub const TIMER_TILE_ANIM: usize = 46;
/// Looks again once windows have had time to get where they were sent:
/// placement is asynchronous, so the outline drawn right after it would
/// go round where the window was.
pub const TIMER_TILE_SETTLE: usize = 47;
/// How many looks, and how far apart.
const SETTLE_LOOKS: u8 = 3;
const SETTLE_MS: u32 = 120;
/// Win+wheel from the hook: `wParam` low word the delta, bit 16 set for a
/// horizontal wheel; `lParam` the point.
pub const WM_WEX_TILE_WHEEL: u32 = WM_APP + 0x75;

const ANIM: Duration = Duration::from_millis(170);
/// More windows than this move at once: they jump (each frame resizes
/// every one of them, and apps repaint on every size).
const ANIM_MAX: usize = 10;

/// One of our click-through or clickable overlay windows.
pub struct Overlay {
    pub hwnd: HWND,
    surface: Surface,
    rect: PxRect,
    dpi: u32,
}

impl Drop for Overlay {
    fn drop(&mut self) {
        unsafe {
            let _ = DestroyWindow(self.hwnd);
        }
    }
}

/// A tabbed or stacked container's title bar.
pub struct DecoWin {
    pub ov: Overlay,
    pub key: SpaceKey,
    pub deco: Deco,
    /// Titles drawn last, to repaint only on a change.
    titles: Vec<String>,
}

struct Anim {
    h: isize,
    from: PxRect,
    to: PxRect,
}

#[derive(Default)]
pub struct TileView {
    pub border: Option<Overlay>,
    /// The window the outline is round, and the rect it was drawn for.
    border_for: Option<(isize, PxRect, bool)>,
    pub decos: Vec<DecoWin>,
    icons: HashMap<isize, ID2D1Bitmap1>,
    anims: Vec<Anim>,
    anim_start: Option<Instant>,
    /// A window being moved or sized by hand, and where it was.
    pub dragging: Option<(isize, PxRect)>,
    /// Drags that swapped two windows, borders dragged (self-test).
    pub swaps: u32,
    /// Looks left for the settle timer.
    settle: u8,
    pub drag_resizes: u32,
}

impl TileView {
    /// A window went: its icon too.
    pub fn forget(&mut self, k: isize) {
        self.icons.remove(&k);
        self.anims.retain(|a| a.h != k);
    }
}

fn hwnd(k: isize) -> HWND {
    HWND(k as *mut _)
}

fn grow(r: PxRect, by: i32) -> PxRect {
    PxRect::new(r.left - by, r.top - by, r.right + by, r.bottom + by)
}

fn lerp(a: i32, b: i32, t: f32) -> i32 {
    (a as f32 + (b - a) as f32 * t).round() as i32
}

fn ease_out(t: f32) -> f32 {
    1.0 - (1.0 - t).powi(3)
}

fn cursor() -> POINT {
    let mut p = POINT::default();
    unsafe {
        let _ = GetCursorPos(&mut p);
    }
    p
}

fn contains(r: PxRect, p: POINT) -> bool {
    p.x >= r.left && p.x < r.right && p.y >= r.top && p.y < r.bottom
}

/// Put `ov` just above `over` in the z-order (at `rect`), shown.
fn stack_above(ov: HWND, over: HWND, rect: PxRect) {
    unsafe {
        let prev = GetWindow(over, GW_HWNDPREV).unwrap_or_default();
        let topmost = |h: HWND| WINDOW_EX_STYLE(GetWindowLongPtrW(h, GWL_EXSTYLE) as u32).contains(WS_EX_TOPMOST);
        let after = if prev == ov {
            None
        } else if prev.is_invalid() || topmost(prev) {
            Some(HWND_TOP)
        } else {
            Some(prev)
        };
        let z = if after.is_none() { SWP_NOZORDER } else { SET_WINDOW_POS_FLAGS(0) };
        let _ = SetWindowPos(
            ov,
            after,
            rect.left,
            rect.top,
            rect.width(),
            rect.height(),
            SWP_NOACTIVATE | SWP_SHOWWINDOW | SWP_NOOWNERZORDER | z,
        );
    }
}

impl Shell {
    fn tile_overlay(&self, rect: PxRect, clickable: bool, label: &'static str) -> Option<Overlay> {
        let mon = window::monitor_info(unsafe { MonitorFromPoint(POINT { x: rect.left + 1, y: rect.top + 1 }, MONITOR_DEFAULTTONEAREST) })?;
        let mut ex = WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE | WS_EX_NOREDIRECTIONBITMAP;
        if !clickable {
            ex |= WS_EX_TRANSPARENT | WS_EX_LAYERED;
        }
        let hwnd =
            match window::create_window(&CreateSpec { class: CLASS_TILE, title: "", style: WS_POPUP, ex_style: ex, rect, owner: None }) {
                Ok(h) => h,
                Err(e) => {
                    log::warn(&format!("tiling overlay: {e}"));
                    return None;
                }
            };
        if !clickable {
            unsafe {
                let _ = SetLayeredWindowAttributes(hwnd, windows::Win32::Foundation::COLORREF(0), 255, LWA_ALPHA);
            }
        }
        // Square: the outline draws its own rounded corners; a title bar
        // is rounded like the windows under it.
        backdrop::round_corners(hwnd, clickable);
        match Surface::new(&self.gfx, hwnd, rect.width().max(1) as u32, rect.height().max(1) as u32, mon.dpi) {
            Ok(mut s) => {
                s.set_label(label);
                Some(Overlay { hwnd, surface: s, rect, dpi: mon.dpi })
            }
            Err(e) => {
                log::warn(&format!("tiling overlay surface: {e}"));
                unsafe {
                    let _ = DestroyWindow(hwnd);
                }
                None
            }
        }
    }

    /// Move and size an overlay, keeping its surface the right size.
    fn fit_overlay(ov: &mut Overlay, rect: PxRect) -> bool {
        if ov.rect == rect {
            return false;
        }
        let dpi = window::monitor_info(unsafe { MonitorFromPoint(POINT { x: rect.left + 1, y: rect.top + 1 }, MONITOR_DEFAULTTONEAREST) })
            .map(|m| m.dpi)
            .unwrap_or(ov.dpi);
        let resized = ov.rect.width() != rect.width() || ov.rect.height() != rect.height() || dpi != ov.dpi;
        if resized {
            let _ = ov.surface.resize(rect.width().max(1) as u32, rect.height().max(1) as u32, dpi);
        }
        ov.rect = rect;
        ov.dpi = dpi;
        resized
    }

    /// Bring the outline and the title bars up to date.
    pub fn tile_sync_view(&mut self) {
        self.tile_sync_border();
        self.tile_sync_decos();
        if self.tiling_on() {
            if self.tiling.view.settle == 0 {
                unsafe {
                    SetTimer(Some(self.controller), TIMER_TILE_SETTLE, SETTLE_MS, None);
                }
            }
            self.tiling.view.settle = SETTLE_LOOKS;
        }
    }

    /// See [`TIMER_TILE_SETTLE`].
    pub fn tile_settle_timer(&mut self) {
        let v = &mut self.tiling.view;
        v.settle = v.settle.saturating_sub(1);
        if v.settle == 0 || !self.tiling_on() {
            self.tiling.view.settle = 0;
            unsafe {
                let _ = KillTimer(Some(self.controller), TIMER_TILE_SETTLE);
            }
        }
        if self.tiling_on() {
            self.tile_sync_border();
            self.tile_sync_decos();
        }
    }

    fn hide_border(&mut self) {
        if let Some(b) = &self.tiling.view.border {
            unsafe {
                let _ = ShowWindow(b.hwnd, SW_HIDE);
            }
        }
        self.tiling.view.border_for = None;
    }

    /// The outline round the window in front, if tiling manages it.
    pub fn tile_sync_border(&mut self) {
        let fg = unsafe { GetForegroundWindow() };
        let k = fg.0 as isize;
        let target = (|| {
            if !self.tiling_on() || !self.cfg.tiling.outline || self.tiling.view.anim_start.is_some() {
                return None;
            }
            if self.tiling.view.dragging.is_some_and(|d| d.0 == k) {
                return None;
            }
            let key = self.tiling.homes.get(&k)?;
            let sp = self.tiling.spaces.get(key)?;
            if sp.fullscreen == Some(k as WinId) || backdrop::is_cloaked(fg) || unsafe { IsIconic(fg).as_bool() } {
                return None;
            }
            backdrop::visible_bounds(fg)
        })();
        let Some(seen) = target else { return self.hide_border() };
        let resize = self.tiling.resize;
        if self.tiling.view.border_for == Some((k, seen, resize)) {
            // Keep it just above its window, which may have been raised.
            if let Some(b) = &self.tiling.view.border {
                stack_above(b.hwnd, fg, b.rect);
            }
            return;
        }
        let dpi = window::monitor_info(unsafe { MonitorFromPoint(POINT { x: seen.left + 1, y: seen.top + 1 }, MONITOR_DEFAULTTONEAREST) })
            .map(|m| m.dpi)
            .unwrap_or(96);
        let scale = dpi as f32 / 96.0;
        let thick = (2.0 * scale).round().max(2.0);
        let pad = thick as i32 + (scale.round() as i32).max(1);
        let rect = grow(seen, pad);
        if self.tiling.view.border.is_none() {
            self.tiling.view.border = self.tile_overlay(rect, false, "tiling outline");
        }
        let theme = self.cfg.theme.clone();
        let Some(b) = self.tiling.view.border.as_mut() else { return };
        Self::fit_overlay(b, rect);
        let colour = if resize { theme.tokens.caution } else { theme.accent };
        let (w, h) = b.surface.size_dip();
        let r = b.surface.draw(|p| {
            let t = thick / scale;
            // Windows 11 rounds windows by 8 px; the outline follows, wider.
            let radius = 8.0 + pad as f32 / scale;
            p.stroke_round(Rect::new(t / 2.0, t / 2.0, w - t, h - t), radius, colour, t);
        });
        if let Err(e) = r {
            log::warn(&format!("drawing the tiling outline failed: {e}"));
        }
        stack_above(b.hwnd, fg, rect);
        self.tiling.view.border_for = Some((k, seen, resize));
    }

    /// One title bar per tabbed or stacked container on this desktop.
    pub fn tile_sync_decos(&mut self) {
        // Hidden while windows slide; back when they stop.
        if self.tiling.view.anim_start.is_some() {
            return;
        }
        let mut want: Vec<(SpaceKey, Deco)> = Vec::new();
        if self.tiling_on() {
            let desk = self.tile_current_desk();
            for (key, ds) in &self.tiling.decos {
                if key.desk == desk && self.tiling.spaces.get(key).is_some_and(|sp| sp.fullscreen.is_none()) {
                    want.extend(ds.iter().map(|d| (*key, d.clone())));
                }
            }
        }
        // Fewer bars than before: the rest go.
        self.tiling.view.decos.truncate(want.len());
        let theme = self.cfg.theme.clone();
        for (i, (key, deco)) in want.into_iter().enumerate() {
            let rect = PxRect::new(
                deco.rect.x.round() as i32,
                deco.rect.y.round() as i32,
                (deco.rect.x + deco.rect.w).round() as i32,
                (deco.rect.y + deco.rect.h).round() as i32,
            );
            if rect.width() < 4 || rect.height() < 4 {
                continue;
            }
            let titles: Vec<String> = deco.tabs.iter().map(|t| tracker::title(tiler::hwnd_of(t.win))).collect();
            for t in &deco.tabs {
                let k = t.win as isize;
                if !self.tiling.view.icons.contains_key(&k) {
                    if let Some(bmp) = wex_win::icons::window_icon(&self.gfx, tiler::hwnd_of(t.win), 32) {
                        self.tiling.view.icons.insert(k, bmp);
                    }
                }
            }
            if i >= self.tiling.view.decos.len() {
                let Some(ov) = self.tile_overlay(rect, true, "tiling title bar") else { continue };
                self.tiling.view.decos.push(DecoWin { ov, key, deco: deco.clone(), titles: Vec::new() });
            }
            let icons: Vec<Option<ID2D1Bitmap1>> =
                deco.tabs.iter().map(|t| self.tiling.view.icons.get(&(t.win as isize)).cloned()).collect();
            let d = &mut self.tiling.view.decos[i];
            let moved = Self::fit_overlay(&mut d.ov, rect);
            let changed = moved || d.deco != deco || d.titles != titles || d.key != key;
            d.key = key;
            if changed {
                d.deco = deco.clone();
                d.titles = titles;
                paint_deco(d, &icons, &theme);
            }
            // Above the tab in view.
            if let Some(front) = deco.tabs.iter().find(|t| t.focused).or(deco.tabs.first()) {
                stack_above(d.ov.hwnd, tiler::hwnd_of(front.win), rect);
            }
        }
    }

    /// Drop everything shown (tiling stopped).
    pub fn tile_view_clear(&mut self) {
        self.tiling.view = TileView::default();
        unsafe {
            let _ = KillTimer(Some(self.controller), TIMER_TILE_ANIM);
        }
    }

    // ---- moves ----

    /// Whether moves animate now.
    fn tile_animates(&self) -> bool {
        self.cfg.tiling.animate && self.animations && wex_win::access::animations_on()
    }

    /// Move `h`'s visible frame from `from` to `to` over the next frames
    /// (or at once, when moves don't animate). Returns false when it
    /// should be placed at once by the caller.
    pub fn tile_animate(&mut self, h: isize, from: PxRect, to: PxRect) -> bool {
        if !self.tile_animates() || from == to || self.tiling.view.anims.len() >= ANIM_MAX {
            return false;
        }
        let v = &mut self.tiling.view;
        v.anims.retain(|a| a.h != h);
        v.anims.push(Anim { h, from, to });
        if v.anim_start.is_none() {
            v.anim_start = Some(Instant::now());
            unsafe {
                SetTimer(Some(self.controller), TIMER_TILE_ANIM, 8, None);
            }
            // The overlays would trail the windows: they come back after.
            if let Some(b) = &v.border {
                unsafe {
                    let _ = ShowWindow(b.hwnd, SW_HIDE);
                }
            }
            v.border_for = None;
            for d in &v.decos {
                unsafe {
                    let _ = ShowWindow(d.ov.hwnd, SW_HIDE);
                }
            }
        }
        true
    }

    /// Too many windows moving at once: they all jump, and no move plays.
    pub fn tile_anim_cap(&self, moving: usize) -> bool {
        moving <= ANIM_MAX
    }

    pub fn tile_anim_timer(&mut self) {
        let Some(start) = self.tiling.view.anim_start else {
            unsafe {
                let _ = KillTimer(Some(self.controller), TIMER_TILE_ANIM);
            }
            return;
        };
        let t = (start.elapsed().as_secs_f32() / ANIM.as_secs_f32()).min(1.0);
        let e = ease_out(t);
        for a in &self.tiling.view.anims {
            let r = PxRect::new(
                lerp(a.from.left, a.to.left, e),
                lerp(a.from.top, a.to.top, e),
                lerp(a.from.right, a.to.right, e),
                lerp(a.from.bottom, a.to.bottom, e),
            );
            tiler::place(hwnd(a.h), r, true, false);
        }
        if t >= 1.0 {
            self.tiling.view.anims.clear();
            self.tiling.view.anim_start = None;
            unsafe {
                let _ = KillTimer(Some(self.controller), TIMER_TILE_ANIM);
            }
            self.tile_sync_view();
        }
    }

    // ---- the mouse ----

    pub fn tile_drag_start(&mut self, h: HWND) {
        let k = h.0 as isize;
        if self.tiling.homes.contains_key(&k) {
            if let Some(r) = backdrop::visible_bounds(h) {
                self.tiling.view.dragging = Some((k, r));
            }
            if self.tiling.view.border_for.is_some_and(|b| b.0 == k) {
                self.hide_border();
            }
        }
    }

    /// A tiled window was let go after a drag: a move onto another window
    /// swaps the two (or takes it to that space); a border drag resizes.
    /// Returns whether it did either.
    pub fn tile_drag_end(&mut self, h: HWND) -> bool {
        let k = h.0 as isize;
        let Some((dk, before)) = self.tiling.view.dragging.take() else { return false };
        if dk != k {
            return false;
        }
        let Some(key) = self.tiling.homes.get(&k).copied() else { return false };
        if self.tiling.spaces.get(&key).is_none_or(|sp| sp.is_floating(k as WinId)) {
            return false;
        }
        let Some(now) = backdrop::visible_bounds(h) else { return false };
        let (dw, dh) = (now.width() - before.width(), now.height() - before.height());
        let Some(mi) = window::monitor_info(windows::Win32::Graphics::Gdi::HMONITOR(key.mon as *mut _)) else { return false };
        let area = mi.work;
        if dw.abs() > 3 || dh.abs() > 3 {
            let m = self.cfg.tiling.metrics(mi.dpi as f32 / 96.0);
            let ar = Rect::new(area.left as f32, area.top as f32, area.width() as f32, area.height() as f32);
            if let Some(sp) = self.tiling.spaces.get_mut(&key) {
                sp.focus(k as WinId);
                if dw.abs() > 3 {
                    sp.layout.resize(Dir::Right, dw as f32 / ar.w.max(1.0), ar, &m);
                }
                if dh.abs() > 3 {
                    sp.layout.resize(Dir::Down, dh as f32 / ar.h.max(1.0), ar, &m);
                }
            }
            self.tiling.view.drag_resizes += 1;
            log::info(&format!("tiling: border drag {dw:+} x {dh:+}"));
            self.tile_forget_placed();
            self.tile_arrange(key);
            return true;
        }
        let p = cursor();
        let desk = key.desk;
        // The tiled window under the pointer, on any monitor of this desktop.
        let under = self
            .tiling
            .homes
            .iter()
            .filter(|(w, s)| **w != k && s.desk == desk)
            .filter(|(w, s)| self.tiling.spaces.get(s).is_some_and(|sp| !sp.is_floating(**w as WinId)))
            .find(|(w, _)| {
                let wh = hwnd(**w);
                !backdrop::is_cloaked(wh) && backdrop::visible_bounds(wh).is_some_and(|r| contains(r, p))
            })
            .map(|(w, s)| (*w, *s));
        let mon = unsafe { MonitorFromPoint(p, MONITOR_DEFAULTTONEAREST) }.0 as isize;
        match under {
            Some((other, okey)) if okey == key => {
                if let Some(sp) = self.tiling.spaces.get_mut(&key) {
                    sp.layout.swap(k as WinId, other as WinId);
                }
                self.tiling.view.swaps += 1;
                log::info("tiling: drag swapped two windows");
            }
            Some((other, okey)) => {
                // Onto a window on another monitor: in beside it.
                if let Some(sp) = self.tiling.spaces.get_mut(&okey) {
                    sp.focus(other as WinId);
                }
                self.tile_move_tiled(k, key, okey);
                self.tiling.view.swaps += 1;
            }
            None if mon != key.mon => self.tile_move_tiled(k, key, SpaceKey { desk, mon }),
            None => {}
        }
        self.tile_forget_placed();
        self.tile_arrange_all();
        sysactions::bring_to_front(h);
        true
    }

    /// Win+wheel over a space: scroll the column strip, or step the focus
    /// through the windows of other layouts.
    pub fn tile_wheel(&mut self, delta: i16, horizontal: bool, p: POINT) {
        if !self.tiling_on() {
            return;
        }
        let mon = unsafe { MonitorFromPoint(p, MONITOR_DEFAULTTONEAREST) }.0 as isize;
        let key = SpaceKey { desk: self.tile_current_desk(), mon };
        let Some(mi) = window::monitor_info(windows::Win32::Graphics::Gdi::HMONITOR(mon as *mut _)) else { return };
        let m = self.cfg.tiling.metrics(mi.dpi as f32 / 96.0);
        let area = Rect::new(mi.work.left as f32, mi.work.top as f32, mi.work.width() as f32, mi.work.height() as f32);
        let Some(sp) = self.tiling.spaces.get_mut(&key) else { return };
        let notches = delta as f32 / 120.0;
        if sp.kind() == LayoutKind::Columns {
            // Wheel down or a swipe left scrolls on, as a page would.
            let dx = if horizontal { notches } else { -notches } * area.w * 0.25;
            sp.layout.scroll_by(dx, area, &m);
            let focus = sp.focused();
            self.tile_arrange_now(key);
            if let Some(w) = focus {
                sysactions::bring_to_front(tiler::hwnd_of(w));
            }
            return;
        }
        let next = step_focus(sp, if notches < 0.0 { 1 } else { -1 });
        if let Some(w) = next {
            sp.focus(w);
            self.tile_arrange(key);
            sysactions::bring_to_front(tiler::hwnd_of(w));
        }
    }

    /// A click on a title bar: the tab under it to the front (a middle
    /// click closes it).
    pub fn tile_view_message(&mut self, hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> Option<LRESULT> {
        match msg {
            WM_PAINT => {
                shell::validate_paint(hwnd);
                Some(LRESULT(0))
            }
            WM_MOUSEACTIVATE => Some(LRESULT(MA_NOACTIVATE as isize)),
            WM_NCHITTEST if self.tiling.view.border.as_ref().is_some_and(|b| b.hwnd == hwnd) => Some(LRESULT(HTTRANSPARENT as isize)),
            WM_LBUTTONDOWN | WM_MBUTTONUP | WM_MOUSEWHEEL => {
                let d = self.tiling.view.decos.iter().find(|d| d.ov.hwnd == hwnd)?;
                let key = d.key;
                let tabs = d.deco.tabs.clone();
                let win = if msg == WM_MOUSEWHEEL {
                    let up = ((wp.0 >> 16) as u16 as i16) > 0;
                    let at = tabs.iter().position(|t| t.focused).unwrap_or(0);
                    let n = tabs.len();
                    if n == 0 {
                        return Some(LRESULT(0));
                    }
                    tabs[if up { (at + n - 1) % n } else { (at + 1) % n }].win
                } else {
                    let (x, y) = (wex_win::util::x_of(lp) + d.ov.rect.left, wex_win::util::y_of(lp) + d.ov.rect.top);
                    let Some(t) = tabs.iter().find(|t| {
                        x as f32 >= t.rect.x && (x as f32) < t.rect.x + t.rect.w && y as f32 >= t.rect.y && (y as f32) < t.rect.y + t.rect.h
                    }) else {
                        return Some(LRESULT(0));
                    };
                    t.win
                };
                if msg == WM_MBUTTONUP {
                    unsafe {
                        let _ = PostMessageW(Some(tiler::hwnd_of(win)), WM_CLOSE, WPARAM(0), LPARAM(0));
                    }
                    return Some(LRESULT(0));
                }
                self.tile_pick_tab(key, win);
                Some(LRESULT(0))
            }
            _ => None,
        }
    }

    /// A tab chosen: its window to the front of its container.
    fn tile_pick_tab(&mut self, key: SpaceKey, win: WinId) {
        if let Some(sp) = self.tiling.spaces.get_mut(&key) {
            sp.focus(win);
        }
        self.tile_arrange(key);
        sysactions::bring_to_front(tiler::hwnd_of(win));
    }

    /// A title bar to screen readers: a tab list.
    pub fn tile_a11y(&mut self, hwnd: HWND) -> Option<wex_core::a11y::Tree> {
        use wex_core::a11y::{id, Node, Role, Tree};
        let d = self.tiling.view.decos.iter().find(|d| d.ov.hwnd == hwnd)?;
        let mut tree = Tree::new(Role::Tab, wex_core::i18n::tr("Tabbed windows"), d.ov.rect);
        for (i, t) in d.deco.tabs.iter().enumerate() {
            let r = PxRect::new(t.rect.x as i32, t.rect.y as i32, (t.rect.x + t.rect.w) as i32, (t.rect.y + t.rect.h) as i32);
            let name = d.titles.get(i).cloned().unwrap_or_default();
            tree.add(0, Node::new(id(1, i), Role::TabItem, name, r).with_selected(t.focused));
        }
        Some(tree)
    }

    pub fn tile_a11y_act(&mut self, hwnd: HWND, node: u32, action: wex_core::a11y::Action) {
        use wex_core::a11y::{split_id, Action};
        if !matches!(action, Action::Invoke | Action::Select) {
            return;
        }
        let Some(d) = self.tiling.view.decos.iter().find(|d| d.ov.hwnd == hwnd) else { return };
        if let (1, i) = split_id(node) {
            if let Some(t) = d.deco.tabs.get(i) {
                let (key, win) = (d.key, t.win);
                self.tile_pick_tab(key, win);
            }
        }
    }
}

/// The window `by` steps along from the focused one, in layout order.
fn step_focus(sp: &Space, by: i32) -> Option<WinId> {
    let ws = sp.layout.windows();
    if ws.len() < 2 {
        return None;
    }
    let at = sp.layout.focused().and_then(|f| ws.iter().position(|w| *w == f)).unwrap_or(0) as i32;
    let n = ws.len() as i32;
    ws.get(((at + by) % n + n) as usize % n as usize).copied()
}

fn paint_deco(d: &mut DecoWin, icons: &[Option<ID2D1Bitmap1>], theme: &wex_core::config::Theme) {
    let scale = d.ov.dpi as f32 / 96.0;
    let origin = (d.ov.rect.left as f32, d.ov.rect.top as f32);
    let deco = d.deco.clone();
    let titles = d.titles.clone();
    let st = TextStyle::new(&theme.font_family, theme.font_size);
    let st_on = st.clone().weight(Weight::SemiBold);
    let (w, h) = d.ov.surface.size_dip();
    let r = d.ov.surface.draw(|p| {
        p.glass_surface(Rect::new(0.0, 0.0, w, h), theme);
        for (i, t) in deco.tabs.iter().enumerate() {
            let r =
                Rect::new((t.rect.x - origin.0) / scale, (t.rect.y - origin.1) / scale, t.rect.w / scale, t.rect.h / scale).inset(2.0, 2.0);
            if t.focused {
                let fill = if deco.active { theme.accent } else { theme.tokens.subtle_selected };
                p.fill_round(r, 6.0, fill);
            }
            let fg = if t.focused && deco.active { super::flyout::on_color(theme.accent) } else { theme.foreground };
            let mut x = r.x + 8.0;
            if let Some(Some(bmp)) = icons.get(i) {
                let s = 16.0_f32.min(r.h - 4.0);
                p.icon(bmp, Rect::new(x, r.y + (r.h - s) / 2.0, s, s), 1.0);
                x += s + 6.0;
            }
            let title = titles.get(i).map(String::as_str).unwrap_or("");
            p.text(title, Rect::new(x, r.y, (r.x + r.w - x - 6.0).max(0.0), r.h), if t.focused { &st_on } else { &st }, fg);
        }
    });
    if let Err(e) = r {
        log::warn(&format!("drawing a tiling title bar failed: {e}"));
    }
}
