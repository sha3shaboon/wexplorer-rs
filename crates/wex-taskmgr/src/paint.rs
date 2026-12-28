//! Drawing Task Manager: a glass rail with the pages, a title bar with the
//! search and the actions, and the page in a rounded panel. Tables are
//! plain rows with busy cells shaded; the performance page draws graphs
//! with a soft fill under the line.

use std::time::Instant;
use wex_core::i18n::{tr, tr_fmt};

use windows::Win32::Graphics::Direct2D::ID2D1Bitmap1;
use windows::Win32::Graphics::Gdi::{BeginPaint, EndPaint, PAINTSTRUCT};

use wex_core::config::Theme;
use wex_core::material::Scheme;
use wex_core::taskmgr::{self as tm, Device, Frame, Page, Series};
use wex_core::{symbols, Color, Rect};
use wex_win::calm::{self, Kind, State};
use wex_win::gfx::{Align, Painter, TextStyle, Weight};

use crate::app::{now, App, Dialog, DialogHit, DialogKind, Focus, Hit, View, MENU_ROW, MENU_SEP, RAIL_PILL};
use crate::tables::Item;

struct Look<'a> {
    th: &'a Theme,
    m: &'a Scheme,
    dark: bool,
    now: f64,
}

impl Look<'_> {
    fn t(&self, size: f32, weight: Weight) -> TextStyle {
        TextStyle::new(&self.th.font_family, wex_core::design::ty::snap(size)).weight(weight)
    }

    fn panel(&self) -> Color {
        if self.dark {
            self.m.surface
        } else {
            self.m.surface_container_lowest
        }
    }

    /// A card on the panel: a neutral veil.
    fn card(&self) -> Color {
        self.m.on_surface.with_alpha(if self.dark { 0.05 } else { 0.035 })
    }

    fn tk(&self) -> &wex_core::design::Tokens {
        &self.th.tokens
    }

    fn label(&self) -> TextStyle {
        calm::label(&self.th.font_family, 13.0)
    }

    /// The colour of a device's graphs.
    fn device(&self, d: Device) -> Color {
        let tints = &self.th.tokens.tints;
        let i = match d {
            Device::Cpu => 1,
            Device::Memory => 4,
            Device::Disk(_) => 3,
            Device::Net(_) => 5,
            Device::Gpu(_) => 2,
        };
        tints[i % tints.len()].fill
    }
}

pub fn sym(size: f32) -> TextStyle {
    TextStyle::new(symbols::FONT, size).align(Align::Center)
}

fn sym_filled(size: f32) -> TextStyle {
    TextStyle::new(symbols::FONT_FILLED, size).align(Align::Center)
}

fn s(c: char) -> String {
    c.to_string()
}

fn state(p: &mut Painter, r: Rect, radius: f32, on: Color, hover: bool, down: bool) {
    let a = if hover { 0.08 } else { 0.0 } + if down { 0.06 } else { 0.0 };
    if a > 0.0 {
        p.fill_round(r, radius, on.with_alpha(a));
    }
}

fn shadow(p: &mut Painter, r: Rect, radius: f32, dark: bool, strength: f32) {
    let a = if dark { 0.10 } else { 0.05 } * strength;
    for i in 1..=4 {
        let g = i as f32 * 1.5;
        let rr = Rect::new(r.x - g * 0.5, r.y - g * 0.2 + g * 0.6, r.w + g, r.h + g * 0.6);
        p.fill_round(rr, radius + g * 0.5, Color::BLACK.with_alpha(a / i as f32));
    }
}

fn lerp(a: f32, b: f32, t: f32) -> f32 {
    a + (b - a) * t
}

pub fn paint(app: &mut App) {
    let t0 = Instant::now();
    unsafe {
        let mut ps = PAINTSTRUCT::default();
        BeginPaint(app.hwnd, &mut ps);
        let _ = EndPaint(app.hwnd, &ps);
    }
    // Icons for the rows on screen (loading needs the app mutable).
    let mut icons: Vec<Option<ID2D1Bitmap1>> = Vec::new();
    if matches!(app.view, View::Page(p) if p != Page::Performance) {
        let (first, n) = tm::visible(app.table.rows.len(), app.row_h(), app.scroll(), app.frame.body.h);
        let paths: Vec<String> = app.table.rows[first..first + n].iter().map(|r| r.icon.clone()).collect();
        icons = paths.iter().map(|p| app.icon(p)).collect();
    }
    let theme = app.theme.clone();
    let look = Look { th: &theme, m: &theme.tokens.m, dark: theme.tokens.dark, now: now() };
    let mut surface = app.surface.clone();
    let result = surface.draw(|p| draw(p, app, &look, &icons));
    app.stats.paints += 1;
    app.stats.last_paint_ms = t0.elapsed().as_secs_f64() * 1000.0;
    if let Err(e) = result {
        crate::log(&format!("paint failed: {e}"));
    }
}

fn draw(p: &mut Painter, app: &mut App, l: &Look, icons: &[Option<ID2D1Bitmap1>]) {
    let f = app.frame.clone();
    let m = l.m;
    p.clear(Color::TRANSPARENT);
    let full = Rect::new(0.0, 0.0, f.w, f.h);
    if p.backdrop(full, 0.0) {
        p.fill_rect(full, m.surface_container.with_alpha(0.86));
    } else {
        p.fill_rect(full, m.surface_container);
    }
    shadow(p, f.panel, tm::PANEL_R, l.dark, 0.8);
    p.fill_round(f.panel, tm::PANEL_R, l.panel());
    p.stroke_round(f.panel.inset(0.5, 0.5), tm::PANEL_R - 0.5, l.tk().stroke, 1.0);
    paint_rail(p, app, l);
    paint_top(p, app, l);
    match app.view {
        View::Settings => paint_settings(p, app, l),
        View::Page(Page::Performance) => paint_performance(p, app, l),
        View::Page(page) => paint_table(p, app, l, page, icons),
    }
    if let Some(menu) = &app.menu {
        paint_menu(p, menu, l);
    }
    if app.snack.is_some() {
        paint_snack(p, app, l);
    }
    if let Some(mut d) = app.dialog.take() {
        paint_dialog(p, app, &mut d, l);
        app.dialog = Some(d);
    }
}

