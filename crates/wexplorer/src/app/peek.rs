//! Hover previews (M24): resting the pointer on a taskbar button shows its
//! windows as live thumbnails rising from it, each with its title, a close
//! button and the app's own thumbnail toolbar buttons (a player's previous,
//! play and next). A click brings a window forward; too many windows become
//! a list of titles. It never takes the focus, and goes once the pointer
//! has left both it and the button.

use std::time::Instant;
use wex_core::i18n::tr;

use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::Graphics::Direct2D::ID2D1Bitmap1;
use windows::Win32::UI::Input::KeyboardAndMouse::{TrackMouseEvent, TME_LEAVE, TRACKMOUSEEVENT};
use windows::Win32::UI::WindowsAndMessaging::*;

use wex_core::geom::PxRect;
use wex_core::peek::{self, Card, Layout, Part};
use wex_core::taskbar::WindowId;
use wex_core::tasklist::ThumbButton;
use wex_core::{symbols, Point, Rect};
use wex_win::calm::{self, State};
use wex_win::gfx::{Align, Surface, Weight};
use wex_win::thumb::Thumb;
use wex_win::util::{x_of, y_of};
use wex_win::window::{self, CreateSpec};

use super::shell::{self, Shell, CLASS_PEEK};
use super::{log, mat, sysactions, tracker};

/// Checks whether the pointer is still on the button or the preview.
const TIMER_PEEK: usize = 1;
/// How long the pointer may be off both before it goes.
const LINGER_MS: u128 = 350;

pub struct Peek {
    pub hwnd: HWND,
    surface: Surface,
    /// The taskbar button it rises from (its index then) and where that is.
    pub button: usize,
    anchor: PxRect,
    pub windows: Vec<WindowId>,
    titles: Vec<String>,
    icons: Vec<Option<ID2D1Bitmap1>>,
    thumbs: Vec<Option<Thumb>>,
    /// Each window's shown thumbnail toolbar buttons and their pictures.
    buttons: Vec<Vec<(ThumbButton, Option<ID2D1Bitmap1>)>>,
    pub layout: Layout,
    hover: Option<Part>,
    press: Option<Part>,
    /// When the pointer was last on the button or the preview.
    seen: Instant,
    /// The self-test keeps it open without the pointer.
    pub held: bool,
}

