//! The taskbar: launcher button, pinned apps, one button per window, clock.

use std::time::Instant;

use windows::core::{Result, PCWSTR};
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::Globalization::{GetDateFormatEx, GetTimeFormatEx, DATE_SHORTDATE, TIME_NOSECONDS};
use windows::Win32::Graphics::Direct2D::ID2D1Bitmap1;
use windows::Win32::UI::Input::KeyboardAndMouse::{ReleaseCapture, SetCapture, TrackMouseEvent, TME_LEAVE, TRACKMOUSEEVENT};
use windows::Win32::UI::WindowsAndMessaging::*;

use wex_core::clock::ms_until_next_minute;
use wex_core::config::{Config, Edge, MiddleClick};
use wex_core::geom::PxRect;
use wex_core::menu::MenuItem;
use wex_core::taskbar::{self, click_action, ClickAction, Hit, Layout, LayoutInput, TaskbarModel, WindowId};
use wex_core::{Point, Rect};
use wex_win::gfx::{Align, Gfx, Painter, Surface, TextStyle, Weight};
use wex_win::util::{from_wide, x_of, y_of, WM_MOUSELEAVE};
use wex_win::window::{self, CreateSpec};
use wex_win::{backdrop, icons};

use super::launch::Origin;
use super::popup::{AnchorKind, Purpose};
use super::shell::{self, Mode, Shell, CLASS_TASKBAR_DEV, CLASS_TASKBAR_SHELL, TIMER_CLOCK};
use super::shellreg::{self, AppBar};
use super::{sysactions, tracker};

pub struct Taskbar {
    pub hwnd: HWND,
    surface: Surface,
    appbar: Option<AppBar>,
    /// Screen rect in physical pixels.
    pub rect: PxRect,
    pub dpi: u32,
    hover: Hit,
    pressed: Option<(Hit, u32)>,
    /// A press that closed an open menu does not also trigger its button.
    swallow_release: bool,
    tracking_mouse: bool,
    topmost: bool,
    pinned_icons: Option<Vec<Option<ID2D1Bitmap1>>>,
    clock: (String, String),
    clock_w: f32,
    /// Layout used for the last frame (hit testing between frames, menus).
    pub last_layout: Option<Layout>,
}

const BTN_LEFT: u32 = 0;
const BTN_MIDDLE: u32 = 1;
const BTN_RIGHT: u32 = 2;

impl Taskbar {
    pub fn create(gfx: &std::rc::Rc<Gfx>, cfg: &Config, mode: Mode) -> Result<Taskbar> {
        let mon = window::primary_monitor().map(|m| m.bounds).unwrap_or(PxRect::new(0, 0, 1024, 768));
        let hwnd = window::create_window(&CreateSpec {
            class: if mode == Mode::Shell { CLASS_TASKBAR_SHELL } else { CLASS_TASKBAR_DEV },
            title: "",
            style: WS_POPUP,
            ex_style: WS_EX_TOOLWINDOW | WS_EX_TOPMOST | WS_EX_NOACTIVATE | WS_EX_NOREDIRECTIONBITMAP,
            rect: PxRect::new(mon.left, mon.bottom - 48, mon.right, mon.bottom),
            owner: None,
        })?;
        let dpi = window::dpi_of_window(hwnd);
        let (w, h) = window::client_size(hwnd);
        let surface = Surface::new(gfx, hwnd, w, h, dpi)?;
        backdrop::apply(hwnd, cfg.taskbar.backdrop, cfg.taskbar.background);
        backdrop::round_corners(hwnd, false);
        let mut t = Taskbar {
            hwnd,
            surface,
            appbar: None,
            rect: window::window_rect(hwnd),
            dpi,
            hover: Hit::Empty,
            pressed: None,
            swallow_release: false,
            tracking_mouse: false,
            topmost: true,
            pinned_icons: None,
            clock: (String::new(), String::new()),
            clock_w: 0.0,
            last_layout: None,
        };
        t.update_clock(gfx, cfg);
        Ok(t)
    }

    pub fn register_appbar(&mut self, callback: u32) {
        self.appbar = Some(AppBar::register(self.hwnd, callback));
    }

