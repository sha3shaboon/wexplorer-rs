//! The desktop's layer over the wallpaper and under the icons: a big
//! clock, the date, and the weather and focus chips. The widget board
//! beside them is [`super::board`]. The clock moves on the taskbar's minute
//! tick; the focus timer ticks every second while it runs. On start
//! everything fades and rises in, one after another.

use std::time::{Duration, Instant};

use windows::Win32::Foundation::HWND;
use windows::Win32::System::Diagnostics::Debug::MessageBeep;
use windows::Win32::UI::WindowsAndMessaging::{KillTimer, SetTimer, MB_ICONASTERISK};

use wex_core::a11y::{id, Action, Node, Role, Tree};
use wex_core::config::Theme;
use wex_core::geom::PxRect;
use wex_core::i18n::{tr, tr_fmt};
use wex_core::motion::{dur, stagger, Easing, Tween, Tweens};
use wex_core::widgets::WidgetLayout;
use wex_core::{symbols, Color, Point, Rect};
use wex_win::gfx::{Painter, Weight};

use super::mat;
use super::shell::{self, Shell};

/// The focus timer's second tick, on the desktop window.
pub const TIMER_FOCUS: usize = 31;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WPart {
    WeatherChip,
    FocusChip,
}

impl WPart {
    const ALL: [WPart; 2] = [WPart::WeatherChip, WPart::FocusChip];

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
    pub weather: Option<(String, String, char, String)>,
    pub focus_running: bool,
    pub focus_label: String,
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
                    self.tweens.set(
                        k,
                        Tween::new(now, 0.0, 1.0, dur::DESKTOP, Easing::EmphasizedDecelerate)
                            .after(0.1 + stagger(k as usize, dur::DESKTOP_STAGGER_STEP, dur::DESKTOP_STAGGER_MAX)),
                    );
                }
            }
        }
        let (secs, ease, out) = mat::hover_motion(v.animations);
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
            shadowed(p, suffix, sr, &mat::text(family, wex_core::design::ty::TITLE, Weight::Light), e);
        }
        let e = get(1);
        shadowed(p, &v.date, rise(l.date, e), &mat::text(family, wex_core::design::ty::SUBTITLE, Weight::Normal), e);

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
    }

    /// The focus timer ended a little while ago (its widget says Done).
    pub fn focus_done(&self) -> bool {
        self.done_until.is_some_and(|t| t > Instant::now())
    }

    /// The focus timer ended by itself (seen by the island first).
    pub fn mark_focus_done(&mut self) {
        self.done_until = Some(Instant::now() + Duration::from_secs(60));
    }

    pub fn clear_done(&mut self) {
        self.done_until = None;
    }

    pub fn moving(&self) -> bool {
        self.tweens.running(mat::now())
    }

    /// The part at `pt` (DIPs in the desktop window).
    pub fn hit(&self, l: &WidgetLayout, pt: Point) -> Option<WPart> {
        if self.chips[0].contains(pt) {
            return Some(WPart::WeatherChip);
        }
        let _ = l;
        self.chips[1].contains(pt).then_some(WPart::FocusChip)
    }
}

/// The widgets' category in the desktop's UI Automation ids.
pub const A11Y: u32 = 2;

