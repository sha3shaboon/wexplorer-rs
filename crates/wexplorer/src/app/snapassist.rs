//! Snap assist and snap groups. After a window is snapped into a zone, the
//! other zones of its layout that nothing fills yet are offered, one at a
//! time: a panel over the empty space shows the other windows (live
//! previews), and the one picked goes there. Windows snapped side by side
//! become a snap group (`wex_core::snap::Snapped`), which Alt-Tab and the
//! taskbar bring back together.

use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    TrackMouseEvent, TME_LEAVE, TRACKMOUSEEVENT, VIRTUAL_KEY, VK_DOWN, VK_ESCAPE, VK_LEFT, VK_RETURN, VK_RIGHT, VK_SHIFT, VK_SPACE, VK_TAB,
    VK_UP,
};
use windows::Win32::UI::WindowsAndMessaging::*;

use wex_core::geom::PxRect;
use wex_core::i18n::{tr, tr_fmt};
use wex_core::keys::Arrow;
use wex_core::snap::{frac_rect, overlaps, Frac, Group, Placed};
use wex_core::switcher::{card_at, grid_layout, navigate, Card};
use wex_core::{Color, Rect};
use wex_win::gfx::{Align, Surface, TextStyle, Weight};
use wex_win::thumb::Thumb;
use wex_win::util::{loword, x_of, y_of, WM_MOUSELEAVE};
use wex_win::window::{self, CreateSpec};
use wex_win::{backdrop, icons};

use super::shell::{self, Shell, CLASS_ASSIST};
use super::startmenu::force_foreground;
use super::switcher::{paint_card, thumb_rect, window_aspect, CardLook, Entry};
use super::{log, mat, sysactions, tracker};

const HEADER_H: f32 = 64.0;
const PAD: f32 = 20.0;
const TITLE_H: f32 = 32.0;
const GAP: f32 = 16.0;

pub struct Assist {
    pub hwnd: HWND,
    surface: Surface,
    /// The window that was snapped first.
    pub target: HWND,
    pub work: PxRect,
    /// The zones still empty; the panel is over the first.
    pub zones: Vec<Frac>,
    pub entries: Vec<Entry>,
    cards: Vec<Card>,
    thumbs: Vec<Option<Thumb>>,
    hover: Option<usize>,
    pub sel: Option<usize>,
    tracking: bool,
    size: (f32, f32),
}

/// Where a window's visible frame is now, in pixels.
fn frame_of(hwnd: HWND) -> Option<PxRect> {
    backdrop::visible_bounds(hwnd)
}

/// Whether a snapped window is still where it was put (minimized counts:
/// restoring it brings it back there).
fn still_placed(p: &Placed) -> bool {
    let h = HWND(p.id as *mut _);
    if unsafe { !IsWindow(Some(h)).as_bool() } {
        return false;
    }
    if unsafe { IsIconic(h).as_bool() } {
        return true;
    }
    let want = frac_rect(p.work, p.frac);
    frame_of(h).is_some_and(|r| {
        (r.left - want.left).abs() <= 12
            && (r.top - want.top).abs() <= 12
            && (r.right - want.right).abs() <= 12
            && (r.bottom - want.bottom).abs() <= 12
    })
}

fn destroy(a: Assist) {
    let hwnd = a.hwnd;
    drop(a);
    unsafe {
        let _ = DestroyWindow(hwnd);
    }
}

impl Shell {
    /// `hwnd` was just snapped to `frac` of `work`: remember it (it may now
    /// be in a group) and, when `offer`, offer windows for the zones left.
    pub fn after_snap(&mut self, hwnd: HWND, work: PxRect, frac: Frac, offer: bool) {
        self.validate_snap_groups();
        self.snap.snapped.snapped(hwnd.0 as isize, work, frac);
        if let Some(g) = self.snap.snapped.group_of(hwnd.0 as isize) {
            log::info(&format!(
                "snap group of {}: {:?}",
                g.members.len(),
                g.members.iter().map(|m| tracker::title(HWND(m.id as *mut _))).collect::<Vec<_>>()
            ));
        }
        if !offer || !self.cfg.switcher.snap_assist {
            return;
        }
        let zones = self.snap.snapped.assist_zones(work, frac);
        if zones.is_empty() {
            return;
        }
        self.open_assist(hwnd, work, zones);
    }

    /// Drop windows that were moved out of their zones or closed.
    pub fn validate_snap_groups(&mut self) {
        self.snap.snapped.validate(still_placed);
    }

    /// The snap group `hwnd` is in, if it is still together.
    pub fn snap_group_of(&mut self, hwnd: HWND) -> Option<Group> {
        self.validate_snap_groups();
        self.snap.snapped.group_of(hwnd.0 as isize).cloned()
    }

