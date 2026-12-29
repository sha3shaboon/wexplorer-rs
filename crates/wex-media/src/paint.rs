//! Drawing the media app. Photos sit on a dark canvas with a quiet toolbar;
//! video fills the window with controls that fade while it plays; music
//! gets a tonal library with a rail, album covers and a now-playing bar.
//! Every control drawn is recorded as a target for clicks and UI Automation.

use std::time::Instant;
use wex_core::i18n::{tr, tr_fmt};

use windows::Win32::Graphics::Direct2D::ID2D1Bitmap1;
use windows::Win32::Graphics::Gdi::{BeginPaint, EndPaint, PAINTSTRUCT};
use windows::Win32::UI::WindowsAndMessaging::IsZoomed;

use wex_core::a11y::Role;
use wex_core::config::Theme;
use wex_core::material::Scheme;
use wex_core::media::edit::Aspect;
use wex_core::media::queue::Repeat;
use wex_core::media::{self as media, fmt_time, fmt_total, subs};
use wex_core::{symbols, Color, Rect};
use wex_win::gfx::{Align, Painter, TextStyle, Weight};

use crate::app::*;

mod online;

pub struct Look<'a> {
    pub th: &'a Theme,
    pub m: &'a Scheme,
    pub dark: bool,
    pub now: f64,
}

impl Look<'_> {
    fn t(&self, size: f32, weight: Weight) -> TextStyle {
        TextStyle::new(&self.th.font_family, wex_core::design::ty::snap(size)).weight(weight)
    }

    pub fn tk(&self) -> &wex_core::design::Tokens {
        &self.th.tokens
    }

    /// The photo canvas: near black in dark mode, a soft grey in light.
    fn canvas(&self) -> Color {
        if self.dark {
            Color::rgba(0.055, 0.055, 0.065, 1.0)
        } else {
            self.m.surface_container_high
        }
    }
}

fn sym(size: f32) -> TextStyle {
    TextStyle::new(symbols::FONT, size).align(Align::Center)
}

fn sym_filled(size: f32) -> TextStyle {
    TextStyle::new(symbols::FONT_FILLED, size).align(Align::Center)
}

fn s(c: char) -> String {
    c.to_string()
}

pub fn paint(app: &mut App) {
    let t0 = Instant::now();
    unsafe {
        let mut ps = PAINTSTRUCT::default();
        BeginPaint(app.hwnd, &mut ps);
        let _ = EndPaint(app.hwnd, &ps);
    }
    app.edit_preview();
    let theme = app.theme.clone();
    let look = Look { th: &theme, m: &theme.tokens.m, dark: theme.tokens.dark, now: now() };
    app.targets.clear();
    let mut surface = app.surface.clone();
    let r = surface.draw(|p| draw(p, app, &look));
    app.stats.paints += 1;
    app.stats.last_paint_ms = t0.elapsed().as_secs_f64() * 1000.0;
    if let Err(e) = r {
        crate::log(&format!("paint failed: {e}"));
    }
}

fn reg(app: &mut App, r: Rect, hit: Hit, label: &str, role: Role) {
    app.targets.push(Target { r, hit, label: label.to_string(), role, on: None, range: None });
}

fn state(p: &mut Painter, app: &App, r: Rect, radius: f32, hit: Hit, on: Color) {
    let hover = app.hover == hit && hit != Hit::None;
    let down = app.press == Some(hit) && hover;
    let a = if hover { 0.08 } else { 0.0 } + if down { 0.06 } else { 0.0 };
    if a > 0.0 {
        p.fill_round(r, radius, on.with_alpha(a));
    }
}

/// A round icon button.
#[allow(clippy::too_many_arguments)]
fn icon_button(p: &mut Painter, app: &mut App, r: Rect, icon: char, hit: Hit, label: &str, c: Color, filled: bool) {
    state(p, app, r, r.h / 2.0, hit, c);
    let st = if filled { sym_filled(r.h * 0.5) } else { sym(r.h * 0.5) };
    p.text(&s(icon), r, &st, c);
    reg(app, r, hit, label, Role::Button);
}

/// A toggle icon button (shuffle, repeat): the accent veil and symbol when on.
#[allow(clippy::too_many_arguments)]
fn toggle_button(p: &mut Painter, app: &mut App, r: Rect, icon: char, hit: Hit, label: &str, on: bool, l: &Look) {
    if on {
        p.fill_round(r, wex_core::design::shape::CONTROL.min(r.h / 2.0), wex_win::calm::accent_veil(l.tk()));
    }
    let c = if on { wex_win::calm::on_accent_veil(l.tk()) } else { l.m.on_surface_variant };
    icon_button(p, app, r, icon, hit, label, c, on);
    if let Some(t) = app.targets.last_mut() {
        t.role = Role::ToggleButton;
        t.on = Some(on);
    }
}

/// A button with an optional icon and a label: `kind` 0 is the accent
/// (the one primary action), 1 and 2 quiet controls with a hairline.
#[allow(clippy::too_many_arguments)]
fn pill(p: &mut Painter, app: &mut App, x: f32, y: f32, icon: Option<char>, label: &str, hit: Hit, kind: u8, l: &Look) -> Rect {
    let style = wex_win::calm::label(&l.th.font_family, l.th.font_size);
    let (tw, _) = p.gfx.measure(label, &style);
    let w = tw + if icon.is_some() { 52.0 } else { 32.0 };
    let r = Rect::new(x, y + 2.0, w, 36.0);
    let kind = if kind == 0 { wex_win::calm::Kind::Primary } else { wex_win::calm::Kind::Secondary };
    let hover = app.hover == hit && hit != Hit::None;
    let st = wex_win::calm::State::new(hover, hover && app.press == Some(hit));
    match icon {
        Some(i) => wex_win::calm::button_with(p, r, i, label, &style, kind, st, l.tk()),
        None => wex_win::calm::button(p, r, label, &style, kind, st, l.tk()),
    }
    reg(app, r, hit, label, Role::Button);
    r
}

/// A horizontal slider (0..1).
#[allow(clippy::too_many_arguments)]
fn slider(p: &mut Painter, app: &mut App, r: Rect, v: f32, hit: Hit, label: &str, track: Color, fill: Color, knob: bool) {
    let v = v.clamp(0.0, 1.0);
    let cy = r.y + r.h / 2.0;
    let th = if app.hover == hit || app.press == Some(hit) { 6.0 } else { 4.0 };
    p.fill_round(Rect::new(r.x, cy - th / 2.0, r.w, th), th / 2.0, track);
    p.fill_round(Rect::new(r.x, cy - th / 2.0, r.w * v, th), th / 2.0, fill);
    if knob || app.hover == hit || app.press == Some(hit) {
        p.fill_circle(r.x + r.w * v, cy, 7.0, fill);
    }
    // Drags measure against the track's own rect (see `App::drag`).
    app.targets.push(Target { r, hit, label: label.to_string(), role: Role::Slider, on: None, range: Some((v as f64, 0.0, 1.0)) });
}

fn caption(p: &mut Painter, app: &mut App, right: f32, top: f32, fg: Color) -> f32 {
    let zoomed = unsafe { IsZoomed(app.hwnd).as_bool() };
    let icons = [symbols::MINIMIZE, if zoomed { symbols::FILTER_NONE } else { symbols::CROP_SQUARE }, symbols::CLOSE];
    let names = [tr("Minimize"), tr("Maximize"), tr("Close")];
    let mut x = right - 46.0 * 3.0;
    let left = x;
    for (i, ic) in icons.iter().enumerate() {
        let cell = Rect::new(x, top, 46.0, TOP_H - 8.0);
        let r = Rect::new(cell.x + 5.0, cell.y + (cell.h - 32.0) / 2.0, 36.0, 32.0);
        let hit = Hit::Caption(i as u8);
        if app.hover == hit {
            let c = if i == 2 { Color::rgba(0.77, 0.17, 0.11, 1.0) } else { fg.with_alpha(0.08) };
            p.fill_round(r, wex_core::design::shape::SMALL, c);
        }
        let c = if i == 2 && app.hover == hit { Color::WHITE } else { fg };
        p.text(&s(*ic), r, &sym(16.0), c);
        reg(app, cell, hit, names[i], Role::Button);
        x += 46.0;
    }
    left
}

fn draw(p: &mut Painter, app: &mut App, l: &Look) {
    let (w, h) = app.size();
    if app.is_peek() {
        draw_peek(p, app, l, w, h);
    } else {
        match app.mode {
            Mode::Photo => draw_photo(p, app, l, w, h),
            Mode::Player => draw_player(p, app, l, Rect::new(0.0, 0.0, w, h), false),
            Mode::Library => draw_library(p, app, l, w, h),
        }
    }
    draw_menu(p, app, l);
    draw_dialog(p, app, l, w, h);
    if let Some((text, _)) = app.snack.clone() {
        let style = l.t(l.th.font_size, Weight::Normal);
        let (tw, _) = p.gfx.measure(&text, &style);
        let bw = (tw + 48.0).min(w - 32.0);
        let bottom = if app.mode == Mode::Library && !app.queue.is_empty() { BAR_H } else { 0.0 }
            + if app.mode == Mode::Player { 120.0 } else { 0.0 };
        let r = Rect::new((w - bw) / 2.0, h - bottom - 72.0, bw, 48.0);
        wex_win::calm::floating(p, r, wex_core::design::shape::CARD, l.tk());
        p.text(&text, r.inset(24.0, 0.0), &style, l.m.on_surface);
        reg(app, r, Hit::None, &text, Role::StatusBar);
    }
}

// ---- Photos ----