fn paint_rail(p: &mut Painter, app: &App, l: &Look) {
    let m = l.m;
    let f = &app.frame;
    // The app's mark and name.
    let b = f.brand;
    let mark = Rect::new(b.x + 4.0, b.y + 6.0, 32.0, 32.0);
    p.fill_round(mark, 10.0, l.tk().accent);
    p.text(&s(symbols::MONITORING), mark, &sym_filled(20.0), l.tk().text_on_accent);
    if b.w > 80.0 {
        p.text(tr("Task Manager"), Rect::new(mark.right() + 12.0, b.y, b.w - 48.0, b.h), &l.t(15.0, Weight::SemiBold), m.on_surface);
    }
    // The current page's veil, with its accent bar, slides to it.
    let current = app.nav_index(app.view);
    let mut rows: Vec<Rect> = f.nav.clone();
    rows.push(f.settings);
    let at = app.tweens.get(RAIL_PILL, l.now, current as f32).clamp(0.0, (rows.len() - 1) as f32);
    let (a, bi) = (at.floor() as usize, (at.ceil() as usize).min(rows.len() - 1));
    let y = lerp(rows[a].y, rows[bi].y, at - at.floor());
    let h = lerp(rows[a].h, rows[bi].h, at - at.floor());
    calm::nav_back(p, Rect::new(rows[a].x, y, rows[a].w, h), true, State::default(), l.tk());
    let wide = b.w > 80.0;
    for (i, r) in rows.iter().enumerate() {
        let (icon, title) =
            if i < Page::ALL.len() { (Page::ALL[i].icon(), Page::ALL[i].title()) } else { (symbols::SETTINGS, tr("Settings")) };
        let hit = if i < Page::ALL.len() { Hit::Nav(i) } else { Hit::Settings };
        let on = i == current;
        state(p, *r, wex_core::design::shape::CONTROL, m.on_surface, !on && app.hover == hit, app.press == Some(hit));
        let fg = if on { l.tk().text_accent } else { m.on_surface_variant };
        let ic = if wide { Rect::new(r.x + 10.0, r.y, 28.0, r.h) } else { Rect::new(r.x, r.y, r.w, r.h) };
        p.text(&s(icon), ic, &if on { sym_filled(20.0) } else { sym(20.0) }, fg);
        if wide {
            let w = if on { Weight::SemiBold } else { Weight::Normal };
            p.text(title, Rect::new(r.x + 48.0, r.y, r.w - 56.0, r.h), &l.t(13.5, w), m.on_surface);
        }
    }
}

fn paint_top(p: &mut Painter, app: &mut App, l: &Look) {
    let m = l.m;
    let f = app.frame.clone();
    // Search.
    let r = f.search;
    if r.w > 60.0 {
        let focused = app.focus == Focus::Search && app.focused;
        calm::field(p, r, r.h / 2.0, focused, app.hover == Hit::Search, l.tk());
        p.text(&s(symbols::SEARCH), Rect::new(r.x + 12.0, r.y, 24.0, r.h), &sym(20.0), m.on_surface_variant);
        let has = !app.search.edit.text().is_empty();
        let field = Rect::new(r.x + 42.0, r.y, r.w - 42.0 - if has { 40.0 } else { 12.0 }, r.h);
        let caret = app.caret_on;
        let th = l.th.clone();
        app.search.paint_text(p, field, &th, focused, caret);
        if has {
            let c = Rect::new(r.right() - 38.0, r.y + 4.0, 32.0, 32.0);
            state(p, c, wex_core::design::shape::SMALL, m.on_surface, app.hover == Hit::SearchClear, app.press == Some(Hit::SearchClear));
            p.text(&s(symbols::CLOSE), c, &sym(18.0), m.on_surface_variant);
        }
    }
    // Run new task (quiet), the page's action (the accent), Run as administrator (quiet).
    let run = f.actions[0];
    let st = State::new(app.hover == Hit::Action(0), app.press == Some(Hit::Action(0)));
    calm::button_with(p, run, symbols::ADD, tr("Run new task"), &l.label(), Kind::Secondary, st, l.tk());
    if let Some((label, _)) = app.main_action() {
        let r = f.actions[1];
        let enabled = app.selected_item().is_some();
        let icon = match label {
            "End task" => symbols::CANCEL,
            "Stop" => symbols::STOP,
            "Start" => symbols::PLAY_ARROW,
            "Enable" => symbols::CHECK_CIRCLE,
            "Disable" => symbols::BLOCK,
            _ => symbols::LOGOUT,
        };
        let st = State::new(app.hover == Hit::Action(1), app.press == Some(Hit::Action(1))).off(!enabled);
        calm::button_with(p, r, icon, tr(label), &l.label(), Kind::Primary, st, l.tk());
    }
    if f.elevate.w > 0.0 {
        let st = State::new(app.hover == Hit::Elevate, app.press == Some(Hit::Elevate));
        calm::button_with(p, f.elevate, symbols::SHIELD, tr("Run as administrator"), &l.label(), Kind::Secondary, st, l.tk());
    }
    // Window buttons.
    let zoomed = unsafe { windows::Win32::UI::WindowsAndMessaging::IsZoomed(app.hwnd).as_bool() };
    let syms = [symbols::MINIMIZE, if zoomed { symbols::FILTER_NONE } else { symbols::CROP_SQUARE }, symbols::CLOSE];
    for (i, r) in f.caption.iter().enumerate() {
        let h = Hit::Caption(i);
        let rr = wex_core::design::shape::SMALL;
        if i == 2 && app.hover == h {
            p.fill_round(*r, rr, l.tk().critical);
            p.text(&s(syms[i]), *r, &sym(18.0), m.on_error);
            continue;
        }
        state(p, *r, rr, m.on_surface, app.hover == h, app.press == Some(h));
        let c = if app.focused { m.on_surface } else { m.on_surface_variant };
        p.text(&s(syms[i]), *r, &sym(18.0), c);
    }
}

