//! The screen ruler (Win+Shift+M) and the colour picker's history panel,
//! both on the frozen-screen overlay of `snip.rs`.
//!
//! The ruler finds the edges around the pointer in the frozen screen and
//! draws the distances between them; a click copies what it reads. The
//! picker shows the colours picked before, newest first: a click on one
//! copies it again, and the format can be chosen there.

use wex_core::i18n::{tr, tr_fmt};
use windows::Win32::Foundation::{HWND, LRESULT, WPARAM};
use windows::Win32::UI::Input::KeyboardAndMouse::{ReleaseCapture, SetCapture, VIRTUAL_KEY, VK_RETURN, VK_TAB};
use windows::Win32::UI::WindowsAndMessaging::*;

use wex_core::design::Tokens;
use wex_core::snip::Purpose;
use wex_core::tools::{format_color, ColorFormat};
use wex_core::utilities::{self, panel, ColorHistory, Reading, RulerMode};
use wex_core::{symbols, Color, Point, Rect};
use wex_win::calm;
use wex_win::gfx::{Align, Painter, TextStyle, Weight};

use super::log;
use super::osd::OsdKind;
use super::shell::{self, Shell};
use super::snip::{Snip, BAR_TOP, BUTTON, GAP};

/// What the pointer is over, in the ruler's bar or the history panel.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MHit {
    Mode(RulerMode),
    Close,
    Format(ColorFormat),
    Swatch(usize),
    Row(usize),
}

/// The ruler's and the history panel's state on the overlay.
#[derive(Debug, Default)]
pub struct Measure {
    pub mode: RulerMode,
    /// A box being dragged out (where it started, screen pixels).
    pub start: Option<(i32, i32)>,
    /// A box let go of, shown until the next one.
    pub fixed: Option<((i32, i32), (i32, i32))>,
    /// What the last frame drew besides the screen (overlay DIPs), so
    /// the next one redraws only that and what it adds.
    pub drawn: Vec<Rect>,
    pub painted: bool,
    /// The text last copied, shown in the hint.
    pub copied: Option<String>,
    pub hover: Option<MHit>,
    pub pressed: Option<MHit>,
    /// The swatch last pointed at, and the colour last under the pointer
    /// outside the panel: what the panel's rows show.
    pub sel: Option<usize>,
    pub last: Option<(u8, u8, u8)>,
}

const FORMATS: [ColorFormat; 3] = [ColorFormat::Hex, ColorFormat::Rgb, ColorFormat::Hsl];

fn format_name(f: ColorFormat) -> &'static str {
    match f {
        ColorFormat::Hex => "hex",
        ColorFormat::Rgb => "rgb",
        ColorFormat::Hsl => "hsl",
    }
}

fn format_label(f: ColorFormat) -> &'static str {
    match f {
        ColorFormat::Hex => "HEX",
        ColorFormat::Rgb => "RGB",
        ColorFormat::Hsl => "HSL",
    }
}

fn rgb8((r, g, b): (u8, u8, u8)) -> Color {
    Color::rgba(r as f32 / 255.0, g as f32 / 255.0, b as f32 / 255.0, 1.0)
}

fn grow(r: Rect, d: f32) -> Rect {
    Rect::new(r.x - d, r.y - d, r.w + d * 2.0, r.h + d * 2.0)
}

fn at(r: Rect, o: Point, k: f32) -> Rect {
    Rect::new(o.x + r.x * k, o.y + r.y * k, r.w * k, r.h * k)
}

/// The history panel as one frame draws it (overlay DIPs).
pub struct PanelView {
    pub rect: Rect,
    pub k: f32,
    pub title: Rect,
    pub formats: [Rect; 3],
    pub swatches: Vec<Rect>,
    pub chosen: Rect,
    pub rows: [Rect; 3],
    pub colors: Vec<(u8, u8, u8)>,
    /// The colour the rows show.
    pub current: Option<(u8, u8, u8)>,
    pub format: ColorFormat,
    pub hover: Option<MHit>,
    pub pressed: Option<MHit>,
}