fn draw_photo(p: &mut Painter, app: &mut App, l: &Look, w: f32, h: f32) {
    p.fill_rect(Rect::new(0.0, 0.0, w, h), l.canvas());
    let editing = app.photo.as_ref().is_some_and(|pv| pv.edit.is_some());
    if editing {
        draw_editor(p, app, l, w, h);
        return;
    }
    let canvas = app.canvas();
    let on_canvas = if l.dark { Color::WHITE } else { l.m.on_surface };
    let Some(pv) = app.photo.as_ref() else { return };
    let (bmp, size) = (pv.bmp.clone(), pv.photo.as_ref().map(|ph| (ph.w as f32, ph.h as f32)));
    let error = pv.error.clone();
    let view = pv.view;
    let (count, at) = (pv.siblings.len(), pv.at);
    let name = pv.path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    let info = pv.info;
    let slideshow = pv.slideshow.is_some();
    reg(app, canvas, Hit::Canvas, &name, Role::Image);
    if let (Some(b), Some((iw, ih))) = (bmp, size) {
        p.push_clip(canvas);
        // Placed in the canvas the right way round, even mirrored: zooming
        // and panning work on the photo as it is seen.
        p.upright(canvas, |p| p.bitmap(&b, view.dest(iw, ih, canvas), 1.0));
        p.pop_clip();
    }
    if let Some(e) = error {
        p.text(&s(symbols::IMAGE), Rect::new(0.0, h / 2.0 - 70.0, canvas.w, 48.0), &sym(40.0), on_canvas.with_alpha(0.6));
        p.text(
            &e,
            Rect::new(24.0, h / 2.0 - 10.0, canvas.w - 48.0, 60.0),
            &l.t(15.0, Weight::Normal).align(Align::Center).wrapped(),
            on_canvas,
        );
    }
    if slideshow && app.hover == Hit::None {
        return;
    }
    // The top bar: over the photo, on a soft scrim.
    let bar = Rect::new(0.0, 0.0, canvas.w, TOP_H + 8.0);
    p.fill_rect(bar, if l.dark { Color::BLACK.with_alpha(0.45) } else { l.tk().flyout.with_alpha(0.9) });
    let fg = if l.dark { Color::WHITE } else { l.m.on_surface };
    let sub = fg.with_alpha(0.7);
    p.text(&name, Rect::new(16.0, 4.0, canvas.w * 0.4, 26.0), &l.t(14.0, Weight::Medium), fg);
    if count > 1 {
        p.text(&format!("{} of {}", at + 1, count), Rect::new(16.0, 28.0, 200.0, 20.0), &l.t(12.0, Weight::Normal), sub);
    }
    let right = if app.fullscreen.is_some() { w } else { caption(p, app, w, 0.0, fg) - 8.0 };
    let tools: [(char, Tool, &str); 9] = [
        (symbols::INFO, Tool::Info, tr("Info")),
        (symbols::SLIDESHOW, Tool::Slideshow, tr("Slideshow")),
        (symbols::DELETE, Tool::Delete, tr("Delete")),
        (symbols::EDIT, Tool::Edit, tr("Edit")),
        (symbols::ROTATE_RIGHT, Tool::RotateRight, tr("Rotate")),
        (symbols::FOLDER_OPEN, Tool::OpenFolder, tr("Open folder")),
        (symbols::ZOOM_IN, Tool::ZoomIn, tr("Zoom in")),
        (symbols::ZOOM_OUT, Tool::ZoomOut, tr("Zoom out")),
        (symbols::FILTER_CENTER_FOCUS, Tool::Fit, tr("Fit")),
    ];
    let mut x = right;
    for (icon, tool, label) in tools {
        if tool == Tool::Fit {
            // The zoom level, which fits the photo again when clicked.
            let lbl = size.map(|(iw, ih)| view.label(iw, ih, canvas)).unwrap_or_default();
            let r = Rect::new(x - 64.0, 8.0, 60.0, 40.0);
            state(p, app, r, wex_core::design::shape::CONTROL, Hit::Tool(tool), fg);
            p.text(&lbl, r, &l.t(13.0, Weight::Medium).align(Align::Center), fg);
            reg(app, r, Hit::Tool(tool), &tr_fmt("Zoom {zoom}, fit", &[("zoom", &lbl)]), Role::Button);
            x -= 68.0;
            continue;
        }
        let r = Rect::new(x - 44.0, 8.0, 40.0, 40.0);
        let on = (tool == Tool::Info && info) || (tool == Tool::Slideshow && slideshow);
        if on {
            p.fill_round(r, wex_core::design::shape::CONTROL, fg.with_alpha(0.16));
        }
        icon_button(p, app, r, icon, Hit::Tool(tool), label, fg, on);
        x -= 44.0;
        if x < canvas.w * 0.45 {
            break;
        }
    }
    // Previous and next.
    if count > 1 {
        for (i, (icon, hit, label)) in
            [(symbols::CHEVRON_LEFT, Hit::Prev, tr("Previous photo")), (symbols::CHEVRON_RIGHT, Hit::Next, tr("Next photo"))]
                .iter()
                .enumerate()
        {
            let x = if i == 0 { 16.0 } else { canvas.w - 64.0 };
            let r = Rect::new(x, canvas.y + canvas.h / 2.0 - 24.0, 48.0, 48.0);
            p.fill_round(r, 24.0, if l.dark { Color::BLACK.with_alpha(0.5) } else { l.tk().flyout.with_alpha(0.9) });
            icon_button(p, app, r, *icon, *hit, label, fg, false);
        }
    }
    if info {
        draw_info(p, app, l, w, h);
    }
}

fn draw_info(p: &mut Painter, app: &mut App, l: &Look, w: f32, h: f32) {
    let r = Rect::new(w - PANEL_W, 0.0, PANEL_W, h);
    p.fill_rect(r, l.tk().chrome);
    p.line(r.x + 0.5, r.y, r.x + 0.5, r.bottom(), l.tk().divider, 1.0);
    let Some(pv) = app.photo.as_ref() else { return };
    let mut rows: Vec<(String, String)> = Vec::new();
    rows.push((tr("Name").into(), pv.path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default()));
    if let Some(ph) = &pv.photo {
        rows.push((tr("Dimensions").into(), format!("{} × {}", ph.source.0, ph.source.1)));
        let mp = ph.source.0 as f64 * ph.source.1 as f64 / 1e6;
        if mp >= 0.1 {
            rows.push((tr("Resolution").into(), tr_fmt("{n} megapixels", &[("n", &format!("{mp:.1}"))])));
        }
        rows.extend(ph.details.iter().cloned());
    }
    if let Ok(md) = std::fs::metadata(&pv.path) {
        rows.push((tr("Size").into(), wex_core::taskmgr::fmt_size(md.len())));
    }
    rows.push(("Folder".into(), pv.path.parent().map(|p| p.display().to_string()).unwrap_or_default()));
    p.text(tr("Info"), Rect::new(r.x + 24.0, TOP_H + 16.0, r.w - 48.0, 32.0), &l.t(16.0, Weight::SemiBold), l.m.on_surface);
    let mut y = TOP_H + 64.0;
    for (k, v) in rows {
        p.text(&k, Rect::new(r.x + 24.0, y, r.w - 48.0, 18.0), &l.t(12.0, Weight::Medium), l.m.on_surface_variant);
        let style = l.t(14.0, Weight::Normal).wrapped();
        let (_, th) = p.gfx.measure_wrapped(&v, &style, r.w - 48.0);
        p.text(&v, Rect::new(r.x + 24.0, y + 20.0, r.w - 48.0, th + 4.0), &style, l.m.on_surface);
        reg(app, Rect::new(r.x + 24.0, y, r.w - 48.0, th + 24.0), Hit::None, &format!("{k}: {v}"), Role::Text);
        y += th + 36.0;
    }
}

