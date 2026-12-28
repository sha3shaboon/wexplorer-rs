//! Drawing the window: glass with a title bar, the add bar, filters, and a
//! card per download whose bar shows each connection's part filling in.

use wex_core::i18n::{tr, tr_fmt, tx};
use windows::Win32::Graphics::Gdi::{BeginPaint, EndPaint, PAINTSTRUCT};

use wex_core::design::{shape, Tokens};
use wex_core::downloads::{self as dl, Download, State};
use wex_core::{symbols, Color, Rect};
use wex_win::calm::{self, Kind, State as St};
use wex_win::gfx::{Align, Painter, TextStyle, Weight};

use crate::app::{now, App, Focus, Hit, View};
use crate::layout::{self as lay, Filter};

/// Under each setting's title.
pub const SETTING_HELP: [&str; 8] = [
    tx("A folder; empty: your Downloads folder"),
    tx("More connections fetch a file faster from servers that allow it"),
    tx("The rest wait their turn"),
    tx("For all downloads together"),
    tx("Times such as 1:00-7:00; empty: any time"),
    tx("Every download in Edge, Chrome or Firefox comes here (with the wexplorer extension)"),
    tx("Sites separated by semicolons; their downloads stay in the browser"),
    tx("With Open and Show in folder"),
];

fn t(app: &App, size: f32, w: Weight) -> TextStyle {
    TextStyle::new(&app.theme.font_family, wex_core::design::ty::snap(size)).weight(w)
}

fn st(app: &App, h: Hit) -> St {
    St::new(app.hover == h, app.press == Some(h))
}

pub fn paint(app: &mut App) {
    unsafe {
        let mut ps = PAINTSTRUCT::default();
        BeginPaint(app.hwnd, &mut ps);
        let _ = EndPaint(app.hwnd, &ps);
    }
    // Icons for the rows on screen (loading needs the app mutable).
    let rows = app.rows();
    let (first, n) = lay::visible(rows.len(), app.scroll, app.frame.body.h);
    let mut icons = Vec::new();
    if app.view == View::List {
        for &i in &rows[first..first + n] {
            let d = app.items[i].clone();
            icons.push(app.icon(&d));
        }
    }
    let mut surface = app.surface.clone();
    let r = surface.draw(|p| draw(p, app, &rows, first, &icons));
    app.paints += 1;
    if let Err(e) = r {
        crate::log(&format!("paint failed: {e}"));
    }
}