impl PanelView {
    fn hit(&self, pt: Point) -> Option<MHit> {
        if !self.rect.contains(pt) {
            return None;
        }
        if let Some(i) = self.formats.iter().position(|r| r.contains(pt)) {
            return Some(MHit::Format(FORMATS[i]));
        }
        if let Some(i) = self.swatches.iter().position(|r| grow(*r, 2.0).contains(pt)) {
            return Some(MHit::Swatch(i));
        }
        if self.current.is_some() {
            if let Some(i) = self.rows.iter().position(|r| r.contains(pt)) {
                return Some(MHit::Row(i));
            }
        }
        None
    }
}

/// The ruler's bar: the four modes and close (overlay DIPs).
fn ruler_bar(s: &Snip) -> (Rect, [Rect; 5]) {
    let k = s.bar_scale / s.scale();
    let mon = s.to_dip(s.bar_monitor);
    let (b, g, pad) = (BUTTON * k, GAP * k, 6.0 * k);
    let w = pad * 2.0 + b * 5.0 + g * 4.0 + 10.0 * k;
    let bar = Rect::new((mon.x + (mon.w - w) / 2.0).round(), (mon.y + BAR_TOP * k).round(), w, b + pad * 2.0);
    let mut x = bar.x + pad;
    let mut out = [Rect::default(); 5];
    for (i, r) in out.iter_mut().enumerate() {
        if i == 4 {
            x += 10.0 * k;
        }
        *r = Rect::new(x, bar.y + pad, b, b);
        x += b + g;
    }
    (bar, out)
}

fn ruler_hit(s: &Snip, pt: Point) -> Option<MHit> {
    let (bar, b) = ruler_bar(s);
    if !bar.contains(pt) {
        return None;
    }
    b.iter().position(|r| r.contains(pt)).map(|i| if i < 4 { MHit::Mode(RulerMode::ALL[i]) } else { MHit::Close })
}

/// What the ruler reads with the pointer at `mouse` (shot pixels).
fn ruler_reading(s: &Snip) -> Option<Reading> {
    let rel = |p: (i32, i32)| (p.0 - s.bounds.left, p.1 - s.bounds.top);
    let m = rel(s.mouse);
    match s.meas.mode {
        RulerMode::Bounds => match (s.meas.start, s.meas.fixed) {
            (Some(a), _) => utilities::reading(RulerMode::Bounds, m, Some(rel(a)), None),
            (None, Some((a, b))) => utilities::reading(RulerMode::Bounds, rel(b), Some(rel(a)), None),
            _ => None,
        },
        mode => {
            let e = utilities::edges(&s.shot.pixels, s.shot.width, s.shot.height, m.0, m.1, utilities::EDGE_TOLERANCE);
            utilities::reading(mode, m, None, e)
        }
    }
}

fn mode_glyph(m: RulerMode) -> char {
    match m {
        RulerMode::Spacing => symbols::SQUARE_FOOT,
        RulerMode::Horizontal => symbols::STRAIGHTEN,
        RulerMode::Vertical => symbols::HEIGHT,
        RulerMode::Bounds => symbols::CROP_FREE,
    }
}

impl Shell {
    /// Win+Shift+M: the screen ruler.
    pub fn start_ruler(&mut self) {
        self.open_snip(Purpose::Ruler);
    }

    fn history_file(&self) -> std::path::PathBuf {
        match &self.opts.selftest {
            Some(dir) => dir.join("colors.json"),
            None => super::paths::config_dir().join("colors.json"),
        }
    }

    /// The colours picked before (read from disk the first time).
    pub fn color_history(&mut self) -> &mut ColorHistory {
        if self.color_history.is_none() {
            let text = std::fs::read_to_string(self.history_file()).unwrap_or_default();
            self.color_history = Some(ColorHistory::from_json(&text));
        }
        self.color_history.get_or_insert_with(Default::default)
    }

    pub fn remember_color(&mut self, rgb: (u8, u8, u8)) {
        self.color_history().push(rgb);
        let path = self.history_file();
        let text = self.color_history().to_json();
        if let Some(dir) = path.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        if let Err(e) = std::fs::write(&path, text) {
            log::warn(&format!("colour history: can't save {}: {e}", path.display()));
        }
    }