fn draw_editor(p: &mut Painter, app: &mut App, l: &Look, w: f32, h: f32) {
    let fg = l.m.on_surface;
    // The bar: Cancel on the left, Save a copy and Save on the right.
    p.fill_rect(Rect::new(0.0, 0.0, w, TOP_H + 8.0), l.tk().chrome);
    let right = if app.fullscreen.is_some() { w } else { caption(p, app, w, 0.0, fg) - 12.0 };
    let r = Rect::new(12.0, 8.0, 40.0, 40.0);
    icon_button(p, app, r, symbols::CLOSE, Hit::Tool(Tool::Cancel), tr("Cancel"), fg, false);
    p.text(tr("Edit"), Rect::new(60.0, 8.0, 200.0, 40.0), &l.t(16.0, Weight::Medium), fg);
    let style = l.t(l.th.font_size, Weight::Medium);
    let save_w = p.gfx.measure(tr("Save"), &style).0 + 32.0;
    let copy_w = p.gfx.measure(tr("Save a copy"), &style).0 + 32.0;
    let can_save = app.photo.as_ref().is_some_and(|pv| crate::image::can_save(&pv.path));
    if can_save {
        pill(p, app, right - save_w, 8.0, None, tr("Save"), Hit::Tool(Tool::Save), 0, l);
        pill(p, app, right - save_w - 8.0 - copy_w, 8.0, None, tr("Save a copy"), Hit::Tool(Tool::SaveCopy), 1, l);
    } else {
        pill(p, app, right - copy_w, 8.0, None, tr("Save a copy"), Hit::Tool(Tool::SaveCopy), 0, l);
    }
    // The photo, with the crop frame when cropping.
    let canvas = app.canvas();
    p.fill_rect(canvas, l.canvas());
    let dest = app.edit_dest();
    let Some(e) = app.photo.as_ref().and_then(|pv| pv.edit.as_ref()) else { return };
    let (tab, crop, aspect, adjust) = (e.tab, e.edits.crop, e.aspect, e.edits.adjust);
    let preview = e.preview.as_ref().map(|(b, _, _)| b.clone());
    if let (Some(b), Some(d)) = (preview, dest) {
        reg(app, d, Hit::None, tr("Photo being edited"), Role::Image);
        // The photo and its crop frame the right way round, even mirrored.
        let mirrored = p.mirrored();
        p.upright(d, |p| {
            p.bitmap(&b, d, 1.0);
            if tab == 0 {
                let (cl, ct) = (d.x + crop.x as f32 * d.w, d.y + crop.y as f32 * d.h);
                let (cw, ch) = (crop.w as f32 * d.w, crop.h as f32 * d.h);
                let shade = Color::BLACK.with_alpha(0.55);
                p.fill_rect(Rect::new(d.x, d.y, d.w, ct - d.y), shade);
                p.fill_rect(Rect::new(d.x, ct + ch, d.w, d.bottom() - ct - ch), shade);
                p.fill_rect(Rect::new(d.x, ct, cl - d.x, ch), shade);
                p.fill_rect(Rect::new(cl + cw, ct, d.right() - cl - cw, ch), shade);
                let frame = Rect::new(cl, ct, cw, ch);
                p.stroke_round(frame, 0.0, Color::WHITE, 1.5);
                for i in 1..3 {
                    let f = i as f32 / 3.0;
                    p.line(cl + cw * f, ct, cl + cw * f, ct + ch, Color::WHITE.with_alpha(0.35), 1.0);
                    p.line(cl, ct + ch * f, cl + cw, ct + ch * f, Color::WHITE.with_alpha(0.35), 1.0);
                }
                for (x, y) in [(cl, ct), (cl + cw, ct), (cl, ct + ch), (cl + cw, ct + ch)] {
                    p.fill_round(Rect::new(x - 7.0, y - 7.0, 14.0, 14.0), 7.0, Color::WHITE);
                }
                // Registered where it is on screen once the window's mirror applies.
                let at = if mirrored { Rect::new(2.0 * d.x + d.w - frame.x - frame.w, frame.y, frame.w, frame.h) } else { frame };
                reg(app, at, Hit::None, tr("Crop frame"), Role::Group);
            }
        });
    }
    // The panel.
    let r = Rect::new(w - PANEL_W, TOP_H + 8.0, PANEL_W, h - TOP_H - 8.0);
    p.fill_rect(r, l.tk().chrome);
    p.line(r.x + 0.5, r.y, r.x + 0.5, r.bottom(), l.tk().divider, 1.0);
    let tabs = [tr("Crop"), tr("Adjust")];
    let tw = (PANEL_W - 48.0) / 2.0;
    let seg = Rect::new(r.x + 24.0, r.y + 16.0, PANEL_W - 48.0, 36.0);
    wex_win::calm::button_back(p, seg, wex_win::calm::Kind::Secondary, wex_win::calm::State::default(), l.tk());
    for (i, t) in tabs.iter().enumerate() {
        let tr = Rect::new(seg.x + i as f32 * tw, seg.y, tw, seg.h);
        let on = tab == i as u8;
        let inner = tr.inset(3.0, 3.0);
        if on {
            p.fill_round(inner, wex_core::design::shape::SMALL, wex_win::calm::accent_veil(l.tk()));
        }
        let c = if on { wex_win::calm::on_accent_veil(l.tk()) } else { fg };
        state(p, app, inner, wex_core::design::shape::SMALL, Hit::EditTab(i as u8), c);
        p.text(t, tr, &l.t(14.0, Weight::Medium).align(Align::Center), c);
        reg(app, tr, Hit::EditTab(i as u8), t, Role::TabItem);
        if let Some(tg) = app.targets.last_mut() {
            tg.on = Some(on);
        }
    }
    let mut y = seg.bottom() + 24.0;
    if tab == 0 {
        p.text(tr("Aspect ratio"), Rect::new(r.x + 24.0, y, 200.0, 20.0), &l.t(12.0, Weight::Medium), l.m.on_surface_variant);
        y += 28.0;
        let mut x = r.x + 24.0;
        for (i, a) in Aspect::ALL.iter().enumerate() {
            let style = l.t(13.0, Weight::Medium);
            let cw = p.gfx.measure(a.label(), &style).0 + 28.0;
            if x + cw > r.right() - 24.0 {
                x = r.x + 24.0;
                y += 40.0;
            }
            let cr = Rect::new(x, y, cw, 32.0);
            let on = *a == aspect;
            let hover = app.hover == Hit::Aspect(i as u8);
            let st = wex_win::calm::State::new(hover, hover && app.press == Some(Hit::Aspect(i as u8)));
            wex_win::calm::chip(p, cr, a.label(), &style, None, on, st, l.tk());
            reg(app, cr, Hit::Aspect(i as u8), a.label(), Role::ToggleButton);
            if let Some(tg) = app.targets.last_mut() {
                tg.on = Some(on);
            }
            x += cw + 8.0;
        }
        y += 56.0;
        p.text(tr("Rotate and flip"), Rect::new(r.x + 24.0, y, 200.0, 20.0), &l.t(12.0, Weight::Medium), l.m.on_surface_variant);
        y += 28.0;
        let tools = [
            (symbols::ROTATE_LEFT, Tool::RotateLeft, tr("Rotate left")),
            (symbols::ROTATE_RIGHT, Tool::RotateRight, tr("Rotate right")),
            (symbols::FLIP, Tool::FlipH, tr("Flip horizontally")),
            (symbols::SWAP_VERT, Tool::FlipV, tr("Flip vertically")),
        ];
        for (i, (icon, tool, label)) in tools.iter().enumerate() {
            let br = Rect::new(r.x + 24.0 + i as f32 * 56.0, y, 48.0, 48.0);
            wex_win::calm::button_back(p, br, wex_win::calm::Kind::Secondary, wex_win::calm::State::default(), l.tk());
            icon_button(p, app, br, *icon, Hit::Tool(*tool), label, fg, false);
        }
        y += 72.0;
    } else {
        let items = [
            (tr("Brightness"), adjust.brightness, symbols::BRIGHTNESS_6),
            (tr("Contrast"), adjust.contrast, symbols::CONTRAST),
            (tr("Saturation"), adjust.saturation, symbols::PALETTE),
        ];
        for (i, (label, v, icon)) in items.iter().enumerate() {
            p.text(&s(*icon), Rect::new(r.x + 24.0, y, 24.0, 24.0), &sym(20.0), l.m.on_surface_variant);
            p.text(label, Rect::new(r.x + 56.0, y, 160.0, 24.0), &l.t(14.0, Weight::Medium), fg);
            p.text(
                &format!("{}", (v * 100.0).round() as i32),
                Rect::new(r.right() - 80.0, y, 56.0, 24.0),
                &l.t(14.0, Weight::Normal).align(Align::Trailing),
                l.m.on_surface_variant,
            );
            let sr = Rect::new(r.x + 32.0, y + 28.0, PANEL_W - 64.0, 28.0);
            slider(p, app, sr, (v + 1.0) / 2.0, Hit::Slider(i as u8), label, l.tk().control_stroke, l.tk().accent, true);
            y += 80.0;
        }
    }
    pill(p, app, r.x + 24.0, y, Some(symbols::UNDO), tr("Reset"), Hit::Tool(Tool::Reset), 2, l);
}

// ---- The player ----

