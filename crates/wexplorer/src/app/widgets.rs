//! The desktop's Material layer, over the wallpaper and under the icons:
//! a big clock, the date, weather and focus chips, and a column of widgets
//! (today with the weather, the battery, the focus timer). The clock moves
//! on the taskbar's minute tick; the focus timer ticks every second while it
//! runs. On start everything fades and rises in, one after another.

use std::time::{Duration, Instant};

use windows::Win32::Foundation::HWND;
use windows::Win32::System::Diagnostics::Debug::MessageBeep;
use windows::Win32::UI::WindowsAndMessaging::{KillTimer, SetTimer, MB_ICONASTERISK};

use wex_core::a11y::{id, Action, Node, Role, Tree};
use wex_core::config::Theme;
use wex_core::geom::PxRect;
use wex_core::motion::{stagger, Easing, Tween, Tweens};
use wex_core::widgets::WidgetLayout;
use wex_core::{symbols, Color, Point, Rect};
use wex_win::gfx::{Align, Painter, Weight};

use super::indicators::BatteryState;
use super::mat;
use super::shell::{self, Shell};

/// The focus timer's second tick, on the desktop window.
pub const TIMER_FOCUS: usize = 31;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WPart {
    WeatherChip,
    FocusChip,
    Today,
    Battery,
    Focus,
}

impl WPart {
    const ALL: [WPart; 5] = [WPart::WeatherChip, WPart::FocusChip, WPart::Today, WPart::Battery, WPart::Focus];

    fn key(self) -> u32 {
        100 + WPart::ALL.iter().position(|p| *p == self).unwrap_or(0) as u32
    }
}

#[derive(Default)]
pub struct Widgets {
    tweens: Tweens,
    pub hover: Option<WPart>,
    shown_hover: Option<WPart>,
    entered: bool,
    /// The focus timer ended: the widget says so for a minute.
    done_until: Option<Instant>,
    /// Where the chips were drawn (their widths follow their text).
    chips: [Rect; 2],
}

/// Everything a paint shows, gathered first.
pub struct WidgetView {
    pub layout: WidgetLayout,
    pub time: String,
    pub date: String,
    pub day: String,
    pub weekday: String,
    pub month: String,
    pub weather: Option<(String, String, char, String)>,
    /// The weather is on, though perhaps not fetched yet.
    pub weather_on: bool,
    pub battery: Option<BatteryState>,
    pub focus_running: bool,
    pub focus_clock: String,
    pub focus_label: String,
    /// 0..1 of the focus session gone.
    pub focus_progress: f32,
    pub focus_done: bool,
    pub animations: bool,
}