impl Shell {
    /// The widgets as UI Automation elements: a group in the desktop's
    /// tree, with the clock as text, the chips as buttons, and each widget
    /// on the board as a button named for what it shows.
    pub fn widget_a11y(&mut self, t: &mut Tree, origin: PxRect, scale: f32) {
        let Some(v) = self.widget_view() else { return };
        let l = &v.layout;
        let axis = self.desk_axis();
        let px = |r: Rect| {
            let r = match axis {
                Some(a) => Rect::new(a - r.x - r.w, r.y, r.w, r.h),
                None => r,
            };
            super::a11y::to_px(origin, scale, r)
        };
        let mut all = Rect::new(l.clock.x, l.clock.y, l.clock.w, l.chips.bottom() - l.clock.y);
        if let Some(b) = l.board {
            let r = b.rect();
            let (x, y) = (all.x.min(r.x), all.y.min(r.y));
            all = Rect::new(x, y, all.right().max(r.right()) - x, all.bottom().max(r.bottom()) - y);
        }
        let g = t.add(0, Node::item(id(A11Y, 0), Role::Group, tr("Desktop widgets"), px(all)));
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
                Node::item(id(A11Y, 2), Role::SplitButton, tr_fmt("Weather: {w}", &[("w", w)]), px(self.widgets.chips[0]))
                    .with_help(tr("Opens the week's forecast")),
            );
        }
        let focus = if v.focus_running {
            tr_fmt("Focus: {time} left", &[("time", &self.focus_timer.clock())])
        } else {
            tr("Start a focus session").to_string()
        };
        t.add(g, Node::item(id(A11Y, 3), Role::ToggleButton, focus, px(self.widgets.chips[1])).with_toggle(v.focus_running));
        let Some(b) = l.board else { return };
        let bv = self.board_view();
        let grid = b.grid;
        for it in self.wdesk.shown() {
            let name = super::board::describe(it, &bv, &self.wdesk);
            let node =
                Node::item(id(A11Y, 100 + it.id as usize), Role::Button, name, px(grid.rect(it))).with_help(tr("Right-click for options"));
            t.add(g, node);
        }
    }

    pub fn widget_a11y_act(&mut self, i: usize, action: Action) {
        if !matches!(action, Action::Invoke | Action::Toggle) {
            return;
        }
        match i {
            2 => {
                self.widget_click(WPart::WeatherChip);
            }
            3 => {
                self.widget_click(WPart::FocusChip);
            }
            n if n >= 100 => {
                // A widget: as a click on its card.
                let id = (n - 100) as u32;
                if let (Some(r), Some(h)) = (self.wdesk.rect_of(id), self.desktop.as_ref().map(|d| d.hwnd)) {
                    let scale = self.desktop.as_ref().map(|d| d.scale()).unwrap_or(1.0);
                    let lp = windows::Win32::Foundation::LPARAM(
                        ((((r.y + 20.0) * scale) as isize) << 16) | (((r.x + 20.0) * scale) as isize & 0xFFFF),
                    );
                    let pt = Point::new(r.x + 20.0, r.y + 20.0);
                    use windows::Win32::UI::WindowsAndMessaging::{WM_LBUTTONDOWN, WM_LBUTTONUP};
                    self.board_input(wex_core::board::Where::Desktop, h, WM_LBUTTONDOWN, Default::default(), lp, pt);
                    self.board_input(wex_core::board::Where::Desktop, h, WM_LBUTTONUP, Default::default(), lp, pt);
                }
            }
            _ => return,
        }
        if let Some(h) = self.desktop.as_ref().map(|d| d.hwnd) {
            shell::invalidate(h);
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
        // Every icon needs a cell: the board narrows, then goes, when they
        // would not. Hidden icons need none.
        let (count, size) =
            self.desk.as_ref().map(|d| (if d.view.show_icons { d.items.len() } else { 0 }, d.view.size)).unwrap_or((0, Default::default()));
        let cols = self.wdesk.board.cols.max(self.cfg.widgets.desktop_cols());
        let mut l = wex_core::widgets::fitted(r, cols, |a| wex_core::desktop::Grid::new(a, size).capacity() >= count)?;
        // An empty board takes no room unless it is being edited.
        if self.wdesk.board.items.is_empty() && !self.wdesk.edit && l.board.is_some() {
            l.board = None;
            l.icons = Rect::new(r.x, l.icons.y, r.w, l.icons.h);
        }
        Some(l)
    }

    pub fn widget_view(&self) -> Option<WidgetView> {
        let layout = self.widget_layout()?;
        let f = &self.focus_timer;
        Some(WidgetView {
            layout,
            time: super::taskbar::time_text(windows::Win32::Globalization::TIME_NOSECONDS),
            date: mat::weekday_date(),
            weather: self
                .weather
                .forecast
                .as_ref()
                // Once on screen is enough: not here when the taskbar's
                // weather island already shows it.
                .filter(|_| self.cfg.weather.enabled && !self.taskbar_shows_weather())
                .map(|w| (format!("{} {}", w.degrees(), w.word()), w.outlook(), w.symbol(), w.range())),
            focus_running: f.running(),
            focus_label: f.label(),
            animations: self.animations,
        })
    }

    /// A click on a chip. True when it took the click.
    pub fn widget_click(&mut self, part: WPart) -> bool {
        match part {
            WPart::WeatherChip => {
                let at = self.desktop.as_ref().map(|d| {
                    let s = d.scale();
                    let r = self.widgets.chips[0];
                    (d.origin().left + (r.x * s) as i32, d.origin().top + (r.bottom() * s) as i32)
                });
                if let Some(at) = at {
                    self.open_weather_menu_at(at);
                }
            }
            WPart::FocusChip => {
                self.focus_timer.toggle();
                self.widgets.done_until = None;
                super::log::info(&format!("focus timer: {}", if self.focus_timer.running() { "started" } else { "stopped" }));
                self.focus_changed();
            }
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
        self.board_invalidate(wex_core::board::Where::Panel);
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
        self.board_invalidate(wex_core::board::Where::Panel);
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
        use windows::Win32::UI::WindowsAndMessaging::*;
        if msg == WM_TIMER && wp.0 == TIMER_FOCUS {
            self.focus_tick(hwnd);
            return Some(LRESULT(0));
        }
        let typing = self.wdesk.typing.is_some() || self.wdesk.edit;
        let mouse = matches!(msg, WM_MOUSEMOVE | WM_LBUTTONDOWN | WM_LBUTTONDBLCLK | WM_LBUTTONUP | WM_RBUTTONUP);
        let keys = matches!(msg, WM_KEYDOWN | WM_SYSKEYDOWN | WM_CHAR) && typing;
        if !mouse && !keys && msg != WM_MOUSEWHEEL {
            return None;
        }
        let l = self.widget_layout()?;
        let scale = self.desktop.as_ref()?.scale();
        let pt = if msg == WM_MOUSEWHEEL {
            // Wheel points are on screen.
            let o = self.desktop.as_ref()?.origin();
            Point::new((wex_win::util::x_of(lp) - o.left) as f32 / scale, (wex_win::util::y_of(lp) - o.top) as f32 / scale)
        } else {
            Point::new(wex_win::util::x_of(lp) as f32 / scale, wex_win::util::y_of(lp) as f32 / scale)
        };
        // Where the widgets have it (they are drawn mirrored right to left).
        let pt = self.desk_flip_point(pt);
        if l.board.is_some() {
            if let Some(r) = self.board_input(wex_core::board::Where::Desktop, hwnd, msg, wp, lp, pt) {
                return Some(r);
            }
        }
        if keys || msg == WM_MOUSEWHEEL || msg == WM_RBUTTONUP || msg == WM_LBUTTONUP || msg == WM_LBUTTONDBLCLK {
            return None;
        }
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