impl Shell {
    /// Show the windows of taskbar button `i`; false when it has none.
    pub fn open_peek(&mut self, i: usize) -> bool {
        if self.peek.as_ref().is_some_and(|p| p.button == i) {
            return true;
        }
        self.close_peek();
        let Some(g) = self.taskbar.last_groups.get(i).cloned() else { return false };
        if g.windows.is_empty() {
            return false;
        }
        let Some(anchor) = self.button_rect(i) else { return false };
        let Some(mon) = window::monitor_of_window(self.taskbar.hwnd) else { return false };
        let scale = wex_win::gfx::ui_scale(mon.dpi);
        let vertical = self.taskbar.edge.vertical();
        let room = if vertical { mon.work.height() } else { mon.work.width() } as f32 / scale;
        let shown: Vec<Vec<ThumbButton>> = g
            .windows
            .iter()
            .map(|id| self.taskband.list.buttons.get(id).map(|l| l.iter().filter(|b| b.shown()).cloned().collect()).unwrap_or_default())
            .collect();
        let cards: Vec<Card> = g
            .windows
            .iter()
            .zip(&shown)
            .map(|(&w, b)| {
                let r = window::window_rect(tracker::hwnd_of(w));
                let aspect = (r.height() > 0).then(|| r.width() as f32 / r.height() as f32);
                Card { aspect, buttons: b.len() }
            })
            .collect();
        let layout = peek::layout(&cards, vertical, room);
        let rect = self.tbpop_rect(anchor, layout.w, layout.h, scale);
        let hwnd = match window::create_window(&CreateSpec {
            class: CLASS_PEEK,
            title: tr("Window previews"),
            style: WS_POPUP,
            ex_style: WS_EX_TOOLWINDOW | WS_EX_TOPMOST | WS_EX_NOACTIVATE | WS_EX_NOREDIRECTIONBITMAP,
            rect,
            owner: None,
        }) {
            Ok(h) => h,
            Err(e) => {
                log::error(&format!("preview window: {e}"));
                return false;
            }
        };
        let surface = match Surface::new(&self.gfx, hwnd, rect.width() as u32, rect.height() as u32, mon.dpi) {
            Ok(mut s) => {
                s.set_label("peek");
                s
            }
            Err(e) => {
                log::error(&format!("preview surface: {e}"));
                unsafe {
                    let _ = DestroyWindow(hwnd);
                }
                return false;
            }
        };
        wex_win::backdrop::round_corners(hwnd, false);
        wex_win::backdrop::apply(hwnd, self.cfg.taskbar.backdrop, self.cfg.theme.menu_background, self.cfg.theme.tokens.dark);
        let icon_px = (20.0 * scale).round() as u32;
        let icons = g.windows.iter().map(|&w| self.window_icon(w, icon_px)).collect();
        let titles = g
            .windows
            .iter()
            .map(|&w| {
                // An app's own thumbnail tooltip, else the window's title.
                self.taskband
                    .list
                    .tooltip
                    .get(&w)
                    .filter(|t| !t.is_empty())
                    .cloned()
                    .unwrap_or_else(|| self.model.get(w).map(|i| i.title.clone()).unwrap_or_default())
            })
            .collect();
        let thumbs = if layout.list { Vec::new() } else { g.windows.iter().map(|&w| Thumb::register(hwnd, tracker::hwnd_of(w))).collect() };
        let buttons = shown
            .into_iter()
            .map(|l| {
                l.into_iter()
                    .map(|b| {
                        let bmp = (b.icon != 0).then(|| wex_win::icons::bitmap_from_hicon(&self.gfx, HICON(b.icon as *mut _))).flatten();
                        (b, bmp)
                    })
                    .collect()
            })
            .collect();
        self.peek = Some(Peek {
            hwnd,
            surface,
            button: i,
            anchor,
            windows: g.windows.clone(),
            titles,
            icons,
            thumbs,
            buttons,
            layout,
            hover: None,
            press: None,
            seen: Instant::now(),
            held: false,
        });
        self.place_peek_thumbs();
        self.hide_tip();
        self.paint_peek();
        unsafe {
            let _ = ShowWindow(hwnd, SW_SHOWNOACTIVATE);
            SetTimer(Some(hwnd), TIMER_PEEK, 100, None);
        }
        true
    }

    pub fn close_peek(&mut self) -> bool {
        let Some(p) = self.peek.take() else { return false };
        unsafe {
            let _ = KillTimer(Some(p.hwnd), TIMER_PEEK);
            let _ = DestroyWindow(p.hwnd);
        }
        true
    }

    fn place_peek_thumbs(&self) {
        let Some(p) = &self.peek else { return };
        let s = p.surface.scale();
        for (t, c) in p.thumbs.iter().zip(&p.layout.cards) {
            if let Some(t) = t {
                let r = c.thumb;
                t.place(
                    PxRect::new(
                        (r.x * s).round() as i32,
                        (r.y * s).round() as i32,
                        (r.right() * s).round() as i32,
                        (r.bottom() * s).round() as i32,
                    ),
                    255,
                );
            }
        }
    }