    pub fn invalidate(&self) {
        shell::invalidate(self.hwnd);
    }

    pub fn scale(&self) -> f32 {
        self.dpi as f32 / 96.0
    }

    pub fn set_topmost(&mut self, on: bool) {
        if on == self.topmost {
            return;
        }
        self.topmost = on;
        let after = if on { HWND_TOPMOST } else { HWND_NOTOPMOST };
        unsafe {
            let _ = SetWindowPos(self.hwnd, Some(after), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE);
            if !on {
                // Drop behind the fullscreen window, not just out of the topmost band.
                let fg = GetForegroundWindow();
                if !fg.is_invalid() {
                    let _ = SetWindowPos(self.hwnd, Some(fg), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE);
                }
            }
        }
    }

    pub fn apply_config(&mut self, _gfx: &Gfx, cfg: &Config) {
        backdrop::apply(self.hwnd, cfg.taskbar.backdrop, cfg.taskbar.background);
        self.pinned_icons = None;
        self.clock_w = 0.0;
        self.invalidate();
    }

    /// Refresh the clock text. Returns true when it changed.
    pub fn update_clock(&mut self, gfx: &Gfx, cfg: &Config) -> bool {
        let mut buf = [0u16; 128];
        let n = unsafe { GetTimeFormatEx(PCWSTR::null(), TIME_NOSECONDS, None, PCWSTR::null(), Some(&mut buf)) };
        let time = from_wide(&buf[..(n.max(0) as usize).min(buf.len())]);
        let mut buf = [0u16; 128];
        let n = unsafe { GetDateFormatEx(PCWSTR::null(), DATE_SHORTDATE, None, PCWSTR::null(), Some(&mut buf), PCWSTR::null()) };
        let date = if cfg.taskbar.show_date { from_wide(&buf[..(n.max(0) as usize).min(buf.len())]) } else { String::new() };
        let changed = self.clock != (time.clone(), date.clone());
        if changed || self.clock_w == 0.0 {
            let style = clock_style(cfg);
            self.clock_w = gfx.measure(&time, &style).0.max(gfx.measure(&date, &style).0);
        }
        self.clock = (time, date);
        changed
    }

    /// Width the clock text needs, in DIPs.
    pub fn clock_width(&self) -> f32 {
        self.clock_w
    }

    fn size_dip(&self) -> (f32, f32) {
        let s = self.scale();
        (self.rect.width() as f32 / s, self.rect.height() as f32 / s)
    }

    pub fn layout(&self, cfg: &Config, model: &TaskbarModel) -> Layout {
        let (w, h) = self.size_dip();
        taskbar::layout(&LayoutInput {
            width: w,
            height: h,
            pinned: cfg.taskbar.pinned.len(),
            items: model.items().len(),
            clock_width: self.clock_w,
            show_labels: cfg.taskbar.show_labels,
            button_min_width: cfg.taskbar.button_min_width,
            button_max_width: cfg.taskbar.button_max_width,
        })
    }

    /// Screen rect of a window's button, for the minimize animation.
    pub fn button_screen_rect(&self, model: &TaskbarModel, id: WindowId) -> Option<PxRect> {
        let idx = model.index_of(id)?;
        let r = *self.last_layout.as_ref()?.items.get(idx)?;
        let s = self.scale();
        Some(PxRect::new(
            self.rect.left + (r.x * s) as i32,
            self.rect.top + (r.y * s) as i32,
            self.rect.left + (r.right() * s) as i32,
            self.rect.top + (r.bottom() * s) as i32,
        ))
    }

    fn icon_dip(&self, h: f32) -> f32 {
        (h * 0.5).clamp(16.0, 32.0).round()
    }
}

fn clock_style(cfg: &Config) -> TextStyle {
    TextStyle::new(&cfg.theme.font_family, cfg.theme.font_size).align(Align::Center)
}

fn pt_dip(lp: LPARAM, scale: f32) -> Point {
    Point::new(x_of(lp) as f32 / scale, y_of(lp) as f32 / scale)
}