    /// Copy `text` and say so on the overlay (the ruler stays open).
    fn copy_reading(&mut self, text: String) {
        let ok = wex_win::clipboard::set_text(self.controller, &text);
        log::info(&format!("ruler: copied {text:?} ({ok})"));
        if let Some(s) = &mut self.snip {
            s.meas.copied = Some(text);
            s.meas.painted = false;
            shell::invalidate(s.hwnd);
        }
    }

    pub fn paint_ruler(&mut self) {
        let theme = &self.cfg.theme;
        let t = &theme.tokens;
        let family = theme.font_family.clone();
        let fsize = theme.font_size;
        let Some(s) = &mut self.snip else { return };
        shell::validate_paint(s.hwnd);
        let scale = s.scale();
        let k = s.bar_scale / scale;
        let full = s.to_dip(s.bounds);
        let reading = ruler_reading(s);
        let (bar, buttons) = ruler_bar(s);
        let d = |v: f32| v / scale;
        let lines: Vec<(Point, Point)> = reading
            .as_ref()
            .map(|r| r.lines.iter().map(|(a, b)| (Point::new(d(a.x), d(a.y)), Point::new(d(b.x), d(b.y)))).collect())
            .unwrap_or_default();
        let frame = reading.as_ref().and_then(|r| r.frame).map(|f| Rect::new(d(f.x), d(f.y), d(f.w), d(f.h)));
        let label_st = TextStyle::new(&family, fsize * k).weight(Weight::SemiBold).align(Align::Center);
        let hint_st = TextStyle::new(&family, fsize * k).align(Align::Center);
        let label = reading.as_ref().map(|r| r.label.clone());
        let mouse = Point::new(d((s.mouse.0 - s.bounds.left) as f32), d((s.mouse.1 - s.bounds.top) as f32));
        let mon = s.monitors.iter().find(|m| m.contains(s.mouse.0, s.mouse.1)).map(|m| s.to_dip(*m)).unwrap_or(full);
        let label_rect = label.as_ref().map(|l| {
            let w = self.gfx.measure(l, &label_st).0 + 20.0 * k;
            let h = 28.0 * k;
            let mut r = Rect::new(mouse.x + 16.0 * k, mouse.y + 18.0 * k, w, h);
            if r.right() > mon.right() {
                r.x = mouse.x - 16.0 * k - w;
            }
            if r.bottom() > mon.bottom() {
                r.y = mouse.y - 18.0 * k - h;
            }
            r
        });
        let hint = match &s.meas.copied {
            Some(c) => tr_fmt("Copied {value}", &[("value", c)]),
            None if s.meas.mode == RulerMode::Bounds => tr("Drag a box to measure it \u{b7} Esc to close").into(),
            None => tr_fmt(
                "{ruler} \u{b7} Click to copy \u{b7} Tab for the next ruler \u{b7} Esc to close",
                &[("ruler", &tr(s.meas.mode.label()))],
            ),
        };
        let hint_w = self.gfx.measure(&hint, &hint_st).0 + 32.0 * k;
        let hint_rect = Rect::new(bar.x + (bar.w - hint_w) / 2.0, bar.bottom() + 8.0 * k, hint_w, 30.0 * k);
        // This frame's marks; the next frame redraws them and its own.
        let mut marks: Vec<Rect> =
            lines.iter().map(|(a, b)| grow(Rect::new(a.x.min(b.x), a.y.min(b.y), (a.x - b.x).abs(), (a.y - b.y).abs()), 8.0 * k)).collect();
        marks.extend(frame.map(|f| grow(f, 4.0 * k)));
        marks.extend(label_rect.map(|r| grow(r, 4.0 * k)));
        marks.push(grow(bar, 24.0 * k));
        marks.push(grow(Rect::new(full.x, hint_rect.y, full.w, hint_rect.h), 4.0));
        let dirty = if s.meas.painted {
            let mut d = std::mem::take(&mut s.meas.drawn);
            d.extend(marks.iter().copied());
            Some(d)
        } else {
            None
        };
        s.meas.drawn = marks;
        s.meas.painted = true;
        let (mode, hover, pressed) = (s.meas.mode, s.meas.hover, s.meas.pressed);
        let bitmap = s.bitmap.clone();
        let result = s.surface.draw_in(dirty.as_deref(), |p| {
            p.clear(Color::TRANSPARENT);
            if let Some(b) = &bitmap {
                p.bitmap(b, full, 1.0);
            }
            let halo = Color::rgba(0.0, 0.0, 0.0, 0.45);
            if let Some(f) = frame {
                p.fill_rect(f, t.accent.with_alpha(0.14));
                p.stroke_round(f, 0.0, halo, 3.0);
                p.stroke_round(f, 0.0, t.accent, 1.0);
            }
            let tick = 6.0 * k;
            for (a, b) in &lines {
                p.line(a.x, a.y, b.x, b.y, halo, 3.0);
                p.line(a.x, a.y, b.x, b.y, t.accent, 1.0);
                let across = (a.y - b.y).abs() < 0.5;
                for e in [a, b] {
                    if across {
                        p.line(e.x, e.y - tick, e.x, e.y + tick, t.accent, 1.0);
                    } else {
                        p.line(e.x - tick, e.y, e.x + tick, e.y, t.accent, 1.0);
                    }
                }
            }
            if let (Some(r), Some(l)) = (label_rect, &label) {
                calm::hint(p, r, l, &label_st);
            }
            calm::floating(p, bar, wex_core::design::shape::CARD * k, t);
            for (i, r) in buttons.iter().enumerate() {
                let h = if i < 4 { MHit::Mode(RulerMode::ALL[i]) } else { MHit::Close };
                let st = calm::State::new(hover == Some(h), pressed == Some(h));
                let (glyph, on) = if i < 4 { (mode_glyph(RulerMode::ALL[i]), RulerMode::ALL[i] == mode) } else { (symbols::CLOSE, false) };
                calm::tool(p, *r, glyph, 20.0 * k, on, false, st, t);
            }
            let x = (buttons[3].right() + buttons[4].x) / 2.0;
            p.line(x, bar.y + 12.0 * k, x, bar.bottom() - 12.0 * k, t.divider, 1.0);
            calm::hint(p, hint_rect, &hint, &hint_st);
        });
        if let Err(e) = result {
            self.render_failed("screen ruler", &e);
        }
    }