    pub fn paint_peek(&mut self) {
        let theme = &self.cfg.theme;
        let t = &theme.tokens;
        let family = theme.font_family.clone();
        let active = self.model.active();
        let Some(p) = &mut self.peek else { return };
        let (w, h) = p.surface.size_dip();
        let (hover, press) = (p.hover, p.press);
        let st = |part: Part| State::new(hover == Some(part), press == Some(part));
        let ink = t.m.on_surface;
        let ink2 = t.m.on_surface_variant;
        let (layout, titles, icons, buttons, windows) = (&p.layout, &p.titles, &p.icons, &p.buttons, &p.windows);
        let result = p.surface.draw(|g| {
            g.clear(wex_core::Color::TRANSPARENT);
            g.glass(Rect::new(0.0, 0.0, w, h), wex_core::design::shape::SURFACE, theme.menu_background, t.rim, theme.menu_border, t.sheen);
            for (i, c) in layout.cards.iter().enumerate() {
                let card_hot = matches!(hover, Some(Part::Card(k) | Part::Close(k) | Part::Button(k, _)) if k == i);
                calm::option_back(g, c.frame, windows.get(i).copied() == active && layout.list, st(Part::Card(i)), t);
                if card_hot && !layout.list {
                    g.fill_round(c.frame, wex_core::design::shape::SMALL, t.subtle_hover);
                }
                let ir = Rect::new(c.frame.x + if layout.list { 10.0 } else { 8.0 }, c.title.y + (c.title.h - 18.0) / 2.0, 18.0, 18.0);
                if let Some(Some(b)) = icons.get(i) {
                    g.icon(b, ir, 1.0);
                }
                let tr = Rect::new(ir.right() + 8.0, c.title.y, (c.close.x - ir.right() - 12.0).max(0.0), c.title.h);
                let title = titles.get(i).map(String::as_str).filter(|s| !s.is_empty()).unwrap_or("(untitled)");
                g.text(title, tr, &mat::text(&family, wex_core::design::ty::CAPTION, Weight::Normal), ink);
                if card_hot || layout.list {
                    calm::icon_button(g, c.close, symbols::CLOSE, 14.0, st(Part::Close(i)), t, None);
                }
                if !layout.list {
                    // DWM draws the window here; a quiet frame shows while it comes.
                    g.fill_round(c.thumb, 6.0, ink2.with_alpha(0.08));
                }
                for (j, (r, (b, bmp))) in c.buttons.iter().zip(buttons.get(i).into_iter().flatten()).enumerate() {
                    let part = Part::Button(i, j);
                    if b.clickable() {
                        calm::option_back(g, *r, false, st(part), t);
                    }
                    let s = 16.0;
                    let ir = Rect::new((r.x + (r.w - s) / 2.0).round(), (r.y + (r.h - s) / 2.0).round(), s, s);
                    match bmp {
                        Some(bmp) => g.icon(bmp, ir, if b.clickable() { 1.0 } else { 0.4 }),
                        None => g.text("\u{2022}", *r, &calm::sym(14.0).align(Align::Center), ink2),
                    }
                }
            }
        });
        if let Err(e) = result {
            self.render_failed("preview", &e);
        }
    }

    /// A part of the preview was clicked.
    pub fn peek_click(&mut self, part: Part) {
        let Some(p) = &self.peek else { return };
        match part {
            Part::Card(i) => {
                if let Some(&w) = p.windows.get(i) {
                    self.close_peek();
                    self.activate_window(w);
                }
            }
            Part::Close(i) => {
                if let Some(&w) = p.windows.get(i) {
                    sysactions::close(tracker::hwnd_of(w));
                    self.close_peek();
                }
            }
            Part::Button(i, j) => {
                let Some(&w) = p.windows.get(i) else { return };
                let Some((b, _)) = p.buttons.get(i).and_then(|l| l.get(j)) else { return };
                let (id, dismiss) = (b.id, b.flags & wex_core::tasklist::thumb::DISMISSONCLICK != 0);
                self.taskband_click(w, id);
                if dismiss {
                    self.close_peek();
                }
            }
        }
    }

    /// Whether the pointer is on the preview or on the button it rose from.
    fn pointer_on_peek(&self) -> bool {
        let Some(p) = &self.peek else { return false };
        let (x, y) = super::taskbar::cursor_pos();
        let on = |r: PxRect| x >= r.left && x < r.right && y >= r.top && y < r.bottom;
        on(window::window_rect(p.hwnd)) || on(p.anchor)
    }