/// The page's title line: its name and a summary on the right.
fn paint_head(p: &mut Painter, app: &App, l: &Look, title: &str, right: &str) {
    let m = l.m;
    let h = app.frame.head;
    p.text(title, Rect::new(h.x, h.y, h.w * 0.6, h.h), &l.t(24.0, Weight::Normal), m.on_surface);
    p.text(right, Rect::new(h.x + h.w * 0.4, h.y, h.w * 0.6, h.h), &l.t(13.0, Weight::Normal).align(Align::Trailing), m.on_surface_variant);
}

fn page_summary(app: &App, page: Page) -> String {
    let Some(t) = &app.tick else { return tr("Reading…").into() };
    match page {
        Page::Processes | Page::Details => tr_fmt(
            "{n} processes · CPU {cpu} · Memory {memory}",
            &[
                ("n", &t.sample.procs.len()),
                ("cpu", &tm::fmt_pct(t.cpu)),
                ("memory", &tm::fmt_pct(t.mem.used() as f32 / t.mem.total.max(1) as f32)),
            ],
        ),
        Page::Services => {
            let running = t.services.iter().filter(|s| s.running).count();
            tr_fmt("{n} services · {running} running", &[("n", &t.services.len()), ("running", &running)])
        }
        Page::Startup => {
            let on = app.startup.iter().filter(|a| a.enabled).count();
            tr_fmt("{n} apps · {on} start with Windows", &[("n", &app.startup.len()), ("on", &on)])
        }
        Page::Users => tr_fmt("{n} signed in", &[("n", &app.table.rows.len())]),
        Page::Performance => tr_fmt("Up {time}", &[("time", &tm::fmt_uptime(t.uptime))]),
    }
}

fn paint_table(p: &mut Painter, app: &App, l: &Look, page: Page, icons: &[Option<ID2D1Bitmap1>]) {
    let m = l.m;
    let f = &app.frame;
    paint_head(p, app, l, page.title(), &page_summary(app, page));
    let table = &app.table;
    let specs: Vec<_> = table.cols.iter().map(|c| c.spec).collect();
    let cols = tm::columns(f.header, &specs);
    let (sort_col, desc) = app.sort_of(page);
    // Column titles, with their totals over them.
    for (i, (c, (x, w))) in table.cols.iter().zip(&cols).enumerate() {
        if *w <= 0.0 {
            continue;
        }
        let r = Rect::new(*x, f.header.y, *w, f.header.h);
        let hit = Hit::Header(i);
        state(p, r.inset(2.0, 4.0), 10.0, m.on_surface, app.hover == hit, app.press == Some(hit));
        let pad = Rect::new(r.x + 12.0, r.y, (r.w - 24.0).max(0.0), r.h);
        let align = if c.spec.right { Align::Trailing } else { Align::Leading };
        let sorted = i == sort_col;
        let fg = if sorted { m.on_surface } else { m.on_surface_variant };
        if c.total.is_empty() {
            p.text(c.title, pad, &l.t(12.5, if sorted { Weight::Medium } else { Weight::Normal }).align(align), fg);
        } else {
            p.text(&c.total, Rect::new(pad.x, r.y + 2.0, pad.w, 20.0), &l.t(14.0, Weight::Medium).align(align), m.on_surface);
            p.text(c.title, Rect::new(pad.x, r.y + 20.0, pad.w, 18.0), &l.t(11.5, Weight::Normal).align(align), fg);
        }
        if sorted {
            let arrow = if desc { symbols::ARROW_DOWNWARD } else { symbols::ARROW_UPWARD };
            let ax = if c.spec.right { r.x - 2.0 } else { (r.right() - 22.0).max(r.x) };
            p.text(&s(arrow), Rect::new(ax, r.y, 18.0, r.h), &sym(14.0), l.tk().text_accent);
        }
    }
    p.line(f.header.x + 8.0, f.header.bottom() - 0.5, f.header.right() - 8.0, f.header.bottom() - 0.5, l.tk().divider, 1.0);
    let body = f.body;
    p.push_clip(body);
    let row_h = app.row_h();
    let scroll = app.scroll();
    let (first, n) = tm::visible(table.rows.len(), row_h, scroll, body.h);
    let selected = app.selected_item();
    for (k, row) in table.rows[first..first + n].iter().enumerate() {
        let i = first + k;
        let y = body.y + i as f32 * row_h - scroll;
        let r = Rect::new(body.x, y, body.w, row_h);
        if let Item::Section(sec) = &row.item {
            p.text(
                &row.cells.first().map(|c| c.text.clone()).unwrap_or_else(|| sec.title().into()),
                Rect::new(r.x + 14.0, r.y + 6.0, r.w, r.h - 6.0),
                &l.t(13.0, Weight::SemiBold),
                m.on_surface,
            );
            continue;
        }
        let is_sel = selected.as_ref() == Some(&row.item);
        let hovered = matches!(app.hover, Hit::Row(h) | Hit::Expander(h) if h == i);
        let rr = wex_core::design::shape::CONTROL;
        if is_sel {
            p.fill_round(r.inset(2.0, 1.0), rr, calm::accent_veil(l.tk()));
        } else if hovered {
            p.fill_round(r.inset(2.0, 1.0), rr, l.tk().subtle_hover);
        }
        let text_c = if row.dim { m.on_surface.with_alpha(0.5) } else { m.on_surface };
        let sub_c = m.on_surface_variant;
        for (ci, (cell, (x, w))) in row.cells.iter().zip(&cols).enumerate() {
            if *w <= 0.0 {
                continue;
            }
            let cr = Rect::new(*x, r.y, *w, r.h);
            if cell.heat > 0.0 && !is_sel {
                p.fill_round(cr.inset(2.0, 4.0), wex_core::design::shape::SMALL, l.tk().accent.with_alpha(0.04 + 0.22 * cell.heat));
            }
            let spec = table.cols.get(ci).map(|c| c.spec);
            let right = spec.is_some_and(|s| s.right);
            if ci == 0 {
                let indent = 12.0 + row.depth as f32 * 24.0;
                let mut x0 = cr.x + indent;
                if let Some(open) = row.expander {
                    let e = Rect::new(x0 - 4.0, r.y, 24.0, r.h);
                    p.text(&s(if open { symbols::EXPAND_MORE } else { symbols::KEYBOARD_ARROW_RIGHT }), e, &sym(18.0), sub_c);
                    x0 += 22.0;
                } else if page == Page::Processes && row.depth == 0 {
                    x0 += 22.0;
                }
                let ic = Rect::new(x0, r.y + (r.h - 18.0) / 2.0, 18.0, 18.0);
                match icons.get(k).and_then(|b| b.as_ref()) {
                    Some(b) => p.icon(b, ic, if row.dim { 0.5 } else { 1.0 }),
                    None => {
                        let glyph = match &row.item {
                            Item::Service(_) => symbols::SETTINGS_APPLICATIONS,
                            Item::User(_) => symbols::ACCOUNT_CIRCLE,
                            _ => symbols::DEPLOYED_CODE,
                        };
                        p.text(&s(glyph), ic.inset(-2.0, -2.0), &sym(18.0), sub_c);
                    }
                }
                let tx = ic.right() + 10.0;
                p.text(&cell.text, Rect::new(tx, r.y, (cr.right() - tx - 8.0).max(0.0), r.h), &l.t(13.5, Weight::Normal), text_c);
            } else {
                let pad = Rect::new(cr.x + 12.0, r.y, (cr.w - 24.0).max(0.0), r.h);
                let style = l.t(13.0, Weight::Normal).align(if right { Align::Trailing } else { Align::Leading });
                let c = if cell.text == tr("Not responding") || cell.text == tr("Suspended") {
                    m.error
                } else if ci == 1 {
                    sub_c
                } else {
                    text_c
                };
                p.text(&cell.text, pad, &style, c);
            }
        }
    }
    if table.rows.is_empty() {
        let msg = if app.tick.is_none() && page != Page::Startup {
            tr("Reading…").to_string()
        } else if app.search.edit.text().is_empty() {
            tr("Nothing to show").to_string()
        } else {
            tr_fmt("Nothing matches “{q}”", &[("q", &app.search.edit.text())])
        };
        p.text(&msg, Rect::new(body.x, body.y + 40.0, body.w, 30.0), &l.t(15.0, Weight::Normal).align(Align::Center), m.on_surface_variant);
    }
    p.pop_clip();
    // Scroll bar.
    let max = app.max_scroll();
    if max > 0.0 {
        let total = table.rows.len() as f32 * row_h;
        let h = (body.h * body.h / total).max(28.0);
        let y = body.y + (body.h - h) * (scroll / max);
        p.fill_round(Rect::new(body.right() - 5.0, y, 4.0, h), 2.0, m.on_surface_variant.with_alpha(0.4));
    }
}