    fn set_ruler_mode(&mut self, m: RulerMode) {
        if let Some(s) = &mut self.snip {
            s.meas.mode = m;
            s.meas.start = None;
            s.meas.fixed = None;
            s.meas.copied = None;
            s.meas.painted = false;
            shell::invalidate(s.hwnd);
        }
    }

    /// The ruler's share of the overlay's messages; None leaves one to
    /// the overlay (Esc, right-click and losing the foreground close it).
    pub fn ruler_message(&mut self, hwnd: HWND, msg: u32, wp: WPARAM, pt: Point, screen: (i32, i32)) -> Option<LRESULT> {
        match msg {
            WM_MOUSEMOVE => {
                let s = self.snip.as_mut()?;
                s.mouse = screen;
                s.meas.hover = ruler_hit(s, pt);
                shell::invalidate(hwnd);
            }
            WM_LBUTTONDOWN => {
                let s = self.snip.as_mut()?;
                s.mouse = screen;
                if let Some(h) = ruler_hit(s, pt) {
                    s.meas.pressed = Some(h);
                } else if s.meas.mode == RulerMode::Bounds {
                    s.meas.start = Some(screen);
                    s.meas.fixed = None;
                    s.meas.copied = None;
                } else if let Some(r) = ruler_reading(s) {
                    self.copy_reading(utilities::copy_text(&r));
                }
                unsafe { SetCapture(hwnd) };
                shell::invalidate(hwnd);
            }
            WM_LBUTTONUP => {
                unsafe {
                    let _ = ReleaseCapture();
                }
                let s = self.snip.as_mut()?;
                s.mouse = screen;
                if let Some(h) = s.meas.pressed.take() {
                    if ruler_hit(s, pt) == Some(h) {
                        match h {
                            MHit::Mode(m) => self.set_ruler_mode(m),
                            MHit::Close => self.close_snip(),
                            _ => {}
                        }
                    }
                    shell::invalidate(hwnd);
                    return Some(LRESULT(0));
                }
                if let Some(a) = s.meas.start.take() {
                    s.meas.fixed = Some((a, screen));
                    if let Some(r) = ruler_reading(s) {
                        self.copy_reading(utilities::copy_text(&r));
                    }
                }
                shell::invalidate(hwnd);
            }
            WM_KEYDOWN | WM_SYSKEYDOWN => {
                let key = VIRTUAL_KEY(wp.0 as u16);
                let mode = self.snip.as_ref()?.meas.mode;
                let i = RulerMode::ALL.iter().position(|m| *m == mode).unwrap_or(0);
                match key {
                    VK_TAB => self.set_ruler_mode(RulerMode::ALL[(i + 1) % RulerMode::ALL.len()]),
                    k if (0x31..=0x34).contains(&k.0) => self.set_ruler_mode(RulerMode::ALL[(k.0 - 0x31) as usize]),
                    VK_RETURN => {
                        let r = ruler_reading(self.snip.as_ref()?)?;
                        self.copy_reading(utilities::copy_text(&r));
                    }
                    _ => return None,
                }
            }
            WM_SETCURSOR => {
                let s = self.snip.as_ref()?;
                let c = if s.meas.hover.is_some() { IDC_ARROW } else { IDC_CROSS };
                unsafe {
                    if let Ok(cur) = LoadCursorW(None, c) {
                        SetCursor(Some(cur));
                    }
                }
                return Some(LRESULT(1));
            }
            _ => return None,
        }
        Some(LRESULT(0))
    }