impl Shell {
    /// Place the taskbar on the primary monitor and reserve its space.
    pub fn position_taskbar(&mut self) {
        let Some(mon) = window::primary_monitor() else { return };
        let tb = &mut self.taskbar;
        tb.dpi = mon.dpi;
        let thickness = (self.cfg.taskbar.height * tb.scale()).round() as i32;
        let b = mon.bounds;
        let rect = match &tb.appbar {
            Some(ab) => ab.place(self.cfg.taskbar.position, b, thickness),
            None => match self.cfg.taskbar.position {
                Edge::Bottom => PxRect::new(b.left, b.bottom - thickness, b.right, b.bottom),
                Edge::Top => PxRect::new(b.left, b.top, b.right, b.top + thickness),
            },
        };
        tb.rect = rect;
        unsafe {
            let after = if tb.topmost { HWND_TOPMOST } else { HWND_NOTOPMOST };
            let _ = SetWindowPos(tb.hwnd, Some(after), rect.left, rect.top, rect.width(), rect.height(), SWP_NOACTIVATE | SWP_SHOWWINDOW);
        }
        if let Err(e) = tb.surface.resize(rect.width() as u32, rect.height() as u32, tb.dpi) {
            self.render_failed("taskbar resize", &e);
        }
        if self.mode == Mode::Shell {
            let work = match self.cfg.taskbar.position {
                Edge::Bottom => PxRect::new(b.left, b.top, b.right, rect.top),
                Edge::Top => PxRect::new(b.left, rect.bottom, b.right, b.bottom),
            };
            shellreg::set_work_area(work);
        }
        self.taskbar.clock_w = 0.0;
        self.taskbar.update_clock(&self.gfx, &self.cfg);
        self.taskbar.invalidate();
    }

    /// Wake up at the next minute boundary to update the clock.
    pub fn schedule_clock(&mut self) {
        let st = unsafe { windows::Win32::System::SystemInformation::GetLocalTime() };
        let ms = ms_until_next_minute(st.wSecond as u32, st.wMilliseconds as u32);
        unsafe { SetTimer(Some(self.taskbar.hwnd), TIMER_CLOCK, ms, None) };
    }

    fn pinned_icons(&mut self) {
        if self.taskbar.pinned_icons.is_some() {
            return;
        }
        let h = self.taskbar.size_dip().1 - 2.0 * taskbar::PAD;
        let px = (self.taskbar.icon_dip(h) * self.taskbar.scale()).round() as u32;
        let icons =
            self.cfg.taskbar.pinned.iter().map(|p| icons::file_icon(&self.gfx, p.icon.as_deref().unwrap_or(&p.command), px)).collect();
        self.taskbar.pinned_icons = Some(icons);
    }

    fn window_icon(&mut self, id: WindowId, px: u32) -> Option<ID2D1Bitmap1> {
        if let Some(cached) = self.icons.get(&id) {
            return cached.clone();
        }
        let icon = icons::window_icon(&self.gfx, tracker::hwnd_of(id), px);
        self.icons.insert(id, icon.clone());
        icon
    }