fn draw(p: &mut Painter, app: &mut App, rows: &[usize], first: usize, icons: &[Option<windows::Win32::Graphics::Direct2D::ID2D1Bitmap1>]) {
    let tk = app.theme.tokens;
    let f = app.frame.clone();
    calm::window(p, Rect::new(0.0, 0.0, f.w, f.h), &tk);
    // Title bar.
    p.text(&symbols::DOWNLOAD.to_string(), Rect::new(14.0, 8.0, 28.0, 30.0), &calm::sym(20.0), tk.accent);
    let title = if app.view == View::Settings { tr("Downloads · Settings") } else { tr("Downloads") };
    p.text(
        title,
        Rect::new(48.0, 8.0, 300.0, 30.0),
        &t(app, 14.0, Weight::SemiBold),
        if app.focused { tk.text } else { tk.text_secondary },
    );
    let zoomed = unsafe { windows::Win32::UI::WindowsAndMessaging::IsZoomed(app.hwnd).as_bool() };
    let syms = [symbols::MINIMIZE, if zoomed { symbols::FILTER_NONE } else { symbols::CROP_SQUARE }, symbols::CLOSE];
    for (i, r) in f.caption.iter().enumerate() {
        let h = Hit::Caption(i);
        if i == 2 && app.hover == h {
            p.fill_rect(*r, tk.critical);
            p.text(&syms[i].to_string(), *r, &calm::sym(16.0), Color::WHITE);
            continue;
        }
        if app.hover == h {
            p.fill_rect(*r, tk.subtle_hover);
        }
        p.text(&syms[i].to_string(), *r, &calm::sym(16.0), if app.focused { tk.text } else { tk.text_secondary });
    }
    calm::tool(p, f.settings, symbols::SETTINGS, 20.0, app.view == View::Settings, false, st(app, Hit::Settings), &tk);
    if app.view == View::List {
        let any_pending = app.items.iter().any(|d| d.state.pending());
        let any_paused = app.items.iter().any(|d| matches!(d.state, State::Paused | State::Failed));
        let (g, label) = if any_pending { (symbols::PAUSE, tr("Pause all")) } else { (symbols::PLAY_ARROW, tr("Resume all")) };
        let s = st(app, Hit::PauseAll).off(!any_pending && !any_paused);
        calm::button_with(p, f.pause_all, g, label, &calm::label(&app.theme.font_family, 13.0), Kind::Quiet, s, &tk);
        draw_list(p, app, &tk, rows, first, icons);
    } else {
        draw_settings(p, app, &tk);
    }
    if let Some(m) = &app.menu {
        calm::floating(p, m.rect, shape::CONTROL, &tk);
        for (i, (label, _)) in m.items.iter().enumerate() {
            let r = App::menu_item_rect(m, i);
            if m.hover == Some(i) {
                p.fill_round(r, shape::SMALL, tk.subtle_hover);
            }
            p.text(label, Rect::new(r.x + 12.0, r.y, r.w - 24.0, r.h), &t(app, 13.0, Weight::Normal), tk.text);
        }
    }
    if app.drag_over {
        let r = Rect::new(8.0, f.field.y - 6.0, f.w - 16.0, f.h - f.field.y - 2.0);
        p.fill_round(r, shape::SURFACE, tk.accent.with_alpha(if tk.dark { 0.20 } else { 0.12 }));
        p.stroke_round(r.inset(1.0, 1.0), shape::SURFACE - 1.0, tk.accent, 2.0);
        p.text(&symbols::DOWNLOAD.to_string(), Rect::new(r.x, r.y + r.h / 2.0 - 70.0, r.w, 60.0), &calm::sym(44.0), tk.accent);
        p.text(
            tr("Drop to download"),
            Rect::new(r.x, r.y + r.h / 2.0, r.w, 30.0),
            &t(app, 18.0, Weight::SemiBold).align(Align::Center),
            tk.text,
        );
    }
    if let Some((s, _)) = &app.snack {
        let font = t(app, 13.0, Weight::Normal).align(Align::Center);
        let w = (p.gfx.measure(s, &font).0 + 40.0).min(f.w - 40.0);
        let r = Rect::new((f.w - w) / 2.0, f.h - 64.0, w, 40.0);
        calm::hint(p, r, s, &font);
    }
}

/// "12.4 MB of 80 MB · 2.5 MB/s · 30 s left".
pub fn status(app: &App, d: &Download) -> String {
    let host = dl::host_of(d.source());
    match d.state {
        State::Queued => {
            let minute = {
                let t = unsafe { windows::Win32::System::SystemInformation::GetLocalTime() };
                t.wHour as u32 * 60 + t.wMinute as u32
            };
            let pol = app.cfg.downloads.policy();
            match pol.window {
                Some((a, _)) if !pol.open_at(minute) => {
                    tr_fmt("Waits until {time} · {host}", &[("time", &format!("{}:{:02}", a / 60, a % 60)), ("host", &host)])
                }
                _ => tr_fmt("Waiting · {host}", &[("host", &host)]),
            }
        }
        State::Running => {
            let speed = app.engine.speed(d.id);
            let done = d.done_bytes();
            if done == 0 && speed < 1.0 {
                return tr_fmt("Connecting to {host}…", &[("host", &host)]);
            }
            let mut s = match d.size {
                Some(n) => tr_fmt("{done} of {size}", &[("done", &dl::fmt_bytes(done)), ("size", &dl::fmt_bytes(n))]),
                None => dl::fmt_bytes(done),
            };
            if speed >= 1.0 {
                s.push_str(&format!(" · {}", dl::fmt_speed(speed)));
                if let Some(eta) = d.left().and_then(|l| (speed > 1.0).then_some(l as f64 / speed)) {
                    s.push_str(&format!(" · {}", tr_fmt("{time} left", &[("time", &dl::fmt_eta(eta))])));
                }
            }
            let parts = d.segments.iter().filter(|s| !s.finished()).count();
            if parts > 1 {
                s.push_str(&format!(" · {}", tr_fmt("{n} connections", &[("n", &parts)])));
            }
            s
        }
        State::Paused => match d.size {
            Some(n) if d.done_bytes() > 0 => {
                tr_fmt("Paused · {done} of {size}", &[("done", &dl::fmt_bytes(d.done_bytes())), ("size", &dl::fmt_bytes(n))])
            }
            _ => tr_fmt("Paused · {host}", &[("host", &host)]),
        },
        State::Failed => tr_fmt("Failed: {error}", &[("error", &d.error)]),
        State::Done => format!("{} · {host}", dl::fmt_bytes(d.size.unwrap_or(d.written))),
    }
}