    /// What the ruler reads now, for the self-test: (mode, w, h, copied).
    pub fn ruler_state(&self) -> Option<(RulerMode, i32, i32, Option<String>)> {
        let s = self.snip.as_ref().filter(|s| s.purpose == Purpose::Ruler)?;
        let r = ruler_reading(s);
        Some((s.meas.mode, r.as_ref().map_or(0, |r| r.w), r.as_ref().map_or(0, |r| r.h), s.meas.copied.clone()))
    }

    /// Point the ruler at `screen` as a mouse move would, for the self-test.
    pub fn ruler_point(&mut self, screen: (i32, i32)) {
        if let Some(s) = &mut self.snip {
            s.mouse = screen;
            shell::invalidate(s.hwnd);
        }
    }

    // ---- The colour history panel ----

    /// The panel as the next frame draws it, while the picker is open.
    pub fn color_panel_view(&mut self) -> Option<PanelView> {
        if self.snip.as_ref().is_none_or(|s| s.purpose != Purpose::Color) {
            return None;
        }
        let colors: Vec<(u8, u8, u8)> = {
            let h = self.color_history();
            (0..h.colors.len()).filter_map(|i| h.rgb(i)).collect()
        };
        let format = ColorFormat::parse(&self.cfg.tools.color_format);
        let s = self.snip.as_ref()?;
        let k = s.bar_scale / s.scale();
        let mon = s.to_dip(s.bar_monitor);
        let l = panel::layout(colors.len());
        let o = Point::new((mon.x + (mon.w - l.w * k) / 2.0).round(), (mon.y + BAR_TOP * k).round());
        let pick = at(l.pick, o, k);
        let fw = pick.w / 3.0;
        let formats = [0, 1, 2].map(|i| Rect::new(pick.x + i as f32 * fw, pick.y, fw, pick.h));
        let current = match s.meas.sel {
            Some(i) => colors.get(i).copied(),
            None => s.meas.last,
        };
        Some(PanelView {
            rect: Rect::new(o.x, o.y, l.w * k, l.h * k),
            k,
            title: at(l.title, o, k),
            formats,
            swatches: l.swatches.iter().map(|r| at(*r, o, k)).collect(),
            chosen: at(l.chosen, o, k),
            rows: l.rows.map(|r| at(r, o, k)),
            colors,
            current,
            format,
            hover: s.meas.hover,
            pressed: s.meas.pressed,
        })
    }