// ---- Performance ----

pub struct PerfLayout {
    pub list: Rect,
    pub devices: Vec<Rect>,
    pub title: Rect,
    /// Overall / each processor.
    pub mode: [Rect; 2],
    pub graph: Rect,
    /// Under the graph: a second graph or a bar.
    pub second: Rect,
    pub stats: Rect,
}

pub fn perf_layout(f: &Frame, n: usize, second: bool) -> PerfLayout {
    let p = f.panel;
    let list_w = (p.w * 0.3).clamp(180.0, 260.0);
    let list = Rect::new(p.x + 12.0, p.y + 12.0, list_w, p.h - 24.0);
    let dh = ((list.h - 4.0 * (n.saturating_sub(1)) as f32) / n.max(1) as f32).clamp(44.0, 68.0);
    let devices = (0..n).map(|i| Rect::new(list.x, list.y + i as f32 * (dh + 4.0), list.w, dh)).collect();
    let x = list.right() + tm::PAD;
    let w = (p.right() - tm::PAD - x).max(0.0);
    let title = Rect::new(x, p.y + 14.0, w, 48.0);
    let mode = [Rect::new(x + w - 216.0, title.bottom() + 2.0, 92.0, 30.0), Rect::new(x + w - 120.0, title.bottom() + 2.0, 120.0, 30.0)];
    let top = title.bottom() + 40.0;
    let avail = (p.bottom() - 16.0 - top).max(0.0);
    let graph = Rect::new(x, top, w, (avail * if second { 0.5 } else { 0.62 }).max(80.0));
    let second = if second {
        Rect::new(x, graph.bottom() + 14.0, w, (avail * 0.16).clamp(28.0, 90.0))
    } else {
        Rect::new(x, graph.bottom(), w, 0.0)
    };
    let stats = Rect::new(x, second.bottom() + 16.0, w, (p.bottom() - 16.0 - second.bottom() - 16.0).max(0.0));
    PerfLayout { list, devices, title, mode, graph, second, stats }
}

fn device_text(app: &App, d: Device) -> (String, String) {
    let Some(t) = &app.tick else { return (String::new(), String::new()) };
    match d {
        Device::Cpu => ("CPU".into(), format!("{}  {}", tm::fmt_pct(t.cpu), tm::fmt_mhz(t.mhz))),
        Device::Memory => (
            tr("Memory").into(),
            format!(
                "{}/{} ({})",
                tm::fmt_size(t.mem.used()),
                tm::fmt_size(t.mem.total),
                tm::fmt_pct(t.mem.used() as f32 / t.mem.total.max(1) as f32)
            ),
        ),
        Device::Disk(i) => t
            .disks
            .get(i)
            .map(|d| {
                (d.title.clone(), format!("{}{}", d.ssd.map(|s| if s { "SSD  " } else { "HDD  " }).unwrap_or(""), tm::fmt_pct(d.active)))
            })
            .unwrap_or_default(),
        Device::Net(i) => t
            .nets
            .get(i)
            .map(|n| (net_title(n), format!("S: {}  R: {}", tm::fmt_bits(n.sent), tm::fmt_bits(n.received))))
            .unwrap_or_default(),
        Device::Gpu(i) => {
            t.gpus.get(i).map(|g| (format!("GPU {i}"), format!("{}  {}", short(&g.name, 22), tm::fmt_pct(g.util)))).unwrap_or_default()
        }
    }
}

/// An adapter's name as Windows shows it ("Ethernet 2", "Wi-Fi").
fn net_title(n: &crate::sys::perf::NetInfo) -> String {
    if !n.alias.is_empty() {
        n.alias.clone()
    } else if n.wifi {
        "Wi-Fi".into()
    } else {
        tr("Ethernet").into()
    }
}