fn draw_list(
    p: &mut Painter,
    app: &mut App,
    tk: &Tokens,
    rows: &[usize],
    first: usize,
    icons: &[Option<windows::Win32::Graphics::Direct2D::ID2D1Bitmap1>],
) {
    let f = app.frame.clone();
    // The add bar.
    calm::field(p, f.field, shape::CONTROL, app.focus == Focus::Field, app.hover == Hit::Field, tk);
    p.text(&symbols::LINK.to_string(), Rect::new(f.field.x + 8.0, f.field.y, 28.0, f.field.h), &calm::sym(18.0), tk.text_secondary);
    let inner = Rect::new(f.field.x + 30.0, f.field.y, f.field.w - 30.0, f.field.h);
    let th = app.theme.clone();
    let (focused, caret) = (app.focus == Focus::Field && app.focused, app.caret_on);
    app.field.paint_text(p, inner, &th, focused, caret);
    let s = st(app, Hit::Add).off(app.field.edit.text().trim().is_empty());
    calm::button_with(p, f.add, symbols::DOWNLOAD, tr("Download"), &calm::label(&th.font_family, 13.0), Kind::Primary, s, tk);
    // Filters and the summary.
    let chip_font = calm::label(&th.font_family, 12.5);
    for (i, flt) in Filter::ALL.iter().enumerate() {
        calm::chip(p, f.filters[i], flt.label(), &chip_font, None, app.filter == *flt, st(app, Hit::Filter(i)), tk);
    }
    p.text(&summary(app), f.summary, &t(app, 12.5, Weight::Normal), tk.text_secondary);
    if app.items.iter().any(|d| d.state == State::Done) {
        calm::button(p, f.clear, tr("Clear finished"), &calm::label(&th.font_family, 12.5), Kind::Quiet, st(app, Hit::Clear), tk);
    }
    // The list.
    if rows.is_empty() {
        let b = f.body;
        let msg = match app.filter {
            Filter::All => tr("Paste a link above, drop one here,\nor let your browser hand its downloads over"),
            Filter::Active => tr("Nothing downloading"),
            Filter::Done => tr("Nothing finished yet"),
        };
        p.text(&symbols::DOWNLOAD.to_string(), Rect::new(b.x, b.y + b.h * 0.3 - 40.0, b.w, 56.0), &calm::sym(48.0), tk.text_tertiary);
        p.text(
            msg,
            Rect::new(b.x, b.y + b.h * 0.3 + 24.0, b.w, 48.0),
            &t(app, 14.0, Weight::Normal).align(Align::Center).wrapped(),
            tk.text_secondary,
        );
        return;
    }
    p.push_clip(f.body);
    for (k, &i) in rows[first..].iter().enumerate().take(icons.len()) {
        let row = first + k;
        let d = app.items[i].clone();
        let r = lay::row_rect(f.body, row, app.scroll);
        let parts = lay::row_parts(r);
        let selected = app.selected == Some(d.id);
        calm::card(p, r, shape::CARD, matches!(app.hover, Hit::Row(x) | Hit::RowButton(x, _) if x == row), tk);
        if selected {
            p.stroke_round(r.inset(0.75, 0.75), shape::CARD - 0.75, tk.accent.with_alpha(0.7), 1.5);
        }
        match &icons[k] {
            Some(b) => p.icon(b, parts.icon, if d.state == State::Done { 1.0 } else { 0.85 }),
            None => calm::symbol_tile(p, parts.icon, symbols::DOWNLOAD, tk),
        }
        let name_c = if d.state == State::Failed { tk.text_secondary } else { tk.text };
        p.text(&d.shown_name(), parts.name, &t(app, 14.0, Weight::SemiBold), name_c);
        let sc = match d.state {
            State::Failed => tk.critical,
            _ => tk.text_secondary,
        };
        p.text(&status(app, &d), parts.status, &t(app, 12.5, Weight::Normal), sc);
        if d.state != State::Done {
            parts_bar(p, parts.bar, &d, tk);
        }
        for (b, (g, _, _, ok)) in App::row_buttons(&d).iter().enumerate() {
            let s = st(app, Hit::RowButton(row, b)).off(!ok);
            let color = (b == 0 && d.state == State::Done).then_some(tk.accent);
            calm::icon_button(p, parts.buttons[b], *g, 18.0, s, tk, color);
        }
    }
    p.pop_clip();
}

