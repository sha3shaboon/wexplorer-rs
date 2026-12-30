//! The Win+W widgets panel: a tall glass panel at the left of the main
//! monitor's work area with its own board of widgets (four columns), a
//! header with the time and date, and buttons to edit the board, add a
//! widget or open the widget settings. It scrolls when the board is taller
//! than the panel, and goes away on Esc, Win+W or a click elsewhere.

use wex_core::i18n::tr;
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::UI::Input::KeyboardAndMouse::{SetFocus, TrackMouseEvent, TME_LEAVE, TRACKMOUSEEVENT, VIRTUAL_KEY, VK_ESCAPE};
use windows::Win32::UI::WindowsAndMessaging::*;

use wex_core::board::{Grid, Where};
use wex_core::geom::PxRect;
use wex_core::{symbols, Point, Rect};
use wex_win::gfx::{Align, Surface, Weight};
use wex_win::util::{loword, x_of, y_of};
use wex_win::window::{self, CreateSpec};

use super::board::BoardHost;
use super::popup::{AnchorKind, Purpose};
use super::shell::{self, Shell, CLASS_WPANEL};
use super::{log, mat};

const PAD: f32 = 20.0;
const HEADER: f32 = 92.0;
/// Checks that the panel still has the foreground (else it closes).
pub const TIMER_WPANEL: usize = 33;