    /// Every snap group still together.
    pub fn snap_groups(&mut self) -> Vec<Group> {
        self.validate_snap_groups();
        self.snap.snapped.groups.clone()
    }

    /// Bring a snap group back: each member in its zone, `front` last (on top).
    pub fn restore_snap_group(&mut self, g: &Group, front: Option<HWND>) {
        let hwnds: Vec<HWND> = g.members.iter().map(|m| HWND(m.id as *mut _)).collect();
        for m in &g.members {
            let h = HWND(m.id as *mut _);
            if unsafe { !IsWindow(Some(h)).as_bool() } {
                continue;
            }
            unsafe {
                if IsIconic(h).as_bool() {
                    let _ = ShowWindow(h, SW_RESTORE);
                }
            }
            super::snapping::place_visible(h, frac_rect(m.work, m.frac));
        }
        let front = front.filter(|f| hwnds.contains(f)).or_else(|| hwnds.last().copied());
        for h in hwnds.iter().filter(|h| Some(**h) != front) {
            sysactions::bring_to_front(*h);
        }
        if let Some(f) = front {
            sysactions::bring_to_front(f);
        }
        log::info(&format!("snap group of {} restored", hwnds.len()));
    }

    pub fn assist_open(&self) -> bool {
        self.assist.is_some()
    }

    /// Close snap assist; returns the window that was snapped first.
    pub fn close_assist(&mut self) -> Option<HWND> {
        let a = self.assist.take()?;
        let target = a.target;
        destroy(a);
        Some(target)
    }

    /// The windows snap assist can offer: not `target`, not snapped on
    /// `work` already, most recently used first.
    fn assist_candidates(&mut self, target: HWND, work: PxRect) -> Vec<Entry> {
        let placed: Vec<isize> = self.snap.snapped.placed.iter().filter(|p| p.work == work).map(|p| p.id).collect();
        self.switchable_windows().into_iter().filter(|e| e.hwnd != target && !placed.contains(&(e.hwnd.0 as isize))).collect()
    }

    fn open_assist(&mut self, target: HWND, work: PxRect, zones: Vec<Frac>) {
        self.close_assist();
        let entries = self.assist_candidates(target, work);
        let Some(&zone) = zones.first() else { return };
        if entries.is_empty() {
            return;
        }
        let Some(mon) = window::monitor_info(unsafe {
            windows::Win32::Graphics::Gdi::MonitorFromWindow(target, windows::Win32::Graphics::Gdi::MONITOR_DEFAULTTONEAREST)
        }) else {
            return;
        };
        let scale = wex_win::gfx::ui_scale(mon.dpi);
        let gap = (6.0 * scale) as i32;
        let r = frac_rect(work, zone);
        let rect = PxRect::new(r.left + gap, r.top + gap, r.right - gap, r.bottom - gap);
        let (w, h) = (rect.width() as f32 / scale, rect.height() as f32 / scale);
        let hwnd = match window::create_window(&CreateSpec {
            class: CLASS_ASSIST,
            title: tr("Snap assist"),
            style: WS_POPUP,
            ex_style: WS_EX_TOOLWINDOW | WS_EX_TOPMOST | WS_EX_NOREDIRECTIONBITMAP,
            rect,
            owner: None,
        }) {
            Ok(h) => h,
            Err(e) => {
                log::error(&format!("snap assist window: {e}"));
                return;
            }
        };
        let surface = match Surface::with_layer(&self.gfx, hwnd, rect.width() as u32, rect.height() as u32, mon.dpi, false) {
            Ok(mut s) => {
                s.set_label("snap_assist");
                s
            }
            Err(e) => {
                log::error(&format!("snap assist surface: {e}"));
                unsafe {
                    let _ = DestroyWindow(hwnd);
                }
                return;
            }
        };
        backdrop::round_corners(hwnd, true);
        backdrop::apply(hwnd, self.cfg.taskbar.backdrop, self.cfg.theme.menu_background, self.cfg.theme.tokens.dark);
        let mut entries = entries;
        let big_px = (64.0 * scale).round() as u32;
        let aspects: Vec<f32> = entries
            .iter_mut()
            .map(|e| {
                if e.minimized && e.big_icon.is_none() {
                    e.big_icon = icons::window_icon(&self.gfx, e.hwnd, big_px);
                }
                window_aspect(e.hwnd, e.minimized)
            })
            .collect();
        let area = Rect::new(PAD, HEADER_H, w - 2.0 * PAD, h - HEADER_H - PAD);
        let cards = grid_layout(&aspects, area, TITLE_H, GAP, 260.0);
        let thumbs = entries
            .iter()
            .zip(&cards)
            .map(|(e, c)| {
                if e.minimized {
                    return None;
                }
                let t = Thumb::register(hwnd, e.hwnd)?;
                t.place(thumb_rect(&t, c.thumb, scale), 255);
                Some(t)
            })
            .collect();
        log::info(&format!("snap assist: {} windows for {zone:?}, {} zones left", entries.len(), zones.len()));
        self.assist = Some(Assist {
            hwnd,
            surface,
            target,
            work,
            zones,
            entries,
            cards,
            thumbs,
            hover: None,
            sel: None,
            tracking: false,
            size: (w, h),
        });
        self.paint_assist();
        unsafe {
            let _ = ShowWindow(hwnd, SW_SHOW);
        }
        force_foreground(hwnd);
    }