impl Widgets {
    /// Draw the layer (`origin`: where the main monitor's work area is).
    pub fn paint(&mut self, p: &mut Painter, v: &WidgetView, theme: &Theme) {
        let now = mat::now();
        if !self.entered {
            self.entered = true;
            if v.animations {
                for k in 0..7u32 {
                    self.tweens
                        .set(k, Tween::new(now, 0.0, 1.0, 0.6, Easing::EmphasizedDecelerate).after(0.15 + stagger(k as usize, 0.07, 0.6)));
                }
            }
        }
        let (secs, ease, out) =
            if v.animations { (0.25, Easing::SPRING_FAST, Easing::Standard) } else { (0.0, Easing::Linear, Easing::Linear) };
        if self.shown_hover != self.hover {
            if let Some(h) = self.shown_hover {
                self.tweens.toward(h.key(), now, 1.0, 0.0, secs, out);
            }
            if let Some(h) = self.hover {
                self.tweens.toward(h.key(), now, 0.0, 1.0, secs, ease);
            }
            self.shown_hover = self.hover;
        }
        let tw = &self.tweens;
        let get = |k: u32| tw.get(k, now, 1.0).clamp(0.0, 1.0);
        let lift = |w: WPart| tw.get(w.key(), now, if self.hover == Some(w) { 1.0 } else { 0.0 }).clamp(0.0, 1.3);
        let t = &theme.tokens;
        let m = &t.m;
        let family = theme.font_family.as_str();
        let l = &v.layout;
        let s = |c: char| c.to_string();
        let rise = |r: Rect, e: f32| Rect::new(r.x, r.y + (1.0 - e) * 20.0, r.w, r.h);
        // Straight on the wallpaper: white with a faint shadow, or dark ink
        // with a faint light glow when the wallpaper is bright there.
        let (white, shade, drop) = if theme.light_wallpaper && !theme.high_contrast {
            (Color::parse("#1A1B20").unwrap().with_alpha(0.92), Color::WHITE.with_alpha(0.45), 1.0)
        } else {
            (Color::WHITE, Color::BLACK.with_alpha(0.22), 2.0)
        };
        let shadowed = |p: &mut Painter, text: &str, r: Rect, st: &wex_win::gfx::TextStyle, a: f32| {
            p.big_text(text, Rect::new(r.x + drop * 0.5, r.y + drop, r.w, r.h), st, shade.with_alpha(shade.a * a));
            p.big_text(text, r, st, white.with_alpha(white.a * a));
        };

        // The clock: big, the AM/PM (if any) small beside it.
        let e = get(0);
        let c = rise(l.clock, e);
        let big = mat::text(family, 108.0, Weight::Light);
        let (hm, suffix) = match v.time.rsplit_once(' ') {
            Some((a, b)) if b.chars().all(|ch| ch.is_alphabetic() || ch == '.') => (a, b),
            _ => (v.time.as_str(), ""),
        };
        shadowed(p, hm, c, &big, e);
        if !suffix.is_empty() {
            let w = p.gfx.measure(hm, &big).0;
            let sr = Rect::new(c.x + w + 12.0, c.y + c.h * 0.52, 120.0, 40.0);
            shadowed(p, suffix, sr, &mat::text(family, 26.0, Weight::Light), e);
        }
        let e = get(1);
        shadowed(p, &v.date, rise(l.date, e), &mat::text(family, 22.0, Weight::Normal), e);

        // Glass, faded in with its widget.
        let glass = |p: &mut Painter, r: Rect, radius: f32, a: f32| {
            if a >= 0.999 {
                mat::island(p, r, radius, t.flyout, t);
            } else if p.push_round_clip(r.inset(-24.0, -24.0), 0.0, a) {
                mat::island(p, r, radius, t.flyout, t);
                p.pop_layer();
            }
        };

        // Chips: the weather and the focus timer, on glass.
        let e = get(2);
        let row = rise(l.chips, e);
        let st = mat::text(family, theme.font_size, Weight::Normal);
        let mut x = row.x;
        if let Some((now_line, _, icon, _)) = &v.weather {
            let label = now_line.replacen(' ', " \u{00B7} ", 1);
            let w = p.gfx.measure(&label, &st).0 + 50.0;
            let r = mat::scaled(Rect::new(x, row.y, w, row.h), 1.0 + 0.04 * lift(WPart::WeatherChip));
            glass(p, r, r.h / 2.0, e);
            p.text(&s(*icon), Rect::new(r.x + 8.0, r.y, 26.0, r.h), &mat::sym_filled(18.0), t.warm.with_alpha(e));
            p.text(&label, Rect::new(r.x + 36.0, r.y, r.w - 44.0, r.h), &st, m.on_surface.with_alpha(e));
            self.chips[0] = r;
            x = r.right() + 8.0;
        } else {
            self.chips[0] = Rect::default();
        }
        let w = p.gfx.measure(&v.focus_label, &st).0 + 50.0;
        let r = mat::scaled(Rect::new(x, row.y, w, row.h), 1.0 + 0.04 * lift(WPart::FocusChip));
        glass(p, r, r.h / 2.0, e);
        let ic = if v.focus_running { t.text_accent } else { m.on_surface_variant };
        p.text(&s(symbols::TIMER), Rect::new(r.x + 8.0, r.y, 26.0, r.h), &mat::sym(18.0), ic.with_alpha(e));
        p.text(&v.focus_label, Rect::new(r.x + 36.0, r.y, r.w - 44.0, r.h), &st, m.on_surface.with_alpha(e));
        self.chips[1] = r;
        if !l.column {
            return;
        }

        // Today: the day, then the weather through it.
        let e = get(3);
        let r = mat::scaled(rise(l.today, e), 1.0 + 0.02 * lift(WPart::Today));
        glass(p, r, wex_core::design::shape::SURFACE, e);
        let on = m.on_surface.with_alpha(e);
        let dim = m.on_surface_variant.with_alpha(e);
        p.text(&v.day, Rect::new(r.x + 18.0, r.y + 12.0, 70.0, 56.0), &mat::text(family, 44.0, Weight::Light), on);
        let dw = p.gfx.measure(&v.day, &mat::text(family, 44.0, Weight::Light)).0;
        let tx = r.x + 18.0 + dw + 10.0;
        p.text(&v.weekday, Rect::new(tx, r.y + 22.0, r.right() - tx - 50.0, 20.0), &mat::text(family, 15.0, Weight::SemiBold), on);
        p.text(&v.month, Rect::new(tx, r.y + 42.0, r.right() - tx - 50.0, 18.0), &mat::text(family, 12.5, Weight::Normal), dim);
        let cal = Rect::new(r.right() - 14.0 - 36.0, r.y + 18.0, 36.0, 36.0);
        p.text(&s(symbols::CALENDAR_TODAY), cal, &mat::sym(20.0), t.text_accent.with_alpha(e));
        p.line(r.x + 18.0, r.y + 72.5, r.right() - 18.0, r.y + 72.5, t.divider.with_alpha(t.divider.a * e), 1.0);
        match &v.weather {
            Some((now_line, outlook, icon, range)) => {
                let y = r.y + 80.0;
                p.text(&s(*icon), Rect::new(r.x + 16.0, y, 28.0, 28.0), &mat::sym_filled(20.0), t.warm.with_alpha(e));
                p.text(now_line, Rect::new(r.x + 48.0, y + 2.0, r.w - 64.0, 22.0), &mat::text(family, 14.0, Weight::SemiBold), on);
                // With no hourly forecast the outlook is the range itself.
                let lines: &[&String] = if outlook == range { &[range] } else { &[outlook, range] };
                for (i, line) in lines.iter().enumerate() {
                    let ly = y + 28.0 + 16.0 * i as f32;
                    p.text(line, Rect::new(r.x + 18.0, ly, r.w - 34.0, 18.0), &mat::text(family, 12.5, Weight::Normal), dim);
                }
            }
            None => {
                p.text("A fresh day", Rect::new(r.x + 18.0, r.y + 84.0, r.w - 34.0, 22.0), &mat::text(family, 14.0, Weight::SemiBold), on);
                p.text(
                    if v.weather_on { "Getting the weather…" } else { "Weather is off" },
                    Rect::new(r.x + 18.0, r.y + 104.0, r.w - 34.0, 18.0),
                    &mat::text(family, 12.5, Weight::Normal),
                    dim,
                );
            }
        }

        // The battery, on glass.
        if let (Some(br), Some(b)) = (l.battery, v.battery) {
            let e = get(4);
            let r = mat::scaled(rise(br, e), 1.0 + 0.03 * lift(WPart::Battery));
            let g = t.tints[3];
            glass(p, r, wex_core::design::shape::SURFACE, e);
            let icon = if b.plugged_in { symbols::BATTERY_CHARGING_FULL } else { symbols::BATTERY_FULL };
            p.text(&s(icon), Rect::new(r.x + 14.0, r.y + 12.0, 24.0, 24.0), &mat::sym(20.0), g.fill.with_alpha(e));
            let pct = b.percent.map(|v| format!("{v}%")).unwrap_or_else(|| "—".into());
            p.text(
                &pct,
                Rect::new(r.x + 14.0, r.y + 44.0, r.w - 20.0, 34.0),
                &mat::text(family, 28.0, Weight::Light),
                m.on_surface.with_alpha(e),
            );
            let sub = if b.plugged_in { "Plugged in" } else { "On battery" };
            p.text(
                sub,
                Rect::new(r.x + 14.0, r.y + 78.0, r.w - 20.0, 18.0),
                &mat::text(family, 12.0, Weight::Normal),
                m.on_surface_variant.with_alpha(e),
            );
        }

        // The focus timer: a circle with its progress around it.
        let e = get(5);
        let r = mat::scaled(rise(l.focus, e), (1.0 + 0.04 * lift(WPart::Focus)) * mat::lerp(0.8, 1.0, e));
        let (cx, cy, rad) = (r.x + r.w / 2.0, r.y + r.h / 2.0, r.w / 2.0);
        let fg = m.on_surface;
        glass(p, r, rad, e);
        if v.focus_running {
            p.arc(cx, cy, rad - 6.0, 0.0, 360.0, t.divider.with_alpha(t.divider.a * 1.6 * e), 3.0);
            let sweep = 360.0 * (1.0 - v.focus_progress).max(0.002);
            p.arc(cx, cy, rad - 6.0, 0.0, sweep, t.accent.with_alpha(e), 3.0);
        }
        let icon = if v.focus_done { symbols::CHECK_CIRCLE } else { symbols::TIMER };
        let ic = if v.focus_done { t.success } else { m.on_surface_variant };
        p.text(&s(icon), Rect::new(cx - 12.0, r.y + 16.0, 24.0, 22.0), &mat::sym(20.0), ic.with_alpha(e));
        let clock = if v.focus_done { "Done" } else { v.focus_clock.as_str() };
        p.text(clock, Rect::new(r.x, cy - 16.0, r.w, 34.0), &mat::text(family, 26.0, Weight::Light).align(Align::Center), fg.with_alpha(e));
        let sub = if v.focus_running { "Tap to stop" } else { "Focus" };
        p.text(
            sub,
            Rect::new(r.x, cy + 18.0, r.w, 18.0),
            &mat::text(family, 12.0, Weight::Normal).align(Align::Center),
            m.on_surface_variant.with_alpha(e),
        );
    }