pub fn width() -> f32 {
    Grid::width(4) + 2.0 * PAD
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Button {
    Edit,
    Add,
    Settings,
}

pub struct PanelWin {
    pub hwnd: HWND,
    pub surface: Surface,
    pub scroll: f32,
    hover: Option<Button>,
    buttons: Vec<(Rect, Button)>,
    opened: std::time::Instant,
}

pub struct PanelState {
    pub host: BoardHost,
    pub win: Option<PanelWin>,
}

impl PanelState {
    pub fn new() -> PanelState {
        let mut host = BoardHost::new(Where::Panel, false);
        host.board.set_cols(4);
        PanelState { host, win: None }
    }
}

impl Default for PanelState {
    fn default() -> Self {
        Self::new()
    }
}

impl Shell {
    pub fn toggle_widget_panel(&mut self) {
        if self.wpanel.win.is_some() {
            self.close_widget_panel();
        } else if self.cfg.widgets.panel {
            self.open_widget_panel();
        }
    }

    pub fn open_widget_panel(&mut self) {
        if self.wpanel.win.is_some() {
            return;
        }
        let t0 = std::time::Instant::now();
        self.close_menu();
        self.close_flyout();
        let Some(mon) = window::primary_monitor() else { return };
        let scale = wex_win::gfx::ui_scale(mon.dpi);
        let work = mon.work;
        let gap = (12.0 * scale).round() as i32;
        let w = (width() * scale).round() as i32;
        let h = ((self.panel_height() * scale).round() as i32).min(work.height() - 2 * gap);
        let rect = PxRect::new(work.left + gap, work.top + gap, work.left + gap + w, work.top + gap + h);
        let hwnd = match window::create_window(&CreateSpec {
            class: CLASS_WPANEL,
            title: tr("Widgets"),
            style: WS_POPUP,
            ex_style: WS_EX_TOOLWINDOW | WS_EX_TOPMOST | WS_EX_NOREDIRECTIONBITMAP,
            rect,
            owner: None,
        }) {
            Ok(h) => h,
            Err(e) => return log::error(&format!("widgets panel window: {e}")),
        };
        let surface = match Surface::new(&self.gfx, hwnd, w as u32, h as u32, mon.dpi) {
            Ok(mut s) => {
                s.set_label("widgets_panel");
                s
            }
            Err(e) => {
                log::error(&format!("widgets panel surface: {e}"));
                unsafe {
                    let _ = DestroyWindow(hwnd);
                }
                return;
            }
        };
        wex_win::backdrop::round_corners(hwnd, false);
        wex_win::backdrop::apply(hwnd, self.cfg.taskbar.backdrop, self.cfg.theme.menu_background, self.cfg.theme.tokens.dark);
        self.wpanel.host.reenter();
        self.wpanel.win =
            Some(PanelWin { hwnd, surface, scroll: 0.0, hover: None, buttons: Vec::new(), opened: std::time::Instant::now() });
        self.widgets_sync();
        self.paint_widget_panel();
        unsafe {
            let _ = ShowWindow(hwnd, SW_SHOW);
        }
        super::startmenu::force_foreground(hwnd);
        unsafe {
            let _ = SetFocus(Some(hwnd));
            SetTimer(Some(hwnd), TIMER_WPANEL, 250, None);
        }
        let ms = t0.elapsed().as_secs_f64() * 1000.0;
        log::info(&format!("widgets panel opened in {ms:.1} ms ({} widgets)", self.wpanel.host.board.items.len()));
    }

    pub fn close_widget_panel(&mut self) {
        if let Some(w) = self.wpanel.win.take() {
            let host = &mut self.wpanel.host;
            if let Some(super::board::Typing::Note(id)) = host.typing.take() {
                host.save_note(id);
            }
            host.edit = false;
            host.drag = None;
            host.hover = None;
            unsafe {
                let _ = KillTimer(Some(w.hwnd), TIMER_WPANEL);
                let _ = DestroyWindow(w.hwnd);
            }
            self.widgets_sync();
        }
    }

    fn panel_grid(&self) -> Option<Grid> {
        let w = self.wpanel.win.as_ref()?;
        Some(Grid::new(PAD, HEADER - w.scroll))
    }

    /// The panel's height (DIPs): as tall as its widgets, with a row to
    /// spare while editing, at least a little more than the header.
    fn panel_height(&self) -> f32 {
        let host = &self.wpanel.host;
        let rows = host.board.rows().max(1) + u16::from(host.edit);
        HEADER + Grid::width(rows) + PAD
    }

    /// Grow or shrink the open panel to its widgets (some added, some
    /// removed, edit mode on or off), within the screen.
    fn fit_widget_panel(&mut self) {
        let want = self.panel_height();
        let Some(mon) = window::primary_monitor() else { return };
        let Some(w) = &mut self.wpanel.win else { return };
        let scale = wex_win::gfx::ui_scale(mon.dpi);
        let gap = (12.0 * scale).round() as i32;
        let h = ((want * scale).round() as i32).min(mon.work.height() - 2 * gap);
        let (pw, ph) = w.surface.size_px();
        if ph as i32 == h {
            return;
        }
        if let Err(e) = w.surface.resize(pw, h as u32, mon.dpi) {
            return log::error(&format!("widgets panel resize: {e}"));
        }
        unsafe {
            let _ = SetWindowPos(w.hwnd, None, 0, 0, pw as i32, h, SWP_NOMOVE | SWP_NOZORDER | SWP_NOACTIVATE);
        }
        w.scroll = 0.0;
    }

    fn panel_max_scroll(&self) -> f32 {
        let Some(w) = &self.wpanel.win else { return 0.0 };
        let (_, h) = w.surface.size_dip();
        let content = HEADER + Grid::width(self.wpanel.host.board.rows().max(1)) + PAD + 40.0;
        (content - h).max(0.0)
    }

    pub fn paint_widget_panel(&mut self) {
        if self.wpanel.win.is_none() {
            return;
        }
        self.fit_widget_panel();
        let view = self.board_view();
        self.board_prepare(Where::Panel);
        let grid = self.panel_grid();
        let theme = &self.cfg.theme;
        let t = &theme.tokens;
        let family = theme.font_family.clone();
        let time = super::taskbar::time_text(windows::Win32::Globalization::TIME_NOSECONDS);
        let date = mat::weekday_date();
        let host = &mut self.wpanel.host;
        let Some(w) = &mut self.wpanel.win else { return };
        let (pw, ph) = w.surface.size_dip();
        let hover = w.hover;
        let editing = host.edit;
        let mut buttons = Vec::new();
        let result = w.surface.draw(|p| {
            p.clear(wex_core::Color::TRANSPARENT);
            p.glass(
                Rect::new(0.0, 0.0, pw, ph),
                wex_core::design::shape::SURFACE,
                theme.menu_background,
                t.rim,
                theme.menu_border,
                t.sheen,
            );
            // The board, clipped under the header.
            if let Some(g) = grid {
                p.push_clip(Rect::new(0.0, HEADER - 48.0, pw, ph - HEADER + 48.0));
                host.paint(p, g, None, &view, theme);
                p.pop_clip();
                if host.board.items.is_empty() {
                    p.text(
                        "No widgets yet. Add one with +.",
                        Rect::new(PAD, HEADER + 40.0, pw - 2.0 * PAD, 24.0),
                        &mat::text(&family, wex_core::design::ty::BODY, Weight::Normal).align(Align::Center),
                        t.m.on_surface_variant,
                    );
                }
            }
            // The header: the time and date, and the buttons.
            p.text(
                &time,
                Rect::new(PAD + 4.0, 14.0, pw - 200.0, 44.0),
                &mat::text(&family, wex_core::design::ty::DISPLAY, Weight::Light),
                t.m.on_surface,
            );
            p.text(
                &date,
                Rect::new(PAD + 6.0, 56.0, pw - 200.0, 20.0),
                &mat::text(&family, wex_core::design::ty::BODY, Weight::Normal),
                t.m.on_surface_variant,
            );
            let list = [
                (Button::Settings, symbols::SETTINGS),
                (Button::Add, symbols::ADD),
                (Button::Edit, if editing { symbols::CHECK } else { symbols::EDIT }),
            ];
            for (n, (b, icon)) in list.iter().enumerate() {
                let r = Rect::new(pw - PAD - 36.0 - n as f32 * 42.0, 24.0, 36.0, 36.0);
                let on = *b == Button::Edit && editing;
                if on {
                    p.fill_circle(r.x + 18.0, r.y + 18.0, 18.0, t.accent);
                } else {
                    mat::group(p, Rect::new(r.x, r.y, r.w, r.h), 18.0, t, if hover == Some(*b) { 1.0 } else { 0.0 });
                }
                let col = if on { t.text_on_accent } else { t.m.on_surface };
                p.text(&icon.to_string(), r, &mat::sym(18.0).align(Align::Center), col);
                buttons.push((r, *b));
            }
        });
        w.buttons = buttons;
        let moving = host.moving();
        let hwnd = w.hwnd;
        if let Err(e) = result {
            self.render_failed("widgets panel", &e);
        } else if moving {
            shell::invalidate(hwnd);
        }
    }

    pub fn widget_panel_message(&mut self, hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> Option<LRESULT> {
        if self.wpanel.win.as_ref().map(|w| w.hwnd) != Some(hwnd) {
            return None;
        }
        let scale = self.wpanel.win.as_ref().map(|w| w.surface.scale()).unwrap_or(1.0);
        let pt = Point::new(x_of(lp) as f32 / scale, y_of(lp) as f32 / scale);
        match msg {
            WM_PAINT => {
                // Validate first: a paint that asks for the next frame
                // (cards entering) must not have that request cleared.
                shell::validate_paint(hwnd);
                self.paint_widget_panel();
                return Some(LRESULT(0));
            }
            WM_ERASEBKGND => return Some(LRESULT(1)),
            WM_ACTIVATE => {
                if loword(wp) != WA_INACTIVE {
                    unsafe {
                        let _ = SetFocus(Some(hwnd));
                    }
                }
                return Some(LRESULT(0));
            }
            WM_TIMER if wp.0 == TIMER_WPANEL => {
                // Gone once something else has the foreground (our own
                // menus aside), as Windows' widgets board goes.
                let fg = unsafe { GetForegroundWindow() };
                let ours = fg == hwnd
                    || self.menu.as_ref().is_some_and(|m| m.hwnd == fg)
                    || self.wpanel.win.as_ref().is_some_and(|w| w.opened.elapsed().as_millis() < 400);
                if !ours {
                    self.close_widget_panel();
                }
                return Some(LRESULT(0));
            }
            WM_MOUSEWHEEL => {
                // Over a note, the note scrolls; else the panel.
                if self.board_input(Where::Panel, hwnd, msg, wp, lp, pt).is_some() {
                    return Some(LRESULT(0));
                }
                let delta = ((wp.0 >> 16) & 0xFFFF) as u16 as i16 as f32;
                let max = self.panel_max_scroll();
                if let Some(w) = &mut self.wpanel.win {
                    w.scroll = (w.scroll - delta / 120.0 * 60.0).clamp(0.0, max);
                    shell::invalidate(hwnd);
                }
                return Some(LRESULT(0));
            }
            WM_KEYDOWN | WM_SYSKEYDOWN => {
                if self.board_input(Where::Panel, hwnd, msg, wp, lp, pt).is_some() {
                    return Some(LRESULT(0));
                }
                if VIRTUAL_KEY(wp.0 as u16) == VK_ESCAPE {
                    self.close_widget_panel();
                }
                return Some(LRESULT(0));
            }
            WM_CHAR => {
                self.board_input(Where::Panel, hwnd, msg, wp, lp, pt);
                return Some(LRESULT(0));
            }
            WM_MOUSEMOVE => {
                let hover = self.wpanel.win.as_ref().and_then(|w| w.buttons.iter().find(|(r, _)| r.contains(pt)).map(|b| b.1));
                if let Some(w) = &mut self.wpanel.win {
                    if w.hover != hover {
                        w.hover = hover;
                        shell::invalidate(hwnd);
                    }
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
                if pt.y >= HEADER - 48.0 || self.wpanel.host.drag.is_some() {
                    self.board_input(Where::Panel, hwnd, msg, wp, lp, pt);
                }
                return Some(LRESULT(0));
            }
            wex_win::util::WM_MOUSELEAVE => {
                if let Some(w) = &mut self.wpanel.win {
                    w.hover = None;
                }
                self.wpanel.host.hover = None;
                shell::invalidate(hwnd);
                return Some(LRESULT(0));
            }
            WM_LBUTTONDOWN | WM_LBUTTONDBLCLK => {
                let button = self.wpanel.win.as_ref().and_then(|w| w.buttons.iter().find(|(r, _)| r.contains(pt)).map(|b| b.1));
                match button {
                    Some(Button::Edit) => {
                        let on = !self.wpanel.host.edit;
                        self.board_edit(Where::Panel, on);
                    }
                    Some(Button::Add) => {
                        let mut p = windows::Win32::Foundation::POINT { x: (pt.x * scale) as i32, y: (pt.y * scale) as i32 };
                        unsafe {
                            let _ = windows::Win32::Graphics::Gdi::ClientToScreen(hwnd, &mut p);
                        }
                        self.show_menu(Purpose::WidgetBoard(Where::Panel), super::boardshell::add_menu(), (p.x, p.y), AnchorKind::AtPoint);
                    }
                    Some(Button::Settings) => {
                        self.close_widget_panel();
                        self.open_settings(Some(wex_core::settings::PageId::Widgets));
                    }
                    None => {
                        self.board_input(Where::Panel, hwnd, msg, wp, lp, pt);
                    }
                }
                return Some(LRESULT(0));
            }
            WM_LBUTTONUP | WM_RBUTTONUP => {
                if self.board_input(Where::Panel, hwnd, msg, wp, lp, pt).is_none() && msg == WM_RBUTTONUP {
                    let mut p = windows::Win32::Foundation::POINT { x: (pt.x * scale) as i32, y: (pt.y * scale) as i32 };
                    unsafe {
                        let _ = windows::Win32::Graphics::Gdi::ClientToScreen(hwnd, &mut p);
                    }
                    self.show_menu(Purpose::WidgetBoard(Where::Panel), super::boardshell::add_menu(), (p.x, p.y), AnchorKind::AtPoint);
                }
                return Some(LRESULT(0));
            }
            WM_CLOSE => {
                self.close_widget_panel();
                return Some(LRESULT(0));
            }
            _ => {}
        }
        None
    }

    /// The panel as UI Automation elements: its buttons, and each widget
    /// as a button named for what it shows.
    pub fn widget_panel_a11y(&mut self) -> Option<wex_core::a11y::Tree> {
        use wex_core::a11y::{id, Node, Role, Tree};
        let (hwnd, scale) = self.wpanel.win.as_ref().map(|w| (w.hwnd, w.surface.scale()))?;
        let origin = window::window_rect(hwnd);
        let view = self.board_view();
        let grid = self.panel_grid()?;
        let mut t = Tree::new(Role::Window, tr("Widgets"), origin);
        let to_px = |r: Rect| super::a11y::to_px(origin, scale, r);
        let w = self.wpanel.win.as_ref()?;
        for (r, b) in &w.buttons {
            let name = match b {
                Button::Edit if self.wpanel.host.edit => tr("Done editing"),
                Button::Edit => tr("Edit widgets"),
                Button::Add => tr("Add widget"),
                Button::Settings => tr("Widget settings"),
            };
            t.add(0, Node::item(id(2, *b as usize), Role::Button, name, to_px(*r)));
        }
        for it in self.wpanel.host.shown() {
            let name = super::board::describe(it, &view, &self.wpanel.host);
            t.add(0, Node::item(id(3, it.id as usize), Role::Button, name, to_px(grid.rect(it))).with_help(tr("Right-click for options")));
        }
        Some(t)
    }

    pub fn widget_panel_a11y_act(&mut self, node: u32, action: wex_core::a11y::Action) {
        if !matches!(action, wex_core::a11y::Action::Invoke) {
            return;
        }
        let Some((hwnd, scale)) = self.wpanel.win.as_ref().map(|w| (w.hwnd, w.surface.scale())) else { return };
        let (cat, i) = wex_core::a11y::split_id(node);
        let r = match cat {
            2 => self.wpanel.win.as_ref().and_then(|w| w.buttons.iter().find(|b| b.1 as usize == i).map(|b| b.0)),
            3 => self.panel_grid().and_then(|g| self.wpanel.host.board.get(i as u32).map(|it| g.rect(it))),
            _ => None,
        };
        let Some(r) = r else { return };
        let (x, y) = (r.x + r.w / 2.0, r.y + r.h / 2.0);
        let lp = LPARAM(((((y * scale) as isize) & 0xFFFF) << 16) | (((x * scale) as isize) & 0xFFFF));
        self.widget_panel_message(hwnd, WM_LBUTTONDOWN, WPARAM(0), lp);
        self.widget_panel_message(hwnd, WM_LBUTTONUP, WPARAM(0), lp);
    }
}