    /// The pointer moved on the picker: what the panel points at, or the
    /// colour under the pointer outside it.
    pub fn color_panel_hover(&mut self, pt: Point) {
        let hit = self.color_panel_view().and_then(|v| v.hit(pt));
        let inside = self.color_panel_view().is_some_and(|v| v.rect.contains(pt));
        let Some(s) = &mut self.snip else { return };
        s.meas.hover = hit;
        if let Some(MHit::Swatch(i)) = hit {
            s.meas.sel = Some(i);
        }
        if !inside {
            s.meas.sel = None;
            s.meas.last = s.color_at_screen(s.mouse.0, s.mouse.1);
        }
    }

    /// A click on the panel; false when it wasn't on the panel.
    pub fn color_panel_click(&mut self, pt: Point) -> bool {
        let Some(v) = self.color_panel_view() else { return false };
        if !v.rect.contains(pt) {
            return false;
        }
        match v.hit(pt) {
            Some(MHit::Format(f)) => {
                if let Some(setting) = wex_core::settings::find("tools.color_format") {
                    self.set_setting(setting, wex_core::settings::Value::Str(format_name(f).into()));
                }
                if let Some(s) = &self.snip {
                    shell::invalidate(s.hwnd);
                }
            }
            Some(MHit::Swatch(i)) => {
                if let Some(rgb) = v.colors.get(i).copied() {
                    self.close_snip();
                    self.copy_color(rgb, v.format);
                }
            }
            Some(MHit::Row(i)) => {
                if let Some(rgb) = v.current {
                    self.close_snip();
                    self.copy_color(rgb, FORMATS[i]);
                }
            }
            _ => {}
        }
        true
    }

    /// Copy `rgb` as `f`, keep it in the history and say so.
    pub fn copy_color(&mut self, rgb: (u8, u8, u8), f: ColorFormat) {
        let text = format_color(rgb.0, rgb.1, rgb.2, f);
        let copied = wex_win::clipboard::set_text(self.controller, &text);
        log::info(&format!("colour picker: {text}, copied {copied}"));
        self.remember_color(rgb);
        self.last_color = Some(text.clone());
        self.show_osd(OsdKind::Note(symbols::COLORIZE, tr_fmt("Copied {value}", &[("value", &text)])));
    }

    pub fn ruler_a11y(&mut self) -> Option<wex_core::a11y::Tree> {
        use wex_core::a11y::{id, Node, Role, Tree};
        let s = self.snip.as_ref()?;
        let origin = wex_win::window::window_rect(s.hwnd);
        let scale = s.scale();
        let px = |x: Rect| super::a11y::to_px(origin, scale, x);
        let mut t = Tree::new(Role::Window, "Screen ruler", origin);
        let (bar, b) = ruler_bar(s);
        let g = t.add(0, Node::new(id(1, 0), Role::Group, tr("Rulers"), px(bar)));
        for (i, m) in RulerMode::ALL.iter().enumerate() {
            t.add(g, Node::new(id(2, i), Role::ToggleButton, tr(m.label()), px(b[i])).with_toggle(*m == s.meas.mode));
        }
        t.add(g, Node::button(id(3, 0), tr("Close"), px(b[4])));
        if let Some(r) = ruler_reading(s) {
            t.add(0, Node::new(id(4, 0), Role::Text, tr_fmt("Measured {what}", &[("what", &r.label)]), origin));
        }
        Some(t)
    }

    pub fn color_a11y(&mut self) -> Option<wex_core::a11y::Tree> {
        use wex_core::a11y::{id, Node, Role, Tree};
        let v = self.color_panel_view()?;
        let s = self.snip.as_ref()?;
        let origin = wex_win::window::window_rect(s.hwnd);
        let scale = s.scale();
        let px = |x: Rect| super::a11y::to_px(origin, scale, x);
        let mut t = Tree::new(Role::Window, tr("Colour picker"), origin);
        let g = t.add(0, Node::new(id(1, 0), Role::Group, tr("Recent colours"), px(v.rect)));
        for (i, f) in FORMATS.iter().enumerate() {
            t.add(g, Node::new(id(2, i), Role::ToggleButton, format_label(*f), px(v.formats[i])).with_toggle(*f == v.format));
        }
        for (i, (c, r)) in v.colors.iter().zip(&v.swatches).enumerate() {
            t.add(g, Node::button(id(5, i), format_color(c.0, c.1, c.2, v.format), px(*r)).with_help("copy this colour"));
        }
        Some(t)
    }

