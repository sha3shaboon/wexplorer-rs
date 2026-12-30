//! The taskbar: launcher, one button per app (pinned apps and running
//! windows grouped like Windows 11), notification-area icons, status
//! indicators, clock and the show-desktop corner.

use std::time::Instant;
use wex_core::i18n::{tr, tr_fmt};

use windows::core::{Result, PCWSTR};
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, WPARAM};
use windows::Win32::Globalization::{GetDateFormatEx, GetTimeFormatEx, DATE_LONGDATE, DATE_SHORTDATE, TIME_NOSECONDS};
use windows::Win32::Graphics::Direct2D::ID2D1Bitmap1;
use windows::Win32::System::DataExchange::COPYDATASTRUCT;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetKeyState, ReleaseCapture, SetCapture, TrackMouseEvent, TME_HOVER, TME_LEAVE, TRACKMOUSEEVENT, VK_CONTROL, VK_SHIFT,
};
use windows::Win32::UI::WindowsAndMessaging::*;

use wex_core::a11y::{Action, Tree};
use wex_core::clock::ms_until_next_minute;
use wex_core::config::{BarLook, Config, Edge, Indicator, IndicatorStyle, MiddleClick, TaskbarAlign, TaskbarStyle};
use wex_core::geom::PxRect;
use wex_core::menu::MenuItem;
use wex_core::motion::{Easing, Tweens};
use wex_core::taskbar::{self, group_click, ClickAction, Group, GroupAction, Hit, Layout, LayoutInput, WindowId};
use wex_core::tasklist::{Bar, Tone};
use wex_core::tray::TrayMouse;
use wex_core::{Color, Point, Rect};
use wex_win::gfx::{Align, Gfx, Painter, Surface, TextStyle, Weight};
use wex_win::util::{from_wide, x_of, y_of, WM_MOUSEHOVER, WM_MOUSELEAVE};
use wex_win::window::{self, CreateSpec};
use wex_win::{backdrop, icons};

use super::a11y::{center_of, first_line};
use super::indicators::{Content, IndicatorView};
use super::launch::Origin;
use super::mat::{self, Mark};
use super::popup::{AnchorKind, Purpose};
use super::shell::{self, Mode, Shell, CLASS_TASKBAR_DEV, CLASS_TASKBAR_SHELL, CLASS_TRAY_NOTIFY, TIMER_CLOCK};
use super::shellreg::AppBar;
use super::{sysactions, tracker};

/// The monitor of a taskbar other than the main one.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BarMonitor {
    pub bounds: PxRect,
    pub work: PxRect,
    /// A stand-in region of a real monitor (self-test on a one-monitor VM).
    pub simulated: bool,
}

/// How the taskbar on `monitor` (None: the main one) looks.
pub fn look_of(cfg: &Config, monitor: Option<BarMonitor>) -> BarLook {
    match monitor {
        None => cfg.taskbar.look_for(None),
        Some(bm) if bm.simulated => cfg.taskbar.look_for(Some("SIMULATED")),
        Some(bm) => cfg.taskbar.look_for(Some(window::device_at(bm.bounds).as_deref().unwrap_or("UNKNOWN"))),
    }
}

pub struct Taskbar {
    pub hwnd: HWND,
    /// None for the main taskbar.
    pub monitor: Option<BarMonitor>,
    /// `TrayNotifyWnd` child over the tray area: some apps look it up to find the tray.
    tray_notify: Option<HWND>,
    pub(super) surface: Surface,
    appbar: Option<AppBar>,
    /// Screen rect in physical pixels.
    pub rect: PxRect,
    /// The edge strip it reserves: the same as `rect` for a bar, the strip
    /// along the screen edge for a dock (whose window is narrower).
    pub band: PxRect,
    /// The screen edge it is on (its monitor's own, or the main position).
    pub edge: Edge,
    /// Its style, alignment, clock and search button, with its monitor's
    /// own settings applied (`[taskbar.monitors.DISPLAYn]`).
    pub look: BarLook,
    pub dpi: u32,
    hover: Hit,
    pressed: Option<(Hit, u32)>,
    /// A press that closed an open menu does not also trigger its button.
    swallow_release: bool,
    tracking_mouse: bool,
    topmost: bool,
    /// Pinned apps' icons, and the pixel size they were made at.
    pinned_icons: Option<(u32, Vec<Option<ID2D1Bitmap1>>)>,
    /// A taskbar group's apps' icons, by pinned entry (empty for the rest).
    pub(super) group_icons: Vec<Vec<Option<ID2D1Bitmap1>>>,
    /// A pinned button being dragged (to move it, or onto another to group).
    pub(super) drag: Option<super::tbgroups::PinDrag>,
    pub(super) clock: (String, String),
    clock_w: f32,
    /// The clock's height on a vertical bar (its lines stacked).
    clock_h: f32,
    /// Surface mode: the main taskbar is down to a thin bar (see `surface`).
    pub collapsed: bool,
    /// A new size is being painted before the window takes it (see `place_taskbar`).
    painting_new_size: bool,
    /// Out of sight until wanted (see `autohide`).
    pub autohide: super::autohide::AutoHide,
    /// What the last frame showed (hit testing between frames, menus, self-test).
    pub last_layout: Option<Layout>,
    pub last_groups: Vec<Group>,
    pub last_tray: Vec<usize>,
    pub last_indicators: Vec<IndicatorView>,
    /// Hover, press and Start-open animations of the islands style.
    tweens: Tweens,
    shown_hover: Hit,
    shown_pressed: Option<Hit>,
    /// Where the keyboard is, after Win+T or Win+B (the main taskbar).
    pub nav: Option<wex_core::taskbar::NavFocus>,
}

const BTN_LEFT: u32 = 0;
const BTN_MIDDLE: u32 = 1;
const BTN_RIGHT: u32 = 2;

impl Taskbar {
    pub fn create(gfx: &std::rc::Rc<Gfx>, cfg: &Config, mode: Mode, monitor: Option<BarMonitor>) -> Result<Taskbar> {
        let mon = match monitor {
            Some(m) => m.bounds,
            None => window::primary_monitor().map(|m| m.bounds).unwrap_or(PxRect::new(0, 0, 1024, 768)),
        };
        // Starting is timed step by step (logged for the main bar).
        let t0 = std::time::Instant::now();
        let class = match (mode, monitor.is_some()) {
            (Mode::Shell, false) => CLASS_TASKBAR_SHELL,
            (Mode::Shell, true) => super::shell::CLASS_TASKBAR_SECONDARY,
            (_, false) => CLASS_TASKBAR_DEV,
            (_, true) => super::shell::CLASS_TASKBAR_DEV_SECONDARY,
        };
        let hwnd = window::create_window(&CreateSpec {
            class,
            title: "",
            style: WS_POPUP | WS_CLIPCHILDREN,
            ex_style: WS_EX_TOOLWINDOW | WS_EX_TOPMOST | WS_EX_NOACTIVATE | WS_EX_NOREDIRECTIONBITMAP,
            rect: PxRect::new(mon.left, mon.bottom - 48, mon.right, mon.bottom),
            owner: None,
        })?;
        let tray_notify = if mode == Mode::Shell && monitor.is_none() {
            let class = wex_win::util::wide(CLASS_TRAY_NOTIFY);
            unsafe {
                CreateWindowExW(
                    WINDOW_EX_STYLE(0),
                    PCWSTR(class.as_ptr()),
                    PCWSTR::null(),
                    WS_CHILD | WS_VISIBLE,
                    0,
                    0,
                    0,
                    0,
                    Some(hwnd),
                    None,
                    None,
                    None,
                )
                .ok()
            }
        } else {
            None
        };
        let t_window = t0.elapsed();
        let dpi = window::dpi_of_window(hwnd);
        let (w, h) = window::client_size(hwnd);
        let mut surface = Surface::new(gfx, hwnd, w, h, dpi)?;
        surface.set_label("taskbar");
        let t_surface = t0.elapsed();
        let t_backdrop = t0.elapsed();
        let mut t = Taskbar {
            hwnd,
            monitor,
            tray_notify,
            surface,
            appbar: None,
            rect: window::window_rect(hwnd),
            band: window::window_rect(hwnd),
            edge: cfg.taskbar.position,
            look: look_of(cfg, monitor),
            dpi,
            hover: Hit::Empty,
            pressed: None,
            swallow_release: false,
            tracking_mouse: false,
            topmost: true,
            pinned_icons: None,
            group_icons: Vec::new(),
            drag: None,
            clock: (String::new(), String::new()),
            clock_w: 0.0,
            clock_h: 0.0,
            last_layout: None,
            last_groups: Vec::new(),
            last_tray: Vec::new(),
            last_indicators: Vec::new(),
            tweens: Tweens::default(),
            shown_hover: Hit::Empty,
            shown_pressed: None,
            nav: None,
            // A rail starts at rest (the main one, along the top or bottom).
            collapsed: monitor.is_none() && look_of(cfg, monitor).style == TaskbarStyle::Rail && !cfg.taskbar.position.vertical(),
            painting_new_size: false,
            autohide: Default::default(),
        };
        t.apply_frame(cfg);
        t.update_clock(gfx, cfg);
        if monitor.is_none() {
            let ms = |d: std::time::Duration| d.as_secs_f64() * 1000.0;
            super::log::info(&format!(
                "taskbar steps (ms): window {:.0}, surface {:.0}, backdrop {:.0}, clock {:.0}",
                ms(t_window),
                ms(t_surface - t_window),
                ms(t_backdrop - t_surface),
                ms(t0.elapsed() - t_backdrop)
            ));
        }
        Ok(t)
    }

    pub fn register_appbar(&mut self, callback: u32) {
        self.appbar = Some(AppBar::register(self.hwnd, callback));
    }

    pub fn invalidate(&self) {
        shell::invalidate(self.hwnd);
    }

    /// The pointer is no longer over anything on the bar (it went out of sight).
    pub fn hover_off(&mut self) {
        if self.hover != Hit::Empty {
            self.hover = Hit::Empty;
            self.invalidate();
        }
        self.tracking_mouse = false;
    }

    /// A button is held down on the bar.
    pub fn is_pressed(&self) -> bool {
        self.pressed.is_some()
    }

    pub fn scale(&self) -> f32 {
        wex_win::gfx::ui_scale(self.dpi)
    }