    pub fn moving(&self) -> bool {
        self.tweens.running(mat::now())
    }

    /// The part at `pt` (DIPs in the desktop window).
    pub fn hit(&self, l: &WidgetLayout, pt: Point) -> Option<WPart> {
        if self.chips[0].contains(pt) {
            return Some(WPart::WeatherChip);
        }
        if self.chips[1].contains(pt) {
            return Some(WPart::FocusChip);
        }
        if !l.column {
            return None;
        }
        if l.today.contains(pt) {
            return Some(WPart::Today);
        }
        if l.battery.is_some_and(|b| b.contains(pt)) {
            return Some(WPart::Battery);
        }
        let (cx, cy) = (l.focus.x + l.focus.w / 2.0, l.focus.y + l.focus.h / 2.0);
        ((pt.x - cx).powi(2) + (pt.y - cy).powi(2) <= (l.focus.w / 2.0).powi(2)).then_some(WPart::Focus)
    }
}

/// The widgets' category in the desktop's UI Automation ids.
pub const A11Y: u32 = 2;

impl Shell {
    /// The widgets as UI Automation elements: a group in the desktop's
    /// tree, with the clock as text and the chips and cards as buttons.
    pub fn widget_a11y(&self, t: &mut Tree, origin: PxRect, scale: f32) {
        let Some(v) = self.widget_view() else { return };
        let l = &v.layout;
        let px = |r: Rect| super::a11y::to_px(origin, scale, r);
        let all = if l.column {
            Rect::new(l.clock.x, l.clock.y, l.today.right() - l.clock.x, l.focus.bottom().max(l.chips.bottom()) - l.clock.y)
        } else {
            Rect::new(l.clock.x, l.clock.y, l.clock.w, l.chips.bottom() - l.clock.y)
        };
        let g = t.add(0, Node::item(id(A11Y, 0), Role::Group, "Desktop widgets", px(all)));
        t.add(
            g,
            Node::item(
                id(A11Y, 1),
                Role::Text,
                format!("{}, {}", v.time, v.date),
                px(Rect::new(l.clock.x, l.clock.y, l.clock.w, l.date.bottom() - l.clock.y)),
            ),
        );
        let weather =
            v.weather.as_ref().map(
                |(now, outlook, _, range)| {
                    if outlook == range {
                        format!("{now}, {range}")
                    } else {
                        format!("{now}, {range}. {outlook}")
                    }
                },
            );
        if let Some(w) = &weather {
            t.add(
                g,
                Node::item(id(A11Y, 2), Role::SplitButton, format!("Weather: {w}"), px(self.widgets.chips[0]))
                    .with_help("Opens the week's forecast"),
            );
        }
        let focus = if v.focus_running { format!("Focus: {} left", v.focus_clock) } else { "Start a focus session".to_string() };
        t.add(g, Node::item(id(A11Y, 3), Role::ToggleButton, focus.clone(), px(self.widgets.chips[1])).with_toggle(v.focus_running));
        if !l.column {
            return;
        }
        let today = format!("Today, {}{}", v.date, weather.map(|w| format!(". {w}")).unwrap_or_default());
        t.add(g, Node::item(id(A11Y, 4), Role::Button, today, px(l.today)).with_help("Opens notifications and the calendar"));
        if let (Some(b), Some(r)) = (v.battery, l.battery) {
            let pct = b.percent.map(|p| format!("{p}%")).unwrap_or_else(|| "unknown".into());
            let name = format!("Battery {pct}{}", if b.plugged_in { ", plugged in" } else { "" });
            t.add(g, Node::item(id(A11Y, 5), Role::Button, name, px(r)).with_help("Opens battery settings"));
        }
        t.add(
            g,
            Node::item(id(A11Y, 6), Role::ToggleButton, format!("{focus} ({} minutes)", super::focus::MINUTES), px(l.focus))
                .with_toggle(v.focus_running),
        );
    }