fn short(s: &str, n: usize) -> String {
    if s.chars().count() <= n {
        s.into()
    } else {
        format!("{}…", s.chars().take(n - 1).collect::<String>())
    }
}

/// The series that a device's sparkline and main graph show, with its top.
fn device_series(app: &App, d: Device) -> Option<(&Series, f64)> {
    let t = app.tick.as_ref()?;
    let h = &app.history;
    match d {
        Device::Cpu => Some((&h.cpu, 1.0)),
        Device::Memory => Some((&h.mem, 1.0)),
        Device::Disk(i) => h.disks.get(&t.disks.get(i)?.instance).map(|s| (&s.0, 1.0)),
        Device::Net(i) => {
            let s = h.nets.get(&t.nets.get(i)?.index)?;
            let top = tm::nice_top(s.0.max().max(s.1.max()), 12_500.0);
            Some((&s.1, top))
        }
        Device::Gpu(i) => h.gpus.get(&t.gpus.get(i)?.luid).map(|s| (s, 1.0)),
    }
}

fn graph(p: &mut Painter, r: Rect, s: &Series, top: f64, c: Color, fill: bool) {
    let pts = s.points(r, top);
    if pts.len() < 2 {
        return;
    }
    if fill {
        let mut poly = pts.clone();
        poly.push((pts[pts.len() - 1].0, r.bottom()));
        poly.push((pts[0].0, r.bottom()));
        p.fill_polygon_gradient(&poly, r.y, r.bottom(), c.with_alpha(0.32), c.with_alpha(0.02));
    }
    p.polyline(&pts, c, 1.6);
}

fn grid(p: &mut Painter, r: Rect, l: &Look) {
    let c = l.m.outline_variant.with_alpha(0.5);
    p.stroke_round(r, 14.0, c, 1.0);
    for k in 1..4 {
        let y = r.y + r.h * k as f32 / 4.0;
        p.line(r.x + 1.0, y, r.right() - 1.0, y, c.with_alpha(0.25), 1.0);
    }
    for k in 1..6 {
        let x = r.x + r.w * k as f32 / 6.0;
        p.line(x, r.y + 1.0, x, r.bottom() - 1.0, c.with_alpha(0.18), 1.0);
    }
}