    pub fn paint_taskbar(&mut self) {
        let t0 = Instant::now();
        shell::validate_paint(self.taskbar.hwnd);
        self.pinned_icons();
        let layout = self.taskbar.layout(&self.cfg, &self.model);
        let h = layout.launcher.h;
        let icon = self.taskbar.icon_dip(h);
        let icon_px = (icon * self.taskbar.scale()).round() as u32;
        // Fetch icons before borrowing the surface for drawing.
        let ids: Vec<WindowId> = self.model.items().iter().take(layout.items.len()).map(|i| i.id).collect();
        let win_icons: Vec<Option<ID2D1Bitmap1>> = ids.iter().map(|&id| self.window_icon(id, icon_px)).collect();

        let cfg = &self.cfg;
        let model = &self.model;
        let tb = &mut self.taskbar;
        let (w, bar_h) = tb.size_dip();
        let hover = tb.hover;
        let pressed = tb.pressed.map(|(h, _)| h);
        let clock = tb.clock.clone();
        let pinned_icons = tb.pinned_icons.clone().unwrap_or_default();
        let theme = &cfg.theme;
        let tc = &cfg.taskbar;
        let radius = theme.corner_radius;
        let label = TextStyle::new(&theme.font_family, theme.font_size);
        let overflow_count = model.items().len().saturating_sub(layout.items.len());

        let state_bg = |hit: Hit| {
            if pressed == Some(hit) {
                Some(tc.item_active)
            } else if hover == hit && hit != Hit::Empty {
                Some(tc.item_hover)
            } else {
                None
            }
        };

        let result = tb.surface.draw(|p: &mut Painter| {
            p.fill_rect(Rect::new(0.0, 0.0, w, bar_h), tc.background);
            let edge_y = if tc.position == Edge::Bottom { 0.5 } else { bar_h - 0.5 };
            p.line(0.0, edge_y, w, edge_y, theme.menu_border, 1.0);

            // Launcher: four squares.
            let l = layout.launcher;
            if let Some(bg) = state_bg(Hit::Launcher) {
                p.fill_round(l, radius, bg);
            }
            let sq = (icon * 0.44).round();
            let gap = (icon * 0.12).round().max(1.0);
            let ox = l.x + (l.w - 2.0 * sq - gap) / 2.0;
            let oy = l.y + (l.h - 2.0 * sq - gap) / 2.0;
            for (dx, dy) in [(0.0, 0.0), (1.0, 0.0), (0.0, 1.0), (1.0, 1.0)] {
                p.fill_round(Rect::new(ox + dx * (sq + gap), oy + dy * (sq + gap), sq, sq), 1.5, theme.accent);
            }

            for (i, r) in layout.pinned.iter().enumerate() {
                if let Some(bg) = state_bg(Hit::Pinned(i)) {
                    p.fill_round(*r, radius, bg);
                }
                let ir = Rect::new(r.x + (r.w - icon) / 2.0, r.y + (r.h - icon) / 2.0, icon, icon);
                match pinned_icons.get(i).cloned().flatten() {
                    Some(bmp) => p.bitmap(&bmp, ir, 1.0),
                    None => letter_icon(p, ir, cfg.taskbar.pinned.get(i).map(|a| a.name.as_str()).unwrap_or("?"), cfg),
                }
            }
            if let Some(x) = layout.divider_x {
                let x = x.round() + 0.5;
                p.line(x, bar_h * 0.3, x, bar_h * 0.7, theme.menu_border, 1.0);
            }

            for (i, (item, r)) in model.items().iter().zip(&layout.items).enumerate() {
                let active = model.active() == Some(item.id);
                let bg = if item.flashing {
                    Some(tc.item_flash)
                } else if active {
                    Some(if pressed == Some(Hit::Item(i)) { tc.item_hover } else { tc.item_active })
                } else {
                    state_bg(Hit::Item(i))
                };
                if let Some(bg) = bg {
                    p.fill_round(*r, radius, bg);
                }
                let labelled = tc.show_labels && r.w >= h * 1.6;
                let ix = if labelled { r.x + 10.0 } else { r.x + (r.w - icon) / 2.0 };
                let ir = Rect::new(ix.round(), (r.y + (r.h - icon) / 2.0).round(), icon, icon);
                let opacity = if item.minimized { 0.75 } else { 1.0 };
                match win_icons.get(i).cloned().flatten() {
                    Some(bmp) => p.bitmap(&bmp, ir, opacity),
                    None => letter_icon(p, ir, &item.title, cfg),
                }
                if labelled {
                    let tr = Rect::new(ir.right() + 8.0, r.y, r.right() - ir.right() - 16.0, r.h);
                    let fg = if item.minimized { theme.foreground_dim } else { theme.foreground };
                    p.text(&item.title, tr, &label, fg);
                }
                // Running indicator: a short dash, wider and accented when active.
                let (iw, color) = if active { (16.0, tc.indicator) } else { (6.0, theme.foreground_dim) };
                let iy = if tc.position == Edge::Bottom { r.bottom() - 3.0 } else { r.y };
                p.fill_round(Rect::new(r.x + (r.w - iw) / 2.0, iy, iw, 3.0), 1.5, color);
            }

            if let Some(o) = layout.overflow {
                if let Some(bg) = state_bg(Hit::Overflow) {
                    p.fill_round(o, radius, bg);
                }
                let st = label.clone().align(Align::Center).weight(Weight::SemiBold);
                p.text(&format!("+{overflow_count}"), o, &st, theme.foreground);
            }

            let c = layout.clock;
            if let Some(bg) = state_bg(Hit::Clock) {
                p.fill_round(c, radius, bg);
            }
            let cs = clock_style(cfg);
            if clock.1.is_empty() {
                p.text(&clock.0, c, &cs, theme.foreground);
            } else {
                let half = c.h / 2.0;
                p.text(&clock.0, Rect::new(c.x, c.y + 2.0, c.w, half - 2.0), &cs, theme.foreground);
                p.text(&clock.1, Rect::new(c.x, c.y + half, c.w, half - 2.0), &cs, theme.foreground);
            }
        });
        self.taskbar.last_layout = Some(layout);
        match result {
            Ok(()) => self.record_paint(t0),
            Err(e) => self.render_failed("taskbar", &e),
        }
    }