    pub fn peek_message(&mut self, hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> Option<LRESULT> {
        if self.peek.as_ref().map(|p| p.hwnd) != Some(hwnd) {
            return None;
        }
        let scale = self.peek.as_ref().map(|p| p.surface.scale()).unwrap_or(1.0);
        let pt = Point::new(x_of(lp) as f32 / scale, y_of(lp) as f32 / scale);
        match msg {
            WM_PAINT => {
                self.paint_peek();
                shell::validate_paint(hwnd);
                Some(LRESULT(0))
            }
            WM_ERASEBKGND => Some(LRESULT(1)),
            // Never take the focus from the window in front.
            WM_MOUSEACTIVATE => Some(LRESULT(MA_NOACTIVATE as isize)),
            WM_TIMER if wp.0 == TIMER_PEEK => {
                let busy = self.menu_is_open() || self.start_visible() || self.flyout_is_open();
                if (self.pointer_on_peek() || self.peek.as_ref().is_some_and(|p| p.held)) && !busy {
                    if let Some(p) = &mut self.peek {
                        p.seen = Instant::now();
                    }
                } else if busy || self.peek.as_ref().is_some_and(|p| p.seen.elapsed().as_millis() > LINGER_MS) {
                    self.close_peek();
                }
                Some(LRESULT(0))
            }
            WM_MOUSEMOVE => {
                if let Some(p) = &mut self.peek {
                    let hover = p.layout.hit(pt);
                    if p.hover != hover {
                        p.hover = hover;
                        shell::invalidate(hwnd);
                    }
                    let mut tme = TRACKMOUSEEVENT {
                        cbSize: std::mem::size_of::<TRACKMOUSEEVENT>() as u32,
                        dwFlags: TME_LEAVE,
                        hwndTrack: hwnd,
                        dwHoverTime: 0,
                    };
                    unsafe {
                        let _ = TrackMouseEvent(&mut tme);
                    }
                }
                Some(LRESULT(0))
            }
            wex_win::util::WM_MOUSELEAVE => {
                if let Some(p) = &mut self.peek {
                    if p.hover.take().is_some() {
                        shell::invalidate(hwnd);
                    }
                }
                Some(LRESULT(0))
            }
            WM_LBUTTONDOWN => {
                if let Some(p) = &mut self.peek {
                    p.press = p.layout.hit(pt);
                    shell::invalidate(hwnd);
                }
                Some(LRESULT(0))
            }
            WM_LBUTTONUP => {
                let part = self.peek.as_mut().and_then(|p| {
                    let pressed = p.press.take();
                    let here = p.layout.hit(pt);
                    (pressed == here).then_some(here).flatten()
                });
                if let Some(part) = part {
                    self.peek_click(part);
                } else {
                    shell::invalidate(hwnd);
                }
                Some(LRESULT(0))
            }
            WM_MBUTTONUP => {
                // Middle click closes a window, as on the taskbar.
                if let Some(Part::Card(i)) = self.peek.as_ref().and_then(|p| p.layout.hit(pt)) {
                    self.peek_click(Part::Close(i));
                }
                Some(LRESULT(0))
            }
            _ => None,
        }
    }

    /// The previews for screen readers: each window, its close button and
    /// the app's buttons.
    pub fn peek_a11y(&mut self) -> Option<wex_core::a11y::Tree> {
        use wex_core::a11y::{id, Node, Role, Tree};
        let p = self.peek.as_ref()?;
        let origin = window::window_rect(p.hwnd);
        let scale = p.surface.scale();
        let px = |r: Rect| super::a11y::to_px(origin, scale, r);
        let mut t = Tree::new(Role::Pane, tr("Window previews"), origin);
        for (i, c) in p.layout.cards.iter().enumerate() {
            let title = p.titles.get(i).cloned().unwrap_or_default();
            let card = t.add(0, Node::button(id(1, i), title.clone(), px(c.frame)).with_help("bring this window forward"));
            t.add(card, Node::button(id(2, i), format!("Close {title}"), px(c.close)));
            for (j, (r, (b, _))) in c.buttons.iter().zip(p.buttons.get(i).into_iter().flatten()).enumerate() {
                let name = if b.tip.is_empty() { format!("Button {}", j + 1) } else { b.tip.clone() };
                t.add(card, Node::button(id(3, i * 8 + j), name, px(*r)).disabled(!b.clickable()));
            }
        }
        Some(t)
    }

    pub fn peek_a11y_act(&mut self, node: u32, action: wex_core::a11y::Action) {
        use wex_core::a11y::Action;
        if !matches!(action, Action::Invoke | Action::Select) {
            return;
        }
        let (cat, i) = wex_core::a11y::split_id(node);
        let part = match cat {
            1 => Part::Card(i),
            2 => Part::Close(i),
            3 => Part::Button(i / 8, i % 8),
            _ => return,
        };
        self.peek_click(part);
    }
}