fn paint_performance(p: &mut Painter, app: &App, l: &Look) {
    let m = l.m;
    let devices = app.devices();
    let lay = perf_layout(&app.frame, devices.len(), uses_second(app.device));
    // The device list.
    for (i, (d, r)) in devices.iter().zip(&lay.devices).enumerate() {
        let on = *d == app.device;
        let rr = wex_core::design::shape::CARD;
        if on {
            p.fill_round(*r, rr, calm::chosen_veil(l.tk()));
            p.stroke_round(r.inset(0.5, 0.5), rr - 0.5, l.tk().stroke, 1.0);
        } else {
            state(p, *r, rr, m.on_surface, app.hover == Hit::Device(i), app.press == Some(Hit::Device(i)));
        }
        let c = l.device(*d);
        let spark = Rect::new(r.x + 10.0, r.y + 8.0, 56.0, r.h - 16.0);
        p.fill_round(spark, 8.0, if on { l.panel().with_alpha(0.6) } else { l.card() });
        if let Some((s, top)) = device_series(app, *d) {
            graph(p, spark.inset(2.0, 3.0), s, top, c, true);
        }
        let (title, sub) = device_text(app, *d);
        let tx = spark.right() + 12.0;
        let tw = (r.right() - tx - 8.0).max(0.0);
        let fg = m.on_surface;
        p.text(&title, Rect::new(tx, r.y + r.h / 2.0 - 19.0, tw, 20.0), &l.t(14.0, if on { Weight::SemiBold } else { Weight::Medium }), fg);
        p.text(&sub, Rect::new(tx, r.y + r.h / 2.0 + 1.0, tw, 18.0), &l.t(12.0, Weight::Normal), m.on_surface_variant);
    }
    let Some(t) = &app.tick else {
        p.text(tr("Reading…"), lay.title, &l.t(15.0, Weight::Normal), m.on_surface_variant);
        return;
    };
    let d = app.device;
    let c = l.device(d);
    let (title, model) = match d {
        Device::Cpu => ("CPU".to_string(), app.cpu.name.clone()),
        Device::Memory => ("Memory".into(), tr_fmt("{size} in all", &[("size", &tm::fmt_size(t.mem.total))])),
        Device::Disk(i) => t.disks.get(i).map(|x| (x.title.clone(), x.model.clone())).unwrap_or_default(),
        Device::Net(i) => t.nets.get(i).map(|x| (net_title(x), x.description.clone())).unwrap_or_default(),
        Device::Gpu(i) => t.gpus.get(i).map(|x| (format!("GPU {i}"), x.name.clone())).unwrap_or_default(),
    };
    let title_r = lay.title;
    p.text(&title, Rect::new(title_r.x, title_r.y, title_r.w * 0.45, title_r.h), &l.t(24.0, Weight::SemiBold), m.on_surface);
    p.text(
        &model,
        Rect::new(title_r.x + title_r.w * 0.3, title_r.y, title_r.w * 0.7, title_r.h),
        &l.t(14.0, Weight::Normal).align(Align::Trailing),
        m.on_surface_variant,
    );
    let g = lay.graph;
    let caption = match d {
        Device::Cpu => "% Utilization over 60 seconds",
        Device::Memory => tr("Memory in use"),
        Device::Disk(_) => tr("Active time"),
        Device::Net(_) => tr("Throughput (send dashed above receive)"),
        Device::Gpu(_) => tr("Utilization (busiest engine)"),
    };
    p.text(caption, Rect::new(g.x, g.y - 30.0, g.w * 0.6, 24.0), &l.t(12.5, Weight::Normal), m.on_surface_variant);
    if d == Device::Cpu {
        for (i, (r, label)) in lay.mode.iter().zip([tr("Overall"), tr("Each core")]).enumerate() {
            let on = app.cores_graph == (i == 1);
            let st = State::new(app.hover == Hit::CpuMode(i), false);
            calm::chip(p, *r, label, &l.t(12.5, Weight::Medium), None, on, st, l.tk());
        }
    }
    if d == Device::Cpu && app.cores_graph && !app.history.cores.is_empty() {
        let cells = tm::core_grid(g, app.history.cores.len(), 6.0);
        for (s, r) in app.history.cores.iter().zip(cells) {
            grid(p, r, l);
            graph(p, r.inset(1.0, 1.0), s, 1.0, c, true);
        }
    } else {
        grid(p, g, l);
        match d {
            Device::Net(i) => {
                if let Some((sent, recv)) = t.nets.get(i).and_then(|n| app.history.nets.get(&n.index)) {
                    let top = tm::nice_top(sent.max().max(recv.max()), 12_500.0);
                    graph(p, g.inset(1.0, 1.0), recv, top, c, true);
                    graph(p, g.inset(1.0, 1.0), sent, top, l.th.tokens.tints[1 % l.th.tokens.tints.len()].fill, false);
                    p.text(
                        &tm::fmt_bits(top),
                        Rect::new(g.right() - 120.0, g.y + 6.0, 112.0, 18.0),
                        &l.t(11.5, Weight::Normal).align(Align::Trailing),
                        m.on_surface_variant,
                    );
                }
            }
            _ => {
                if let Some((s, top)) = device_series(app, d) {
                    graph(p, g.inset(1.0, 1.0), s, top, c, true);
                }
            }
        }
    }
    // Under the graph.
    let sec = lay.second;
    match d {
        Device::Memory => memory_bar(p, sec, t, c, l),
        Device::Disk(i) => {
            if let (Some(x), Some(h)) = (t.disks.get(i), t.disks.get(i).and_then(|x| app.history.disks.get(&x.instance))) {
                grid(p, sec, l);
                let top = tm::nice_top(h.1.max().max(h.2.max()), 1_048_576.0);
                graph(p, sec.inset(1.0, 1.0), &h.1, top, c, true);
                graph(p, sec.inset(1.0, 1.0), &h.2, top, l.th.tokens.tints[5 % l.th.tokens.tints.len()].fill, false);
                p.text(
                    &tr_fmt("Transfer rate · {rate}", &[("rate", &tm::fmt_disk(top))]),
                    Rect::new(sec.x + 10.0, sec.y + 4.0, sec.w - 20.0, 18.0),
                    &l.t(11.5, Weight::Normal),
                    m.on_surface_variant,
                );
                let _ = x;
            }
        }
        Device::Gpu(i) => {
            if let Some(gpu) = t.gpus.get(i) {
                let n = gpu.engines.len().min(4);
                if n > 0 {
                    let w = (sec.w - 12.0 * (n - 1) as f32) / n as f32;
                    for (k, (name, v)) in gpu.engines.iter().take(n).enumerate() {
                        let r = Rect::new(sec.x + k as f32 * (w + 12.0), sec.y, w, sec.h);
                        p.fill_round(r, 14.0, l.card());
                        let bar = Rect::new(r.x + 12.0, r.bottom() - 14.0, r.w - 24.0, 4.0);
                        p.fill_round(bar, 2.0, m.outline_variant.with_alpha(0.5));
                        p.fill_round(Rect::new(bar.x, bar.y, bar.w * v.clamp(0.0, 1.0), bar.h), 2.0, c);
                        p.text(name, Rect::new(r.x + 12.0, r.y + 6.0, r.w - 70.0, 20.0), &l.t(12.5, Weight::Normal), m.on_surface_variant);
                        p.text(
                            &tm::fmt_pct(*v),
                            Rect::new(r.right() - 70.0, r.y + 6.0, 58.0, 20.0),
                            &l.t(12.5, Weight::Medium).align(Align::Trailing),
                            m.on_surface,
                        );
                    }
                }
            }
        }
        _ => {}
    }
    // The numbers.
    let stats = perf_stats(app, t, d);
    let per = ((lay.stats.w / 130.0).floor() as usize).clamp(2, 6);
    for ((label, value), r) in stats.iter().zip(tm::stat_grid(lay.stats, stats.len(), per, 50.0)) {
        if r.bottom() > lay.stats.bottom() + 4.0 {
            break;
        }
        p.text(label, Rect::new(r.x, r.y, r.w - 8.0, 18.0), &l.t(12.0, Weight::Normal), m.on_surface_variant);
        p.text(value, Rect::new(r.x, r.y + 18.0, r.w - 8.0, 28.0), &l.t(19.0, Weight::Normal), m.on_surface);
    }
}

/// Whether a device shows something under its graph (composition, rates, engines).
pub fn uses_second(d: Device) -> bool {
    matches!(d, Device::Memory | Device::Disk(_) | Device::Gpu(_))
}

fn memory_bar(p: &mut Painter, r: Rect, t: &crate::sys::Tick, c: Color, l: &Look) {
    let m = l.m;
    let total = t.mem.total.max(1) as f32;
    let used = t.mem.used() as f32 / total;
    let cached = (t.mem.cached as f32 / total).min(1.0 - used);
    let bar = Rect::new(r.x, r.y + 22.0, r.w, (r.h - 22.0).clamp(14.0, 36.0));
    p.text(tr("Memory composition"), Rect::new(r.x, r.y, r.w, 18.0), &l.t(12.0, Weight::Normal), m.on_surface_variant);
    p.fill_round(bar, 10.0, l.card());
    p.push_round_clip(bar, 10.0, 1.0);
    p.fill_rect(Rect::new(bar.x, bar.y, bar.w * used, bar.h), c);
    p.fill_rect(Rect::new(bar.x + bar.w * used, bar.y, bar.w * cached, bar.h), c.with_alpha(0.35));
    p.pop_layer();
}