    /// Put candidate `i` into the zone the panel is over, then offer the
    /// next empty zone (if any).
    pub fn assist_pick(&mut self, i: usize) {
        let Some(a) = self.assist.take() else { return };
        let (target, work) = (a.target, a.work);
        let mut zones = a.zones.clone();
        let chosen = a.entries.get(i).map(|e| e.hwnd);
        destroy(a);
        let Some(chosen) = chosen.filter(|h| unsafe { IsWindow(Some(*h)).as_bool() }) else { return };
        let zone = zones.remove(0);
        unsafe {
            if IsIconic(chosen).as_bool() {
                let _ = ShowWindow(chosen, SW_RESTORE);
            }
        }
        super::snapping::place_visible(chosen, frac_rect(work, zone));
        log::info(&format!("snap assist: {:?} into {zone:?}", tracker::title(chosen)));
        self.after_snap(chosen, work, zone, false);
        zones.retain(|z| !self.snap.snapped.placed.iter().any(|p| p.work == work && overlaps(p.frac, *z)));
        sysactions::bring_to_front(chosen);
        if !zones.is_empty() {
            self.open_assist(target, work, zones);
        }
    }

    fn paint_assist(&mut self) {
        let glyphs = self.glyph_font();
        let theme = self.cfg.theme.clone();
        let Some(a) = &mut self.assist else { return };
        shell::validate_paint(a.hwnd);
        let (w, h) = a.size;
        let (hover, sel) = (a.hover, a.sel);
        let cards = a.cards.clone();
        let has_thumb: Vec<bool> = a.thumbs.iter().map(|t| t.is_some()).collect();
        let entries = &a.entries;
        let m = theme.tokens.m;
        let left = a.zones.len();
        let r = a.surface.draw(|p| {
            p.clear(Color::TRANSPARENT);
            p.glass_surface(Rect::new(0.0, 0.0, w, h), &theme);
            let f = &theme.font_family;
            p.text(
                tr("Snap assist"),
                Rect::new(PAD, 12.0, w - 2.0 * PAD, 26.0),
                &mat::text(f, wex_core::design::ty::BODY_LARGE, Weight::Medium),
                m.on_surface,
            );
            let hint = if left > 1 {
                tr_fmt("Pick a window for this space ({left} left) \u{00B7} Esc to skip", &[("left", &left)])
            } else {
                tr("Pick a window for this space \u{00B7} Esc to skip").to_owned()
            };
            p.text(
                &hint,
                Rect::new(PAD, 38.0, w - 2.0 * PAD, 20.0),
                &mat::text(f, wex_core::design::ty::CAPTION, Weight::Normal),
                m.on_surface_variant,
            );
            for (i, (c, e)) in cards.iter().zip(entries).enumerate() {
                let look = CardLook {
                    title: &e.title,
                    icon: e.icon.as_ref(),
                    big_icon: e.big_icon.as_ref(),
                    selected: sel == Some(i),
                    hovered: hover == Some(i),
                    close_hot: false,
                    no_preview: !has_thumb.get(i).copied().unwrap_or(false),
                };
                paint_card(p, c, &look, TITLE_H, &theme, &glyphs);
            }
            if cards.is_empty() {
                p.text(
                    tr("No other windows"),
                    Rect::new(0.0, 0.0, w, h),
                    &TextStyle::new(f, wex_core::design::ty::BODY).align(Align::Center),
                    m.on_surface_variant,
                );
            }
        });
        if let Err(e) = r {
            self.render_failed("snap assist", &e);
        }
    }