    pub fn widget_a11y_act(&mut self, i: usize, action: Action) {
        let part = match i {
            2 => WPart::WeatherChip,
            3 => WPart::FocusChip,
            4 => WPart::Today,
            5 => WPart::Battery,
            6 => WPart::Focus,
            _ => return,
        };
        if matches!(action, Action::Invoke | Action::Toggle) {
            self.widget_click(part);
            if let Some(h) = self.desktop.as_ref().map(|d| d.hwnd) {
                shell::invalidate(h);
            }
        }
    }

    /// The widgets' layout in the desktop window, when they show.
    pub fn widget_layout(&self) -> Option<WidgetLayout> {
        if !self.cfg.desktop.widgets || self.mode != super::shell::Mode::Shell {
            return None;
        }
        let d = self.desktop.as_ref()?;
        let scale = d.scale();
        let origin = d.origin();
        let work = wex_win::window::primary_monitor()?.work;
        let r = Rect::new(
            (work.left - origin.left) as f32 / scale,
            (work.top - origin.top) as f32 / scale,
            work.width() as f32 / scale,
            work.height() as f32 / scale,
        );
        let battery = self.indicators.as_ref().and_then(|i| i.battery).is_some();
        // Every icon needs a cell: the widgets give way when they would not.
        let (count, size) = self.desk.as_ref().map(|d| (d.items.len(), d.view.size)).unwrap_or((0, Default::default()));
        wex_core::widgets::fitted(r, battery, |a| wex_core::desktop::Grid::new(a, size).capacity() >= count)
    }