/// The bar: each connection's part filling in where it lies in the file,
/// or a moving stretch while the size isn't known.
fn parts_bar(p: &mut Painter, r: Rect, d: &Download, tk: &Tokens) {
    let color = match d.state {
        State::Running => tk.accent,
        State::Failed => tk.critical,
        _ => tk.text_secondary,
    };
    calm::bar(p, r, 0.0, None, tk);
    match d.size {
        Some(n) if n > 0 && !d.segments.is_empty() => {
            for s in &d.segments {
                let x0 = r.x + r.w * (s.start as f64 / n as f64) as f32;
                let w = r.w * (s.done.min(s.len()) as f64 / n as f64) as f32;
                if w > 0.2 {
                    p.fill_round(Rect::new(x0, r.y, w.max(r.h), r.h), r.h / 2.0, color);
                }
            }
        }
        _ if d.state == State::Running => {
            let k = ((now() * 0.6) % 1.0) as f32;
            let w = r.w * 0.25;
            let x = r.x - w + (r.w + w) * k;
            p.push_clip(r);
            p.fill_round(Rect::new(x, r.y, w, r.h), r.h / 2.0, color);
            p.pop_clip();
        }
        _ => {}
    }
}

pub fn summary(app: &App) -> String {
    let running = app.items.iter().filter(|d| d.state == State::Running).count();
    let waiting = app.items.iter().filter(|d| d.state == State::Queued).count();
    let mut parts = Vec::new();
    if running > 0 {
        parts.push(format!("{running} downloading · {}", dl::fmt_speed(app.speed_total())));
    }
    if waiting > 0 {
        parts.push(format!("{waiting} waiting"));
    }
    let limit = app.cfg.downloads.limit_bytes();
    if limit > 0 {
        parts.push(format!("limited to {}", dl::fmt_speed(limit as f64)));
    }
    if parts.is_empty() {
        let done = app.items.iter().filter(|d| d.state == State::Done).count();
        if done > 0 {
            parts.push(format!("{done} finished"));
        }
    }
    parts.join(" · ")
}

fn draw_settings(p: &mut Painter, app: &mut App, tk: &Tokens) {
    let f = app.frame.clone();
    let th = app.theme.clone();
    let rows = app.setting_rows();
    let labels = app.chip_labels();
    p.push_clip(Rect::new(0.0, lay::TITLE_H, f.w, f.h - lay::TITLE_H));
    for (i, r) in rows.iter().enumerate() {
        calm::card(p, r.rect, shape::CARD, false, tk);
        p.text(tr(lay::SETTINGS[i]), Rect::new(r.text.x, r.text.y, r.text.w, 22.0), &t(app, 14.0, Weight::Normal), tk.text);
        p.text(tr(SETTING_HELP[i]), Rect::new(r.text.x, r.text.y + 22.0, r.text.w, 20.0), &t(app, 12.0, Weight::Normal), tk.text_secondary);
        if !r.chips.is_empty() {
            let chosen = app.chosen_chip(i);
            for (j, c) in r.chips.iter().enumerate() {
                calm::chip(p, *c, labels[i][j], &calm::label(&th.font_family, 12.5), None, chosen == Some(j), st(app, Hit::Chip(i, j)), tk);
            }
            continue;
        }
        match i {
            5 | 7 => calm::switch(p, r.control, app.switch_on(i), st(app, Hit::Control(i)), tk),
            0 | 4 | 6 => {
                let fo = match i {
                    0 => Focus::Folder,
                    4 => Focus::Schedule,
                    _ => Focus::Exclude,
                };
                let focused = app.focus == fo && app.focused;
                let caret = app.caret_on;
                calm::field(p, r.control, shape::CONTROL, app.focus == fo, app.hover == Hit::Control(i), tk);
                if let Some(b) = app.textbox(fo) {
                    b.paint_text(p, r.control, &th, focused, caret);
                }
            }
            _ => {}
        }
    }
    // Setting up the browser extension.
    if let Some(last) = rows.last() {
        let r = Rect::new(f.body.x, last.rect.bottom() + 16.0, f.body.w, 60.0);
        p.text(
            tr("To hand browser downloads over, load the extension from the \"extension\" folder next to wex-downloads.exe (Edge, Chrome: Extensions, Developer mode, Load unpacked; Firefox: about:debugging)."),
            r,
            &t(app, 12.0, Weight::Normal).wrapped(),
            tk.text_secondary,
        );
    }
    p.pop_clip();
}