    pub fn measure_a11y_act(&mut self, node: u32, action: wex_core::a11y::Action) {
        use wex_core::a11y::Action;
        if !matches!(action, Action::Invoke | Action::Select) {
            return;
        }
        let purpose = self.snip.as_ref().map(|s| s.purpose);
        match (purpose, wex_core::a11y::split_id(node)) {
            (Some(Purpose::Ruler), (2, i)) if i < 4 => self.set_ruler_mode(RulerMode::ALL[i]),
            (Some(Purpose::Ruler), (3, 0)) => self.close_snip(),
            (Some(Purpose::Color), (2, i)) if i < 3 => {
                if let Some(setting) = wex_core::settings::find("tools.color_format") {
                    self.set_setting(setting, wex_core::settings::Value::Str(format_name(FORMATS[i]).into()));
                }
            }
            (Some(Purpose::Color), (5, i)) => {
                let rgb = self.color_history().rgb(i);
                let f = ColorFormat::parse(&self.cfg.tools.color_format);
                if let Some(rgb) = rgb {
                    self.close_snip();
                    self.copy_color(rgb, f);
                }
            }
            _ => {}
        }
    }
}

/// The history panel: glass, its title and format choice, the swatches,
/// and the colour pointed at in each format.
pub fn paint_panel(p: &mut Painter, v: &PanelView, t: &Tokens, family: &str) {
    let k = v.k;
    calm::floating(p, v.rect, wex_core::design::shape::CARD * k, t);
    let title = TextStyle::new(family, 14.0 * k).weight(Weight::SemiBold);
    p.text(if v.colors.is_empty() { tr("Colour picker") } else { tr("Recent colours") }, v.title, &title, t.text);
    let small = calm::label(family, 12.0 * k);
    for (i, r) in v.formats.iter().enumerate() {
        let f = FORMATS[i];
        let st = calm::State::new(v.hover == Some(MHit::Format(f)), v.pressed == Some(MHit::Format(f)));
        calm::chip(p, r.inset(1.5 * k, 0.0), format_label(f), &small, None, f == v.format, st, t);
    }
    if v.colors.is_empty() {
        let first = Rect::new(v.rect.x + panel::PAD * k, v.title.bottom() + 4.0 * k, v.rect.w - panel::PAD * 2.0 * k, panel::SWATCH * k);
        p.text(tr("Colours you pick are kept here"), first, &TextStyle::new(family, 13.0 * k), t.text_secondary);
    }
    for (i, (c, r)) in v.colors.iter().zip(&v.swatches).enumerate() {
        let radius = 8.0 * k;
        p.fill_round(*r, radius, rgb8(*c));
        p.stroke_round(r.inset(0.5, 0.5), radius, t.control_stroke, 1.0);
        let lit = v.hover == Some(MHit::Swatch(i));
        if lit {
            p.stroke_round(grow(*r, 2.5 * k), radius + 2.5 * k, t.accent, 2.0 * k);
        }
    }
    let Some(c) = v.current else { return };
    let radius = 10.0 * k;
    p.fill_round(v.chosen, radius, rgb8(c));
    p.stroke_round(v.chosen.inset(0.5, 0.5), radius, t.control_stroke, 1.0);
    let mono = TextStyle::new(family, 13.0 * k).weight(Weight::Medium);
    for (i, (f, text)) in utilities::all_formats(c).iter().enumerate() {
        let r = v.rows[i];
        let h = MHit::Row(i);
        let st = calm::State::new(v.hover == Some(h), v.pressed == Some(h));
        let fg = calm::option_back(p, r, *f == v.format, st, t);
        let tag = Rect::new(r.x + 10.0 * k, r.y, 36.0 * k, r.h);
        p.text(format_label(*f), tag, &calm::label(family, 11.0 * k), t.text_secondary);
        p.text(text, Rect::new(tag.right(), r.y, r.w - tag.w - 40.0 * k, r.h), &mono, fg);
        let g = Rect::new(r.right() - 30.0 * k, r.y, 22.0 * k, r.h);
        p.text(&symbols::CONTENT_COPY.to_string(), g, &calm::sym(15.0 * k), if st.hover { fg } else { t.text_secondary });
    }
}