    fn assist_key(&mut self, vk: VIRTUAL_KEY) {
        let Some(a) = &mut self.assist else { return };
        let n = a.cards.len();
        if n == 0 {
            self.close_assist();
            return;
        }
        let cur = a.sel.unwrap_or(0);
        let shift = unsafe { windows::Win32::UI::Input::KeyboardAndMouse::GetKeyState(VK_SHIFT.0 as i32) } < 0;
        match vk {
            VK_ESCAPE => {
                if let Some(t) = self.close_assist() {
                    sysactions::bring_to_front(t);
                }
                return;
            }
            VK_RETURN | VK_SPACE => return self.assist_pick(cur),
            VK_TAB if shift => a.sel = Some((cur + n - 1) % n),
            VK_TAB => a.sel = Some(if a.sel.is_none() { 0 } else { (cur + 1) % n }),
            VK_LEFT | VK_RIGHT | VK_UP | VK_DOWN => {
                let arrow = match vk {
                    VK_LEFT => Arrow::Left,
                    VK_RIGHT => Arrow::Right,
                    VK_UP => Arrow::Up,
                    _ => Arrow::Down,
                };
                a.sel = Some(if a.sel.is_none() { 0 } else { navigate(&a.cards, cur, arrow) });
            }
            _ => return,
        }
        if let Some(a) = &self.assist {
            wex_win::uia::focus_changed(a.hwnd, wex_core::a11y::id(1, a.sel.unwrap_or(0)));
        }
        self.paint_assist();
    }

    pub fn assist_message(&mut self, hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> Option<LRESULT> {
        let mine = self.assist.as_ref().is_some_and(|a| a.hwnd == hwnd);
        match msg {
            WM_PAINT => {
                if mine {
                    self.paint_assist();
                } else {
                    shell::validate_paint(hwnd);
                }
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
                if mine {
                    self.close_assist();
                }
                Some(LRESULT(0))
            }
            WM_KEYDOWN | WM_SYSKEYDOWN => {
                self.assist_key(VIRTUAL_KEY(wp.0 as u16));
                Some(LRESULT(0))
            }
            WM_MOUSEMOVE => {
                let Some(a) = self.assist.as_mut().filter(|a| a.hwnd == hwnd) else { return Some(LRESULT(0)) };
                if !a.tracking {
                    let mut t = TRACKMOUSEEVENT {
                        cbSize: std::mem::size_of::<TRACKMOUSEEVENT>() as u32,
                        dwFlags: TME_LEAVE,
                        hwndTrack: hwnd,
                        dwHoverTime: 0,
                    };
                    unsafe {
                        let _ = TrackMouseEvent(&mut t);
                    }
                    a.tracking = true;
                }
                let s = a.surface.scale();
                let hover = card_at(&a.cards, x_of(lp) as f32 / s, y_of(lp) as f32 / s);
                if hover != a.hover {
                    a.hover = hover;
                    self.paint_assist();
                }
                Some(LRESULT(0))
            }
            WM_MOUSELEAVE => {
                if let Some(a) = self.assist.as_mut() {
                    a.tracking = false;
                    a.hover = None;
                }
                self.paint_assist();
                Some(LRESULT(0))
            }
            WM_LBUTTONUP => {
                let Some(a) = self.assist.as_ref().filter(|a| a.hwnd == hwnd) else { return Some(LRESULT(0)) };
                let s = a.surface.scale();
                if let Some(i) = card_at(&a.cards, x_of(lp) as f32 / s, y_of(lp) as f32 / s) {
                    self.assist_pick(i);
                }
                Some(LRESULT(0))
            }
            _ => None,
        }
    }

    pub fn assist_a11y(&mut self) -> Option<wex_core::a11y::Tree> {
        use wex_core::a11y::{id, Node, Role, Tree};
        let a = self.assist.as_ref()?;
        let origin = window::window_rect(a.hwnd);
        let scale = a.surface.scale();
        let px = |x: Rect| super::a11y::to_px(origin, scale, x);
        let mut t = Tree::new(Role::Window, tr("Snap assist"), origin);
        let list =
            t.add(0, Node::new(id(2, 0), Role::List, tr("Pick a window for this space"), px(Rect::new(0.0, 0.0, a.size.0, a.size.1))));
        for (i, (c, e)) in a.cards.iter().zip(&a.entries).enumerate() {
            t.add(list, Node::item(id(1, i), Role::ListItem, e.title.clone(), px(c.frame)).with_selected(a.sel == Some(i)));
        }
        Some(t)
    }

    pub fn assist_a11y_act(&mut self, node: u32, action: wex_core::a11y::Action) {
        use wex_core::a11y::{split_id, Action};
        if let ((1, i), Action::Invoke | Action::Select) = (split_id(node), action) {
            self.assist_pick(i);
        }
    }
}