fn perf_stats(app: &App, t: &crate::sys::Tick, d: Device) -> Vec<(String, String)> {
    let v = |a: &str, b: String| (a.to_string(), b);
    match d {
        Device::Cpu => {
            let procs = t.sample.procs.len() as u64;
            let threads: u64 = t.sample.procs.iter().map(|p| p.threads as u64).sum();
            let handles: u64 = t.sample.procs.iter().map(|p| p.handles as u64).sum();
            vec![
                v(tr("Utilization"), tm::fmt_pct(t.cpu)),
                v(tr("Speed"), tm::fmt_mhz(t.mhz)),
                v(tr("Processes"), tm::fmt_count(procs)),
                v(tr("Threads"), tm::fmt_count(threads)),
                v(tr("Handles"), tm::fmt_count(handles)),
                v(tr("Up time"), tm::fmt_uptime(t.uptime)),
                v(tr("Base speed"), tm::fmt_mhz(app.cpu.base_mhz)),
                v(tr("Sockets"), app.cpu.sockets.to_string()),
                v(tr("Cores"), app.cpu.cores.to_string()),
                v(tr("Logical processors"), app.cpu.logical.to_string()),
            ]
        }
        Device::Memory => vec![
            v(tr("In use"), tm::fmt_size(t.mem.used())),
            v(tr("Available"), tm::fmt_size(t.mem.available)),
            v(tr("Committed"), format!("{}/{}", tm::fmt_size(t.mem.commit), tm::fmt_size(t.mem.commit_limit))),
            v(tr("Cached"), tm::fmt_size(t.mem.cached)),
            v(tr("Paged pool"), tm::fmt_size(t.mem.paged)),
            v(tr("Non-paged pool"), tm::fmt_size(t.mem.nonpaged)),
        ],
        Device::Disk(i) => t
            .disks
            .get(i)
            .map(|x| {
                vec![
                    v(tr("Active time"), tm::fmt_pct(x.active)),
                    v(tr("Average response"), format!("{:.1} ms", x.response_ms)),
                    v(tr("Read speed"), tm::fmt_disk(x.read)),
                    v(tr("Write speed"), tm::fmt_disk(x.write)),
                    v(tr("Capacity"), if x.capacity > 0 { tm::fmt_size(x.capacity) } else { "—".into() }),
                    v(tr("Type"), x.ssd.map(|s| if s { "SSD" } else { "HDD" }).unwrap_or(tr("Unknown")).into()),
                ]
            })
            .unwrap_or_default(),
        Device::Net(i) => t
            .nets
            .get(i)
            .map(|x| {
                vec![
                    v(tr("Send"), tm::fmt_bits(x.sent)),
                    v(tr("Receive"), tm::fmt_bits(x.received)),
                    v(tr("Adapter"), x.alias.clone()),
                    v(tr("Link speed"), if x.link_bps > 0 { tm::fmt_bits(x.link_bps as f64 / 8.0) } else { "—".into() }),
                ]
            })
            .unwrap_or_default(),
        Device::Gpu(i) => t
            .gpus
            .get(i)
            .map(|x| {
                vec![
                    v(tr("Utilization"), tm::fmt_pct(x.util)),
                    v(tr("Dedicated memory"), format!("{}/{}", tm::fmt_size(x.dedicated_used), tm::fmt_size(x.dedicated_total))),
                    v(tr("Shared memory"), format!("{}/{}", tm::fmt_size(x.shared_used), tm::fmt_size(x.shared_total))),
                ]
            })
            .unwrap_or_default(),
    }
}

// ---- Settings ----

const SET_ROW: f32 = 84.0;

/// Each setting's option chips.
pub fn settings_layout(f: &Frame, rows: &[(&'static str, Vec<&'static str>, usize)]) -> Vec<Vec<Rect>> {
    let x0 = f.head.x;
    let mut y = f.head.bottom() + 20.0;
    rows.iter()
        .map(|(_, opts, _)| {
            let mut x = x0;
            let mut out = Vec::new();
            let chip_y = y + 30.0;
            for o in opts {
                let w = 26.0 + o.chars().count() as f32 * 7.6;
                if x + w > f.head.right() {
                    break;
                }
                out.push(Rect::new(x, chip_y, w, 34.0));
                x += w + 8.0;
            }
            y += SET_ROW;
            out
        })
        .collect()
}

fn paint_settings(p: &mut Painter, app: &App, l: &Look) {
    let m = l.m;
    let f = &app.frame;
    paint_head(p, app, l, tr("Settings"), tr("Saved in wexplorer's config.toml"));
    let rows = app.settings_rows();
    let lay = settings_layout(f, &rows);
    let mut y = f.head.bottom() + 20.0;
    for (ri, ((title, opts, chosen), rects)) in rows.iter().zip(&lay).enumerate() {
        p.text(title, Rect::new(f.head.x, y, f.head.w, 24.0), &l.t(13.5, Weight::SemiBold), m.on_surface);
        for (oi, (label, r)) in opts.iter().zip(rects).enumerate() {
            let on = oi == *chosen;
            let h = Hit::Choice(ri, oi);
            let st = State::new(app.hover == h, app.press == Some(h));
            calm::option(p, *r, label, &l.t(13.0, Weight::Medium).align(Align::Center), on, st, l.tk());
        }
        y += SET_ROW;
    }
    let about = format!(
        "wex-taskmgr {} · {} · Ctrl+Shift+Esc opens it when it replaces Task Manager",
        env!("CARGO_PKG_VERSION"),
        if app.elevated { "running as administrator" } else { "running as you" }
    );
    p.text(&about, Rect::new(f.head.x, y + 8.0, f.head.w, 20.0), &l.t(12.0, Weight::Normal), m.on_surface_variant);
}

// ---- Overlays ----

fn paint_menu(p: &mut Painter, menu: &crate::app::Menu, l: &Look) {
    let m = l.m;
    let r = menu.rect;
    calm::floating(p, r, wex_core::design::shape::CARD, l.tk());
    for (i, e) in menu.items.iter().enumerate() {
        let rr = menu.row_rect(i);
        if e.cmd.is_none() && e.label.is_empty() {
            let y = rr.y + MENU_SEP / 2.0;
            p.line(rr.x + 8.0, y, rr.right() - 8.0, y, l.tk().divider, 1.0);
            continue;
        }
        if menu.hover == Some(i) && e.enabled {
            p.fill_round(rr, wex_core::design::shape::SMALL, l.tk().subtle_hover);
        }
        let fg = if e.enabled { m.on_surface } else { m.on_surface.with_alpha(0.38) };
        if e.checked {
            p.text(&s(symbols::CHECK), Rect::new(rr.x + 6.0, rr.y, 24.0, MENU_ROW), &sym(18.0), l.tk().text_accent);
        }
        p.text(&e.label, Rect::new(rr.x + 36.0, rr.y, rr.w - 44.0, MENU_ROW), &l.t(13.5, Weight::Normal), fg);
    }
}