    pub fn widget_view(&self) -> Option<WidgetView> {
        let layout = self.widget_layout()?;
        let f = &self.focus_timer;
        let total = super::focus::MINUTES as f32 * 60.0;
        let done = self.widgets.done_until.is_some_and(|t| t > Instant::now());
        Some(WidgetView {
            layout,
            time: super::taskbar::time_text(windows::Win32::Globalization::TIME_NOSECONDS),
            date: mat::date_as("dddd, d MMMM"),
            day: mat::date_as("d"),
            weekday: mat::date_as("dddd"),
            month: mat::date_as("MMMM"),
            weather: self
                .weather
                .forecast
                .as_ref()
                .filter(|_| self.cfg.weather.enabled)
                .map(|w| (format!("{} {}", w.degrees(), w.word()), w.outlook(), w.symbol(), w.range())),
            weather_on: self.cfg.weather.enabled,
            battery: self.indicators.as_ref().and_then(|i| i.battery),
            focus_running: f.running(),
            focus_clock: f.clock(),
            focus_label: f.label(),
            focus_progress: if f.running() { 1.0 - f.left().as_secs_f32() / total } else { 0.0 },
            focus_done: done,
            animations: self.animations,
        })
    }

    /// A click on a widget. True when it took the click.
    pub fn widget_click(&mut self, part: WPart) -> bool {
        match part {
            WPart::WeatherChip | WPart::Today => {
                let at = self.widget_layout().and_then(|l| {
                    let d = self.desktop.as_ref()?;
                    let s = d.scale();
                    let r = if part == WPart::Today { l.today } else { self.widgets.chips[0] };
                    Some((d.origin().left + (r.x * s) as i32, d.origin().top + (r.bottom() * s) as i32))
                });
                if part == WPart::WeatherChip {
                    if let Some(at) = at {
                        self.open_weather_menu_at(at);
                    }
                } else {
                    self.open_center();
                }
            }
            WPart::FocusChip | WPart::Focus => {
                self.focus_timer.toggle();
                self.widgets.done_until = None;
                super::log::info(&format!("focus timer: {}", if self.focus_timer.running() { "started" } else { "stopped" }));
                self.focus_changed();
            }
            WPart::Battery => self.launch_simple("ms-settings:batterysaver", "", super::launch::Origin::Menu),
        }
        true
    }

