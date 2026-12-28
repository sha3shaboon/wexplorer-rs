//! Small non-activating pop-ups: the hover tooltip, and balloon
//! notifications that tray apps raise with `NIF_INFO`.

use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, WPARAM};
use windows::Win32::Graphics::Direct2D::ID2D1Bitmap1;
use windows::Win32::Graphics::Gdi::{MonitorFromPoint, MONITOR_DEFAULTTONEAREST};
use windows::Win32::UI::WindowsAndMessaging::*;

use wex_core::geom::PxRect;
use wex_core::taskbar::Along;
use wex_core::tray::{Balloon, NIIF_ERROR, NIIF_ICON_MASK, NIIF_INFO, NIIF_USER, NIIF_WARNING};
use wex_core::Rect;
use wex_win::backdrop;
use wex_win::gfx::{Align, Surface, TextStyle, Weight};
use wex_win::window::{self, CreateSpec};

use super::log;
use super::shell::{self, Shell, CLASS_BUBBLE, TIMER_BALLOON};

/// How long a balloon stays up.
pub const BALLOON_MS: u32 = 7000;
const TIP_MAX_W: f32 = 420.0;
const BALLOON_W: f32 = 340.0;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BubbleKind {
    Tip,
    /// Owned by the tray icon (window, id) that raised it.
    Balloon {
        hwnd: u32,
        uid: u32,
    },
}

pub struct Bubble {
    pub hwnd: HWND,
    surface: Surface,
    pub kind: BubbleKind,
    title: String,
    text: String,
    flags: u32,
    icon: Option<ID2D1Bitmap1>,
}

impl Shell {
    fn bubble_styles(&self) -> (TextStyle, TextStyle) {
        let t = &self.cfg.theme;
        (
            TextStyle::new(&t.font_family, wex_core::design::ty::snap(t.font_size + 1.0)).weight(Weight::SemiBold),
            TextStyle::new(&t.font_family, t.font_size).wrapped(),
        )
    }

    /// Show a tooltip just outside the taskbar, centered over `anchor` (screen pixels).
    pub fn show_tip(&mut self, text: &str, anchor: PxRect) {
        if text.is_empty() {
            self.hide_tip();
            return;
        }
        if let Some(t) = &self.tip {
            if t.text == text {
                return;
            }
        }
        self.hide_tip();
        let (_, body) = self.bubble_styles();
        let (tw, th) = self.gfx.measure_wrapped(text, &body, TIP_MAX_W);
        let size = (tw.ceil() + 20.0, th.ceil() + 12.0);
        // The last tip's window and surface, moved and resized: a new
        // window and swap chain for each tip made its first frame slow.
        if let Some(mut b) = self.tip_spare.take() {
            b.text = text.to_owned();
            if self.reuse_bubble(&mut b, size, anchor) {
                self.tip = Some(b);
                return;
            }
            unsafe {
                let _ = DestroyWindow(b.hwnd);
            }
        }
        self.tip = self.create_bubble(BubbleKind::Tip, String::new(), text.to_owned(), 0, None, size, anchor);
    }

    /// Hide the tip; its window is kept, hidden, for the next one.
    pub fn hide_tip(&mut self) {
        if let Some(t) = self.tip.take() {
            unsafe {
                let _ = ShowWindow(t.hwnd, SW_HIDE);
            }
            if let Some(old) = self.tip_spare.replace(t) {
                unsafe {
                    let _ = DestroyWindow(old.hwnd);
                }
            }
        }
    }

    /// Show the kept window `b` again with what it now says, at its new place.
    fn reuse_bubble(&mut self, b: &mut Bubble, size: (f32, f32), anchor: PxRect) -> bool {
        let Some((rect, dpi)) = self.place_bubble(b.kind.clone(), size, anchor) else { return false };
        if b.surface.resize(rect.width() as u32, rect.height() as u32, dpi).is_err() {
            return false;
        }
        unsafe {
            let _ =
                SetWindowPos(b.hwnd, Some(HWND_TOPMOST), rect.left, rect.top, rect.width(), rect.height(), SWP_NOACTIVATE | SWP_NOREDRAW);
        }
        backdrop::apply(b.hwnd, self.cfg.taskbar.backdrop, self.cfg.theme.menu_background, self.cfg.theme.tokens.dark);
        self.paint_bubble(b);
        unsafe {
            let _ = SetWindowPos(b.hwnd, Some(HWND_TOPMOST), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_SHOWWINDOW);
        }
        true
    }