/// Draws the player in `area` (the whole window, the mini player, or
/// Quick Look's body when `compact`).
fn draw_player(p: &mut Painter, app: &mut App, l: &Look, area: Rect, compact: bool) {
    let mini = app.mini.is_some();
    let video = app.pv.player.as_ref().is_some_and(|pl| pl.has_video());
    let t = l.now;
    let (pos, dur, paused) = match &app.pv.player {
        Some(pl) => (app.pv.scrub.unwrap_or_else(|| pl.clock()), pl.duration(), pl.paused()),
        None => (0.0, 0.0, true),
    };
    let show = !video || paused || t < app.pv.controls_until || app.hover != Hit::None && app.hover != Hit::Canvas || app.press.is_some();
    // The picture (or the cover).
    if video {
        p.fill_rect(area, Color::BLACK);
        if let Some((b, bw, bh)) = &app.pv.bmp {
            let d = wex_core::media::view::letterbox(*bw as f32, *bh as f32, area);
            p.bitmap(b, d, 1.0);
            draw_subs(p, app, l, d, pos);
        }
    } else {
        let bg = l.tk().chrome;
        p.fill_rect(area, bg);
        if let Some(art) = app.pv.art.clone() {
            p.bitmap_cover(&art, area, if l.dark { 0.22 } else { 0.16 });
            p.fill_rect(area, bg.with_alpha(0.55));
        }
    }
    reg(app, area, Hit::Canvas, if video { tr("Video") } else { tr("Now playing") }, Role::Pane);
    if mini {
        draw_mini(p, app, l, area, video, pos, dur, paused, show);
        return;
    }
    let fg = if video { Color::WHITE } else { l.m.on_surface };
    let sub = fg.with_alpha(0.72);
    if !video {
        // The cover, large, with the title under it.
        let controls_h = if compact { 96.0 } else { 150.0 };
        let avail = Rect::new(
            area.x,
            area.y + if compact { 16.0 } else { TOP_H },
            area.w,
            area.h - controls_h - if compact { 16.0 } else { TOP_H },
        );
        let side = (avail.h - 96.0).min(avail.w * 0.6).clamp(48.0, 420.0);
        let ar = Rect::new(area.x + (area.w - side) / 2.0, avail.y + (avail.h - side - 84.0).max(0.0) / 2.0, side, side);
        match app.pv.art.clone() {
            Some(b) => {
                if p.push_round_clip(ar, 24.0, 1.0) {
                    p.bitmap_cover(&b, ar, 1.0);
                    p.pop_layer();
                }
            }
            None => {
                wex_win::calm::symbol_tile(p, ar, symbols::MUSIC_NOTE, l.tk());
            }
        }
        let title = app.pv.title.clone();
        p.text(
            &title,
            Rect::new(area.x + 24.0, ar.bottom() + 16.0, area.w - 48.0, 32.0),
            &l.t(22.0, Weight::Medium).align(Align::Center),
            fg,
        );
        let line =
            [app.pv.artist.as_str(), app.pv.album.as_str()].iter().filter(|s| !s.is_empty()).cloned().collect::<Vec<_>>().join(" · ");
        p.text(
            &line,
            Rect::new(area.x + 24.0, ar.bottom() + 50.0, area.w - 48.0, 24.0),
            &l.t(15.0, Weight::Normal).align(Align::Center),
            sub,
        );
        reg(app, ar, Hit::None, &format!("{title}, {line}"), Role::Image);
    }
    if let Some(e) = app.pv.error.clone() {
        let r = Rect::new(area.x + 32.0, area.y + area.h / 2.0 - 40.0, area.w - 64.0, 80.0);
        wex_win::calm::floating(p, r, wex_core::design::shape::CARD, l.tk());
        p.text(&e, r.inset(20.0, 8.0), &l.t(14.0, Weight::Normal).align(Align::Center).wrapped(), l.tk().critical);
        reg(app, r, Hit::None, &e, Role::Text);
    }
    if !show {
        return;
    }
    // The top: back to the library, the title, the window's buttons.
    if !compact {
        if video {
            p.fill_polygon_gradient(
                &[(area.x, area.y), (area.right(), area.y), (area.right(), area.y + 96.0), (area.x, area.y + 96.0)],
                area.y,
                area.y + 96.0,
                Color::BLACK.with_alpha(0.6),
                Color::TRANSPARENT,
            );
        }
        let br = Rect::new(area.x + 8.0, area.y + 4.0, 40.0, 40.0);
        icon_button(p, app, br, symbols::ARROW_BACK, Hit::Tool(Tool::Library), tr("Music library"), fg, false);
        if video {
            p.text(&app.pv.title.clone(), Rect::new(br.right() + 8.0, area.y + 4.0, area.w * 0.5, 40.0), &l.t(15.0, Weight::Medium), fg);
        }
        if app.fullscreen.is_none() {
            caption(p, app, area.right(), area.y, fg);
        }
    }
    // The controls at the bottom.
    let ch = if compact { 96.0 } else { 120.0 };
    let cr = Rect::new(area.x, area.bottom() - ch, area.w, ch);
    if video {
        p.fill_polygon_gradient(
            &[(cr.x, cr.y - 40.0), (cr.right(), cr.y - 40.0), (cr.right(), cr.bottom()), (cr.x, cr.bottom())],
            cr.y - 40.0,
            cr.bottom(),
            Color::TRANSPARENT,
            Color::BLACK.with_alpha(0.7),
        );
    }
    let accent = if video { Color::WHITE } else { l.m.primary };
    let track = fg.with_alpha(0.25);
    let seek = Rect::new(cr.x + 72.0, cr.y + 8.0, cr.w - 144.0, 24.0);
    p.text(&fmt_time(pos), Rect::new(cr.x + 8.0, seek.y, 56.0, 24.0), &l.t(12.0, Weight::Medium).align(Align::Trailing), sub);
    p.text(&fmt_time(dur), Rect::new(seek.right() + 8.0, seek.y, 56.0, 24.0), &l.t(12.0, Weight::Medium), sub);
    let frac = if dur > 0.0 { (pos / dur) as f32 } else { 0.0 };
    slider(p, app, seek, frac, Hit::Seek, tr("Seek"), track, accent, false);
    if let Some(tg) = app.targets.last_mut() {
        tg.range = Some((pos, 0.0, dur.max(0.0)));
    }
    // Middle: transport.
    let row = cr.y + 40.0;
    let mid = cr.x + cr.w / 2.0;
    let big = Rect::new(mid - 28.0, row, 56.0, 56.0);
    p.fill_round(big, 28.0, if video { Color::WHITE } else { l.m.primary });
    let play_icon = if paused { symbols::PLAY_ARROW } else { symbols::PAUSE };
    icon_button(
        p,
        app,
        big,
        play_icon,
        Hit::Tool(Tool::Play),
        if paused { tr("Play") } else { tr("Pause") },
        if video { Color::BLACK } else { l.m.on_primary },
        true,
    );
    let small = |x: f32| Rect::new(x, row + 8.0, 40.0, 40.0);
    let many = app.queue.len() > 1;
    // Back on the left, forward on the right, even in a right-to-left
    // language (the surface is mirrored there).
    let mirrored = p.mirrored();
    let ltr = |back: f32, fwd: f32| {
        let [b, _, f] = wex_core::i18n::transport_order([back, 0.0, fwd], mirrored);
        (b, f)
    };
    if many {
        let (prev, next) = ltr(mid - 84.0, mid + 44.0);
        icon_button(p, app, small(prev), symbols::SKIP_PREVIOUS, Hit::Tool(Tool::PrevTrack), tr("Previous"), fg, true);
        icon_button(p, app, small(next), symbols::SKIP_NEXT, Hit::Tool(Tool::NextTrack), tr("Next"), fg, true);
    }
    let off = if many { 132.0 } else { 84.0 };
    let (back, fwd) = ltr(mid - off, mid + off - 40.0);
    icon_button(p, app, small(back), symbols::REPLAY_10, Hit::Tool(Tool::Back10), tr("Back 10 seconds"), fg, false);
    icon_button(p, app, small(fwd), symbols::FORWARD_10, Hit::Tool(Tool::Fwd10), tr("Forward 10 seconds"), fg, false);
    if !video && !compact {
        let shuffle = app.queue.shuffled();
        let repeat = app.queue.repeat;
        toggle_button(p, app, small(mid - off - 52.0), symbols::SHUFFLE, Hit::Tool(Tool::Shuffle), tr("Shuffle"), shuffle, l);
        let ri = if repeat == Repeat::One { symbols::REPEAT_ONE } else { symbols::REPEAT };
        toggle_button(p, app, small(mid + off + 12.0), ri, Hit::Tool(Tool::Repeat), tr("Repeat"), repeat != Repeat::Off, l);
    }
    // Right: volume, speed, tracks, mini player, full screen.
    let mut x = cr.right() - 16.0;
    if !compact {
        let fs = app.fullscreen.is_some();
        x -= 40.0;
        icon_button(
            p,
            app,
            small(x),
            if fs { symbols::FULLSCREEN_EXIT } else { symbols::FULLSCREEN },
            Hit::Tool(Tool::Fullscreen),
            tr("Full screen"),
            fg,
            false,
        );
        x -= 44.0;
        icon_button(p, app, small(x), symbols::PICTURE_IN_PICTURE_ALT, Hit::Tool(Tool::Mini), "Mini player", fg, false);
    }
    if video {
        let nsubs = app.pv.player.as_ref().map(|pl| pl.info.of(crate::ff::StreamKind::Subtitle).len()).unwrap_or(0) + app.pv.ext_subs.len();
        let naudio = app.pv.player.as_ref().map(|pl| pl.info.of(crate::ff::StreamKind::Audio).len()).unwrap_or(0);
        if nsubs > 0 {
            x -= 44.0;
            let on = app.pv.ext_sub.is_some() || app.pv.player.as_ref().is_some_and(|pl| pl.sub_stream().is_some());
            icon_button(
                p,
                app,
                small(x),
                if on { symbols::SUBTITLES } else { symbols::SUBTITLES_OFF },
                Hit::Tool(Tool::Subtitles),
                tr("Subtitles"),
                fg,
                on,
            );
        }
        if naudio > 1 {
            x -= 44.0;
            icon_button(p, app, small(x), symbols::AUDIOTRACK, Hit::Tool(Tool::AudioTracks), tr("Audio track"), fg, false);
        }
    }
    let speed = app.pv.player.as_ref().map(|pl| pl.speed()).unwrap_or(1.0);
    let sl = if (speed - 1.0).abs() < 1e-6 { "1×".to_string() } else { media::speed_label(speed) };
    let sr = Rect::new(x - 60.0, row + 12.0, 52.0, 32.0);
    p.stroke_round(sr.inset(0.5, 0.5), 16.0, fg.with_alpha(0.4), 1.0);
    state(p, app, sr, 16.0, Hit::Tool(Tool::Speed), fg);
    p.text(&sl, sr, &l.t(13.0, Weight::Medium).align(Align::Center), fg);
    reg(app, sr, Hit::Tool(Tool::Speed), &tr_fmt("Playback speed {speed}", &[("speed", &sl)]), Role::SplitButton);
    x = sr.x;
    // YouTube: the picture's height.
    if let Some((_, h)) = &app.online.current {
        let ql = if *h == 0 { tr("Audio").to_string() } else { format!("{h}p") };
        let qr = Rect::new(x - 72.0, row + 12.0, 64.0, 32.0);
        p.stroke_round(qr.inset(0.5, 0.5), 16.0, fg.with_alpha(0.4), 1.0);
        let hit = Hit::On(crate::online::On::Quality);
        state(p, app, qr, 16.0, hit, fg);
        p.text(&ql, qr, &l.t(13.0, Weight::Medium).align(Align::Center), fg);
        reg(app, qr, hit, &tr_fmt("Quality {quality}", &[("quality", &ql)]), Role::SplitButton);
        x = qr.x;
    }
    if x - 150.0 > mid + off + 60.0 {
        let vr = Rect::new(x - 108.0, row + 14.0, 92.0, 28.0);
        let (vol, muted) = (app.volume, app.muted);
        slider(p, app, vr, if muted { 0.0 } else { vol }, Hit::Volume, tr("Volume"), track, accent, false);
        let mr = Rect::new(vr.x - 44.0, row + 8.0, 40.0, 40.0);
        icon_button(
            p,
            app,
            mr,
            if muted || vol == 0.0 { symbols::VOLUME_OFF } else { symbols::VOLUME_UP },
            Hit::Tool(Tool::Mute),
            tr("Mute"),
            fg,
            false,
        );
        if let Some(tg) = app.targets.last_mut() {
            tg.role = Role::ToggleButton;
            tg.on = Some(muted);
        }
    }
    if !video && !compact {
        // Left: the queue's place.
        let q = format!("{} of {}", app.queue.position() + 1, app.queue.len());
        if app.queue.len() > 1 {
            p.text(&q, Rect::new(cr.x + 24.0, row + 8.0, 140.0, 40.0), &l.t(13.0, Weight::Normal), sub);
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn draw_mini(p: &mut Painter, app: &mut App, l: &Look, area: Rect, video: bool, pos: f64, dur: f64, paused: bool, show: bool) {
    let fg = if video { Color::WHITE } else { l.m.on_surface };
    if !video {
        let ar = Rect::new(area.x + 12.0, area.y + 12.0, area.h - 24.0, area.h - 24.0);
        match app.pv.art.clone() {
            Some(b) => {
                if p.push_round_clip(ar, 12.0, 1.0) {
                    p.bitmap_cover(&b, ar, 1.0);
                    p.pop_layer();
                }
            }
            None => {
                wex_win::calm::symbol_tile(p, ar, symbols::MUSIC_NOTE, l.tk());
            }
        }
        let tx = ar.right() + 12.0;
        let tw = area.right() - tx - 140.0;
        p.text(&app.pv.title.clone(), Rect::new(tx, area.y + 22.0, tw, 22.0), &l.t(14.0, Weight::Medium), fg);
        p.text(&app.pv.artist.clone(), Rect::new(tx, area.y + 46.0, tw, 20.0), &l.t(12.0, Weight::Normal), fg.with_alpha(0.7));
        let bx = area.right() - 136.0;
        let y = area.y + (area.h - 40.0) / 2.0 - 6.0;
        let [prev_x, _, next_x] = wex_core::i18n::transport_order([bx, 0.0, bx + 88.0], p.mirrored());
        icon_button(p, app, Rect::new(prev_x, y, 40.0, 40.0), symbols::SKIP_PREVIOUS, Hit::Tool(Tool::PrevTrack), tr("Previous"), fg, true);
        let pr = Rect::new(bx + 44.0, y, 40.0, 40.0);
        p.fill_round(pr, 20.0, l.m.primary);
        icon_button(
            p,
            app,
            pr,
            if paused { symbols::PLAY_ARROW } else { symbols::PAUSE },
            Hit::Tool(Tool::Play),
            if paused { tr("Play") } else { tr("Pause") },
            l.m.on_primary,
            true,
        );
        icon_button(p, app, Rect::new(next_x, y, 40.0, 40.0), symbols::SKIP_NEXT, Hit::Tool(Tool::NextTrack), tr("Next"), fg, true);
        let frac = if dur > 0.0 { (pos / dur) as f32 } else { 0.0 };
        p.fill_rect(Rect::new(area.x, area.bottom() - 3.0, area.w, 3.0), fg.with_alpha(0.15));
        p.fill_rect(Rect::new(area.x, area.bottom() - 3.0, area.w * frac, 3.0), l.m.primary);
        if show {
            icon_button(
                p,
                app,
                Rect::new(area.right() - 32.0, area.y + 4.0, 28.0, 28.0),
                symbols::OPEN_IN_FULL,
                Hit::Tool(Tool::Mini),
                tr("Back to full size"),
                fg,
                false,
            );
        }
        return;
    }
    if !show {
        return;
    }
    p.fill_rect(area, Color::BLACK.with_alpha(0.35));
    let c = Rect::new(area.x + area.w / 2.0 - 28.0, area.y + area.h / 2.0 - 28.0, 56.0, 56.0);
    p.fill_round(c, 28.0, Color::BLACK.with_alpha(0.5));
    icon_button(
        p,
        app,
        c,
        if paused { symbols::PLAY_ARROW } else { symbols::PAUSE },
        Hit::Tool(Tool::Play),
        if paused { tr("Play") } else { tr("Pause") },
        fg,
        true,
    );
    icon_button(
        p,
        app,
        Rect::new(area.right() - 76.0, area.y + 6.0, 32.0, 32.0),
        symbols::OPEN_IN_FULL,
        Hit::Tool(Tool::Mini),
        tr("Back to full size"),
        fg,
        false,
    );
    icon_button(p, app, Rect::new(area.right() - 40.0, area.y + 6.0, 32.0, 32.0), symbols::CLOSE, Hit::Caption(2), tr("Close"), fg, false);
    let seek = Rect::new(area.x + 12.0, area.bottom() - 28.0, area.w - 24.0, 20.0);
    let frac = if dur > 0.0 { (pos / dur) as f32 } else { 0.0 };
    slider(p, app, seek, frac, Hit::Seek, tr("Seek"), fg.with_alpha(0.3), Color::WHITE, false);
}

/// Subtitles over the video `d`: the file's own (text or pictures) or a
/// subtitle file's cues.
fn draw_subs(p: &mut Painter, app: &mut App, l: &Look, d: Rect, t: f64) {
    let mut lines: Vec<String> = Vec::new();
    if let Some(n) = app.pv.ext_sub {
        if let Some((_, cues)) = app.pv.ext_subs.get(n) {
            lines.extend(subs::active(cues, t).iter().map(|c| c.text.clone()));
        }
    }
    let items = app.pv.player.as_ref().map(|pl| pl.subs_at(t)).unwrap_or_default();
    let gfx = app.gfx.clone();
    for it in items {
        match &it.picture {
            Some(pic) => {
                let key = it.start;
                let b = match app.pv.sub_bmps.iter().find(|(k, _)| *k == key) {
                    Some((_, b)) => Some(b.clone()),
                    None => {
                        let b = bitmap_premul(&gfx, &pic.data, pic.w, pic.h);
                        if let Some(b) = &b {
                            app.pv.sub_bmps.push((key, b.clone()));
                            if app.pv.sub_bmps.len() > 8 {
                                app.pv.sub_bmps.remove(0);
                            }
                        }
                        b
                    }
                };
                if let Some(b) = b {
                    let (x, y, w, h) = pic.rect;
                    p.bitmap(&b, Rect::new(d.x + x * d.w, d.y + y * d.h, w * d.w, h * d.h), 1.0);
                }
            }
            None => lines.push(it.text.clone()),
        }
    }
    if lines.is_empty() {
        return;
    }
    let text = lines.join("\n");
    let size = (d.h / 22.0).clamp(16.0, 40.0);
    let style = TextStyle::new(&l.th.font_family, size).weight(Weight::Medium).align(Align::Center).wrapped();
    let (tw, th) = p.gfx.measure_wrapped(&text, &style, d.w * 0.86);
    let bottom = d.bottom() - d.h * 0.06 - if app.pv.controls_until > l.now { 90.0 } else { 0.0 };
    let r = Rect::new(d.x + (d.w - tw) / 2.0 - 12.0, bottom - th - 8.0, tw + 24.0, th + 8.0);
    p.fill_round(r, 8.0, Color::BLACK.with_alpha(0.62));
    p.text(&text, Rect::new(r.x + 12.0, r.y + 4.0, tw, th), &style, Color::WHITE);
    reg(app, r, Hit::None, &text, Role::Text);
}

// ---- The library ----

fn draw_library(p: &mut Painter, app: &mut App, l: &Look, w: f32, h: f32) {
    let m = l.m;
    wex_win::calm::window(p, Rect::new(0.0, 0.0, w, h), l.tk());
    // The rail.
    p.text(&s(symbols::LIBRARY_MUSIC), Rect::new(16.0, 12.0, 32.0, 32.0), &sym_filled(24.0), l.tk().text_accent);
    p.text(tr("Media"), Rect::new(52.0, 12.0, 140.0, 32.0), &l.t(16.0, Weight::SemiBold), m.on_surface);
    let bar = !app.queue.is_empty();
    // Eleven pages and a heading: tighter when the window is short.
    let room = h - TOP_H - 16.0 - if bar { BAR_H } else { 0.0 } - 48.0 - 28.0;
    let step = (room / LibView::ALL.len() as f32).clamp(40.0, 52.0);
    let mut y = TOP_H + 16.0;
    for (i, v) in LibView::ALL.iter().enumerate() {
        if i == LibView::FIRST_ONLINE {
            p.fill_rect(Rect::new(28.0, y + 4.0, RAIL_W - 56.0, 1.0), l.tk().divider);
            p.text(tr("Online"), Rect::new(28.0, y + 8.0, RAIL_W - 56.0, 20.0), &l.t(12.0, Weight::Medium), m.on_surface_variant);
            y += 28.0;
        }
        let r = Rect::new(12.0, y, RAIL_W - 24.0, step - 4.0);
        let on = app.lib_view == *v && app.found.is_none();
        wex_win::calm::nav_back(p, r, on, wex_win::calm::State::default(), l.tk());
        let c = if on { l.tk().text_accent } else { m.on_surface_variant };
        if !on {
            state(p, app, r, wex_core::design::shape::CONTROL, Hit::Nav(i as u8), m.on_surface);
        }
        p.text(&s(v.icon()), Rect::new(r.x + 12.0, r.y, 28.0, r.h), &if on { sym_filled(21.0) } else { sym(21.0) }, c);
        let downloading = app.online.running_count();
        let label = if *v == LibView::Queue && !app.queue.is_empty() {
            format!("{} ({})", v.title(), app.queue.len())
        } else if *v == LibView::Downloads && downloading > 0 {
            format!("{} ({downloading})", v.title())
        } else {
            v.title().to_string()
        };
        p.text(
            &label,
            Rect::new(r.x + 52.0, r.y, r.w - 60.0, r.h),
            &l.t(13.5, if on { Weight::SemiBold } else { Weight::Normal }),
            m.on_surface,
        );
        reg(app, r, Hit::Nav(i as u8), v.title(), Role::TabItem);
        if let Some(t) = app.targets.last_mut() {
            t.on = Some(on);
        }
        y += step;
    }
    // The library's state, at the rail's foot.
    let foot = h - if bar { BAR_H } else { 0.0 } - 40.0;
    let status = match app.scanning {
        Some((d, t)) if t > 0 => tr_fmt("Reading {d} of {of}…", &[("d", &d), ("of", &t)]),
        Some(_) => tr("Looking for music…").to_string(),
        None => format!("{} songs", app.lib.tracks.len()),
    };
    p.text(&status, Rect::new(24.0, foot, RAIL_W - 48.0, 24.0), &l.t(12.0, Weight::Normal), m.on_surface_variant);
    reg(app, Rect::new(24.0, foot, RAIL_W - 48.0, 24.0), Hit::None, &status, Role::StatusBar);
    // The panel.
    let panel = Rect::new(RAIL_W, 8.0, w - RAIL_W - 8.0, h - 16.0 - if bar { BAR_H - 8.0 } else { 0.0 });
    p.fill_round(panel, 16.0, if l.dark { m.surface } else { m.surface_container_lowest });
    p.stroke_round(panel.inset(0.5, 0.5), 15.5, l.tk().stroke, 1.0);
    // The top: search, window buttons.
    let right = caption(p, app, w, 0.0, m.on_surface);
    let sw = (right - panel.x - 48.0).min(480.0);
    let sr = Rect::new(panel.x + 24.0, 12.0 + 6.0, sw, 36.0);
    wex_win::calm::field(p, sr, sr.h / 2.0, app.search_focus, app.hover == Hit::Search, l.tk());
    p.text(&s(symbols::SEARCH), Rect::new(sr.x + 10.0, sr.y, 24.0, sr.h), &sym(20.0), m.on_surface_variant);
    let field = Rect::new(sr.x + 34.0, sr.y, sr.w - 70.0, sr.h);
    app.search.placeholder = match app.lib_view {
        LibView::YouTube => tr("Search YouTube or paste a link"),
        LibView::Spotify => tr("Search Spotify"),
        LibView::Downloads => tr("Paste a YouTube link to download"),
        LibView::Accounts => tr("Search your music"),
        _ => tr("Search your music"),
    }
    .into();
    let (focus, caret) = (app.search_focus, app.caret_on);
    let th = app.theme.clone();
    app.search.paint_text(p, field, &th, focus, caret);
    app.targets.push(Target { r: sr, hit: Hit::Search, label: tr("Search").into(), role: Role::Edit, on: None, range: None });
    if !app.search.edit.text().is_empty() {
        let cr = Rect::new(sr.right() - 34.0, sr.y + 2.0, 32.0, 32.0);
        icon_button(p, app, cr, symbols::CLOSE, Hit::SearchClear, tr("Clear search"), m.on_surface_variant, false);
    }
    // The page.
    let body = app.body();
    let header = Rect::new(body.x + 24.0, TOP_H + 8.0, body.w - 24.0, 48.0);
    let title = if app.found.is_some() {
        tr_fmt("Results for “{q}”", &[("q", &app.search.edit.text().trim())])
    } else if app.detail.is_some() {
        String::new()
    } else if let Some(pg) = app.online.page(app.lib_view).filter(|_| online_deep(app)) {
        pg.title.clone()
    } else {
        app.lib_view.title().to_string()
    };
    if online_deep(app) {
        icon_button(
            p,
            app,
            Rect::new(body.x + 16.0, TOP_H + 12.0, 40.0, 40.0),
            symbols::ARROW_BACK,
            Hit::Back,
            tr("Back"),
            m.on_surface,
            false,
        );
        p.text(&title, Rect::new(header.x + 40.0, header.y, header.w - 40.0, header.h), &l.t(22.0, Weight::SemiBold), m.on_surface);
    } else if app.detail.is_some() && app.found.is_none() {
        icon_button(
            p,
            app,
            Rect::new(body.x + 16.0, TOP_H + 12.0, 40.0, 40.0),
            symbols::ARROW_BACK,
            Hit::Back,
            tr("Back"),
            m.on_surface,
            false,
        );
    } else {
        p.text(&title, header, &l.t(24.0, Weight::SemiBold), m.on_surface);
    }
    // Page actions.
    let mut ax = header.right();
    let style = l.t(l.th.font_size, Weight::Medium);
    let mut action = |p: &mut Painter, app: &mut App, icon: char, label: &str, tool: Tool, kind: u8| {
        let w = p.gfx.measure(label, &style).0 + 52.0;
        ax -= w + 8.0;
        pill(p, app, ax, header.y + 4.0, Some(icon), label, Hit::Tool(tool), kind, l);
    };
    match (app.detail, app.lib_view, app.found.is_some()) {
        (None, LibView::Songs, false) | (None, LibView::Recent, false) | (_, _, true) if !app.list().is_empty() => {
            action(p, app, symbols::SHUFFLE, tr("Shuffle"), Tool::ShuffleAll, 1);
        }
        (None, LibView::Playlists, false) => action(p, app, symbols::ADD, tr("New playlist"), Tool::NewPlaylist, 1),
        (None, LibView::Queue, false) if app.queue.len() > 1 => action(p, app, symbols::CLEAR_ALL, "Clear", Tool::ClearQueue, 2),
        (None, LibView::Albums | LibView::Artists | LibView::Genres, false) => {
            action(p, app, symbols::REFRESH, tr("Rescan"), Tool::Rescan, 2)
        }
        (_, LibView::Downloads, _) => {
            if app.online.jobs.iter().any(|j| matches!(j.state, wex_core::media::yt::JobState::Done(_))) {
                let w = p.gfx.measure(tr("Clear finished"), &style).0 + 52.0;
                ax -= w + 8.0;
                pill(
                    p,
                    app,
                    ax,
                    header.y + 4.0,
                    Some(symbols::CLEAR_ALL),
                    tr("Clear finished"),
                    Hit::On(crate::online::On::ClearDone),
                    2,
                    l,
                );
            }
            let w = p.gfx.measure(tr("Download link"), &style).0 + 52.0;
            ax -= w + 8.0;
            pill(p, app, ax, header.y + 4.0, Some(symbols::DOWNLOAD), tr("Download link"), Hit::On(crate::online::On::DownloadLink), 1, l);
        }
        _ => {}
    }
    p.push_clip(Rect::new(body.x, body.y, body.w + 16.0, body.h));
    let y0 = body.y - app.scroll;
    if app.is_online_view() {
        online::draw(p, app, l, body, y0);
        p.pop_clip();
        if let Some((_, title)) = app.online.resolving.clone() {
            let text = tr_fmt("Opening “{title}”…", &[("title", &title)]);
            let r = Rect::new(body.x + 24.0, body.bottom() - 64.0, (body.w - 48.0).min(560.0), 48.0);
            wex_win::calm::floating(p, r, wex_core::design::shape::CARD, l.tk());
            p.text(&text, Rect::new(r.x + 20.0, r.y, r.w - 40.0, r.h), &l.t(14.0, Weight::Medium), m.on_surface);
            reg(app, r, Hit::None, &text, Role::StatusBar);
        }
        if bar {
            draw_now_bar(p, app, l, Rect::new(0.0, h - BAR_H, w, BAR_H));
        }
        return;
    }
    if crate::ff::api().is_none() && app.lib.tracks.is_empty() {
        let msg = crate::ff::load_error().unwrap_or_default();
        p.text(
            &msg,
            Rect::new(body.x + 24.0, body.y + 24.0, body.w - 48.0, 60.0),
            &l.t(14.0, Weight::Normal).wrapped(),
            m.on_surface_variant,
        );
    }
    let mut list_y = y0;
    if let (Some(d), false) = (app.detail, app.found.is_some()) {
        draw_detail_header(p, app, l, Rect::new(body.x + 24.0, y0, body.w - 24.0, 184.0), d);
        list_y = y0 + 200.0;
    }
    if app.shows_songs() {
        let list = app.list();
        if list.is_empty() && app.scanning.is_none() {
            let empty = if app.found.is_some() {
                tr("Nothing matches.").to_string()
            } else if app.lib_view == LibView::Recent {
                tr("Songs you play show here.").to_string()
            } else {
                tr_fmt("No music found in {folder}.", &[("folder", &app.lib_dir.display())])
            };
            p.text(
                &empty,
                Rect::new(body.x + 24.0, list_y + 16.0, body.w - 48.0, 40.0),
                &l.t(14.0, Weight::Normal).wrapped(),
                m.on_surface_variant,
            );
        }
        draw_song_rows(p, app, l, body, list_y, &list);
    } else {
        match app.lib_view {
            LibView::Albums => draw_albums(p, app, l, body, y0),
            LibView::Artists | LibView::Genres => {
                let groups = if app.lib_view == LibView::Artists { app.artists.clone() } else { app.genres.clone() };
                let first = ((body.y - list_y) / ROW_H).floor().max(0.0) as usize;
                for (i, g) in groups.iter().enumerate().skip(first) {
                    let r = Rect::new(body.x + 8.0, list_y + i as f32 * ROW_H, body.w - 8.0, ROW_H);
                    if r.y > body.bottom() {
                        break;
                    }
                    state(p, app, r, wex_core::design::shape::CONTROL, Hit::Row(i), m.on_surface);
                    let ir = Rect::new(r.x + 12.0, r.y + 8.0, 36.0, 36.0);
                    let icon = if app.lib_view == LibView::Artists { symbols::PERSON } else { symbols::GENRES };
                    wex_win::calm::symbol_tile(p, ir, icon, l.tk());
                    p.text(&g.name, Rect::new(r.x + 60.0, r.y, r.w * 0.5, r.h), &l.t(14.0, Weight::Medium), m.on_surface);
                    let info = format!("{} albums · {} songs", g.albums, g.tracks.len());
                    p.text(
                        &info,
                        Rect::new(r.x + r.w * 0.55, r.y, r.w * 0.45 - 16.0, r.h),
                        &l.t(13.0, Weight::Normal).align(Align::Trailing),
                        m.on_surface_variant,
                    );
                    reg(app, r, Hit::Row(i), &format!("{}, {info}", g.name), Role::ListItem);
                }
            }
            LibView::Playlists => {
                let n = app.lib.playlists.len();
                for i in 0..=n {
                    let r = Rect::new(body.x + 8.0, list_y + i as f32 * ROW_H, body.w - 8.0, ROW_H);
                    state(p, app, r, wex_core::design::shape::CONTROL, Hit::Row(i), m.on_surface);
                    let ir = Rect::new(r.x + 12.0, r.y + 8.0, 36.0, 36.0);
                    p.fill_round(
                        ir,
                        wex_core::design::shape::CONTROL,
                        if i == n { l.tk().group_hover } else { wex_win::calm::accent_veil(l.tk()) },
                    );
                    let (icon, name, info) = if i == n {
                        (symbols::ADD, tr("New playlist").to_string(), String::new())
                    } else {
                        let pl = &app.lib.playlists[i];
                        (symbols::QUEUE_MUSIC, pl.name.clone(), format!("{} songs", pl.paths.len()))
                    };
                    p.text(&s(icon), ir, &sym(20.0), if i == n { m.on_surface } else { wex_win::calm::on_accent_veil(l.tk()) });
                    p.text(&name, Rect::new(r.x + 60.0, r.y, r.w * 0.6, r.h), &l.t(14.0, Weight::Medium), m.on_surface);
                    p.text(
                        &info,
                        Rect::new(r.x + r.w * 0.6, r.y, r.w * 0.4 - 16.0, r.h),
                        &l.t(13.0, Weight::Normal).align(Align::Trailing),
                        m.on_surface_variant,
                    );
                    reg(app, r, Hit::Row(i), &name, Role::ListItem);
                }
            }
            LibView::Queue => {
                let items: Vec<String> = app.queue.in_order().cloned().collect();
                if items.is_empty() {
                    p.text(
                        tr("Nothing is playing. Play a song and it shows here with what plays next."),
                        Rect::new(body.x + 24.0, list_y + 16.0, body.w - 48.0, 40.0),
                        &l.t(14.0, Weight::Normal).wrapped(),
                        m.on_surface_variant,
                    );
                }
                let cur = app.queue.position();
                let first = ((body.y - list_y) / ROW_H).floor().max(0.0) as usize;
                for (i, path) in items.iter().enumerate().skip(first) {
                    let r = Rect::new(body.x + 8.0, list_y + i as f32 * ROW_H, body.w - 8.0, ROW_H);
                    if r.y > body.bottom() {
                        break;
                    }
                    let track = app.lib.index_of(path);
                    let (title, artist, dur) = match track.and_then(|t| app.lib.tracks.get(t)) {
                        Some(t) => (t.title.clone(), t.artist_or_unknown().to_string(), t.duration),
                        None => (
                            std::path::Path::new(path).file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default(),
                            String::new(),
                            0.0,
                        ),
                    };
                    let art = track.and_then(|t| app.track_art(t));
                    song_row(p, app, l, r, i, &title, &artist, "", dur, art, i == cur);
                }
            }
            _ => {}
        }
    }
    p.pop_clip();
    if bar {
        draw_now_bar(p, app, l, Rect::new(0.0, h - BAR_H, w, BAR_H));
    }
}

/// An online page opened from another (a playlist, a channel): it has a Back button.
fn online_deep(app: &App) -> bool {
    match app.lib_view {
        LibView::YouTube => app.online.yt.len() > 1,
        LibView::Spotify => app.online.sp.len() > 1,
        _ => false,
    }
}

fn draw_detail_header(p: &mut Painter, app: &mut App, l: &Look, r: Rect, d: Detail) {
    let m = l.m;
    let (title, line, art, icon) = match d {
        Detail::Album(i) => {
            let a = app.albums.get(i).cloned();
            let art = app.album_art(i);
            match a {
                Some(a) => {
                    let mut parts = vec![a.artist.clone()];
                    if a.year > 0 {
                        parts.push(a.year.to_string());
                    }
                    parts.push(format!("{} songs", a.tracks.len()));
                    parts.push(fmt_total(app.lib.total(&a.tracks)));
                    (a.title.clone(), parts.join(" · "), art, symbols::ALBUM)
                }
                None => (String::new(), String::new(), None, symbols::ALBUM),
            }
        }
        Detail::Artist(i) | Detail::Genre(i) => {
            let g = if matches!(d, Detail::Artist(_)) { app.artists.get(i).cloned() } else { app.genres.get(i).cloned() };
            let g = g.unwrap_or(wex_core::media::library::Group { name: String::new(), tracks: Vec::new(), albums: 0 });
            let art = g.tracks.first().and_then(|&t| app.track_art(t));
            let icon = if matches!(d, Detail::Artist(_)) { symbols::PERSON } else { symbols::GENRES };
            (g.name.clone(), format!("{} albums · {} songs · {}", g.albums, g.tracks.len(), fmt_total(app.lib.total(&g.tracks))), art, icon)
        }
        Detail::Playlist(i) => {
            let pl = app.lib.playlists.get(i).cloned().unwrap_or_default();
            let tracks = app.lib.playlist_tracks(i);
            (
                pl.name.clone(),
                tr_fmt("Playlist · {n} songs · {time}", &[("n", &tracks.len()), ("time", &fmt_total(app.lib.total(&tracks)))]),
                None,
                symbols::QUEUE_MUSIC,
            )
        }
    };
    let ar = Rect::new(r.x, r.y + 8.0, 168.0, 168.0);
    match art {
        Some(b) => {
            if p.push_round_clip(ar, 20.0, 1.0) {
                p.bitmap_cover(&b, ar, 1.0);
                p.pop_layer();
            }
        }
        None => {
            wex_win::calm::symbol_tile(p, ar, icon, l.tk());
        }
    }
    let tx = ar.right() + 24.0;
    p.text(&title, Rect::new(tx, r.y + 24.0, r.right() - tx, 40.0), &l.t(28.0, Weight::SemiBold), m.on_surface);
    p.text(&line, Rect::new(tx, r.y + 70.0, r.right() - tx, 24.0), &l.t(14.0, Weight::Normal), m.on_surface_variant);
    reg(app, Rect::new(tx, r.y + 24.0, r.right() - tx, 70.0), Hit::None, &format!("{title}, {line}"), Role::Text);
    let b = pill(p, app, tx, r.y + 116.0, Some(symbols::PLAY_ARROW), tr("Play"), Hit::Tool(Tool::PlayAll), 0, l);
    let b2 = pill(p, app, b.right() + 8.0, r.y + 116.0, Some(symbols::SHUFFLE), tr("Shuffle"), Hit::Tool(Tool::ShuffleAll), 1, l);
    if matches!(d, Detail::Playlist(_)) {
        pill(p, app, b2.right() + 8.0, r.y + 116.0, Some(symbols::DELETE), tr("Delete"), Hit::Tool(Tool::DeletePlaylist), 2, l);
    }
}

fn draw_song_rows(p: &mut Painter, app: &mut App, l: &Look, body: Rect, y0: f32, list: &[usize]) {
    let first = ((body.y - y0) / ROW_H).floor().max(0.0) as usize;
    let current = app.queue.current().cloned();
    let album_view = matches!(app.detail, Some(Detail::Album(_))) && app.found.is_none();
    for (i, &t) in list.iter().enumerate().skip(first) {
        let r = Rect::new(body.x + 8.0, y0 + i as f32 * ROW_H, body.w - 8.0, ROW_H);
        if r.y > body.bottom() {
            break;
        }
        let Some(tr) = app.lib.tracks.get(t).cloned() else { continue };
        let playing = current.as_deref().is_some_and(|c| c.eq_ignore_ascii_case(&tr.path));
        let art = if album_view { None } else { app.track_art(t) };
        let album = if album_view { String::new() } else { tr.album_or_unknown().to_string() };
        let num = if album_view && tr.track > 0 { Some(tr.track) } else { None };
        song_row_n(p, app, l, r, i, &tr.title, tr.artist_or_unknown(), &album, tr.duration, art, playing, num);
    }
}

#[allow(clippy::too_many_arguments)]
fn song_row(
    p: &mut Painter,
    app: &mut App,
    l: &Look,
    r: Rect,
    i: usize,
    title: &str,
    artist: &str,
    album: &str,
    dur: f64,
    art: Option<ID2D1Bitmap1>,
    playing: bool,
) {
    song_row_n(p, app, l, r, i, title, artist, album, dur, art, playing, None);
}

#[allow(clippy::too_many_arguments)]
fn song_row_n(
    p: &mut Painter,
    app: &mut App,
    l: &Look,
    r: Rect,
    i: usize,
    title: &str,
    artist: &str,
    album: &str,
    dur: f64,
    art: Option<ID2D1Bitmap1>,
    playing: bool,
    num: Option<u32>,
) {
    let m = l.m;
    if playing {
        p.fill_round(r, wex_core::design::shape::CONTROL, wex_win::calm::accent_veil(l.tk()));
    }
    state(p, app, r, wex_core::design::shape::CONTROL, Hit::Row(i), m.on_surface);
    let ir = Rect::new(r.x + 12.0, r.y + 8.0, 36.0, 36.0);
    match (num, art) {
        (Some(n), _) => {
            p.text(&n.to_string(), ir, &l.t(14.0, Weight::Medium).align(Align::Center), m.on_surface_variant);
        }
        (None, Some(b)) => {
            if p.push_round_clip(ir, 8.0, 1.0) {
                p.bitmap_cover(&b, ir, 1.0);
                p.pop_layer();
            }
        }
        (None, None) => {
            p.fill_round(ir, 8.0, l.tk().group_hover);
            p.text(&s(symbols::MUSIC_NOTE), ir, &sym(18.0), m.on_surface_variant);
        }
    }
    if playing {
        p.text(&s(symbols::GRAPHIC_EQ), Rect::new(ir.x, ir.y, ir.w, ir.h), &sym(18.0), l.tk().text_accent);
    }
    let tc = if playing { l.tk().text_accent } else { m.on_surface };
    let tw = if album.is_empty() { r.w - 160.0 } else { r.w * 0.45 };
    p.text(title, Rect::new(r.x + 60.0, r.y + 6.0, tw, 22.0), &l.t(14.0, Weight::Medium), tc);
    p.text(artist, Rect::new(r.x + 60.0, r.y + 27.0, tw, 20.0), &l.t(12.0, Weight::Normal), m.on_surface_variant);
    if !album.is_empty() {
        p.text(album, Rect::new(r.x + r.w * 0.5, r.y, r.w * 0.35, r.h), &l.t(13.0, Weight::Normal), m.on_surface_variant);
    }
    if dur > 0.0 {
        p.text(
            &fmt_time(dur),
            Rect::new(r.right() - 80.0, r.y, 64.0, r.h),
            &l.t(13.0, Weight::Normal).align(Align::Trailing),
            m.on_surface_variant,
        );
    }
    reg(app, r, Hit::Row(i), &format!("{title}, {artist}"), Role::ListItem);
    if let Some(t) = app.targets.last_mut() {
        t.on = Some(playing);
    }
}

fn draw_albums(p: &mut Painter, app: &mut App, l: &Look, body: Rect, y0: f32) {
    let m = l.m;
    let (cols, cw, ch) = grid(body.w - 16.0);
    if app.albums.is_empty() && app.scanning.is_none() {
        p.text(
            tr("Albums show here once the Music folder has songs."),
            Rect::new(body.x + 24.0, y0 + 16.0, body.w - 48.0, 40.0),
            &l.t(14.0, Weight::Normal),
            m.on_surface_variant,
        );
    }
    let first_row = ((body.y - y0) / (ch + 16.0)).floor().max(0.0) as usize;
    for i in first_row * cols..app.albums.len() {
        let (row, col) = (i / cols, i % cols);
        let r = Rect::new(body.x + 16.0 + col as f32 * (cw + 16.0), y0 + 8.0 + row as f32 * (ch + 16.0), cw, ch);
        if r.y > body.bottom() {
            break;
        }
        let (title, artist) = (app.albums[i].title.clone(), app.albums[i].artist.clone());
        state(p, app, r.inset(-6.0, -6.0), 16.0, Hit::Card(i), m.on_surface);
        let ar = Rect::new(r.x, r.y, cw, cw);
        match app.album_art(i) {
            Some(b) => {
                if p.push_round_clip(ar, 16.0, 1.0) {
                    p.bitmap_cover(&b, ar, 1.0);
                    p.pop_layer();
                }
            }
            None => {
                let tint = &l.th.tokens.tints[i % l.th.tokens.tints.len()];
                p.fill_round(ar, 16.0, tint.container);
                p.text(&s(symbols::ALBUM), ar, &sym_filled(cw * 0.3), tint.fill);
            }
        }
        p.text(&title, Rect::new(r.x + 4.0, ar.bottom() + 8.0, cw - 8.0, 20.0), &l.t(14.0, Weight::Medium), m.on_surface);
        p.text(&artist, Rect::new(r.x + 4.0, ar.bottom() + 28.0, cw - 8.0, 18.0), &l.t(12.0, Weight::Normal), m.on_surface_variant);
        reg(app, r, Hit::Card(i), &format!("{title}, {artist}"), Role::ListItem);
    }
}

fn draw_now_bar(p: &mut Painter, app: &mut App, l: &Look, r: Rect) {
    let m = l.m;
    let (pos, dur, paused) = match &app.pv.player {
        Some(pl) => (app.pv.scrub.unwrap_or_else(|| pl.clock()), pl.duration(), pl.paused()),
        None => (0.0, 0.0, true),
    };
    // The cover and the title open the player.
    let ar = Rect::new(r.x + 16.0, r.y + 14.0, 56.0, 56.0);
    match app.pv.art.clone() {
        Some(b) => {
            if p.push_round_clip(ar, 12.0, 1.0) {
                p.bitmap_cover(&b, ar, 1.0);
                p.pop_layer();
            }
        }
        None => {
            let icon = if app.pv.player.as_ref().is_some_and(|pl| pl.has_video()) { symbols::MOVIE } else { symbols::MUSIC_NOTE };
            wex_win::calm::symbol_tile(p, ar, icon, l.tk());
        }
    }
    let info = Rect::new(r.x + 8.0, r.y + 6.0, (r.w * 0.28).max(160.0), r.h - 12.0);
    state(p, app, info, wex_core::design::shape::CARD, Hit::Tool(Tool::NowPlaying), m.on_surface);
    let tw = info.right() - ar.right() - 16.0;
    p.text(&app.pv.title.clone(), Rect::new(ar.right() + 12.0, r.y + 22.0, tw, 22.0), &l.t(14.0, Weight::Medium), m.on_surface);
    p.text(&app.pv.artist.clone(), Rect::new(ar.right() + 12.0, r.y + 44.0, tw, 20.0), &l.t(12.0, Weight::Normal), m.on_surface_variant);
    reg(app, info, Hit::Tool(Tool::NowPlaying), &tr_fmt("Now playing: {title}", &[("title", &app.pv.title)]), Role::Button);
    // The transport.
    let mid = r.x + r.w / 2.0;
    let y = r.y + 8.0;
    let pr = Rect::new(mid - 24.0, y, 48.0, 48.0);
    p.fill_round(pr, 24.0, m.primary);
    icon_button(
        p,
        app,
        pr,
        if paused { symbols::PLAY_ARROW } else { symbols::PAUSE },
        Hit::Tool(Tool::Play),
        if paused { tr("Play") } else { tr("Pause") },
        m.on_primary,
        true,
    );
    let small = |x: f32| Rect::new(x, y + 4.0, 40.0, 40.0);
    let [prev_x, _, next_x] = wex_core::i18n::transport_order([mid - 76.0, 0.0, mid + 36.0], p.mirrored());
    icon_button(p, app, small(prev_x), symbols::SKIP_PREVIOUS, Hit::Tool(Tool::PrevTrack), tr("Previous"), m.on_surface, true);
    icon_button(p, app, small(next_x), symbols::SKIP_NEXT, Hit::Tool(Tool::NextTrack), tr("Next"), m.on_surface, true);
    let (shuffle, repeat) = (app.queue.shuffled(), app.queue.repeat);
    toggle_button(p, app, small(mid - 124.0), symbols::SHUFFLE, Hit::Tool(Tool::Shuffle), tr("Shuffle"), shuffle, l);
    let ri = if repeat == Repeat::One { symbols::REPEAT_ONE } else { symbols::REPEAT };
    toggle_button(p, app, small(mid + 84.0), ri, Hit::Tool(Tool::Repeat), tr("Repeat"), repeat != Repeat::Off, l);
    let sw = (r.w * 0.36).min(520.0);
    let seek = Rect::new(mid - sw / 2.0, r.y + 58.0, sw, 20.0);
    p.text(
        &fmt_time(pos),
        Rect::new(seek.x - 56.0, seek.y, 48.0, 20.0),
        &l.t(11.0, Weight::Normal).align(Align::Trailing),
        m.on_surface_variant,
    );
    p.text(&fmt_time(dur), Rect::new(seek.right() + 8.0, seek.y, 48.0, 20.0), &l.t(11.0, Weight::Normal), m.on_surface_variant);
    let frac = if dur > 0.0 { (pos / dur) as f32 } else { 0.0 };
    slider(p, app, seek, frac, Hit::Seek, tr("Seek"), l.tk().control_stroke, l.tk().accent, false);
    if let Some(t) = app.targets.last_mut() {
        t.range = Some((pos, 0.0, dur.max(0.0)));
    }
    // Volume, mini player.
    let mut x = r.right() - 56.0;
    icon_button(
        p,
        app,
        Rect::new(x, y + 12.0, 40.0, 40.0),
        symbols::PICTURE_IN_PICTURE_ALT,
        Hit::Tool(Tool::Mini),
        "Mini player",
        m.on_surface_variant,
        false,
    );
    x -= 112.0;
    if x > seek.right() + 120.0 {
        let (vol, muted) = (app.volume, app.muted);
        slider(
            p,
            app,
            Rect::new(x, y + 18.0, 100.0, 28.0),
            if muted { 0.0 } else { vol },
            Hit::Volume,
            tr("Volume"),
            l.tk().control_stroke,
            l.tk().accent,
            false,
        );
        icon_button(
            p,
            app,
            Rect::new(x - 44.0, y + 12.0, 40.0, 40.0),
            if muted || vol == 0.0 { symbols::VOLUME_OFF } else { symbols::VOLUME_UP },
            Hit::Tool(Tool::Mute),
            tr("Mute"),
            m.on_surface_variant,
            false,
        );
    }
}

// ---- Quick Look ----

fn draw_peek(p: &mut Painter, app: &mut App, l: &Look, w: f32, h: f32) {
    let m = l.m;
    wex_win::calm::window(p, Rect::new(0.0, 0.0, w, h), l.tk());
    let name =
        app.peek.as_ref().map(|pk| pk.path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default()).unwrap_or_default();
    p.text(&name, Rect::new(20.0, 4.0, w - 260.0, 40.0), &l.t(14.0, Weight::SemiBold), m.on_surface);
    let cr = Rect::new(w - 48.0, 4.0, 40.0, 40.0);
    icon_button(p, app, cr, symbols::CLOSE, Hit::Caption(2), tr("Close"), m.on_surface, false);
    let label = if app.peek.as_ref().is_some_and(|pk| media::is_media(&pk.path)) { tr("Open in Media") } else { tr("Open") };
    let style = l.t(l.th.font_size, Weight::Medium);
    let bw = p.gfx.measure(label, &style).0 + 52.0;
    pill(p, app, cr.x - bw - 8.0, 4.0, Some(symbols::OPEN_IN_NEW), label, Hit::Tool(Tool::PeekOpen), 1, l);
    let body = Rect::new(8.0, TOP_H, w - 16.0, h - TOP_H - 8.0);
    let content = app.peek.as_ref().map(|pk| match &pk.content {
        PeekContent::Photo => 0,
        PeekContent::Player => 1,
        PeekContent::Pages(_) => 2,
        PeekContent::Text(_) => 3,
        PeekContent::Loading => 4,
        PeekContent::Unsupported => 5,
    });
    let bg = if l.dark { m.surface_container_low } else { m.surface_container_lowest };
    p.fill_round(body, 16.0, bg);
    p.stroke_round(body.inset(0.5, 0.5), 15.5, l.tk().stroke, 1.0);
    let clipped = p.push_round_clip(body, 16.0, 1.0);
    match content {
        Some(0) => {
            if let Some(pv) = app.photo.as_ref() {
                if let (Some(b), Some(ph)) = (&pv.bmp, &pv.photo) {
                    let d = pv.view.dest(ph.w as f32, ph.h as f32, body.inset(12.0, 12.0));
                    p.bitmap(b, d, 1.0);
                }
                if let Some(e) = &pv.error {
                    p.text(e, body.inset(24.0, 24.0), &l.t(14.0, Weight::Normal).align(Align::Center).wrapped(), m.on_surface_variant);
                }
            }
            reg(app, body, Hit::None, &name, Role::Image);
        }
        Some(1) => draw_player(p, app, l, body, true),
        Some(2) => {
            let scroll = app.peek.as_ref().map(|pk| pk.scroll).unwrap_or(0.0);
            let pages: Vec<(ID2D1Bitmap1, u32, u32)> = match app.peek.as_ref().map(|pk| &pk.content) {
                Some(PeekContent::Pages(v)) => v.clone(),
                _ => Vec::new(),
            };
            let pw = (body.w - 48.0).min(900.0);
            let mut y = body.y + 16.0 - scroll;
            for (b, bw, bh) in &pages {
                let ph = pw * *bh as f32 / (*bw).max(1) as f32;
                let r = Rect::new(body.x + (body.w - pw) / 2.0, y, pw, ph);
                if r.bottom() > body.y && r.y < body.bottom() {
                    p.fill_rect(r, Color::WHITE);
                    p.bitmap(b, r, 1.0);
                }
                y += ph + 16.0;
            }
            if let Some(pk) = app.peek.as_mut() {
                let max = (y + scroll - body.y - body.h).max(0.0);
                pk.scroll = pk.scroll.min(max);
            }
            reg(app, body, Hit::None, &tr_fmt("{name}, {n} pages", &[("name", &name), ("n", &pages.len())]), Role::Pane);
        }
        Some(3) => {
            let scroll = app.peek.as_ref().map(|pk| pk.scroll).unwrap_or(0.0);
            let style = TextStyle::new("Consolas", 13.0);
            let lh = 19.0;
            let lines = match app.peek.as_ref().map(|pk| &pk.content) {
                Some(PeekContent::Text(v)) => v.clone(),
                _ => Vec::new(),
            };
            let first = (scroll / lh).floor().max(0.0) as usize;
            let mut y = body.y + 16.0 - (scroll - first as f32 * lh);
            for line in lines.iter().skip(first) {
                if y > body.bottom() {
                    break;
                }
                p.text(line, Rect::new(body.x + 20.0, y, body.w - 40.0, lh), &style, m.on_surface);
                y += lh;
            }
            if let Some(pk) = app.peek.as_mut() {
                pk.scroll = pk.scroll.min((lines.len() as f32 * lh + 32.0 - body.h).max(0.0));
            }
            let preview: String = lines.iter().take(3).cloned().collect::<Vec<_>>().join(" ");
            reg(app, body, Hit::None, &format!("{name}: {preview}"), Role::Text);
        }
        Some(4) => p.text(tr("Loading…"), body, &l.t(14.0, Weight::Normal).align(Align::Center), m.on_surface_variant),
        _ => {
            p.text(
                &s(symbols::DESCRIPTION),
                Rect::new(body.x, body.y + body.h / 2.0 - 60.0, body.w, 48.0),
                &sym(44.0),
                m.on_surface_variant,
            );
            p.text(
                tr("No preview for this kind of file."),
                Rect::new(body.x, body.y + body.h / 2.0, body.w, 30.0),
                &l.t(14.0, Weight::Normal).align(Align::Center),
                m.on_surface_variant,
            );
        }
    }
    if clipped {
        p.pop_layer();
    }
}

// ---- Menus and dialogs ----

fn draw_menu(p: &mut Painter, app: &mut App, l: &Look) {
    let Some(menu) = app.menu.as_ref() else { return };
    let m = l.m;
    let r = menu.rect;
    wex_win::calm::floating(p, r, wex_core::design::shape::CARD, l.tk());
    let rows: Vec<(Rect, String, bool, bool)> =
        menu.items.iter().enumerate().map(|(i, e)| (menu.row_rect(i), e.label.clone(), e.checked, menu.hover == Some(i))).collect();
    for (i, (rr, label, checked, hover)) in rows.into_iter().enumerate() {
        if hover {
            p.fill_round(rr, wex_core::design::shape::SMALL, l.tk().subtle_hover);
        }
        if checked {
            p.text(&s(symbols::CHECK), Rect::new(rr.x + 6.0, rr.y, 24.0, rr.h), &sym(18.0), l.tk().text_accent);
        }
        p.text(&label, Rect::new(rr.x + 36.0, rr.y, rr.w - 44.0, rr.h), &l.t(13.5, Weight::Normal), m.on_surface);
        reg(app, rr, Hit::Menu(i), &label, Role::MenuItem);
        if let Some(t) = app.targets.last_mut() {
            t.on = checked.then_some(true);
        }
    }
}

fn draw_dialog(p: &mut Painter, app: &mut App, l: &Look, w: f32, h: f32) {
    let Some(mut d) = app.dialog.take() else { return };
    let m = l.m;
    p.fill_rect(Rect::new(0.0, 0.0, w, h), m.scrim.with_alpha(0.32));
    let r = Rect::new((w - 400.0) / 2.0, (h - 210.0) / 2.0, 400.0, 210.0);
    wex_win::calm::floating(p, r, wex_core::design::shape::SURFACE, l.tk());
    p.text(&d.title, Rect::new(r.x + 24.0, r.y + 24.0, r.w - 48.0, 32.0), &l.t(18.0, Weight::SemiBold), m.on_surface);
    let fr = Rect::new(r.x + 24.0, r.y + 72.0, r.w - 48.0, 44.0);
    wex_win::calm::field(p, fr, wex_core::design::shape::CONTROL, true, false, l.tk());
    let th = app.theme.clone();
    d.field.paint_text(p, fr.inset(6.0, 0.0), &th, true, app.caret_on);
    reg(app, fr, Hit::None, &d.title, Role::Edit);
    let style = l.t(14.0, Weight::Medium);
    let okw = p.gfx.measure(&d.ok, &style).0 + 32.0;
    let ok = pill(p, app, r.right() - 24.0 - okw, r.bottom() - 64.0, None, &d.ok.clone(), Hit::Dialog(0), 0, l);
    let cw = p.gfx.measure(tr("Cancel"), &style).0 + 32.0;
    pill(p, app, ok.x - 8.0 - cw, r.bottom() - 64.0, None, tr("Cancel"), Hit::Dialog(1), 2, l);
    app.dialog = Some(d);
}