    /// Bar-local DIPs to screen pixels.
    pub fn to_screen(&self, r: Rect) -> PxRect {
        let s = self.scale();
        PxRect::new(
            self.rect.left + (r.x * s).round() as i32,
            self.rect.top + (r.y * s).round() as i32,
            self.rect.left + (r.right() * s).round() as i32,
            self.rect.top + (r.bottom() * s).round() as i32,
        )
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

    pub fn is_topmost(&self) -> bool {
        self.topmost
    }

    /// The window's own blur and corners, for its style. A see-through
    /// strip (islands, lens, shelf) has neither: its parts draw their own
    /// glass, and Windows' blur and border would cover the whole strip.
    /// Only a dock, whose window is its glass, has round corners; no
    /// style has Windows' border round it.
    pub(super) fn apply_frame(&self, cfg: &Config) {
        let kind = if self.look.style.see_through() { wex_core::config::Backdrop::None } else { cfg.taskbar.backdrop };
        backdrop::apply(self.hwnd, kind, cfg.taskbar.background, cfg.theme.tokens.dark);
        if self.look.style == TaskbarStyle::Dock {
            backdrop::round_corners(self.hwnd, false);
        } else {
            backdrop::square_corners(self.hwnd);
        }
    }

    pub fn apply_config(&mut self, _gfx: &Gfx, cfg: &Config) {
        self.apply_frame(cfg);
        self.pinned_icons = None;
        self.clock_w = 0.0;
        self.invalidate();
    }

    /// Refresh the clock text. Returns true when it changed.
    pub fn update_clock(&mut self, gfx: &Gfx, cfg: &Config) -> bool {
        let hidden = !self.look.clock;
        let vertical = self.edge.vertical();
        let time = if hidden { String::new() } else { time_text(TIME_NOSECONDS) };
        let date = match (cfg.taskbar.show_date && !hidden, vertical) {
            (false, _) => String::new(),
            // A narrow bar: the day and the month's short name.
            (true, true) => date_text_as(&mat::month_day_picture().replace("MMMM", "MMM")),
            (true, false) => date_text(DATE_SHORTDATE),
        };
        let changed = self.clock != (time.clone(), date.clone());
        if changed || self.clock_w == 0.0 {
            let style = clock_style(cfg);
            let lines = clock_lines(&(time.clone(), date.clone()), vertical);
            self.clock_w = lines.iter().map(|l| gfx.measure(l, &style).0).fold(0.0, f32::max);
            let line_h = gfx.measure("0", &style).1.max(12.0);
            self.clock_h = lines.len() as f32 * (line_h + 1.0) + 8.0;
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

    fn icon_dip(&self, h: f32) -> f32 {
        (h * 0.5).clamp(16.0, 32.0).round()
    }

    /// Keep the `TrayNotifyWnd` child over the tray icons.
    fn place_tray_notify(&self, layout: &Layout) {
        let Some(child) = self.tray_notify else { return };
        // Around the chevron and the icons (a row, or a column down a side).
        let parts: Vec<Rect> = layout.tray_chevron.into_iter().chain(layout.tray.iter().copied()).collect();
        let r = match parts.first() {
            Some(f) => {
                let (x, y) = parts.iter().fold((f.x, f.y), |(x, y), r| (x.min(r.x), y.min(r.y)));
                let (rr, bb) = parts.iter().fold((f.right(), f.bottom()), |(a, b), r| (a.max(r.right()), b.max(r.bottom())));
                Rect::new(x, y, rr - x, bb - y)
            }
            None => Rect::new(layout.clock.x, layout.clock.y, 0.0, layout.clock.h),
        };
        let s = self.scale();
        unsafe {
            let _ = SetWindowPos(
                child,
                None,
                (r.x * s).round() as i32,
                (r.y * s).round() as i32,
                (r.w * s).round() as i32,
                (r.h * s).round() as i32,
                SWP_NOACTIVATE | SWP_NOZORDER,
            );
        }
    }
}

pub(super) fn time_text(flags: windows::Win32::Globalization::TIME_FORMAT_FLAGS) -> String {
    let mut buf = [0u16; 128];
    let n = unsafe { GetTimeFormatEx(PCWSTR::null(), flags, None, PCWSTR::null(), Some(&mut buf)) };
    from_wide(&buf[..(n.max(0) as usize).min(buf.len())])
}

fn date_text(flags: windows::Win32::Globalization::ENUM_DATE_FORMATS_FLAGS) -> String {
    let mut buf = [0u16; 128];
    let n = unsafe { GetDateFormatEx(PCWSTR::null(), flags, None, PCWSTR::null(), Some(&mut buf), PCWSTR::null()) };
    from_wide(&buf[..(n.max(0) as usize).min(buf.len())])
}

/// A date in a custom pattern ("d MMM").
fn date_text_as(pattern: &str) -> String {
    let mut buf = [0u16; 128];
    let fmt = wex_win::util::wide(pattern);
    let n = unsafe { GetDateFormatEx(PCWSTR::null(), Default::default(), None, PCWSTR(fmt.as_ptr()), Some(&mut buf), PCWSTR::null()) };
    from_wide(&buf[..(n.max(0) as usize).min(buf.len())])
}

/// The clock's lines: the time over the date, and on a vertical bar the
/// time's parts ("1:45", "PM") one under the other.
pub(super) fn clock_lines(clock: &(String, String), vertical: bool) -> Vec<String> {
    let mut out: Vec<String> = if vertical {
        clock.0.split_whitespace().map(str::to_owned).collect()
    } else if clock.0.is_empty() {
        Vec::new()
    } else {
        vec![clock.0.clone()]
    };
    if !clock.1.is_empty() {
        out.push(clock.1.clone());
    }
    out
}

fn clock_style(cfg: &Config) -> TextStyle {
    TextStyle::new(&cfg.theme.font_family, cfg.theme.font_size).align(Align::Center)
}

fn pt_dip(lp: LPARAM, scale: f32) -> Point {
    Point::new(x_of(lp) as f32 / scale, y_of(lp) as f32 / scale)
}

fn key_down(vk: windows::Win32::UI::Input::KeyboardAndMouse::VIRTUAL_KEY) -> bool {
    unsafe { GetKeyState(vk.0 as i32) < 0 }
}

pub(super) fn cursor_pos() -> (i32, i32) {
    let mut p = POINT::default();
    unsafe {
        let _ = GetCursorPos(&mut p);
    }
    (p.x, p.y)
}

impl Shell {
    /// The taskbar's buttons right now.
    pub fn groups(&self) -> Vec<Group> {
        let groups = taskbar::build_pinned(&self.model, &self.pins, self.cfg.taskbar.combine);
        let mode = self.cfg.taskbar.buttons_on;
        if mode == taskbar::ButtonsOn::All || !self.has_secondary_bars() {
            return groups;
        }
        let here = self.taskbar.monitor.map(|m| m.bounds);
        let main = here.is_none();
        taskbar::filter_groups(groups, |w| taskbar::shows_window(mode, main, self.window_bar_monitor(w) == here))
    }

    fn tray_visible(&self) -> Vec<usize> {
        if self.tray_enabled() && self.taskbar.monitor.is_none() {
            self.tray.model.visible()
        } else {
            Vec::new()
        }
    }

    pub(super) fn indicator_views(&self) -> Vec<IndicatorView> {
        if self.taskbar.monitor.is_some() {
            return Vec::new();
        }
        let mut v = self.hardware_views();
        v.extend(self.indicators.as_ref().map(|i| i.views(&self.cfg.taskbar.indicators)).unwrap_or_default());
        // The drop shelf's button, while it holds something.
        let n = self.shelf_model.as_ref().map(|s| s.items.len()).unwrap_or(0);
        if n > 0 && self.cfg.tools.hotkeys {
            v.insert(
                0,
                IndicatorView {
                    kind: Indicator::Shelf,
                    content: super::indicators::Content::Symbol(wex_core::symbols::SHELVES),
                    tooltip: if n == 1 {
                        tr("Drop shelf: 1 item (Win+Shift+D)").to_owned()
                    } else {
                        tr_fmt("Drop shelf: {n} items (Win+Shift+D)", &[("n", &n)])
                    },
                    dim: self.shelf.is_none(),
                    width: super::indicators::GLYPH_W,
                },
            );
        }
        v
    }

    /// The main taskbar shows the weather in an island of its own.
    pub fn taskbar_shows_weather(&self) -> bool {
        let style = self.taskbar.look.style;
        matches!(style, TaskbarStyle::Islands | TaskbarStyle::Lens | TaskbarStyle::Shelf)
            && !self.taskbar.collapsed
            && self.weather_lines().is_some()
    }

    /// The shelf's clock: the time, big, over the date and the weather.
    fn shelf_clock_width(&self) -> f32 {
        let clock = &self.taskbar.clock;
        if clock.0.is_empty() {
            return 0.0;
        }
        let f = &self.cfg.theme.font_family;
        let weather = if self.taskbar.monitor.is_none() { self.weather_lines() } else { None };
        let date = shelf_date_line(clock, weather.as_ref());
        let (tw, _) = self.gfx.measure(&clock.0, &mat::text(f, wex_core::design::ty::SUBTITLE, Weight::Medium));
        let (dw, _) = self.gfx.measure(&date, &mat::text(f, wex_core::design::ty::CAPTION, Weight::Normal));
        tw.max(dw).ceil() + 4.0
    }

    fn layout_input(&self, groups: &[Group], tray: usize, views: &[IndicatorView], w: f32, h: f32) -> LayoutInput {
        let tc = &self.cfg.taskbar;
        let look = self.taskbar.look;
        let dock = look.style == TaskbarStyle::Dock;
        let islands = look.style == TaskbarStyle::Islands;
        let lens = look.style == TaskbarStyle::Lens;
        let shelf = look.style == TaskbarStyle::Shelf;
        let rail = look.style == TaskbarStyle::Rail;
        let f = &self.cfg.theme.font_family;
        let weather_width = match (islands || lens, self.taskbar.monitor.is_none(), self.weather_lines()) {
            // The lens shows the temperature alone.
            (true, true, Some((a, _, _))) if lens => {
                self.gfx.measure(&lens_temp(&a), &mat::text(f, wex_core::design::ty::BODY, Weight::Medium)).0.ceil() + 2.0
            }
            (true, true, Some((a, b, _))) => {
                let (wa, _) = self.gfx.measure(&a, &mat::text(f, wex_core::design::ty::BODY, Weight::Medium));
                let (wb, _) = self.gfx.measure(&b, &mat::text(f, wex_core::design::ty::CAPTION, Weight::Normal));
                wa.max(wb).ceil() + 2.0
            }
            _ => 0.0,
        };
        let edge = self.taskbar.edge;
        // The shelf's clock is bigger, and its date line carries the weather.
        let clock_width = if shelf && !edge.vertical() { self.shelf_clock_width() } else { self.taskbar.clock_w };
        LayoutInput {
            width: w,
            height: h,
            buttons: groups.iter().map(|g| !g.windows.is_empty()).collect(),
            tray_icons: tray,
            indicators: views.iter().map(|v| v.width).collect(),
            clock_width,
            // The rail names its running apps.
            show_labels: (tc.show_labels || rail) && !dock && !edge.vertical(),
            button_min_width: tc.button_min_width,
            button_max_width: tc.button_max_width,
            center: look.alignment == TaskbarAlign::Center && !dock,
            search: look.search_button,
            dock,
            islands,
            lens,
            shelf,
            weather_width,
            margin: tc.dock_margin.max(0.0),
            top: edge.near(),
            vertical: edge.vertical(),
            clock_height: self.taskbar.clock_h,
            meters_len: wex_core::tbtools::capsule_len(self.taskbar_meter_kinds().len(), edge.vertical()),
        }
    }

    /// The length in pixels a dock needs along its edge for what it shows
    /// right now (its width, or its height on a vertical edge).
    fn dock_width_px(&self) -> i32 {
        let s = self.taskbar.scale();
        let h = self.cfg.taskbar.height;
        let (w, h) = if self.taskbar.edge.vertical() { (h, 0.0) } else { (0.0, h) };
        let input = self.layout_input(&self.groups(), self.tray_visible().len(), &self.indicator_views(), w, h);
        (taskbar::natural_length(&input) * s).ceil() as i32
    }

    fn compute_layout(&self, groups: &[Group], tray: usize, views: &[IndicatorView]) -> Layout {
        let (w, h) = self.taskbar.size_dip();
        let l = taskbar::layout(&self.layout_input(groups, tray, views, w, h));
        // Right to left: Start at the right end, the clock at the left.
        if self.cfg.theme.rtl {
            l.mirrored(w)
        } else {
            l
        }
    }

    /// The current layout (for code that runs between frames).
    pub fn current_layout(&self) -> Layout {
        self.compute_layout(&self.groups(), self.tray_visible().len(), &self.indicator_views())
    }

    /// Screen rect of the button that holds window `id`, from the last frame.
    pub fn button_screen_rect(&self, id: WindowId) -> Option<PxRect> {
        let i = taskbar::group_of(&self.taskbar.last_groups, id)?;
        self.button_rect(i)
    }

    /// Screen rect of button `i` of the last frame.
    pub fn button_rect(&self, i: usize) -> Option<PxRect> {
        let r = *self.taskbar.last_layout.as_ref()?.buttons.get(i)?;
        Some(self.taskbar.to_screen(r))
    }

    /// Place the taskbar on its monitor (the primary one for the main
    /// taskbar) and reserve its space.
    pub fn position_taskbar(&mut self) {
        self.place_taskbar(true);
    }

    /// `work_areas`: also re-reserve the screen edge (not needed when only a
    /// dock's width changed: its strip stays the same).
    pub(super) fn place_taskbar(&mut self, work_areas: bool) {
        let mon = match self.taskbar.monitor {
            Some(bm) => {
                let dpi = window::all_monitors()
                    .into_iter()
                    .find(|m| m.bounds == bm.bounds)
                    .or_else(window::primary_monitor)
                    .map(|m| m.dpi)
                    .unwrap_or(96);
                window::MonitorInfo { handle: Default::default(), bounds: bm.bounds, work: bm.work, dpi, primary: false }
            }
            None => {
                let Some(m) = window::primary_monitor() else { return };
                m
            }
        };
        // The main taskbar takes the main settings; another monitor's may
        // have its own (a stand-in monitor is called "SIMULATED").
        let look = look_of(&self.cfg, self.taskbar.monitor);
        if look.clock != self.taskbar.look.clock {
            self.taskbar.clock_w = 0.0;
        }
        let restyled = look.style != self.taskbar.look.style;
        self.taskbar.look = look;
        if restyled {
            self.taskbar.apply_frame(&self.cfg);
            self.taskbar.tweens.clear();
            // A rail starts at rest; another style starts up.
            self.taskbar.collapsed = look.style == TaskbarStyle::Rail && self.taskbar.monitor.is_none();
        }
        let dock = look.style == TaskbarStyle::Dock;
        let edge = look.edge;
        if edge.vertical() != self.taskbar.edge.vertical() {
            self.taskbar.clock_w = 0.0;
        }
        self.taskbar.edge = edge;
        self.taskbar.dpi = mon.dpi;
        let s = self.taskbar.scale();
        let thickness = (self.cfg.taskbar.height * s).round() as i32;
        let floats = matches!(look.style, TaskbarStyle::Dock | TaskbarStyle::Islands | TaskbarStyle::Lens);
        let margin = if floats { (self.cfg.taskbar.dock_margin.max(0.0) * s).round() as i32 } else { 0 };
        let b = mon.bounds;
        // Surface mode: the main taskbar keeps only a thin strip of the
        // screen, and comes up over the apps when expanded.
        let collapsible = self.taskbar.monitor.is_none() && self.taskbar_collapsible_as(look.style) && !edge.vertical();
        if !collapsible {
            self.taskbar.collapsed = false;
        }
        // Auto-hide: none of the screen is kept, and windows get it all.
        let auto = self.autohide_wanted(collapsible);
        let reserve = if collapsible {
            (super::surface::collapsed_h(look.style) * s).round() as i32
        } else if auto {
            0
        } else {
            thickness + margin
        };
        let band = match &self.taskbar.appbar {
            Some(ab) => ab.place(edge, b, reserve),
            None => taskbar::band_of(b, edge, reserve),
        };
        let full = taskbar::band_of(band, edge, thickness + margin);
        // The dock's width depends on the clock's, so measure that first.
        self.taskbar.clock_w = 0.0;
        self.taskbar.update_clock(&self.gfx, &self.cfg);
        let rect = if self.taskbar.collapsed {
            band
        } else if dock {
            let along = if edge.vertical() { full.height() } else { full.width() };
            let len = self.dock_width_px().min(along - 2 * margin).max(thickness);
            taskbar::dock_rect(full, edge, len, thickness, margin)
        } else {
            full
        };
        self.taskbar.band = band;
        self.taskbar.rect = rect;
        let show = self.autohide_placed(auto, b);
        let sliding = self.autohide_sliding();
        // A new size empties the surface (its buffers are made again), and the
        // window would show that until the next paint: when a style changes,
        // other surfaces restyle first and the bar is blank for a frame or two.
        // So the new size is drawn before the window takes it, back to back
        // with the resize; the window then moves in the same frame.
        let resized = self.taskbar.surface.would_resize(rect.width() as u32, rect.height() as u32, self.taskbar.dpi);
        if let Err(e) = self.taskbar.surface.resize(rect.width() as u32, rect.height() as u32, self.taskbar.dpi) {
            self.render_failed("taskbar resize", &e);
        }
        let painted = resized && !self.taskbar.painting_new_size;
        if painted {
            // A dock's paint may place the bar again (its width follows what it
            // shows); that inner placing then paints without coming back here.
            self.taskbar.painting_new_size = true;
            self.paint_taskbar();
            self.taskbar.painting_new_size = false;
        }
        let tb = &mut self.taskbar;
        unsafe {
            let after = if tb.topmost { HWND_TOPMOST } else { HWND_NOTOPMOST };
            if sliding {
                // The slide has the window; only its size follows now.
                let _ = SetWindowPos(tb.hwnd, None, 0, 0, rect.width(), rect.height(), SWP_NOACTIVATE | SWP_NOMOVE | SWP_NOZORDER);
            } else {
                let vis = if show { SWP_SHOWWINDOW } else { SWP_HIDEWINDOW };
                let _ = SetWindowPos(tb.hwnd, Some(after), rect.left, rect.top, rect.width(), rect.height(), SWP_NOACTIVATE | vis);
            }
        }
        if work_areas {
            self.apply_work_areas();
        }
        self.autohide_sync_strips();
        if !painted {
            self.taskbar.invalidate();
        }
    }

    /// Wake up at the next minute boundary to update the clock.
    pub fn schedule_clock(&mut self) {
        let st = unsafe { windows::Win32::System::SystemInformation::GetLocalTime() };
        let ms = ms_until_next_minute(st.wSecond as u32, st.wMilliseconds as u32);
        unsafe { SetTimer(Some(self.taskbar.hwnd), TIMER_CLOCK, ms, None) };
    }

    fn pinned_icons(&mut self, px: u32) {
        if self.taskbar.pinned_icons.as_ref().is_some_and(|(made, _)| *made == px) {
            return;
        }
        let icon = |a: &wex_core::config::PinnedApp| icons::file_icon(&self.gfx, a.icon.as_deref().unwrap_or(&a.command), px);
        let pinned = &self.cfg.taskbar.pinned;
        // A group's button shows its first four apps, small.
        let small = (px / 2).max(16);
        let small_icon = |a: &wex_core::config::PinnedApp| icons::file_icon(&self.gfx, a.icon.as_deref().unwrap_or(&a.command), small);
        let group_icons = pinned.iter().map(|p| p.group.iter().take(4).map(small_icon).collect()).collect();
        let icons = pinned.iter().map(|p| if p.group.is_empty() { icon(p) } else { None }).collect();
        self.taskbar.pinned_icons = Some((px, icons));
        self.taskbar.group_icons = group_icons;
    }

    /// The pixel size app icons are drawn at, so they are made at it: the
    /// islands draw a picture at `mat::PICTURE_IN_48` of its button, the
    /// other styles at `icon_dip`.
    fn app_icon_px(&self, layout: &Layout) -> u32 {
        let dip = match layout.buttons.first() {
            Some(b) if self.taskbar.look.style == TaskbarStyle::Islands => (b.h * mat::PICTURE_IN_48 / 48.0).round(),
            _ => self.taskbar.icon_dip(layout.launcher.h),
        };
        (dip * self.taskbar.scale()).round() as u32
    }

    pub(super) fn window_icon(&mut self, id: WindowId, px: u32) -> Option<ID2D1Bitmap1> {
        if let Some(cached) = self.icons.get(&(id, px)) {
            return cached.clone();
        }
        let icon = icons::window_icon(&self.gfx, tracker::hwnd_of(id), px);
        self.icons.insert((id, px), icon.clone());
        icon
    }

    /// What a button is called: its window's title, or the app's name when
    /// it holds several windows (or none).
    pub fn group_label(&mut self, g: &Group) -> String {
        if let [one] = g.windows.as_slice() {
            return self.model.get(*one).map(|i| i.title.clone()).unwrap_or_default();
        }
        self.group_name(g)
    }

    /// The app's name: the pinned name, else the executable's description.
    pub fn group_name(&mut self, g: &Group) -> String {
        if let Some(app) = g.pinned.and_then(|p| self.cfg.taskbar.pinned.get(p)) {
            return app.name.clone();
        }
        let exe = g.windows.iter().find_map(|w| self.window_apps.get(w).and_then(|a| a.exe.clone()));
        match exe {
            Some(exe) => self.app_names.name_for_exe(&exe),
            None => g.windows.first().and_then(|w| self.model.get(*w)).map(|i| i.title.clone()).unwrap_or_default(),
        }
    }

    pub fn paint_taskbar(&mut self) {
        let t0 = Instant::now();
        shell::validate_paint(self.taskbar.hwnd);
        if self.taskbar.collapsed {
            return self.paint_collapsed_taskbar();
        }
        // A dock grows and shrinks with what it shows.
        if self.taskbar.look.style == TaskbarStyle::Dock {
            let margin = (self.cfg.taskbar.dock_margin.max(0.0) * self.taskbar.scale()).round() as i32;
            let (r, band) = (self.taskbar.rect, self.taskbar.band);
            let (thickness, len, along) =
                if self.taskbar.edge.vertical() { (r.width(), r.height(), band.height()) } else { (r.height(), r.width(), band.width()) };
            let want = self.dock_width_px().min(along - 2 * margin).max(thickness);
            if (want - len).abs() > 1 && want > 0 {
                self.place_taskbar(false);
                return;
            }
        }
        let groups = self.groups();
        let tray_visible = self.tray_visible();
        let views = self.indicator_views();
        let layout = self.compute_layout(&groups, tray_visible.len(), &views);
        let h = layout.launcher.h;
        let icon = self.taskbar.icon_dip(h);
        let icon_px = self.app_icon_px(&layout);
        self.pinned_icons(icon_px);
        // Fetch icons and labels before borrowing the surface for drawing.
        let shown = &groups[..layout.buttons.len()];
        let pinned_icons = self.taskbar.pinned_icons.clone().map(|(_, v)| v).unwrap_or_default();
        let button_icons: Vec<Option<ID2D1Bitmap1>> = shown
            .iter()
            .map(|g| match g.pinned.and_then(|p| pinned_icons.get(p).cloned().flatten()) {
                Some(b) => Some(b),
                None => g.windows.first().and_then(|&w| self.window_icon(w, icon_px)),
            })
            .collect();
        let labels: Vec<String> = shown.iter().map(|g| self.group_label(g)).collect();
        let tray_icons: Vec<(Option<ID2D1Bitmap1>, String)> = tray_visible
            .iter()
            .take(layout.tray.len())
            .map(|&i| {
                let ic = &self.tray.model.icons()[i];
                (self.tray_bitmap(ic.hwnd, ic.uid), ic.tip.clone())
            })
            .collect();
        let glyph_font = self.indicators.as_ref().map(|i| i.glyph_font.clone()).unwrap_or_else(|| "Segoe MDL2 Assets".into());
        let style = self.taskbar.look.style;
        // Islands, the lens and the shelf draw apps as marks (see `mat::app`).
        let islands = matches!(style, TaskbarStyle::Islands | TaskbarStyle::Lens | TaskbarStyle::Shelf);
        let rail = style == TaskbarStyle::Rail;
        let (marks, keys): (Vec<Mark>, Vec<String>) = if islands || rail {
            let symbols_on = self.cfg.theme.app_icons == wex_core::config::AppIcons::Symbols;
            shown
                .iter()
                .enumerate()
                .map(|(i, g)| {
                    let name = self.group_name(g);
                    let target =
                        g.pinned.and_then(|p| self.cfg.taskbar.pinned.get(p)).map(|a| a.command.clone()).unwrap_or_else(|| g.app.clone());
                    {
                        // Keyed by name, so an app has the same shape and colour in Start.
                        let key = name.to_lowercase();
                        (mat::mark(symbols_on, &name, &target, button_icons.get(i).cloned().flatten()), key)
                    }
                })
                .unzip()
        } else {
            Default::default()
        };
        let weather = if islands && self.taskbar.monitor.is_none() { self.weather_lines() } else { None };
        let center_open = self.center_is_open();
        let animations = self.animations;
        let meter_kinds = self.taskbar_meter_kinds();
        let meters = &self.wdata.meters;
        // A group's button: its first four apps' icons and names.
        let quads: Vec<Option<Quad>> = shown
            .iter()
            .map(|g| {
                let p = g.pinned?;
                let e = self.cfg.taskbar.pinned.get(p).filter(|e| e.kind() == wex_core::config::PinKind::Group)?;
                Some((
                    self.taskbar.group_icons.get(p).cloned().unwrap_or_default(),
                    e.group.iter().take(4).map(|a| a.name.clone()).collect(),
                ))
            })
            .collect();
        let drag = self.drag_view();
        // Progress on a button (the download manager's, or any app's through
        // ITaskbarList3), and an app's overlay badge.
        let now = mat::now();
        let bars: Vec<Option<Bar>> = shown.iter().map(|g| g.windows.iter().find_map(|&w| self.button_bar(w, now))).collect();
        let badges: Vec<Option<ID2D1Bitmap1>> = shown.iter().map(|g| g.windows.iter().find_map(|&w| self.button_badge(w))).collect();
        let t_now = now;

        let cfg = &self.cfg;
        let model = &self.model;
        let tb = &mut self.taskbar;
        let (w, bar_h) = tb.size_dip();
        // The keyboard's ring (Win+T, Win+B): the accent, round the item.
        let ring = tb.nav.and_then(|f| f.hit(&layout)).and_then(|h| layout.hit_rect(h));
        let ring_color = cfg.theme.accent;
        let draw_ring = move |p: &mut Painter| {
            if let Some(r) = ring {
                let r = Rect::new(r.x + 1.0, r.y + 1.0, r.w - 2.0, r.h - 2.0);
                p.stroke_round(r, wex_core::design::shape::SMALL.min(r.h / 2.0), ring_color, 2.0);
            }
        };
        let hover = tb.nav.and_then(|f| f.hit(&layout)).unwrap_or(tb.hover);
        let pressed = tb.pressed.map(|(h, _)| h);
        let start_open = self.start.as_ref().is_some_and(|s| s.visible);
        let clock = tb.clock.clone();
        let edge = tb.edge;
        let unread = self.quick.unread;
        let focus = self.quick.focus;
        let theme = &cfg.theme;
        let tc = &cfg.taskbar;
        let radius = theme.corner_radius;
        let label = TextStyle::new(&theme.font_family, theme.font_size);
        let overflow_count = groups.len().saturating_sub(layout.buttons.len());

        let state_bg = |hit: Hit| {
            if pressed == Some(hit) {
                Some(tc.item_active)
            } else if hover == hit && hit != Hit::Empty {
                Some(tc.item_hover)
            } else {
                None
            }
        };

        let dock = tb.look.style == TaskbarStyle::Dock;
        let mut moving = false;
        let result = if islands {
            let now = mat::now();
            // Hover lifts and presses squeeze, with springs.
            let (secs, ease, out) = mat::hover_motion(animations);
            if tb.shown_hover != hover {
                tb.tweens.toward(hit_key(tb.shown_hover), now, 1.0, 0.0, secs, out);
                tb.tweens.toward(hit_key(hover), now, 0.0, 1.0, secs, ease);
                tb.shown_hover = hover;
            }
            if tb.shown_pressed != pressed {
                if let Some(h) = tb.shown_pressed {
                    tb.tweens.toward(PRESS + hit_key(h), now, 1.0, 0.0, secs, ease);
                }
                if let Some(h) = pressed {
                    tb.tweens.toward(PRESS + hit_key(h), now, 0.0, 1.0, secs * 0.6, if animations { Easing::Standard } else { ease });
                }
                tb.shown_pressed = pressed;
            }
            tb.tweens.toward(START_OPEN, now, 0.0, if start_open { 1.0 } else { 0.0 }, 0.3, if animations { Easing::SPRING } else { ease });
            // The lens's glow under the app in front glides to the next one.
            let glow = match (style, shown.iter().position(|g| g.is_active(model)).and_then(|i| layout.buttons.get(i))) {
                (TaskbarStyle::Lens, Some(r)) if !edge.vertical() => {
                    let x = r.x + r.w / 2.0;
                    let (secs, ease) = if animations { (0.42, Easing::SPRING) } else { (0.0, Easing::Standard) };
                    tb.tweens.toward(GLOW_X, now, x, x, secs, ease);
                    Some(tb.tweens.get(GLOW_X, now, x))
                }
                _ => None,
            };
            let lift = |h: Hit| tb.tweens.get(hit_key(h), now, 0.0).max(0.0);
            let squeeze = |h: Hit| tb.tweens.get(PRESS + hit_key(h), now, 0.0).clamp(0.0, 1.0);
            let view = Islands {
                layout: &layout,
                groups: shown,
                marks: &marks,
                keys: &keys,
                model,
                cfg,
                tray_icons: &tray_icons,
                views: &views,
                glyph_font: &glyph_font,
                clock: &clock,
                edge,
                unread,
                focus,
                weather: weather.as_ref(),
                start_open: tb.tweens.get(START_OPEN, now, 0.0),
                center_open,
                overflow_count,
                lift: &lift,
                squeeze: &squeeze,
                meter_kinds: &meter_kinds,
                meters,
                quads: &quads,
                drag: drag.as_ref(),
                bars: &bars,
                badges: &badges,
                now: t_now,
                style,
                size: (w, bar_h),
                glow,
            };
            let r = tb.surface.draw(|p| {
                if style == TaskbarStyle::Shelf {
                    paint_shelf(p, &view);
                } else {
                    paint_islands(p, &view);
                }
                draw_ring(p);
            });
            moving = tb.tweens.running(now);
            r
        } else {
            tb.surface.draw(|p: &mut Painter| {
                let t = &theme.tokens;
                if dock {
                    p.glass(Rect::new(0.0, 0.0, w, bar_h), 8.0, tc.background, t.rim, t.stroke, t.sheen);
                } else {
                    // Glass across the screen: lit along the edge that faces the desktop.
                    let bar = Rect::new(0.0, 0.0, w, bar_h);
                    p.backdrop(bar, 0.0);
                    p.fill_rect(bar, tc.background);
                    let (lit, clear) = (wex_core::Color::WHITE.with_alpha(t.sheen), wex_core::Color::WHITE.with_alpha(0.0));
                    match edge {
                        Edge::Bottom => {
                            p.fill_round_gradient(bar, 0.0, 0.0, bar_h, lit, clear);
                            p.line(0.0, 0.5, w, 0.5, t.rim, 1.0);
                        }
                        Edge::Top => {
                            p.fill_round_gradient(bar, 0.0, 0.0, bar_h, clear, lit);
                            p.line(0.0, bar_h - 0.5, w, bar_h - 0.5, t.rim, 1.0);
                        }
                        // Down a side: the rim along the edge facing the desktop.
                        Edge::Left => p.line(w - 0.5, 0.0, w - 0.5, bar_h, t.rim, 1.0),
                        Edge::Right => p.line(0.5, 0.0, 0.5, bar_h, t.rim, 1.0),
                    }
                }

                // Launcher: our ring with its accent dot.
                let l = layout.launcher;
                if let Some(bg) = state_bg(Hit::Launcher).or(start_open.then_some(tc.item_hover)) {
                    p.fill_round(l, radius, bg);
                }
                let mark = (icon * 1.3).round();
                let mr = Rect::new((l.x + (l.w - mark) / 2.0).round(), (l.y + (l.h - mark) / 2.0).round(), mark, mark);
                mat::ring_mark(p, mr, theme.foreground, theme.accent, tc.background.with_alpha(1.0));

                if let Some(sr) = layout.search {
                    if let Some(bg) = state_bg(Hit::Search) {
                        p.fill_round(sr, radius, bg);
                    }
                    let st = TextStyle::new(&glyph_font, (icon * 0.7).round()).align(Align::Center);
                    p.text("\u{E721}", sr, &st, theme.foreground);
                }

                for (i, (g, r)) in shown.iter().zip(&layout.buttons).enumerate() {
                    let active = g.is_active(model);
                    let bg = if g.is_flashing(model) {
                        Some(tc.item_flash)
                    } else if active {
                        Some(if pressed == Some(Hit::Button(i)) { tc.item_hover } else { tc.item_active })
                    } else {
                        state_bg(Hit::Button(i))
                    };
                    if let Some(bg) = bg {
                        p.fill_round(*r, radius, bg);
                    }
                    let running = !g.windows.is_empty();
                    let labelled = running && (tc.show_labels || rail) && r.w >= h * 1.6;
                    let ix = if labelled { r.x + 10.0 } else { r.x + (r.w - icon) / 2.0 };
                    let ir = Rect::new(ix.round(), (r.y + (r.h - icon) / 2.0).round(), icon, icon);
                    let dim = g.all_minimized(model);
                    let quad = quads.get(i).and_then(|q| q.as_ref());
                    match (quad, button_icons.get(i).cloned().flatten()) {
                        (Some((icons, names)), _) => super::tbgroups::paint_quad(
                            p,
                            Rect::new((ir.x + ir.w / 2.0 - r.h / 2.0).round(), r.y, r.h, r.h),
                            icons,
                            names,
                            &theme.tokens,
                            &theme.font_family,
                            if dim { 0.75 } else { 1.0 },
                        ),
                        (None, Some(bmp)) => p.icon(&bmp, ir, if dim { 0.75 } else { 1.0 }),
                        (None, None) => letter_icon(p, ir, &labels[i], cfg),
                    }
                    if g.windows.len() > 1 || (quad.is_some() && !g.windows.is_empty()) {
                        // Window count badge on the icon's corner.
                        let (bx, by) = (ir.right() - 1.0, ir.bottom() - 1.0);
                        p.fill_circle(bx, by, 7.0, tc.background.with_alpha(1.0));
                        p.fill_circle(bx, by, 6.0, theme.accent);
                        let st = TextStyle::new(&theme.font_family, 8.5).align(Align::Center).weight(Weight::Bold);
                        let n = g.windows.len().min(99).to_string();
                        p.text(&n, Rect::new(bx - 7.0, by - 6.5, 14.0, 13.0), &st, super::flyout::on_color(theme.accent));
                    }
                    if labelled {
                        let tr = Rect::new(ir.right() + 8.0, r.y, r.right() - ir.right() - 16.0, r.h);
                        p.text(&labels[i], tr, &label, if dim { theme.foreground_dim } else { theme.foreground });
                    }
                    if running && rail && !edge.vertical() {
                        // The rail: a line under the button in the app's colour.
                        let c = keys.get(i).map(|k| mat::tint_of(t, k).fill).unwrap_or(tc.indicator);
                        let (inset, th) = if active { (8.0, 3.0) } else { (12.0, 2.0) };
                        let y = if edge == Edge::Top { r.y + 1.0 } else { r.bottom() - th - 1.0 };
                        p.fill_round(
                            Rect::new(r.x + inset, y, r.w - 2.0 * inset, th),
                            th / 2.0,
                            if active { c } else { c.with_alpha(0.6) },
                        );
                    } else if running {
                        // Running indicator: a dot (a short accent pill when active), or a dash.
                        let (iw, ih, color) = match (tc.indicator_style, active) {
                            (IndicatorStyle::Dot, true) => (12.0, 4.0, tc.indicator),
                            (IndicatorStyle::Dot, false) => (4.0, 4.0, theme.foreground_dim),
                            (IndicatorStyle::Line, true) => (16.0, 3.0, tc.indicator),
                            (IndicatorStyle::Line, false) => (6.0, 3.0, theme.foreground_dim),
                        };
                        // On the button's side that faces the screen edge.
                        let mark = match edge {
                            Edge::Bottom => Rect::new((r.x + (r.w - iw) / 2.0).round(), r.bottom() - ih - 0.5, iw, ih),
                            Edge::Top => Rect::new((r.x + (r.w - iw) / 2.0).round(), r.y + 0.5, iw, ih),
                            Edge::Left => Rect::new(r.x + 0.5, (r.y + (r.h - iw) / 2.0).round(), ih, iw),
                            Edge::Right => Rect::new(r.right() - ih - 0.5, (r.y + (r.h - iw) / 2.0).round(), ih, iw),
                        };
                        p.fill_round(mark, ih / 2.0, color);
                    }
                    if let Some(Some(b)) = bars.get(i) {
                        paint_button_bar(p, *r, edge, b, &theme.tokens, tc.indicator, t_now);
                    }
                    if let Some(Some(bmp)) = badges.get(i) {
                        paint_badge(p, ir, bmp, tc.background.with_alpha(1.0));
                    }
                }

                if let Some(v) = &drag {
                    super::tbgroups::paint_drag(p, &layout, v, edge.vertical(), &theme.tokens);
                }

                if let Some(o) = layout.overflow {
                    if let Some(bg) = state_bg(Hit::Overflow) {
                        p.fill_round(o, radius, bg);
                    }
                    let st = label.clone().align(Align::Center).weight(Weight::SemiBold);
                    p.text(&format!("+{overflow_count}"), o, &st, theme.foreground);
                }

                let glyph = TextStyle::new(&glyph_font, 15.0).align(Align::Center);
                if let Some(c) = layout.tray_chevron {
                    if let Some(bg) = state_bg(Hit::TrayChevron) {
                        p.fill_round(c, radius, bg);
                    }
                    p.text("\u{E70E}", c, &TextStyle::new(&glyph_font, 11.0).align(Align::Center), theme.foreground);
                }
                for (slot, r) in layout.tray.iter().enumerate() {
                    if let Some(bg) = state_bg(Hit::Tray(slot)) {
                        p.fill_round(*r, radius, bg);
                    }
                    let ir = Rect::new((r.x + (r.w - 16.0) / 2.0).round(), (r.y + (r.h - 16.0) / 2.0).round(), 16.0, 16.0);
                    match tray_icons.get(slot) {
                        Some((Some(bmp), _)) => p.icon(bmp, ir, 1.0),
                        Some((None, tip)) => letter_icon(p, ir, tip, cfg),
                        None => {}
                    }
                }
                for (i, (v, r)) in views.iter().zip(&layout.indicators).enumerate() {
                    if let Some(bg) = state_bg(Hit::Indicator(i)) {
                        p.fill_round(*r, radius, bg);
                    }
                    let fg = if v.dim { theme.foreground_dim } else { theme.foreground };
                    match &v.content {
                        Content::Glyph(c) => p.text(&c.to_string(), *r, &glyph, fg),
                        Content::Symbol(c) => p.text(&c.to_string(), *r, &wex_win::calm::sym(16.0).align(Align::Center), fg),
                        Content::Lines(a, b) => {
                            let st =
                                TextStyle::new(&theme.font_family, wex_core::design::ty::snap(theme.font_size - 1.0)).align(Align::Center);
                            let half = r.h / 2.0;
                            p.text(a, Rect::new(r.x, r.y + 3.0, r.w, half - 3.0), &st, fg);
                            p.text(b, Rect::new(r.x, r.y + half, r.w, half - 3.0), &st, fg);
                        }
                    }
                }

                let c = layout.clock;
                if let Some(bg) = state_bg(Hit::Clock) {
                    p.fill_round(c, radius, bg);
                }
                let cs = clock_style(cfg);
                let lines = clock_lines(&clock, edge.vertical());
                if lines.len() == 1 {
                    p.text(&lines[0], c, &cs, theme.foreground);
                } else if !lines.is_empty() {
                    let row = (c.h - 4.0) / lines.len() as f32;
                    for (k, line) in lines.iter().enumerate() {
                        p.text(line, Rect::new(c.x, c.y + 2.0 + k as f32 * row, c.w, row), &cs, theme.foreground);
                    }
                }
                // Unread notifications: a count in the clock's corner (a moon with focus on).
                if unread > 0 || focus {
                    let (bx, by) = (c.right() - 10.0, c.y + 9.0);
                    if focus {
                        p.text(
                            "\u{E708}",
                            Rect::new(bx - 7.0, by - 7.0, 14.0, 14.0),
                            &TextStyle::new(&glyph.family, 9.0).align(Align::Center),
                            theme.foreground_dim,
                        );
                    } else {
                        let label = if unread > 9 { "9+".to_owned() } else { unread.to_string() };
                        let rw = if unread > 9 { 18.0 } else { 14.0 };
                        p.fill_round(Rect::new(bx - rw / 2.0, by - 7.0, rw, 14.0), 7.0, theme.accent);
                        let st = TextStyle::new(&theme.font_family, 9.0).align(Align::Center);
                        p.text(&label, Rect::new(bx - rw / 2.0, by - 7.0, rw, 14.0), &st, super::flyout::on_color(theme.accent));
                    }
                }

                if let Some(mr) = layout.meters {
                    let hovered = if hover == Hit::Meters { 1.0 } else { 0.0 };
                    super::tbmeters::paint(p, mr, &meter_kinds, meters, t, &theme.font_family, edge.vertical(), true, hovered);
                }

                let sd = layout.show_desktop;
                if sd.w > 0.0 {
                    if let Some(bg) = state_bg(Hit::ShowDesktop) {
                        p.fill_rect(sd, bg);
                    }
                    if edge.vertical() {
                        p.line(w * 0.3, sd.y + 0.5, w * 0.7, sd.y + 0.5, theme.menu_border, 1.0);
                    } else {
                        p.line(sd.x + 0.5, bar_h * 0.3, sd.x + 0.5, bar_h * 0.7, theme.menu_border, 1.0);
                    }
                }
                draw_ring(p);
            })
        };
        if moving {
            // Keep drawing frames (each waits for the display) until it settles.
            shell::invalidate(self.taskbar.hwnd);
        }
        // A bar whose end isn't known keeps moving, for as long as the app
        // says so: on a timer, not by drawing again from here, which would
        // keep a paint always waiting and starve every timer on this thread.
        let busy = self.animations && bars.iter().any(|b| b.is_some_and(|b| b.fraction.is_none()));
        unsafe {
            if busy {
                SetTimer(Some(self.taskbar.hwnd), TIMER_BUSY_BAR, 33, None);
            } else {
                let _ = KillTimer(Some(self.taskbar.hwnd), TIMER_BUSY_BAR);
            }
        }
        self.taskbar.place_tray_notify(&layout);
        self.taskbar.last_layout = Some(layout);
        self.taskbar.last_groups = groups;
        self.taskbar.last_tray = tray_visible;
        self.taskbar.last_indicators = views;
        if self.taskbar.monitor.is_none() {
            self.bars_model_changed();
        }
        match result {
            Ok(()) => self.record_paint(t0),
            Err(e) => self.render_failed("taskbar", &e),
        }
    }

    fn track_mouse(&mut self, hwnd: HWND, hover: bool) {
        let mut flags = TME_LEAVE;
        if hover {
            flags |= TME_HOVER;
        }
        let mut tme =
            TRACKMOUSEEVENT { cbSize: std::mem::size_of::<TRACKMOUSEEVENT>() as u32, dwFlags: flags, hwndTrack: hwnd, dwHoverTime: 400 };
        unsafe {
            let _ = TrackMouseEvent(&mut tme);
        }
        self.taskbar.tracking_mouse = true;
    }

    /// Model index of the tray icon in visible slot `slot` (last frame).
    fn tray_index(&self, slot: usize) -> Option<usize> {
        self.taskbar.last_tray.get(slot).copied()
    }

    pub fn taskbar_message(&mut self, hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> Option<LRESULT> {
        let scale = self.taskbar.scale();
        if self.taskbar.collapsed && hwnd == self.taskbar.hwnd {
            // The rail grows as soon as the pointer is on it.
            if msg == WM_MOUSEMOVE && self.taskbar_is_rail() {
                self.rail_touched();
                return Some(LRESULT(0));
            }
            // The thin bar: a tap or click brings the taskbar up.
            match msg {
                WM_LBUTTONUP | WM_RBUTTONUP | WM_MBUTTONUP => {
                    self.set_taskbar_collapsed(false);
                    return Some(LRESULT(0));
                }
                WM_LBUTTONDOWN | WM_RBUTTONDOWN | WM_MBUTTONDOWN | WM_LBUTTONDBLCLK | WM_MOUSEMOVE => return Some(LRESULT(0)),
                _ => {}
            }
        }
        match msg {
            WM_TIMER if wp.0 == TIMER_BUSY_BAR => {
                self.taskbar.invalidate();
                Some(LRESULT(0))
            }
            WM_TIMER if wp.0 == super::surface::TIMER_COLLAPSE => {
                self.taskbar_collapse_timer();
                Some(LRESULT(0))
            }
            WM_TIMER if wp.0 == super::autohide::TIMER_AUTOHIDE => {
                self.autohide_poll();
                Some(LRESULT(0))
            }
            WM_TIMER if wp.0 == super::autohide::TIMER_AUTOHIDE_SLIDE => {
                self.autohide_slide_step();
                Some(LRESULT(0))
            }
            super::autohide::WM_WEX_AUTOHIDE => {
                self.autohide_message(wp);
                Some(LRESULT(0))
            }
            WM_PAINT => {
                self.paint_taskbar();
                Some(LRESULT(0))
            }
            WM_MOUSEACTIVATE => Some(LRESULT(MA_NOACTIVATE as isize)),
            WM_CAPTURECHANGED => {
                self.pin_drag_cancel();
                None
            }
            WM_MOUSEMOVE => {
                if self.taskbar.drag.is_some() && self.pin_drag_move(pt_dip(lp, scale)) {
                    return Some(LRESULT(0));
                }
                let hit = self.taskbar_hit(pt_dip(lp, scale));
                let changed = hit != self.taskbar.hover;
                if !self.taskbar.tracking_mouse || changed {
                    self.track_mouse(hwnd, true);
                }
                if changed {
                    self.taskbar.hover = hit;
                    let tip_was_up = self.tip.is_some();
                    self.hide_tip();
                    let tray = if let Hit::Tray(s) = hit { self.tray_index(s) } else { None };
                    self.tray_hover(tray, cursor_pos());
                    // Moving between items while a tooltip is up shows the next one at once.
                    if tip_was_up && self.taskbar.pressed.is_none() {
                        self.on_taskbar_hover();
                    }
                    self.taskbar.invalidate();
                }
                if let Hit::Tray(s) = hit {
                    if let Some(i) = self.tray_index(s) {
                        self.tray_mouse(i, TrayMouse::Move, cursor_pos());
                    }
                }
                Some(LRESULT(0))
            }
            WM_MOUSEHOVER => {
                if self.taskbar.pressed.is_none() && !self.menu_is_open() && !self.flyout_is_open() && !self.start_visible() {
                    self.on_taskbar_hover();
                }
                self.track_mouse(hwnd, false);
                Some(LRESULT(0))
            }
            WM_MOUSELEAVE => {
                self.taskbar.tracking_mouse = false;
                self.hide_tip();
                self.tray_hover(None, cursor_pos());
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
                self.hide_tip();
                self.close_peek();
                let hit = self.taskbar_hit(pt_dip(lp, scale));
                // A click on the button that opened the open menu or flyout just closes it.
                let reopening_same = match (&self.menu, hit) {
                    (Some(m), Hit::Launcher) => m.purpose == Purpose::Launcher,
                    (Some(m), Hit::TrayChevron) => matches!(m.purpose, Purpose::TrayOverflow(_)),
                    _ => false,
                };
                let flyout_toggle = self.flyout_is_open()
                    && matches!(hit, Hit::Indicator(i) if matches!(self.indicator_kind(i), Some(Indicator::Volume | Indicator::Network | Indicator::Battery)));
                let center_toggle = self.center_is_open() && hit == Hit::Clock;
                let closed_menu = self.close_menu();
                let closed_flyout = self.close_flyout();
                let closed_center = self.close_center();
                // The taskbar never takes the focus, so Start does not see this click: close it here.
                let closed_start = self.hide_start();
                // A group's or stack's pop-up goes, unless its own button
                // was pressed (that click closes it).
                let own_pop = matches!(hit, Hit::Button(i)
                    if self.tbpop.is_some() && self.taskbar.last_groups.get(i).and_then(|g| g.pinned) == self.tbpop.as_ref().map(|p| p.pin));
                if !own_pop {
                    self.close_tbpop();
                }
                self.taskbar.swallow_release = (closed_menu && reopening_same)
                    || (closed_flyout && flyout_toggle)
                    || (closed_center && center_toggle)
                    || (closed_start && hit == Hit::Launcher && button == BTN_LEFT);
                self.taskbar.pressed = Some((hit, button));
                match (hit, button) {
                    (Hit::Button(i), BTN_LEFT) if msg == WM_LBUTTONDOWN => self.pin_press(i, pt_dip(lp, scale)),
                    _ => self.taskbar.drag = None,
                }
                unsafe { SetCapture(hwnd) };
                if let Hit::Tray(s) = hit {
                    if let Some(i) = self.tray_index(s) {
                        let ev = match (msg, button) {
                            (WM_LBUTTONDBLCLK, _) => TrayMouse::LeftDouble,
                            (_, BTN_MIDDLE) => TrayMouse::MiddleDown,
                            (_, BTN_RIGHT) => TrayMouse::RightDown,
                            _ => TrayMouse::LeftDown,
                        };
                        self.tray_mouse(i, ev, cursor_pos());
                    }
                }
                self.taskbar.invalidate();
                Some(LRESULT(0))
            }
            WM_LBUTTONUP | WM_MBUTTONUP | WM_RBUTTONUP => {
                // A drag drops before the capture goes (losing it cancels one).
                if msg == WM_LBUTTONUP && self.pin_release() {
                    self.taskbar.pressed = None;
                    unsafe {
                        let _ = ReleaseCapture();
                    }
                    return Some(LRESULT(0));
                }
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
            WM_MOUSEWHEEL => {
                // With "scroll inactive windows" the wheel reaches us under the cursor.
                let pt = Point::new((x_of(lp) - self.taskbar.rect.left) as f32 / scale, (y_of(lp) - self.taskbar.rect.top) as f32 / scale);
                if let Hit::Indicator(i) = self.taskbar_hit(pt) {
                    if self.indicator_kind(i) == Some(Indicator::Volume) {
                        let delta = (wp.0 >> 16) as u16 as i16 as f32 / 120.0;
                        self.volume_step(delta * 0.02);
                        self.hide_tip();
                        self.on_taskbar_hover();
                    }
                }
                Some(LRESULT(0))
            }
            WM_DWMCOMPOSITIONCHANGED => {
                self.check_composition("composition changed (taskbar)");
                Some(LRESULT(0))
            }
            WM_TIMER if wp.0 == TIMER_CLOCK => {
                // A compositor restart that sent no message is caught here,
                // within a minute.
                if !self.check_composition_quietly() {
                    return Some(LRESULT(0));
                }
                self.check_low_memory();
                if self.taskbar.update_clock(&self.gfx, &self.cfg) {
                    self.taskbar.invalidate();
                }
                // The desktop's big clock moves on the same minute.
                if let Some(h) = self.desktop.as_ref().map(|d| d.hwnd).filter(|_| self.widget_layout().is_some()) {
                    self.widgets_invalidate(h);
                }
                self.widgets_minute();
                self.island_minute();
                // Pictures by time of day move on when their time comes.
                if !self.cfg.desktop.timed.trim().is_empty() {
                    let before = self.desktop.as_ref().map(|d| d.wallpaper_path().to_owned());
                    if let Some(d) = &mut self.desktop {
                        d.reload_wallpaper(&self.cfg);
                    }
                    if self.desktop.as_ref().map(|d| d.wallpaper_path().to_owned()) != before {
                        self.reload_glass();
                    }
                }
                // A newer wexplorer, once a day.
                self.check_for_updates(false);
                self.schedule_clock();
                Some(LRESULT(0))
            }
            WM_DPICHANGED => {
                self.position_taskbar();
                Some(LRESULT(0))
            }
            // Shell_NotifyIcon, SHAppBarMessage and Shell_NotifyIconGetRect traffic.
            WM_COPYDATA => {
                let cds = unsafe { &*(lp.0 as *const COPYDATASTRUCT) };
                Some(self.tray_copydata(cds))
            }
            super::trayhost::WM_WEX_TRAYDATA => {
                let bytes = unsafe { Box::from_raw(lp.0 as *mut Vec<u8>) };
                self.tray_notify(&bytes);
                Some(LRESULT(0))
            }
            WM_ACTIVATE => {
                if let Some(ab) = &self.taskbar.appbar {
                    ab.activated();
                }
                None
            }
            _ => None,
        }
    }

    pub fn indicator_kind(&self, i: usize) -> Option<Indicator> {
        self.taskbar.last_indicators.get(i).map(|v| v.kind)
    }

    /// The mouse rested on the taskbar: show what is under it.
    fn on_taskbar_hover(&mut self) {
        let hit = self.taskbar.hover;
        let Some(layout) = self.taskbar.last_layout.clone() else { return };
        let tb_rect = self.taskbar.rect;
        let scale = self.taskbar.scale();
        let rect_of = move |r: Rect| {
            PxRect::new(
                tb_rect.left + (r.x * scale).round() as i32,
                tb_rect.top + (r.y * scale).round() as i32,
                tb_rect.left + (r.right() * scale).round() as i32,
                tb_rect.top + (r.bottom() * scale).round() as i32,
            )
        };
        if !matches!(hit, Hit::Button(_)) {
            self.close_peek();
        }
        let (text, anchor) = match hit {
            Hit::Button(i) => {
                // Running windows show as live previews; a pinned app's name as a tip.
                if self.taskbar.monitor.is_none() && self.open_peek(i) {
                    return;
                }
                let Some(g) = self.taskbar.last_groups.get(i).cloned() else { return };
                let mut text = match g.windows.as_slice() {
                    [] | [_] => self.group_label(&g),
                    many => {
                        let titles: Vec<String> = many.iter().filter_map(|w| self.model.get(*w)).map(|i| i.title.clone()).collect();
                        format!("{}\n{}", self.group_name(&g), titles.join("\n"))
                    }
                };
                if let Some(sg) = g.windows.iter().find_map(|w| self.snap_group_of(tracker::hwnd_of(*w))) {
                    text.push_str(&format!("\nIn a snap group of {} (right-click to bring it back)", sg.members.len()));
                }
                (text, layout.buttons.get(i).map(|r| rect_of(*r)))
            }
            Hit::Tray(s) => {
                if let Some(i) = self.tray_index(s) {
                    self.tray_hovered(i, cursor_pos());
                }
                return;
            }
            Hit::TrayChevron => (tr("Show hidden icons").into(), layout.tray_chevron.map(rect_of)),
            Hit::Indicator(i) => {
                let text = self.indicator_views().get(i).map(|v| v.tooltip.clone()).unwrap_or_default();
                (text, layout.indicators.get(i).map(|r| rect_of(*r)))
            }
            Hit::Clock => (date_text(DATE_LONGDATE), Some(rect_of(layout.clock))),
            Hit::ShowDesktop => (tr("Show desktop").into(), Some(rect_of(layout.show_desktop))),
            Hit::Launcher => (tr("Start").into(), Some(rect_of(layout.launcher))),
            Hit::Search => (tr("Search").into(), layout.search.map(rect_of)),
            Hit::Overflow => (tr("More windows").into(), layout.overflow.map(rect_of)),
            Hit::Weather => (self.weather_tip(), layout.weather.map(rect_of)),
            Hit::Bell => (tr("Notifications").into(), layout.bell.map(rect_of)),
            Hit::Status => (tr("Quick settings").into(), layout.status.map(rect_of)),
            Hit::Meters => (self.meters_text(), layout.meters.map(rect_of)),
            Hit::Empty => return,
        };
        if let Some(a) = anchor {
            self.show_tip(&text, a);
        }
    }

    pub fn taskbar_hit(&mut self, pt: Point) -> Hit {
        self.current_layout().hit(pt)
    }

    fn taskbar_click(&mut self, hit: Hit, button: u32, screen: (i32, i32)) {
        match (hit, button) {
            (Hit::Launcher, BTN_LEFT) => self.show_start(false),
            (Hit::Launcher, BTN_RIGHT) => self.open_launcher_menu(),
            (Hit::Search, BTN_LEFT) => self.show_start(true),
            (Hit::Button(i), BTN_LEFT) => {
                if key_down(VK_SHIFT) {
                    self.launch_group(i);
                } else {
                    self.click_group(i, key_down(VK_CONTROL));
                }
            }
            (Hit::Button(i), BTN_MIDDLE) => match self.cfg.taskbar.middle_click {
                MiddleClick::New => self.launch_group(i),
                MiddleClick::Close => {
                    if let Some([one]) = self.groups().get(i).map(|g| g.windows.clone()).as_deref() {
                        sysactions::close(tracker::hwnd_of(*one));
                    }
                }
                MiddleClick::None => {}
            },
            (Hit::Button(i), BTN_RIGHT) => self.open_group_menu(i, screen),
            (Hit::Tray(s), _) => {
                if let Some(i) = self.tray_index(s) {
                    let ev = match button {
                        BTN_RIGHT => TrayMouse::RightUp,
                        BTN_MIDDLE => TrayMouse::MiddleUp,
                        _ => TrayMouse::LeftUp,
                    };
                    self.tray_mouse(i, ev, cursor_pos());
                }
            }
            (Hit::TrayChevron, BTN_LEFT) => self.open_tray_overflow_menu(),
            (Hit::Clock, BTN_LEFT) | (Hit::Bell, BTN_LEFT) => self.open_center(),
            (Hit::Status, BTN_LEFT) => {
                let anchor = self.taskbar.last_layout.as_ref().and_then(|l| l.status).map(|r| self.taskbar.to_screen(r));
                self.open_quick_settings(anchor, super::flyout::Page::Main);
            }
            (Hit::Weather, BTN_LEFT) => self.open_weather_menu(),
            (Hit::Meters, BTN_LEFT) => self.open_meters(),
            (Hit::Indicator(i), BTN_LEFT) => self.click_indicator(i),
            (Hit::Indicator(i), BTN_RIGHT) if self.indicator_kind(i) == Some(Indicator::Volume) => self.open_volume_menu(screen),
            (Hit::Overflow, BTN_LEFT) => self.open_overflow_menu(),
            (Hit::ShowDesktop, BTN_LEFT) => self.toggle_show_desktop(),
            (_, BTN_RIGHT) => self.open_taskbar_menu(screen),
            _ => {}
        }
    }

    /// Win+T or Win+B: the keyboard moves through the taskbar's apps or
    /// its notification area (again: the next item).
    pub fn taskbar_focus(&mut self, section: wex_core::taskbar::NavSection) {
        use wex_core::taskbar::{NavFocus, NavKey};
        if self.taskbar.collapsed {
            self.set_taskbar_collapsed(false);
        }
        self.close_menu();
        self.hide_start();
        let Some(l) = self.taskbar.last_layout.clone() else { return };
        match &mut self.taskbar.nav {
            Some(f) if f.section == section => f.step(&l, NavKey::Next),
            nav => *nav = Some(NavFocus::enter(&l, section)),
        }
        self.taskbar.invalidate();
        self.nav_tip();
    }

    /// A key while the taskbar has the keyboard.
    pub fn taskbar_nav(&mut self, key: wex_core::taskbar::NavKey) {
        use wex_core::taskbar::NavKey;
        let Some(mut f) = self.taskbar.nav else { return };
        let Some(l) = self.taskbar.last_layout.clone() else { return };
        let hit = f.hit(&l);
        let center = hit.and_then(|h| l.hit_rect(h)).map(|r| {
            let p = self.taskbar.to_screen(r);
            ((p.left + p.right) / 2, (p.top + p.bottom) / 2)
        });
        match key {
            NavKey::Leave => self.taskbar_nav_end(),
            NavKey::Activate | NavKey::ActivateNew | NavKey::Menu => {
                self.taskbar_nav_end();
                let (Some(hit), Some(at)) = (hit, center) else { return };
                match (key, hit) {
                    (NavKey::ActivateNew, Hit::Button(i)) => self.launch_group(i),
                    (NavKey::Menu, Hit::Tray(s)) => {
                        if let Some(i) = self.tray_index(s) {
                            self.tray_mouse(i, TrayMouse::RightDown, at);
                            self.tray_mouse(i, TrayMouse::RightUp, at);
                        }
                    }
                    (NavKey::Menu, h) => self.taskbar_click(h, BTN_RIGHT, at),
                    (_, Hit::Tray(s)) => {
                        if let Some(i) = self.tray_index(s) {
                            self.tray_mouse(i, TrayMouse::LeftDown, at);
                            self.tray_mouse(i, TrayMouse::LeftUp, at);
                        }
                    }
                    (_, h) => self.taskbar_click(h, BTN_LEFT, at),
                }
            }
            k => {
                f.step(&l, k);
                self.taskbar.nav = Some(f);
                self.taskbar.invalidate();
                self.nav_tip();
            }
        }
    }

    /// The taskbar lets the keyboard go.
    pub fn taskbar_nav_end(&mut self) {
        if self.taskbar.nav.take().is_some() {
            super::winkey::end_nav();
            self.taskbar.hover = Hit::Empty;
            self.hide_tip();
            self.taskbar.invalidate();
        }
    }

    /// The item the keyboard is on says what it is (its tooltip).
    fn nav_tip(&mut self) {
        let Some(l) = self.taskbar.last_layout.clone() else { return };
        let Some(hit) = self.taskbar.nav.and_then(|f| f.hit(&l)) else { return };
        self.hide_tip();
        self.taskbar.hover = hit;
        self.on_taskbar_hover();
    }

    pub fn click_indicator(&mut self, i: usize) {
        let Some(kind) = self.indicator_kind(i) else { return };
        match kind {
            Indicator::Volume | Indicator::Network | Indicator::Battery => {
                // The indicators sit together: quick settings hangs from the last of them.
                let anchor = self
                    .taskbar
                    .last_layout
                    .as_ref()
                    .and_then(|l| l.indicators.iter().copied().reduce(|a, b| if b.right() > a.right() { b } else { a }))
                    .map(|r| self.taskbar.to_screen(r));
                self.open_quick_settings(anchor, super::flyout::Page::Main);
            }
            Indicator::Language => self.open_language_menu(i),
            Indicator::Shelf => self.toggle_shelf(),
            Indicator::Microphone | Indicator::Camera | Indicator::Location | Indicator::Eject => {
                let at = self.taskbar.last_layout.as_ref().and_then(|l| l.indicators.get(i).copied()).map(|r| self.taskbar.to_screen(r));
                self.click_hardware(kind, at);
            }
        }
    }

    pub fn launch_pinned(&mut self, i: usize) {
        if let Some(app) = self.cfg.taskbar.pinned.get(i).cloned() {
            self.launch_simple(&app.command, &app.args, Origin::Pinned);
        }
    }

    /// Start a new instance of button `i`'s app.
    pub fn launch_group(&mut self, i: usize) {
        let Some(g) = self.groups().get(i).cloned() else { return };
        self.launch_new_instance(&g);
    }

    pub fn launch_new_instance(&mut self, g: &Group) {
        if g.pinned.is_some_and(|p| self.launch_pin(p)) {
            return;
        }
        if let Some(p) = g.pinned {
            self.launch_pinned(p);
            return;
        }
        let app = g.windows.iter().find_map(|w| self.window_apps.get(w).cloned());
        let Some(app) = app else { return };
        match (&app.exe, &app.aumid) {
            // Packaged apps start through their AppUserModelID.
            (Some(exe), Some(id)) if exe.to_ascii_lowercase().contains("\\windowsapps\\") => {
                self.launch_simple(&format!("shell:AppsFolder\\{id}"), "", Origin::Pinned)
            }
            (Some(exe), _) => self.launch_simple(exe, "", Origin::Pinned),
            (None, Some(id)) => self.launch_simple(&format!("shell:AppsFolder\\{id}"), "", Origin::Pinned),
            (None, None) => {}
        }
    }

    /// A left click on button `i`: launch, toggle the window, list the windows, or cycle (Ctrl).
    pub fn click_group(&mut self, i: usize, cycle: bool) {
        let Some(g) = self.groups().get(i).cloned() else { return };
        if self.click_pin_button(&g) {
            return;
        }
        self.act_on_group(&g, cycle, i);
    }

    fn act_on_group(&mut self, g: &Group, cycle: bool, index: usize) {
        match group_click(g, &self.model, cycle) {
            GroupAction::Launch => self.launch_new_instance(g),
            GroupAction::Window(ClickAction::Minimize, id) => sysactions::minimize(tracker::hwnd_of(id)),
            GroupAction::Window(_, id) | GroupAction::Activate(id) => self.activate_window(id),
            GroupAction::ShowList => self.open_window_list(g, index),
        }
    }

    /// Bring a window to the front (restoring it if minimized) and highlight
    /// whatever actually is in front afterwards (activation can be refused).
    pub fn activate_window(&mut self, id: WindowId) {
        sysactions::activate(tracker::hwnd_of(id));
        let fg = unsafe { GetForegroundWindow() };
        self.on_foreground(fg);
    }

    /// Anchor for menus that open from the taskbar.
    /// `at`: the part (or the point) it opens from, in screen pixels.
    pub(super) fn taskbar_anchor(&self, at: PxRect) -> (i32, i32, AnchorKind) {
        let r = self.taskbar.rect;
        match self.taskbar.edge {
            Edge::Bottom => (at.left, r.top, AnchorKind::Above),
            Edge::Top => (at.left, r.bottom, AnchorKind::Below),
            Edge::Left => (r.right, at.top, AnchorKind::RightOf),
            Edge::Right => (r.left, at.top, AnchorKind::LeftOf),
        }
    }

    fn button_anchor(&self, i: usize) -> (i32, i32, AnchorKind) {
        let at = self.button_rect(i).unwrap_or(self.taskbar.rect);
        self.taskbar_anchor(at)
    }

    /// The power-user menu (Win+X, or right-click on Start).
    pub fn open_launcher_menu(&mut self) {
        use super::popup::ids::*;
        self.hide_start();
        let mut items = Vec::new();
        if let Some(err) = &self.cfg_error {
            let short: String = err.lines().next().unwrap_or("").chars().take(60).collect();
            items.push(MenuItem::action(0, tr_fmt("Config error: {short}", &[("short", &short)])).enabled(false));
            items.push(MenuItem::Separator);
        }
        items.extend([
            MenuItem::action(X_APPS, tr("Installed a&pps")),
            MenuItem::action(X_POWER_OPTIONS, tr("P&ower Options")),
            MenuItem::action(X_EVENT_VIEWER, tr("E&vent Viewer")),
            MenuItem::action(X_SYSTEM, tr("S&ystem")),
            MenuItem::action(X_DEVICE_MANAGER, tr("Device &Manager")),
            MenuItem::action(X_NETWORK, tr("Net&work Connections")),
            MenuItem::action(X_DISK_MANAGEMENT, tr("Dis&k Management")),
            MenuItem::action(X_COMPUTER_MANAGEMENT, tr("Computer Mana&gement")),
            MenuItem::action(TERMINAL, tr("&Terminal")),
            MenuItem::action(X_TERMINAL_ADMIN, tr("Terminal (&Admin)")),
            MenuItem::Separator,
            MenuItem::action(TASK_MANAGER, tr("Task Manager")).hint("Ctrl+Shift+Esc"),
            MenuItem::action(SETTINGS, tr("Setti&ngs")),
            MenuItem::action(FILE_EXPLORER, tr("File &Explorer")).hint("Win+E"),
            MenuItem::action(X_SEARCH, tr("&Search")).hint("Win+S"),
            MenuItem::action(RUN, tr("&Run")).hint("Win+R"),
            MenuItem::Separator,
            MenuItem::action(SIGN_OUT, tr("Sign o&ut")),
            MenuItem::action(REBOOT, tr("Restart")),
            MenuItem::action(SHUTDOWN, tr("Shut &down")),
            MenuItem::action(SHOW_DESKTOP, tr("&Desktop")).hint("Win+D"),
        ]);
        let l = self.taskbar.last_layout.clone().unwrap_or_else(|| self.current_layout());
        let (ax, ay, kind) = self.taskbar_anchor(self.taskbar.to_screen(l.launcher));
        self.show_menu(Purpose::Launcher, items, (ax, ay), kind);
    }

    /// Right-click menu of a button: new instance, window commands, close.
    pub fn open_group_menu(&mut self, i: usize, screen: (i32, i32)) {
        use super::popup::ids::*;
        let Some(g) = self.groups().get(i).cloned() else { return };
        if let Some(items) = self.pin_entry_menu(&g) {
            let (ax, ay, kind) = self.taskbar_anchor(PxRect::new(screen.0, screen.1, screen.0, screen.1));
            self.show_menu(Purpose::Group(g), items, (ax, ay), kind);
            return;
        }
        let name = self.group_name(&g);
        // The app's jump list first: its recent files, its own lists, its tasks.
        self.jump = self.group_app(&g).map(|a| super::jumplist::load(&a)).unwrap_or_default();
        let mut items = self.jump.menu();
        items.push(MenuItem::action(GROUP_NEW, if name.is_empty() { tr("New window").to_owned() } else { name.replace('&', "&&") }));
        match g.windows.as_slice() {
            [] => {}
            [one] => {
                let hwnd = tracker::hwnd_of(*one);
                let minimized = tracker::is_minimized(hwnd);
                let maximized = sysactions::is_maximized(hwnd);
                items.extend([
                    MenuItem::Separator,
                    MenuItem::action(WIN_RESTORE, tr("&Restore")).enabled(minimized || maximized),
                    MenuItem::action(WIN_MINIMIZE, tr("Mi&nimize")).enabled(!minimized),
                    MenuItem::action(WIN_MAXIMIZE, tr("Ma&ximize")).enabled(!maximized),
                    MenuItem::Separator,
                    MenuItem::action(GROUP_NOTE, tr("Add a &note\u{2026}")).hint("Win+Shift+N"),
                    MenuItem::action(WIN_CLOSE, tr("&Close window")).hint("Alt+F4"),
                ]);
            }
            many => {
                items.push(MenuItem::Separator);
                items.push(MenuItem::action(GROUP_CLOSE_ALL, tr_fmt("&Close all {n} windows", &[("n", &many.len())])));
            }
        }
        // A window in a snap group: bring the whole group back.
        if let Some(sg) = g.windows.iter().find_map(|w| self.snap_group_of(tracker::hwnd_of(*w))) {
            let names: Vec<String> = sg
                .members
                .iter()
                .map(|m| tracker::title(HWND(m.id as *mut _)).chars().take(24).collect::<String>().replace('&', "&&"))
                .collect();
            items.insert(1, MenuItem::action(GROUP_SNAP, tr_fmt("Snap &group: {names}", &[("names", &names.join(" + "))])));
            items.insert(2, MenuItem::Separator);
        }
        items.extend(self.pin_app_items(&g));
        let (ax, ay, kind) = self.taskbar_anchor(PxRect::new(screen.0, screen.1, screen.0, screen.1));
        self.show_menu(Purpose::Group(g), items, (ax, ay), kind);
    }

    /// The app behind a button: its windows' app, else its pinned entry's.
    pub(super) fn group_app(&self, g: &Group) -> Option<super::apps::AppInfo> {
        if let Some(a) = g.windows.iter().find_map(|w| self.window_apps.get(w)) {
            return Some(a.clone());
        }
        let entry = self.cfg.taskbar.pinned.get(g.pinned?)?;
        let aumid = entry.app_id.clone().filter(|s| !s.trim().is_empty());
        let cmd = wex_win::util::expand_env(entry.command.trim());
        let exe = if cmd.contains('\\') || cmd.contains('/') { Some(cmd) } else { wex_win::icons::resolve_program(&cmd) };
        let exe = exe.filter(|p| p.to_ascii_lowercase().ends_with(".exe"));
        (aumid.is_some() || exe.is_some()).then(|| super::apps::AppInfo { key: String::new(), exe, aumid })
    }

    /// The windows of a multi-window button, to pick one.
    pub fn open_window_list(&mut self, g: &Group, index: usize) {
        use super::popup::ids::*;
        let mut items: Vec<MenuItem> = g
            .windows
            .iter()
            .enumerate()
            .filter_map(|(k, w)| {
                let it = self.model.get(*w)?;
                let title: String = it.title.chars().take(60).collect();
                let title = if title.is_empty() { "(untitled)".to_owned() } else { title.replace('&', "&&") };
                Some(MenuItem::action(WINLIST_BASE + k as u32, title).checked(self.model.active() == Some(*w)).hint(if it.minimized {
                    "minimized"
                } else {
                    ""
                }))
            })
            .collect();
        items.push(MenuItem::Separator);
        items.push(MenuItem::action(GROUP_CLOSE_ALL, tr("Close all windows")));
        let (ax, ay, kind) = self.button_anchor(index);
        self.show_menu(Purpose::WindowList(g.windows.clone()), items, (ax, ay), kind);
    }

    pub fn open_taskbar_menu(&mut self, screen: (i32, i32)) {
        use super::popup::ids::*;
        let items = vec![
            MenuItem::action(TASK_MANAGER, tr("&Task Manager")),
            MenuItem::action(SHOW_DESKTOP, tr("Show &desktop")).hint("Win+D"),
            self.workspace_menu(),
            MenuItem::Separator,
            MenuItem::action(EDIT_CONFIG, tr("Edit wexplorer &configuration")),
            MenuItem::action(RELOAD_CONFIG, tr("Re&load configuration")),
            MenuItem::action(RESTART_SHELL, tr("Restart wexplorer")),
            MenuItem::action(EXIT_SHELL, if self.mode == Mode::Shell { tr("Switch to Windows Explorer") } else { tr("Exit wexplorer") }),
        ];
        let (ax, ay, kind) = self.taskbar_anchor(PxRect::new(screen.0, screen.1, screen.0, screen.1));
        self.show_menu(Purpose::Taskbar, items, (ax, ay), kind);
    }

    /// Buttons that did not fit, by name.
    pub fn open_overflow_menu(&mut self) {
        let Some(l) = self.taskbar.last_layout.clone() else { return };
        let rest: Vec<Group> = self.taskbar.last_groups.iter().skip(l.overflow_start()).cloned().collect();
        let mut items = Vec::new();
        for (k, g) in rest.iter().enumerate() {
            let label: String = self.group_label(g).chars().take(60).collect();
            let label = if label.is_empty() { "(untitled)".to_owned() } else { label.replace('&', "&&") };
            let label = if g.windows.len() > 1 { format!("{label} ({})", g.windows.len()) } else { label };
            items.push(MenuItem::action(super::popup::ids::OVERFLOW_BASE + k as u32, label).checked(g.is_active(&self.model)));
        }
        let at = l.overflow.map(|o| self.taskbar.to_screen(o)).unwrap_or(self.taskbar.rect);
        let (ax, ay, kind) = self.taskbar_anchor(at);
        self.show_menu(Purpose::OverflowGroups(rest), items, (ax, ay), kind);
    }

    /// Act on a button chosen from the overflow menu, as if it was clicked.
    pub fn overflow_chosen(&mut self, g: &Group) {
        let mut g = g.clone();
        g.windows.retain(|w| self.model.get(*w).is_some());
        let index = self.groups().iter().position(|x| x.app == g.app && x.pinned == g.pinned).unwrap_or(0);
        self.act_on_group(&g, false, index);
    }

    /// Tray icons that did not fit.
    pub fn open_tray_overflow_menu(&mut self) {
        let Some(l) = self.taskbar.last_layout.clone() else { return };
        let rest: Vec<(u32, u32)> = self
            .taskbar
            .last_tray
            .iter()
            .skip(l.tray_overflow_start())
            .filter_map(|&i| self.tray.model.icons().get(i).map(|ic| (ic.hwnd, ic.uid)))
            .collect();
        let items = rest
            .iter()
            .enumerate()
            .map(|(k, &(h, u))| {
                let tip = self.tray.model.find(h, u, None).map(|i| self.tray.model.icons()[i].tip.clone()).unwrap_or_default();
                let tip: String = tip.lines().next().unwrap_or("").chars().take(60).collect();
                let tip = if tip.is_empty() { "(no name)".to_owned() } else { tip.replace('&', "&&") };
                MenuItem::action(super::popup::ids::TRAY_BASE + k as u32, tip)
            })
            .collect();
        let at = l.tray_chevron.map(|c| self.taskbar.to_screen(c)).unwrap_or(self.taskbar.rect);
        let (ax, ay, kind) = self.taskbar_anchor(at);
        self.show_menu(Purpose::TrayOverflow(rest), items, (ax, ay), kind);
    }

    fn open_volume_menu(&mut self, screen: (i32, i32)) {
        use super::popup::ids::*;
        let muted = self.indicators.as_ref().and_then(|i| i.volume).map(|v| v.muted);
        let items = vec![
            MenuItem::action(VOL_MUTE, tr("&Mute")).checked(muted == Some(true)).enabled(muted.is_some()),
            MenuItem::Separator,
            MenuItem::action(VOL_MIXER, tr("Open volume &mixer")),
            MenuItem::action(SOUND_SETTINGS, tr("&Sound settings")),
        ];
        let (ax, ay, kind) = self.taskbar_anchor(PxRect::new(screen.0, screen.1, screen.0, screen.1));
        self.show_menu(Purpose::Volume, items, (ax, ay), kind);
    }

    fn open_language_menu(&mut self, i: usize) {
        let Some(ind) = &self.indicators else { return };
        let layouts = ind.layouts.clone();
        let current = ind.layout;
        let items = layouts
            .iter()
            .enumerate()
            .map(|(k, hkl)| {
                let (lang, region) = super::indicators::layout_names(*hkl);
                MenuItem::action(super::popup::ids::LANG_BASE + k as u32, format!("{lang}  {region}")).checked(*hkl == current)
            })
            .collect();
        let at = self.taskbar.last_layout.as_ref().and_then(|l| l.indicators.get(i).copied()).map(|r| self.taskbar.to_screen(r));
        let r = self.taskbar.rect;
        let (ax, ay, kind) = self.taskbar_anchor(at.unwrap_or(PxRect::new(r.right, r.bottom, r.right, r.bottom)));
        self.show_menu(Purpose::Language(layouts.iter().map(|h| h.0 as isize).collect()), items, (ax, ay), kind);
    }
}

fn letter_icon(p: &mut Painter, r: Rect, name: &str, cfg: &Config) {
    p.fill_round(r, 4.0, cfg.theme.accent.with_alpha(0.35));
    let ch: String = name.chars().find(|c| c.is_alphanumeric()).map(|c| c.to_uppercase().collect()).unwrap_or_else(|| "?".into());
    let st = TextStyle::new(&cfg.theme.font_family, (r.h * 0.55).max(8.0)).align(Align::Center).weight(Weight::SemiBold);
    p.text(&ch, r, &st, cfg.theme.foreground);
}

/// UI Automation ids of the taskbar's parts.
mod ax {
    pub const START: u32 = 1;
    pub const BUTTON: u32 = 2;
    pub const OVERFLOW: u32 = 3;
    pub const CHEVRON: u32 = 4;
    pub const TRAY: u32 = 5;
    pub const INDICATOR: u32 = 6;
    pub const CLOCK: u32 = 7;
    pub const SHOW_DESKTOP: u32 = 8;
    pub const SECTION: u32 = 9;
    pub const SEARCH: u32 = 10;
    pub const METERS: u32 = 11;
}

impl Shell {
    /// The taskbar's accessibility tree, from its last frame.
    pub fn taskbar_a11y(&mut self) -> Option<Tree> {
        use wex_core::a11y::{id, Node, Role};
        if self.taskbar.collapsed {
            return Some(self.collapsed_taskbar_a11y());
        }
        let layout = self.taskbar.last_layout.clone()?;
        let groups = self.taskbar.last_groups.clone();
        let name = if self.taskbar.monitor.is_some() { tr("Taskbar (other monitor)") } else { tr("Taskbar") };
        let mut t = Tree::new(Role::Pane, name, self.taskbar.rect);
        let (origin, scale) = (self.taskbar.rect, self.taskbar.scale());
        let px = move |r: Rect| super::a11y::to_px(origin, scale, r);
        t.add(0, Node::button(id(ax::START, 0), tr("Start"), px(layout.launcher)).with_expanded(self.start_visible()).with_shortcut("Win"));
        if let Some(r) = layout.search {
            t.add(0, Node::button(id(ax::SEARCH, 0), tr("Search"), px(r)).with_shortcut("Win+S"));
        }
        let n = layout.buttons.len().min(groups.len());
        if n > 0 {
            let span = layout.buttons[..n].iter().copied().reduce(|a, b| a.union(b)).unwrap_or_default();
            let bar = t.add(0, Node::new(id(ax::SECTION, 0), Role::ToolBar, tr("Running applications"), px(span)));
            let active = self.model.active();
            for (i, g) in groups.iter().take(n).enumerate() {
                let label = self.group_label(g);
                let state = match g.windows.len() {
                    0 => "pinned".to_string(),
                    1 => "1 window".to_string(),
                    k => format!("{k} windows"),
                };
                let is_active = active.is_some_and(|a| g.windows.contains(&a));
                let help = if is_active { format!("{state}, active") } else { state };
                let label = if label.is_empty() { self.group_name(g) } else { label };
                t.add(bar, Node::button(id(ax::BUTTON, i), label, px(layout.buttons[i])).with_help(help));
            }
            if let Some(r) = layout.overflow {
                t.add(bar, Node::button(id(ax::OVERFLOW, 0), tr("More windows"), px(r)));
            }
        }
        if layout.tray_chevron.is_some() || !layout.tray.is_empty() {
            let span = layout.tray.iter().copied().chain(layout.tray_chevron).reduce(|a, b| a.union(b)).unwrap_or_default();
            let area = t.add(0, Node::new(id(ax::SECTION, 1), Role::ToolBar, tr("Notification area"), px(span)));
            if let Some(r) = layout.tray_chevron {
                t.add(area, Node::button(id(ax::CHEVRON, 0), tr("Show hidden icons"), px(r)));
            }
            let icons = self.tray.model.icons();
            for (slot, r) in layout.tray.iter().enumerate() {
                let tip = self.taskbar.last_tray.get(slot).and_then(|&i| icons.get(i)).map(|ic| first_line(&ic.tip)).unwrap_or_default();
                let tip = if tip.is_empty() { tr("Notification icon").to_string() } else { tip };
                t.add(area, Node::button(id(ax::TRAY, slot), tip, px(*r)));
            }
        }
        let flyout = self.flyout_is_open();
        for (i, r) in layout.indicators.iter().enumerate() {
            let Some(v) = self.taskbar.last_indicators.get(i) else { continue };
            let tip = first_line(&v.tooltip);
            let name = if tip.is_empty() { format!("{:?}", v.kind) } else { tip };
            let node = Node::button(id(ax::INDICATOR, i), name, px(*r)).with_help(v.tooltip.replace('\n', ", "));
            let node = if v.kind == Indicator::Language { node } else { node.with_expanded(flyout).with_shortcut("Win+A") };
            t.add(0, node);
        }
        if let Some(r) = layout.meters {
            t.add(0, Node::button(id(ax::METERS, 0), tr("Live meters"), px(r)).with_help(self.meters_text()));
        }
        if !layout.clock.is_empty() && !self.taskbar.clock.0.is_empty() {
            let (time, date) = self.taskbar.clock.clone();
            t.add(
                0,
                Node::button(id(ax::CLOCK, 0), tr_fmt("Clock {time} {date}", &[("time", &time), ("date", &date)]), px(layout.clock))
                    .with_help(date_text(DATE_LONGDATE))
                    .with_expanded(self.center_is_open())
                    .with_shortcut("Win+N"),
            );
        }
        if !layout.show_desktop.is_empty() {
            t.add(0, Node::button(id(ax::SHOW_DESKTOP, 0), tr("Show desktop"), px(layout.show_desktop)).with_shortcut("Win+D"));
        }
        Some(t)
    }

    pub fn taskbar_a11y_act(&mut self, node: u32, action: Action) {
        if self.taskbar.collapsed {
            if matches!(action, Action::Invoke | Action::Expand) {
                self.set_taskbar_collapsed(false);
            }
            return;
        }
        let (cat, i) = wex_core::a11y::split_id(node);
        let hit = match cat {
            ax::START => Hit::Launcher,
            ax::SEARCH => Hit::Search,
            ax::BUTTON => Hit::Button(i),
            ax::OVERFLOW => Hit::Overflow,
            ax::CHEVRON => Hit::TrayChevron,
            ax::TRAY => Hit::Tray(i),
            ax::INDICATOR => Hit::Indicator(i),
            ax::CLOCK => Hit::Clock,
            ax::SHOW_DESKTOP => Hit::ShowDesktop,
            ax::METERS => Hit::Meters,
            _ => return,
        };
        let open = match hit {
            Hit::Launcher => self.start_visible(),
            Hit::Clock => self.center_is_open(),
            Hit::Indicator(_) => self.flyout_is_open(),
            _ => false,
        };
        let click = match action {
            Action::Invoke | Action::Toggle | Action::Select => true,
            Action::Expand => !open,
            Action::Collapse => open,
            Action::Focus | Action::SetValue(_) | Action::SetRange(_) | Action::SelectText(..) => false,
        };
        if !click {
            return;
        }
        let at = self
            .taskbar
            .last_layout
            .as_ref()
            .and_then(|l| match hit {
                Hit::Launcher => Some(l.launcher),
                Hit::Search => l.search,
                Hit::Button(i) => l.buttons.get(i).copied(),
                Hit::Overflow => l.overflow,
                Hit::TrayChevron => l.tray_chevron,
                Hit::Tray(i) => l.tray.get(i).copied(),
                Hit::Indicator(i) => l.indicators.get(i).copied(),
                Hit::Clock => Some(l.clock),
                Hit::ShowDesktop => Some(l.show_desktop),
                Hit::Weather => l.weather,
                Hit::Bell => l.bell,
                Hit::Status => l.status,
                Hit::Meters => l.meters,
                Hit::Empty => None,
            })
            .map(|r| center_of(self.taskbar.to_screen(r)))
            .unwrap_or_else(cursor_pos);
        self.taskbar_click(hit, BTN_LEFT, at);
    }
}

const PRESS: u32 = 1000;
const START_OPEN: u32 = 5000;
const GLOW_X: u32 = 5001;

/// A tween key for each part of the taskbar.
fn hit_key(h: Hit) -> u32 {
    match h {
        Hit::Launcher => 1,
        Hit::Search => 2,
        Hit::Overflow => 3,
        Hit::TrayChevron => 4,
        Hit::Clock => 5,
        Hit::ShowDesktop => 6,
        Hit::Weather => 7,
        Hit::Bell => 8,
        Hit::Status => 9,
        Hit::Empty => 10,
        Hit::Meters => 11,
        Hit::Button(i) => 100 + i as u32,
        Hit::Tray(i) => 400 + i as u32,
        Hit::Indicator(i) => 700 + i as u32,
    }
}

/// What the islands style draws, gathered before drawing.
struct Islands<'a> {
    layout: &'a Layout,
    groups: &'a [Group],
    marks: &'a [Mark],
    keys: &'a [String],
    model: &'a taskbar::TaskbarModel,
    cfg: &'a Config,
    tray_icons: &'a [(Option<ID2D1Bitmap1>, String)],
    views: &'a [IndicatorView],
    glyph_font: &'a str,
    clock: &'a (String, String),
    edge: Edge,
    unread: usize,
    focus: bool,
    weather: Option<&'a (String, String, char)>,
    /// 0..1: Start opening (the Start button turns round).
    start_open: f32,
    center_open: bool,
    overflow_count: usize,
    lift: &'a dyn Fn(Hit) -> f32,
    squeeze: &'a dyn Fn(Hit) -> f32,
    meter_kinds: &'a [wex_core::tbtools::MeterKind],
    meters: &'a wex_core::meters::Meters,
    quads: &'a [Option<Quad>],
    drag: Option<&'a super::tbgroups::DragView>,
    /// Each button's progress line and overlay badge.
    bars: &'a [Option<Bar>],
    badges: &'a [Option<ID2D1Bitmap1>],
    now: f64,
    style: TaskbarStyle,
    /// The bar's size in DIPs.
    size: (f32, f32),
    /// The lens: where the glow under the app in front is (its centre's x).
    glow: Option<f32>,
}

/// Redraws a progress bar whose end isn't known.
const TIMER_BUSY_BAR: usize = 44;

/// A progress line across a button, inside the side that faces the screen
/// edge: the app's colour for normal progress, amber paused, red in error;
/// a moving stretch when the end isn't known.
fn paint_button_bar(p: &mut Painter, r: Rect, edge: Edge, b: &Bar, t: &wex_core::design::Tokens, ink: wex_core::Color, now: f64) {
    let vertical = edge.vertical();
    let ink = match b.tone {
        Tone::Normal => ink,
        Tone::Paused => t.caution,
        Tone::Error => t.critical,
    };
    let track = if vertical {
        let x = if edge == Edge::Left { r.right() - 9.0 } else { r.x + 6.0 };
        Rect::new(x, (r.y + 7.0).round(), 3.0, (r.h - 14.0).max(8.0))
    } else {
        let y = if edge == Edge::Top { r.y + 6.0 } else { r.bottom() - 9.0 };
        Rect::new((r.x + 7.0).round(), y, (r.w - 14.0).max(8.0), 3.0)
    };
    p.fill_round(track, 1.5, t.m.on_surface_variant.with_alpha(0.22));
    let len = if vertical { track.h } else { track.w };
    let (from, part) = match b.fraction {
        Some(f) => (0.0, len * f.clamp(0.0, 1.0)),
        None => (((now * 0.5).fract() as f32) * len * 0.75, len * 0.25),
    };
    if part > 0.0 {
        let fill = if vertical {
            // Up from the bottom, like a level.
            Rect::new(track.x, track.bottom() - from - part, track.w, part)
        } else {
            Rect::new(track.x + from, track.y, part, track.h)
        };
        p.fill_round(fill, 1.5, ink);
    }
}

/// An app's overlay badge on the corner of its icon, on a ring of the bar's colour.
fn paint_badge(p: &mut Painter, icon: Rect, bmp: &ID2D1Bitmap1, ring: wex_core::Color) {
    let s = (icon.w * 0.55).round().clamp(10.0, 20.0);
    let r = Rect::new((icon.right() - s * 0.75).round(), (icon.bottom() - s * 0.75).round(), s, s);
    p.fill_circle(r.x + s / 2.0, r.y + s / 2.0, s / 2.0 + 1.5, ring);
    p.icon(bmp, r, 1.0);
}

/// A group button's small icons and names.
type Quad = (Vec<Option<ID2D1Bitmap1>>, Vec<String>);

/// The islands taskbar: weather, the dock and the status island, each a
/// rounded tonal island over glass, with the desktop showing between.
fn paint_islands(p: &mut Painter, v: &Islands) {
    let theme = &v.cfg.theme;
    let t = &theme.tokens;
    let m = &t.m;
    let family = theme.font_family.as_str();
    let l = v.layout;
    let ink = m.on_surface;
    let ink2 = m.on_surface_variant;
    // How a part reacts: grown a little on hover, squeezed on press.
    let grow = |h: Hit| 1.0 + 0.06 * (v.lift)(h) - 0.08 * (v.squeeze)(h);
    let layer = |p: &mut Painter, r: Rect, radius: f32, h: Hit, on: wex_core::Color| {
        let a = 0.08 * (v.lift)(h) + 0.04 * (v.squeeze)(h);
        if a > 0.0 {
            p.fill_round(r, radius, on.with_alpha(a));
        }
    };

    let vertical = v.edge.vertical();
    let lens = v.style == TaskbarStyle::Lens && !vertical;
    let round = |r: Rect| r.w.min(r.h) / 2.0;
    for r in &l.islands {
        mat::island_clear(p, *r, round(*r), t.base, t);
    }
    // The lens: a soft accent glow under the app in front.
    if let Some(gx) = v.glow {
        let s = l.launcher.h;
        p.fill_glow(gx, l.launcher.y + s / 2.0, s * 0.95, s * 0.78, t.accent.with_alpha(if t.dark { 0.5 } else { 0.38 }));
    }

    // The weather: on a vertical bar its icon over the temperature.
    if let (true, Some(r), Some((top, _, glyph))) = (vertical, l.weather, v.weather) {
        layer(p, r, round(r), Hit::Weather, ink);
        let s = r.w - 2.0 * taskbar::ISLAND_PAD;
        let icon = Rect::new(r.x + taskbar::ISLAND_PAD, r.y + taskbar::ISLAND_PAD, s, s);
        p.text(&glyph.to_string(), mat::scaled(icon, grow(Hit::Weather)), &mat::sym_filled((s * 0.62).round()), t.warm);
        let temp = top.split_whitespace().next().unwrap_or_default();
        p.text(
            temp,
            Rect::new(r.x, icon.bottom(), r.w, taskbar::WEATHER_TEXT_H),
            &mat::text(family, wex_core::design::ty::CAPTION, Weight::Medium).align(Align::Center),
            ink,
        );
    } else if let (true, Some(r), Some((top, _, glyph))) = (lens, l.weather, v.weather) {
        // The lens's chip starts with the weather's symbol and temperature.
        layer(p, r, r.h / 2.0, Hit::Weather, ink);
        let s = (r.h * 0.75).round();
        let icon = Rect::new(r.x + taskbar::ISLAND_PAD, r.y + (r.h - s) / 2.0, s, s);
        p.text(&glyph.to_string(), mat::scaled(icon, grow(Hit::Weather)), &mat::sym_filled((s * 0.8).round()), t.warm);
        let tx = icon.right() + 4.0;
        p.text(
            &lens_temp(top),
            Rect::new(tx, r.y, r.right() - tx, r.h),
            &mat::text(family, wex_core::design::ty::BODY, Weight::Medium),
            ink,
        );
    } else if let (Some(r), Some((top, bottom, glyph))) = (l.weather, v.weather) {
        layer(p, r, r.h / 2.0, Hit::Weather, ink);
        let s = r.h - 2.0 * taskbar::ISLAND_PAD;
        let icon = Rect::new(r.x + taskbar::ISLAND_PAD, r.y + taskbar::ISLAND_PAD, s, s);
        p.text(&glyph.to_string(), mat::scaled(icon, grow(Hit::Weather)), &mat::sym_filled((s * 0.62).round()), t.warm);
        let tx = icon.right() + 6.0;
        let tw = r.right() - tx - taskbar::ISLAND_PAD;
        let mid = r.y + r.h / 2.0;
        p.text(top, Rect::new(tx, mid - 16.0, tw, 17.0), &mat::text(family, wex_core::design::ty::CAPTION, Weight::SemiBold), ink);
        p.text(bottom, Rect::new(tx, mid + 0.5, tw, 15.0), &mat::text(family, wex_core::design::ty::CAPTION, Weight::Normal), ink2);
    }

    // Start: our ring mark, on a veil while Start is open.
    let lr = mat::scaled(l.launcher, grow(Hit::Launcher));
    let radius = (lr.h * 0.3).round();
    let open = v.start_open.clamp(0.0, 1.0);
    if open > 0.0 {
        p.fill_round(lr, radius, t.group_hover.with_alpha(t.group_hover.a * open));
    }
    layer(p, lr, radius, Hit::Launcher, ink);
    // Our Start mark: a ring with an accent dot, in every style.
    mat::ring_mark(p, lr, ink, t.accent, t.base.with_alpha(1.0));

    if let (true, Some(sr)) = (lens, l.search) {
        // The lens: search is a bare magnifier beside Start.
        let sr2 = mat::scaled(sr, grow(Hit::Search));
        layer(p, sr2, sr2.h / 2.0, Hit::Search, ink);
        p.text(&wex_core::symbols::SEARCH.to_string(), sr2, &mat::sym(20.0).align(Align::Center), ink2);
    } else if let (true, Some(sr)) = (vertical, l.search) {
        // A round search button: no room for the word.
        let sr2 = mat::scaled(sr, grow(Hit::Search));
        p.fill_round(sr2, sr2.h / 2.0, t.group);
        layer(p, sr2, sr2.h / 2.0, Hit::Search, ink);
        p.text(&wex_core::symbols::SEARCH.to_string(), sr2, &mat::sym(18.0).align(Align::Center), ink2);
    } else if let Some(sr) = l.search {
        let sr2 = mat::scaled(sr, 1.0 + 0.02 * (v.lift)(Hit::Search) - 0.03 * (v.squeeze)(Hit::Search));
        p.fill_round(sr2, sr2.h / 2.0, t.group);
        p.stroke_round(sr2.inset(0.5, 0.5), sr2.h / 2.0 - 0.5, t.stroke, 1.0);
        layer(p, sr2, sr2.h / 2.0, Hit::Search, ink);
        let icon = Rect::new(sr2.x + 6.0, sr2.y, sr2.h - 4.0, sr2.h);
        p.text(&wex_core::symbols::SEARCH.to_string(), icon, &mat::sym(18.0), ink2);
        p.text(
            tr("Search"),
            Rect::new(icon.right() + 2.0, sr2.y, sr2.right() - icon.right() - 8.0, sr2.h),
            &mat::text(family, wex_core::design::ty::BODY, Weight::Normal),
            ink2,
        );
    }

    let dock = l.islands.iter().copied().find(|r| r.contains(wex_core::Point::new(l.launcher.x, l.launcher.y + 1.0)));
    for (i, (g, r)) in v.groups.iter().zip(&l.buttons).enumerate() {
        let h = Hit::Button(i);
        let rr = mat::scaled(*r, grow(h));
        let dim = g.all_minimized(v.model);
        let quad = v.quads.get(i).and_then(|q| q.as_ref());
        if let Some((icons, names)) = quad {
            let lift = (v.lift)(h);
            if lift > 0.0 {
                p.fill_round(rr, (rr.h * 0.28).round(), t.subtle_hover.with_alpha(t.subtle_hover.a * 1.4 * lift));
            }
            super::tbgroups::paint_quad(p, rr, icons, names, t, family, if dim { 0.62 } else { 1.0 });
        } else if let (Some(mk), Some(key)) = (v.marks.get(i), v.keys.get(i)) {
            mat::app(p, rr, key, mk, t, family, (v.lift)(h), dim);
        }
        if g.is_flashing(v.model) {
            p.stroke_round(rr.inset(-2.0, -2.0), rr.h / 2.0 + 2.0, t.tints[5].fill, 2.0);
        }
        if let Some(Some(b)) = v.bars.get(i) {
            paint_button_bar(p, rr, v.edge, b, t, t.accent, v.now);
        }
        if let Some(Some(bmp)) = v.badges.get(i) {
            paint_badge(p, mat::scaled(rr, 0.72), bmp, m.surface_container);
        }
        if g.windows.len() > 1 || (quad.is_some() && !g.windows.is_empty()) {
            let (bx, by) = (rr.right() - 2.0, rr.y + 3.0);
            p.fill_circle(bx, by, 7.0, m.surface_container);
            p.fill_circle(bx, by, 6.0, t.accent);
            let st = TextStyle::new(family, 8.5).align(Align::Center).weight(Weight::Bold);
            p.text(&g.windows.len().min(99).to_string(), Rect::new(bx - 7.0, by - 6.5, 14.0, 13.0), &st, t.text_on_accent);
        }
        if !g.windows.is_empty() {
            // Running: a dot under it; the active app: a primary dash.
            let active = g.is_active(v.model);
            let (w, c) = if active { (12.0, t.accent) } else { (4.0, ink2.with_alpha(0.7)) };
            let d = dock.unwrap_or(r.inset(-4.0, -4.0));
            // Along the dock's side that faces the screen edge.
            let mark = match v.edge {
                Edge::Top => Rect::new((r.x + (r.w - w) / 2.0).round(), d.y + 2.5, w, 3.0),
                Edge::Bottom => Rect::new((r.x + (r.w - w) / 2.0).round(), d.bottom() - 5.5, w, 3.0),
                Edge::Left => Rect::new(d.x + 2.5, (r.y + (r.h - w) / 2.0).round(), 3.0, w),
                Edge::Right => Rect::new(d.right() - 5.5, (r.y + (r.h - w) / 2.0).round(), 3.0, w),
            };
            p.fill_round(mark, 1.5, c);
        }
    }
    if let Some(d) = v.drag {
        super::tbgroups::paint_drag(p, l, d, vertical, t);
    }
    if let Some(o) = l.overflow {
        let oo = mat::scaled(o, grow(Hit::Overflow));
        p.fill_round(oo, oo.h / 2.0, t.group);
        layer(p, oo, oo.h / 2.0, Hit::Overflow, ink);
        p.text(
            &format!("+{}", v.overflow_count),
            oo,
            &TextStyle::new(family, wex_core::design::ty::CAPTION).align(Align::Center).weight(Weight::SemiBold),
            ink,
        );
    }

    // Status: tray icons and indicators in one pill.
    if let Some(sr) = l.status {
        p.fill_round(sr, round(sr), t.group);
        layer(p, sr, round(sr), Hit::Status, ink);
        if let Some(c) = l.tray_chevron {
            layer(p, c.inset(1.0, 3.0), 10.0, Hit::TrayChevron, ink);
            p.text(&wex_core::symbols::EXPAND_LESS.to_string(), c, &mat::sym(18.0), ink);
        }
        for (slot, r) in l.tray.iter().enumerate() {
            layer(p, r.inset(1.0, 3.0), 10.0, Hit::Tray(slot), ink);
            let ir = Rect::new((r.x + (r.w - 16.0) / 2.0).round(), (r.y + (r.h - 16.0) / 2.0).round(), 16.0, 16.0);
            match v.tray_icons.get(slot) {
                Some((Some(bmp), _)) => p.icon(bmp, ir, 1.0),
                Some((None, tip)) => {
                    let st = TextStyle::new(family, wex_core::design::ty::CAPTION).align(Align::Center).weight(Weight::SemiBold);
                    p.fill_round(ir, 5.0, t.group_hover);
                    p.text(&tip.chars().next().map(|c| c.to_uppercase().to_string()).unwrap_or_default(), ir, &st, m.on_surface);
                }
                None => {}
            }
        }
        let glyph = TextStyle::new(v.glyph_font, 15.0).align(Align::Center);
        for (i, (iv, r)) in v.views.iter().zip(&l.indicators).enumerate() {
            layer(p, r.inset(1.0, 3.0), 10.0, Hit::Indicator(i), ink);
            let fg = if iv.dim { ink2 } else { ink };
            match &iv.content {
                Content::Glyph(c) => p.text(&c.to_string(), *r, &glyph, fg),
                Content::Symbol(c) => p.text(&c.to_string(), *r, &wex_win::calm::sym(16.0).align(Align::Center), fg),
                Content::Lines(a, b) => {
                    let st = TextStyle::new(family, wex_core::design::ty::CAPTION).align(Align::Center);
                    let half = r.h / 2.0;
                    p.text(a, Rect::new(r.x, r.y + 1.0, r.w, half - 1.0), &st, fg);
                    p.text(b, Rect::new(r.x, r.y + half, r.w, half - 1.0), &st, fg);
                }
            }
        }
    }

    // The live meters, on their own island.
    if let Some(mr) = l.meters {
        super::tbmeters::paint(p, mr, v.meter_kinds, v.meters, t, family, vertical, false, (v.lift)(Hit::Meters));
    }

    // The clock: the time over the date.
    let c = l.clock;
    layer(p, c.inset(0.0, 4.0), 12.0, Hit::Clock, ink);
    let mid = c.y + c.h / 2.0;
    if vertical {
        let lines = clock_lines(v.clock, true);
        let n = lines.len().max(1) as f32;
        let row = 16.0;
        let y0 = mid - n * row / 2.0;
        for (k, line) in lines.iter().enumerate() {
            let last_is_date = k + 1 == lines.len() && !v.clock.1.is_empty();
            let st = if last_is_date {
                mat::text(family, wex_core::design::ty::CAPTION, Weight::Normal)
            } else {
                mat::text(family, wex_core::design::ty::BODY, Weight::SemiBold)
            };
            p.text(line, Rect::new(c.x, y0 + k as f32 * row, c.w, row), &st.align(Align::Center), if last_is_date { ink2 } else { ink });
        }
    } else if v.clock.1.is_empty() {
        p.text(&v.clock.0, c, &mat::text(family, wex_core::design::ty::BODY, Weight::SemiBold).align(Align::Center), ink);
    } else {
        p.text(
            &v.clock.0,
            Rect::new(c.x, mid - 16.0, c.w, 17.0),
            &mat::text(family, wex_core::design::ty::CAPTION, Weight::SemiBold).align(Align::Center),
            ink,
        );
        p.text(
            &v.clock.1,
            Rect::new(c.x, mid + 0.5, c.w, 15.0),
            &mat::text(family, wex_core::design::ty::CAPTION, Weight::Normal).align(Align::Center),
            ink2,
        );
    }

    // Notifications: a bell, on a veil while the center is open, with the count.
    if let Some(b) = l.bell {
        let bb = mat::scaled(b, grow(Hit::Bell));
        let on = if v.center_open || v.unread > 0 { t.text_accent } else { ink };
        if v.center_open {
            p.fill_circle(bb.x + bb.w / 2.0, bb.y + bb.h / 2.0, bb.w / 2.0, t.group_hover);
        }
        layer(p, bb, bb.h / 2.0, Hit::Bell, ink);
        let glyph = if v.focus {
            wex_core::symbols::DO_NOT_DISTURB_ON
        } else if v.unread > 0 {
            wex_core::symbols::NOTIFICATIONS_ACTIVE
        } else {
            wex_core::symbols::NOTIFICATIONS
        };
        let st = if v.center_open { mat::sym_filled(18.0) } else { mat::sym(19.0) };
        p.text(&glyph.to_string(), bb, &st, on);
        if v.unread > 0 && !v.focus {
            let label = if v.unread > 9 { "9+".to_owned() } else { v.unread.to_string() };
            let w = if v.unread > 9 { 18.0 } else { 14.0 };
            let br = Rect::new(bb.right() - w + 4.0, bb.y - 3.0, w, 14.0);
            p.fill_round(br.inset(-1.5, -1.5), 8.5, t.base.with_alpha(1.0));
            p.fill_round(br, 7.0, t.accent);
            p.text(&label, br, &TextStyle::new(family, 9.0).align(Align::Center).weight(Weight::Bold), t.text_on_accent);
        }
    }
}

/// The temperature alone, from the weather's first line ("12° Clear").
fn lens_temp(line: &str) -> String {
    line.split_whitespace().next().unwrap_or_default().to_owned()
}

/// The shelf: no bar. A soft shade rises from the screen edge; on it the
/// clock (time over the date and the weather) at the start, Start, the
/// apps and search in the middle, the tray, status icons and the bell at
/// the end. The app in front stands a little higher, a light line under it.
fn paint_shelf(p: &mut Painter, v: &Islands) {
    let theme = &v.cfg.theme;
    let t = &theme.tokens;
    let m = &t.m;
    let family = theme.font_family.as_str();
    let l = v.layout;
    let (w, h) = v.size;
    let vertical = v.edge.vertical();
    // Ink that reads on the shade whatever the wallpaper.
    let ink = if t.dark { Color::WHITE.with_alpha(0.96) } else { Color::from_u32_rgba(0x1B1A1FFF) };
    let ink2 = ink.with_alpha(0.68);
    let shade = if t.high_contrast {
        m.surface_container
    } else if t.dark {
        Color::from_u32_rgba(0x08060CFF).with_alpha(0.72)
    } else {
        Color::WHITE.with_alpha(0.8)
    };
    // Never quite clear at the far side: the clock's time sits there.
    let far = shade.with_alpha(shade.a * 0.42);
    let full = Rect::new(0.0, 0.0, w, h);
    p.clear(Color::TRANSPARENT);
    match v.edge {
        Edge::Bottom => p.fill_rect_gradient(full, 0.0, h, far, shade),
        Edge::Top => p.fill_rect_gradient(full, 0.0, h, shade, far),
        _ => p.fill_rect(full, shade.with_alpha(shade.a * 0.8)),
    }
    let grow = |h: Hit| 1.0 + 0.08 * (v.lift)(h) - 0.08 * (v.squeeze)(h);
    let layer = |p: &mut Painter, r: Rect, radius: f32, h: Hit| {
        let a = 0.10 * (v.lift)(h) + 0.05 * (v.squeeze)(h);
        if a > 0.0 {
            p.fill_round(r, radius, ink.with_alpha(a));
        }
    };
    // Up, away from the screen edge.
    let away = match v.edge {
        Edge::Bottom => (0.0, -1.0),
        Edge::Top => (0.0, 1.0),
        Edge::Left => (1.0, 0.0),
        Edge::Right => (-1.0, 0.0),
    };

    // The clock: the time, big, over the date and the weather.
    let c = l.clock;
    layer(p, c.inset(-4.0, 2.0), 12.0, Hit::Clock);
    if vertical {
        let lines = clock_lines(v.clock, true);
        let row = 16.0;
        let y0 = c.y + (c.h - lines.len() as f32 * row) / 2.0;
        for (k, line) in lines.iter().enumerate() {
            let st = mat::text(family, wex_core::design::ty::BODY, if k == 0 { Weight::SemiBold } else { Weight::Normal });
            p.text(line, Rect::new(c.x, y0 + k as f32 * row, c.w, row), &st.align(Align::Center), if k == 0 { ink } else { ink2 });
        }
    } else {
        let date = shelf_date_line(v.clock, v.weather);
        let time_st = mat::text(family, wex_core::design::ty::SUBTITLE, Weight::Medium);
        if date.is_empty() {
            p.text(&v.clock.0, c, &time_st, ink);
        } else {
            let mid = c.y + c.h / 2.0;
            p.text(&v.clock.0, Rect::new(c.x + 2.0, mid - 22.0, c.w, 26.0), &time_st, ink);
            p.text(
                &date,
                Rect::new(c.x + 2.0, mid + 3.0, c.w, 16.0),
                &mat::text(family, wex_core::design::ty::CAPTION, Weight::Normal),
                ink2,
            );
        }
    }

    // Start: the ring.
    let lr = mat::scaled(l.launcher, grow(Hit::Launcher));
    let open = v.start_open.clamp(0.0, 1.0);
    if open > 0.0 {
        p.fill_round(lr, lr.h * 0.3, ink.with_alpha(0.12 * open));
    }
    layer(p, lr, lr.h * 0.3, Hit::Launcher);
    let ring_bg = if t.dark { Color::from_u32_rgba(0x141218FF) } else { Color::from_u32_rgba(0xF6F4F8FF) };
    mat::ring_mark(p, lr, ink, t.accent, ring_bg);

    for (i, (g, r)) in v.groups.iter().zip(&l.buttons).enumerate() {
        let hit = Hit::Button(i);
        let active = g.is_active(v.model);
        // The app in front stands 4 DIP higher.
        let rise = if active { 4.0 } else { 0.0 };
        let base = Rect::new(r.x + away.0 * rise, r.y + away.1 * rise, r.w, r.h);
        let rr = mat::scaled(base, grow(hit));
        let dim = g.all_minimized(v.model);
        match (v.quads.get(i).and_then(|q| q.as_ref()), v.marks.get(i), v.keys.get(i)) {
            (Some((icons, names)), _, _) => super::tbgroups::paint_quad(p, rr, icons, names, t, family, if dim { 0.62 } else { 1.0 }),
            (None, Some(mk), Some(key)) => mat::app(p, rr, key, mk, t, family, (v.lift)(hit), dim),
            _ => {}
        }
        if g.is_flashing(v.model) {
            p.stroke_round(rr.inset(-2.0, -2.0), rr.h * 0.3 + 2.0, t.tints[5].fill, 2.0);
        }
        if let Some(Some(b)) = v.bars.get(i) {
            paint_button_bar(p, rr, v.edge, b, t, t.accent, v.now);
        }
        if let Some(Some(bmp)) = v.badges.get(i) {
            paint_badge(p, mat::scaled(rr, 0.72), bmp, ring_bg);
        }
        if g.windows.len() > 1 {
            let (bx, by) = (rr.right() - 2.0, rr.y + 3.0);
            p.fill_circle(bx, by, 7.0, ring_bg);
            p.fill_circle(bx, by, 6.0, t.accent);
            let st = TextStyle::new(family, 8.5).align(Align::Center).weight(Weight::Bold);
            p.text(&g.windows.len().min(99).to_string(), Rect::new(bx - 7.0, by - 6.5, 14.0, 13.0), &st, t.text_on_accent);
        }
        if !g.windows.is_empty() {
            // A line under it, towards the screen edge: the accent, glowing,
            // under the app in front.
            let (len, c) = if active { (22.0, t.accent) } else { (6.0, ink2) };
            let mark = match v.edge {
                Edge::Bottom => Rect::new(r.x + (r.w - len) / 2.0, (h - 5.0).min(r.bottom() + 2.0), len, 3.0),
                Edge::Top => Rect::new(r.x + (r.w - len) / 2.0, (2.0f32).max(r.y - 5.0), len, 3.0),
                Edge::Left => Rect::new((2.0f32).max(r.x - 5.0), r.y + (r.h - len) / 2.0, 3.0, len),
                Edge::Right => Rect::new((w - 5.0).min(r.right() + 2.0), r.y + (r.h - len) / 2.0, 3.0, len),
            };
            if active {
                p.fill_glow(mark.x + mark.w / 2.0, mark.y + mark.h / 2.0, len, 8.0, c.with_alpha(0.55));
            }
            p.fill_round(mark, 1.5, c);
        }
    }
    if let Some(d) = v.drag {
        super::tbgroups::paint_drag(p, l, d, vertical, t);
    }
    if let Some(o) = l.overflow {
        let oo = mat::scaled(o, grow(Hit::Overflow));
        p.fill_round(oo, oo.h / 2.0, ink.with_alpha(0.12));
        layer(p, oo, oo.h / 2.0, Hit::Overflow);
        let st = TextStyle::new(family, wex_core::design::ty::CAPTION).align(Align::Center).weight(Weight::SemiBold);
        p.text(&format!("+{}", v.overflow_count), oo, &st, ink);
    }
    if let Some(sr) = l.search {
        let sr2 = mat::scaled(sr, grow(Hit::Search));
        layer(p, sr2, sr2.h / 2.0, Hit::Search);
        p.text(&wex_core::symbols::SEARCH.to_string(), sr2, &mat::sym(22.0).align(Align::Center), ink2);
    }

    // The end: tray icons, status icons and the bell, bare.
    if let Some(cr) = l.tray_chevron {
        layer(p, cr.inset(1.0, 3.0), 10.0, Hit::TrayChevron);
        p.text(&wex_core::symbols::EXPAND_LESS.to_string(), cr, &mat::sym(18.0), ink);
    }
    for (slot, r) in l.tray.iter().enumerate() {
        layer(p, r.inset(1.0, 3.0), 10.0, Hit::Tray(slot));
        let ir = Rect::new((r.x + (r.w - 16.0) / 2.0).round(), (r.y + (r.h - 16.0) / 2.0).round(), 16.0, 16.0);
        match v.tray_icons.get(slot) {
            Some((Some(bmp), _)) => p.icon(bmp, ir, 1.0),
            Some((None, tip)) => {
                let st = TextStyle::new(family, wex_core::design::ty::CAPTION).align(Align::Center).weight(Weight::SemiBold);
                p.fill_round(ir, 5.0, ink.with_alpha(0.14));
                p.text(&tip.chars().next().map(|c| c.to_uppercase().to_string()).unwrap_or_default(), ir, &st, ink);
            }
            None => {}
        }
    }
    let glyph = TextStyle::new(v.glyph_font, 16.0).align(Align::Center);
    for (i, (iv, r)) in v.views.iter().zip(&l.indicators).enumerate() {
        layer(p, r.inset(1.0, 3.0), 10.0, Hit::Indicator(i));
        let fg = if iv.dim { ink2 } else { ink };
        match &iv.content {
            Content::Glyph(c) => p.text(&c.to_string(), *r, &glyph, fg),
            Content::Symbol(c) => p.text(&c.to_string(), *r, &wex_win::calm::sym(18.0).align(Align::Center), fg),
            Content::Lines(a, b) => {
                let st = TextStyle::new(family, wex_core::design::ty::CAPTION).align(Align::Center);
                let half = r.h / 2.0;
                p.text(a, Rect::new(r.x, r.y + 1.0, r.w, half - 1.0), &st, fg);
                p.text(b, Rect::new(r.x, r.y + half, r.w, half - 1.0), &st, fg);
            }
        }
    }
    if let Some(mr) = l.meters {
        super::tbmeters::paint(p, mr, v.meter_kinds, v.meters, t, family, vertical, false, (v.lift)(Hit::Meters));
    }
    if let Some(b) = l.bell {
        let bb = mat::scaled(b, grow(Hit::Bell));
        if v.center_open {
            p.fill_circle(bb.x + bb.w / 2.0, bb.y + bb.h / 2.0, bb.w / 2.0, ink.with_alpha(0.14));
        }
        layer(p, bb, bb.h / 2.0, Hit::Bell);
        let glyph = if v.focus {
            wex_core::symbols::DO_NOT_DISTURB_ON
        } else if v.unread > 0 {
            wex_core::symbols::NOTIFICATIONS_ACTIVE
        } else {
            wex_core::symbols::NOTIFICATIONS
        };
        p.text(&glyph.to_string(), bb, &mat::sym(20.0).align(Align::Center), if v.unread > 0 { t.text_accent } else { ink });
        if v.unread > 0 && !v.focus {
            // An accent dot, not a count: the shelf stays quiet.
            p.fill_circle(bb.right() - bb.w * 0.28, bb.y + bb.h * 0.26, 4.5, ring_bg);
            p.fill_circle(bb.right() - bb.w * 0.28, bb.y + bb.h * 0.26, 3.5, t.accent);
        }
    }
}

/// The shelf's line under the time: the date, then the weather's
/// temperature (" · 12°") when there is a forecast.
fn shelf_date_line(clock: &(String, String), weather: Option<&(String, String, char)>) -> String {
    // (The weather's symbol is in the symbol font, not the text's.)
    match weather {
        Some((top, _, _)) if !clock.1.is_empty() => format!("{} \u{00B7} {}", clock.1, lens_temp(top)),
        Some((top, _, _)) => lens_temp(top),
        None => clock.1.clone(),
    }
}