    /// Where a bubble of `size` (DIPs) goes for `anchor`, and its monitor's DPI.
    fn place_bubble(&self, kind: BubbleKind, size: (f32, f32), anchor: PxRect) -> Option<(PxRect, u32)> {
        let center = ((anchor.left + anchor.right) / 2, (anchor.top + anchor.bottom) / 2);
        let mon = window::monitor_info(unsafe { MonitorFromPoint(POINT { x: center.0, y: center.1 }, MONITOR_DEFAULTTONEAREST) })?;
        let scale = wex_win::gfx::ui_scale(mon.dpi);
        let (w, h) = ((size.0 * scale).ceil() as i32, (size.1 * scale).ceil() as i32);
        let gap = (8.0 * scale) as i32;
        let b = mon.bounds;
        let tb = self.taskbar.rect;
        let edge = self.taskbar.edge;
        // Tips centre on what they are about; balloons end at their icon.
        let along = match (kind == BubbleKind::Tip, edge.vertical()) {
            (true, false) => Along::Center(center.0),
            (true, true) => Along::Center(center.1),
            (false, false) => Along::End(anchor.right + gap),
            (false, true) => Along::End(anchor.bottom + gap),
        };
        let inner = PxRect::new(b.left + gap, b.top + gap, b.right - gap, b.bottom - gap);
        let (x, y) = wex_core::taskbar::clamp_into(wex_core::taskbar::beside(edge, tb, w, h, gap, along), w, h, inner);
        Some((PxRect::new(x, y, x + w, y + h), mon.dpi))
    }

    /// Show a tray icon's balloon above the tray. Replaces any open balloon.
    pub fn show_balloon(&mut self, hwnd: u32, uid: u32, b: &Balloon, icon: Option<ID2D1Bitmap1>, anchor: PxRect) {
        self.close_balloon(wex_core::tray::NIN_BALLOONHIDE);
        let (title_st, body) = self.bubble_styles();
        let icon_w = if b.flags & NIIF_ICON_MASK != 0 { 28.0 } else { 0.0 };
        let text_w = BALLOON_W - 32.0 - icon_w;
        let th = if b.title.is_empty() { 0.0 } else { self.gfx.measure(&b.title, &title_st).1 + 4.0 };
        let (_, bh) = self.gfx.measure_wrapped(&b.text, &body, text_w);
        let size = (BALLOON_W, (th + bh + 28.0).ceil().max(52.0));
        let icon = if b.flags & NIIF_ICON_MASK == NIIF_USER { icon } else { None };
        let kind = BubbleKind::Balloon { hwnd, uid };
        // The last balloon's window, like the tip's: a new window and swap
        // chain made each balloon's first frame cost 15 to 23 ms on CI.
        if let Some(mut s) = self.balloon_spare.take() {
            (s.kind, s.title, s.text, s.flags, s.icon) = (kind.clone(), b.title.clone(), b.text.clone(), b.flags, icon.clone());
            if self.reuse_bubble(&mut s, size, anchor) {
                self.balloon = Some(s);
            } else {
                unsafe {
                    let _ = DestroyWindow(s.hwnd);
                }
            }
        }
        if self.balloon.is_none() {
            self.balloon = self.create_bubble(kind, b.title.clone(), b.text.clone(), b.flags, icon, size, anchor);
        }
        if let Some(bl) = &self.balloon {
            unsafe { SetTimer(Some(bl.hwnd), TIMER_BALLOON, BALLOON_MS, None) };
            self.tray_notify_owner(hwnd, uid, wex_core::tray::NIN_BALLOONSHOW, None);
        }
    }