    /// The focus timer started or stopped: tick while it runs, redraw.
    pub fn focus_changed(&mut self) {
        if let Some(st) = &self.start {
            shell::invalidate(st.hwnd);
        }
        if let Some(h) = self.desk_hwnd_any() {
            unsafe {
                if self.focus_timer.running() {
                    SetTimer(Some(h), TIMER_FOCUS, 1000, None);
                } else {
                    let _ = KillTimer(Some(h), TIMER_FOCUS);
                }
            }
            shell::invalidate(h);
        }
    }

    /// A second of focus went by.
    pub fn focus_tick(&mut self, hwnd: HWND) {
        if !self.focus_timer.running() {
            unsafe {
                let _ = KillTimer(Some(hwnd), TIMER_FOCUS);
            }
            if self.focus_timer.ends.take().is_some() {
                // The session ended by itself.
                super::log::info("focus timer: done");
                self.widgets.done_until = Some(Instant::now() + Duration::from_secs(60));
                unsafe {
                    let _ = MessageBeep(MB_ICONASTERISK);
                }
                if let Some(st) = &self.start {
                    shell::invalidate(st.hwnd);
                }
            }
        }
        self.widgets_invalidate(hwnd);
    }

    fn desk_hwnd_any(&self) -> Option<HWND> {
        self.desktop.as_ref().map(|d| d.hwnd)
    }
}

impl Shell {
    /// The desktop's messages that concern the widgets (before the icons).
    pub(super) fn widget_message(
        &mut self,
        hwnd: HWND,
        msg: u32,
        wp: windows::Win32::Foundation::WPARAM,
        lp: windows::Win32::Foundation::LPARAM,
    ) -> Option<windows::Win32::Foundation::LRESULT> {
        use windows::Win32::Foundation::LRESULT;
        use windows::Win32::UI::WindowsAndMessaging::{WM_LBUTTONDOWN, WM_MOUSEMOVE, WM_TIMER};
        if msg == WM_TIMER && wp.0 == TIMER_FOCUS {
            self.focus_tick(hwnd);
            return Some(LRESULT(0));
        }
        if msg != WM_MOUSEMOVE && msg != WM_LBUTTONDOWN {
            return None;
        }
        let l = self.widget_layout()?;
        let scale = self.desktop.as_ref()?.scale();
        let pt = Point::new(wex_win::util::x_of(lp) as f32 / scale, wex_win::util::y_of(lp) as f32 / scale);
        let part = self.widgets.hit(&l, pt);
        if msg == WM_MOUSEMOVE {
            if part != self.widgets.hover {
                self.widgets.hover = part;
                self.widgets_invalidate(hwnd);
            }
            // The icons still see the move (their hover ends).
            return None;
        }
        let part = part?;
        self.close_menu();
        self.widget_click(part);
        Some(LRESULT(0))
    }
}