    pub fn taskbar_message(&mut self, hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> Option<LRESULT> {
        let scale = self.taskbar.scale();
        match msg {
            WM_PAINT => {
                self.paint_taskbar();
                Some(LRESULT(0))
            }
            WM_MOUSEACTIVATE => Some(LRESULT(MA_NOACTIVATE as isize)),
            WM_MOUSEMOVE => {
                if !self.taskbar.tracking_mouse {
                    let mut tme = TRACKMOUSEEVENT {
                        cbSize: std::mem::size_of::<TRACKMOUSEEVENT>() as u32,
                        dwFlags: TME_LEAVE,
                        hwndTrack: hwnd,
                        dwHoverTime: 0,
                    };
                    unsafe {
                        let _ = TrackMouseEvent(&mut tme);
                    }
                    self.taskbar.tracking_mouse = true;
                }
                let hit = self.taskbar_hit(pt_dip(lp, scale));
                if hit != self.taskbar.hover {
                    self.taskbar.hover = hit;
                    self.taskbar.invalidate();
                }
                Some(LRESULT(0))
            }
            WM_MOUSELEAVE => {
                self.taskbar.tracking_mouse = false;
                if self.taskbar.hover != Hit::Empty {
                    self.taskbar.hover = Hit::Empty;
                    self.taskbar.invalidate();
                }
                Some(LRESULT(0))
            }
            WM_LBUTTONDOWN | WM_MBUTTONDOWN | WM_RBUTTONDOWN | WM_LBUTTONDBLCLK => {
                let button = match msg {
                    WM_MBUTTONDOWN => BTN_MIDDLE,
                    WM_RBUTTONDOWN => BTN_RIGHT,
                    _ => BTN_LEFT,
                };
                let hit = self.taskbar_hit(pt_dip(lp, scale));
                // A click on the button that opened the open menu just closes it.
                let reopening_same = matches!((&self.menu, hit), (Some(m), Hit::Launcher) if m.purpose == Purpose::Launcher);
                self.taskbar.swallow_release = self.close_menu() && reopening_same;
                self.taskbar.pressed = Some((hit, button));
                unsafe { SetCapture(hwnd) };
                self.taskbar.invalidate();
                Some(LRESULT(0))
            }
            WM_LBUTTONUP | WM_MBUTTONUP | WM_RBUTTONUP => {
                unsafe {
                    let _ = ReleaseCapture();
                }
                let pressed = self.taskbar.pressed.take();
                self.taskbar.invalidate();
                let swallow = std::mem::take(&mut self.taskbar.swallow_release);
                let hit = self.taskbar_hit(pt_dip(lp, scale));
                if let Some((p, button)) = pressed {
                    if p == hit && !swallow {
                        let screen = (self.taskbar.rect.left + x_of(lp), self.taskbar.rect.top + y_of(lp));
                        self.taskbar_click(hit, button, screen);
                    }
                }
                Some(LRESULT(0))
            }
            WM_TIMER if wp.0 == TIMER_CLOCK => {
                if self.taskbar.update_clock(&self.gfx, &self.cfg) {
                    self.taskbar.invalidate();
                }
                self.schedule_clock();
                Some(LRESULT(0))
            }
            WM_DPICHANGED => {
                self.position_taskbar();
                Some(LRESULT(0))
            }
            // Tray traffic (Shell_NotifyIcon) arrives here once we are
            // Shell_TrayWnd; the tray host comes in milestone 2.
            WM_COPYDATA => Some(LRESULT(0)),
            WM_ACTIVATE => {
                if let Some(ab) = &self.taskbar.appbar {
                    ab.activated();
                }
                None
            }
            _ => None,
        }
    }

    pub fn taskbar_hit(&mut self, pt: Point) -> Hit {
        self.taskbar.layout(&self.cfg, &self.model).hit(pt)
    }

    fn taskbar_click(&mut self, hit: Hit, button: u32, screen: (i32, i32)) {
        match (hit, button) {
            (Hit::Launcher, BTN_LEFT) => self.open_launcher_menu(),
            (Hit::Pinned(i), BTN_LEFT | BTN_MIDDLE) => self.launch_pinned(i),
            (Hit::Item(i), BTN_LEFT) => self.click_item(i),
            (Hit::Item(i), BTN_MIDDLE) if self.cfg.taskbar.middle_click == MiddleClick::Close => {
                if let Some(item) = self.model.items().get(i) {
                    sysactions::close(tracker::hwnd_of(item.id));
                }
            }
            (Hit::Item(i), BTN_RIGHT) => {
                if let Some(item) = self.model.items().get(i) {
                    self.open_window_menu(item.id, screen);
                }
            }
            (Hit::Overflow, BTN_LEFT) => self.open_overflow_menu(),
            (_, BTN_RIGHT) => self.open_taskbar_menu(screen),
            _ => {}
        }
    }

    pub fn launch_pinned(&mut self, i: usize) {
        if let Some(app) = self.cfg.taskbar.pinned.get(i).cloned() {
            self.launch_simple(&app.command, &app.args, Origin::Pinned);
        }
    }

    /// What clicking a window button does: activate, minimize or restore.
    pub fn click_item(&mut self, i: usize) {
        let Some(item) = self.model.items().get(i).cloned() else { return };
        let hwnd = tracker::hwnd_of(item.id);
        match click_action(&item, self.model.active()) {
            ClickAction::Minimize => sysactions::minimize(hwnd),
            ClickAction::Activate | ClickAction::RestoreAndActivate => {
                sysactions::activate(hwnd);
                // Highlight whatever actually is in front now (the activation
                // can be refused), rather than assuming it worked.
                let fg = unsafe { GetForegroundWindow() };
                self.on_foreground(fg);
            }
        }
    }

    /// Anchor for menus that open from the taskbar.
    fn taskbar_anchor(&self, x: i32) -> (i32, i32, AnchorKind) {
        match self.cfg.taskbar.position {
            Edge::Bottom => (x, self.taskbar.rect.top, AnchorKind::Above),
            Edge::Top => (x, self.taskbar.rect.bottom, AnchorKind::Below),
        }
    }

    pub fn open_launcher_menu(&mut self) {
        use super::popup::ids::*;
        let mut items = Vec::new();
        if let Some(err) = &self.cfg_error {
            let short: String = err.lines().next().unwrap_or("").chars().take(60).collect();
            items.push(MenuItem::action(0, format!("Config error: {short}")).enabled(false));
            items.push(MenuItem::Separator);
        }
        for (i, app) in self.cfg.taskbar.pinned.iter().enumerate() {
            items.push(MenuItem::action(PINNED_BASE + i as u32, app.name.replace('&', "&&")));
        }
        if !self.cfg.taskbar.pinned.is_empty() {
            items.push(MenuItem::Separator);
        }
        items.extend([
            MenuItem::action(RUN, "&Run…").hint("Win+R"),
            MenuItem::action(FILE_EXPLORER, "File &Explorer").hint("Win+E"),
            MenuItem::action(TASK_MANAGER, "&Task Manager").hint("Ctrl+Shift+Esc"),
            MenuItem::action(SETTINGS, "&Settings"),
            MenuItem::Separator,
            MenuItem::action(EDIT_CONFIG, "Edit wexplorer &configuration"),
            MenuItem::action(RESTART_SHELL, "Restart wexplorer"),
            MenuItem::action(EXIT_SHELL, if self.mode == Mode::Shell { "Switch to Windows Explorer" } else { "Exit wexplorer" }),
            MenuItem::Separator,
            MenuItem::action(SIGN_OUT, "Sign &out"),
            MenuItem::action(REBOOT, "&Restart"),
            MenuItem::action(SHUTDOWN, "Shut &down"),
        ]);
        let l = self.taskbar.last_layout.clone().unwrap_or_else(|| self.taskbar.layout(&self.cfg, &self.model));
        let x = self.taskbar.rect.left + (l.launcher.x * self.taskbar.scale()) as i32;
        let (ax, ay, kind) = self.taskbar_anchor(x);
        self.show_menu(Purpose::Launcher, items, (ax, ay), kind);
    }

    pub fn open_window_menu(&mut self, id: WindowId, screen: (i32, i32)) {
        use super::popup::ids::*;
        let hwnd = tracker::hwnd_of(id);
        let minimized = tracker::is_minimized(hwnd);
        let maximized = sysactions::is_maximized(hwnd);
        let items = vec![
            MenuItem::action(WIN_RESTORE, "&Restore").enabled(minimized || maximized),
            MenuItem::action(WIN_MINIMIZE, "Mi&nimize").enabled(!minimized),
            MenuItem::action(WIN_MAXIMIZE, "Ma&ximize").enabled(!maximized),
            MenuItem::Separator,
            MenuItem::action(WIN_CLOSE, "&Close window").hint("Alt+F4"),
        ];
        let (ax, ay, kind) = self.taskbar_anchor(screen.0);
        self.show_menu(Purpose::Window(id), items, (ax, ay), kind);
    }

    pub fn open_taskbar_menu(&mut self, screen: (i32, i32)) {
        use super::popup::ids::*;
        let items = vec![
            MenuItem::action(TASK_MANAGER, "&Task Manager"),
            MenuItem::action(SHOW_DESKTOP, "Show &desktop").hint("Win+D"),
            MenuItem::Separator,
            MenuItem::action(EDIT_CONFIG, "Edit wexplorer &configuration"),
            MenuItem::action(RELOAD_CONFIG, "Re&load configuration"),
            MenuItem::action(RESTART_SHELL, "Restart wexplorer"),
        ];
        let (ax, ay, kind) = self.taskbar_anchor(screen.0);
        self.show_menu(Purpose::Taskbar, items, (ax, ay), kind);
    }

    pub fn open_overflow_menu(&mut self) {
        let Some(l) = self.taskbar.last_layout.clone() else { return };
        let ids: Vec<WindowId> = self.model.items().iter().skip(l.overflow_start()).map(|i| i.id).collect();
        let items = self
            .model
            .items()
            .iter()
            .skip(l.overflow_start())
            .enumerate()
            .map(|(k, it)| {
                let title: String = it.title.chars().take(60).collect();
                let title = if title.is_empty() { "(untitled)".to_owned() } else { title.replace('&', "&&") };
                MenuItem::action(super::popup::ids::OVERFLOW_BASE + k as u32, title).checked(self.model.active() == Some(it.id))
            })
            .collect();
        let x = l.overflow.map(|o| self.taskbar.rect.left + (o.x * self.taskbar.scale()) as i32).unwrap_or(self.taskbar.rect.left);
        let (ax, ay, kind) = self.taskbar_anchor(x);
        self.show_menu(Purpose::Overflow(ids), items, (ax, ay), kind);
    }
}

fn letter_icon(p: &mut Painter, r: Rect, name: &str, cfg: &Config) {
    p.fill_round(r, 4.0, cfg.theme.accent.with_alpha(0.35));
    let ch: String = name.chars().find(|c| c.is_alphanumeric()).map(|c| c.to_uppercase().collect()).unwrap_or_else(|| "?".into());
    let st = TextStyle::new(&cfg.theme.font_family, (r.h * 0.55).max(8.0)).align(Align::Center).weight(Weight::SemiBold);
    p.text(&ch, r, &st, cfg.theme.foreground);
}