    /// Close the balloon, telling its app why (`NIN_BALLOONTIMEOUT`,
    /// `NIN_BALLOONUSERCLICK` or `NIN_BALLOONHIDE`).
    pub fn close_balloon(&mut self, reason: u32) {
        if let Some(b) = self.balloon.take() {
            unsafe {
                let _ = KillTimer(Some(b.hwnd), TIMER_BALLOON);
                let _ = ShowWindow(b.hwnd, SW_HIDE);
            }
            if let BubbleKind::Balloon { hwnd, uid } = b.kind {
                self.tray_notify_owner(hwnd, uid, reason, None);
            }
            // Kept, hidden, for the next one.
            if let Some(old) = self.balloon_spare.replace(b) {
                unsafe {
                    let _ = DestroyWindow(old.hwnd);
                }
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn create_bubble(
        &mut self,
        kind: BubbleKind,
        title: String,
        text: String,
        flags: u32,
        icon: Option<ID2D1Bitmap1>,
        size: (f32, f32),
        anchor: PxRect,
    ) -> Option<Bubble> {
        let (rect, dpi) = self.place_bubble(kind.clone(), size, anchor)?;
        let (w, h) = (rect.width(), rect.height());
        let mut ex = WS_EX_TOOLWINDOW | WS_EX_TOPMOST | WS_EX_NOACTIVATE | WS_EX_NOREDIRECTIONBITMAP;
        if kind == BubbleKind::Tip {
            ex |= WS_EX_TRANSPARENT; // never catches the mouse
        }
        let hwnd =
            match window::create_window(&CreateSpec { class: CLASS_BUBBLE, title: "", style: WS_POPUP, ex_style: ex, rect, owner: None }) {
                Ok(h) => h,
                Err(e) => {
                    log::warn(&format!("bubble window: {e}"));
                    return None;
                }
            };
        let surface = match Surface::new(&self.gfx, hwnd, w as u32, h as u32, dpi) {
            Ok(mut s) => {
                s.set_label("tooltip");
                s
            }
            Err(e) => {
                log::warn(&format!("bubble surface: {e}"));
                unsafe {
                    let _ = DestroyWindow(hwnd);
                }
                return None;
            }
        };
        backdrop::round_corners(hwnd, true);
        backdrop::apply(hwnd, self.cfg.taskbar.backdrop, self.cfg.theme.menu_background, self.cfg.theme.tokens.dark);
        let mut bubble = Bubble { hwnd, surface, kind, title, text, flags, icon };
        self.paint_bubble(&mut bubble);
        unsafe {
            let _ = SetWindowPos(hwnd, Some(HWND_TOPMOST), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_SHOWWINDOW);
        }
        Some(bubble)
    }

    fn paint_bubble(&self, b: &mut Bubble) {
        shell::validate_paint(b.hwnd);
        let theme = &self.cfg.theme;
        let (title_st, body) = self.bubble_styles();
        let (w, h) = b.surface.size_dip();
        let (title, text, flags, icon, is_tip) = (&b.title, &b.text, b.flags, b.icon.clone(), b.kind == BubbleKind::Tip);
        let r = b.surface.draw(|p| {
            p.glass_surface(Rect::new(0.0, 0.0, w, h), theme);
            if is_tip {
                p.text(text, Rect::new(10.0, 6.0, w - 20.0, h - 12.0), &body, theme.foreground);
                return;
            }
            let mut x = 16.0;
            let kind = flags & NIIF_ICON_MASK;
            if kind != 0 {
                let ir = Rect::new(x, 16.0, 20.0, 20.0);
                match (kind, &icon) {
                    (NIIF_USER, Some(bmp)) => p.icon(bmp, ir, 1.0),
                    _ => {
                        let (c, ch) = match kind {
                            NIIF_WARNING => (theme.tokens.caution, "!"),
                            NIIF_ERROR => (theme.tokens.critical, "×"),
                            NIIF_INFO => (theme.accent, "i"),
                            _ => (theme.accent, "•"),
                        };
                        p.fill_circle(ir.x + 10.0, ir.y + 10.0, 10.0, c);
                        let st = TextStyle::new(&theme.font_family, wex_core::design::ty::BODY).weight(Weight::Bold).align(Align::Center);
                        p.text(ch, ir, &st, super::flyout::on_color(c));
                    }
                }
                x += 28.0;
            }
            let tw = w - x - 16.0;
            let mut y = 14.0;
            if !title.is_empty() {
                let th = p.gfx.measure(title, &title_st).1;
                p.text(title, Rect::new(x, y, tw, th), &title_st, theme.foreground);
                y += th + 4.0;
            }
            if let Ok(layout) = p.gfx.layout(text, &body, tw, h - y) {
                p.text_layout(&layout, x, y, theme.foreground.with_alpha(0.85));
            }
        });
        if let Err(e) = r {
            log::warn(&format!("drawing bubble failed: {e}"));
        }
    }

    pub fn bubble_message(&mut self, hwnd: HWND, msg: u32, wp: WPARAM, _lp: LPARAM) -> Option<LRESULT> {
        let is_balloon = self.balloon.as_ref().is_some_and(|b| b.hwnd == hwnd);
        match msg {
            WM_PAINT => {
                if let Some(mut b) = self.tip.take() {
                    if b.hwnd == hwnd {
                        self.paint_bubble(&mut b);
                    }
                    self.tip = Some(b);
                }
                if let Some(mut b) = self.balloon.take() {
                    if b.hwnd == hwnd {
                        self.paint_bubble(&mut b);
                    }
                    self.balloon = Some(b);
                }
                shell::validate_paint(hwnd);
                Some(LRESULT(0))
            }
            WM_MOUSEACTIVATE => Some(LRESULT(MA_NOACTIVATE as isize)),
            WM_LBUTTONUP if is_balloon => {
                self.close_balloon(wex_core::tray::NIN_BALLOONUSERCLICK);
                Some(LRESULT(0))
            }
            WM_RBUTTONUP if is_balloon => {
                self.close_balloon(wex_core::tray::NIN_BALLOONHIDE);
                Some(LRESULT(0))
            }
            WM_TIMER if is_balloon && wp.0 == TIMER_BALLOON => {
                self.close_balloon(wex_core::tray::NIN_BALLOONTIMEOUT);
                Some(LRESULT(0))
            }
            _ => None,
        }
    }
}