pub fn snack_rect(f: &Frame) -> Rect {
    let w = (f.panel.w - 48.0).min(560.0);
    Rect::new(f.panel.x + (f.panel.w - w) / 2.0, f.h - 24.0 - 52.0, w, 52.0)
}

pub fn snack_action(s: Rect) -> Rect {
    Rect::new(s.right() - 196.0, s.y + 8.0, 184.0, 36.0)
}

fn paint_snack(p: &mut Painter, app: &App, l: &Look) {
    let Some(sn) = &app.snack else { return };
    let m = l.m;
    let r = snack_rect(&app.frame);
    calm::floating(p, r, wex_core::design::shape::CARD, l.tk());
    let tw = if sn.elevate { r.w - 220.0 } else { r.w - 32.0 };
    p.text(&sn.text, Rect::new(r.x + 18.0, r.y, tw, r.h), &l.t(13.5, Weight::Normal), m.on_surface);
    if sn.elevate {
        let a = snack_action(r);
        let st = State::new(app.hover == Hit::SnackAction, app.press == Some(Hit::SnackAction));
        calm::button(p, a, tr("Run as administrator"), &l.label(), Kind::Secondary, st, l.tk());
    }
}

pub struct DialogLayout {
    pub sheet: Rect,
    pub field: Rect,
    pub checks: Vec<Rect>,
    pub buttons: Vec<Rect>,
}

pub fn dialog_layout(f: &Frame, d: &Dialog) -> DialogLayout {
    let w = 460.0f32.min(f.w - 40.0);
    let field_h = if d.field.is_some() { 56.0 } else { 0.0 };
    let (cols, check_rows) = match d.kind {
        DialogKind::Affinity(_) => {
            let n = d.checks.len().saturating_sub(1);
            (4usize, 1 + n.div_ceil(4))
        }
        _ => (1, d.checks.len()),
    };
    let h = 64.0 + 52.0 + field_h + check_rows as f32 * 40.0 + 20.0 + 24.0 + 64.0;
    let h = h.min(f.h - 40.0);
    let sheet = Rect::new((f.w - w) / 2.0, (f.h - h) / 2.0, w, h);
    let mut y = sheet.y + 64.0 + 52.0;
    let field = Rect::new(sheet.x + 24.0, y, w - 48.0, 44.0);
    y += field_h;
    let mut checks = Vec::new();
    for (i, _) in d.checks.iter().enumerate() {
        if cols > 1 && i > 0 {
            let k = i - 1;
            let cw = (w - 48.0) / cols as f32;
            checks.push(Rect::new(sheet.x + 24.0 + (k % cols) as f32 * cw, y + 40.0 + (k / cols) as f32 * 40.0, cw, 36.0));
        } else {
            checks.push(Rect::new(sheet.x + 24.0, y + i as f32 * 40.0, w - 48.0, 36.0));
        }
    }
    let n = d.buttons.len();
    let buttons =
        (0..n).map(|i| Rect::new(sheet.right() - 24.0 - (n - i) as f32 * 128.0 + 8.0, sheet.bottom() - 58.0, 120.0, 36.0)).collect();
    DialogLayout { sheet, field, checks, buttons }
}

fn paint_dialog(p: &mut Painter, app: &App, d: &mut Dialog, l: &Look) {
    let m = l.m;
    let f = &app.frame;
    p.fill_rect(Rect::new(0.0, 0.0, f.w, f.h), m.scrim.with_alpha(0.32));
    let lay = dialog_layout(f, d);
    let r = lay.sheet;
    calm::floating(p, r, wex_core::design::shape::SURFACE, l.tk());
    p.text(&d.title, Rect::new(r.x + 24.0, r.y + 22.0, r.w - 48.0, 32.0), &l.t(18.0, Weight::SemiBold), m.on_surface);
    p.text(&d.body, Rect::new(r.x + 24.0, r.y + 60.0, r.w - 48.0, 48.0), &l.t(13.5, Weight::Normal).wrapped(), m.on_surface_variant);
    if let Some(field) = d.field.as_mut() {
        let fr = lay.field;
        calm::field(p, fr, wex_core::design::shape::CONTROL, app.focused, false, l.tk());
        field.paint_text(p, Rect::new(fr.x + 14.0, fr.y, fr.w - 28.0, fr.h), l.th, app.focused, app.caret_on);
    }
    for (i, ((label, on), cr)) in d.checks.iter().zip(&lay.checks).enumerate() {
        let h = Hit::Dialog(DialogHit::Check(i));
        state(p, *cr, 10.0, m.on_surface, app.hover == h, false);
        let icon = if *on { symbols::CHECK_BOX } else { symbols::CHECK_BOX_OUTLINE_BLANK };
        p.text(
            &s(icon),
            Rect::new(cr.x + 4.0, cr.y, 28.0, cr.h),
            &if *on { sym_filled(22.0) } else { sym(22.0) },
            if *on { l.tk().accent } else { m.on_surface_variant },
        );
        p.text(label, Rect::new(cr.x + 38.0, cr.y, cr.w - 40.0, cr.h), &l.t(13.5, Weight::Normal), m.on_surface);
    }
    if !d.error.is_empty() {
        p.text(&d.error, Rect::new(r.x + 24.0, r.bottom() - 92.0, r.w - 48.0, 24.0), &l.t(12.5, Weight::Normal), l.tk().critical);
    }
    let last = d.buttons.len().saturating_sub(1);
    for (i, (label, br)) in d.buttons.iter().zip(&lay.buttons).enumerate() {
        let h = Hit::Dialog(DialogHit::Button(i));
        let kind = if i == last { Kind::Primary } else { Kind::Secondary };
        let st = State::new(app.hover == h, app.press == Some(h));
        calm::button(p, *br, label, &l.label(), kind, st, l.tk());
    }
}
