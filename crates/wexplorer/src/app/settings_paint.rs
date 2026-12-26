//! Drawing the Settings app (see `settings`): a tonal rail with the account,
//! search and the pages; the page in a rounded panel. Hover and switches
//! move on springs, pages come in staggered, and nothing animates while
//! still.

use std::time::Instant;

use windows::Win32::Foundation::HWND;

use wex_core::config::Theme;
use wex_core::material::{Scheme, Tint};
use wex_core::motion::{stagger, Easing};
use wex_core::settings::{self as model, Control, PageId, Value, PAGES};
use wex_core::{symbols, Color, Rect};
use wex_win::gfx::{Align, Painter, TextStyle, Weight};

use super::mat;
use super::settings::{
    device_buttons, hit_key, seed_rects, value_key, wifi_switch, Focus, Hit, SettingsWindow, ENTER_SECS, PANEL_GAP, PANEL_R, RAIL, WIFI_KEY,
};
use super::shell::{self, Shell};

/// Everything one frame's drawing shares.
struct Look<'a> {
    th: &'a Theme,
    m: &'a Scheme,
    family: String,
    dark: bool,
    now: f64,
    table: model::Table,
    seed: Option<usize>,
    wifi: (Option<bool>, String),
    user: String,
    first: String,
    account: String,
}

impl Look<'_> {
    fn t(&self, size: f32, weight: Weight) -> TextStyle {
        mat::text(&self.family, size, weight)
    }

    fn chrome(&self) -> Color {
        self.m.surface_container
    }

    fn panel(&self) -> Color {
        if self.dark {
            self.m.surface
        } else {
            self.m.surface_container_lowest
        }
    }

    /// Cards on the panel.
    fn card(&self) -> Color {
        if self.dark {
            self.m.surface_container_high
        } else {
            self.m.surface_container
        }
    }

    /// Buttons and fields on the rail.
    fn button(&self) -> Color {
        if self.dark {
            self.m.surface_container_high
        } else {
            self.m.surface_container_lowest
        }
    }

    fn tint(&self, i: usize) -> Tint {
        self.th.tokens.tints[i % self.th.tokens.tints.len()]
    }

    fn value(&self, s: &model::Setting) -> Option<Value> {
        model::value(&self.table, s)
    }
}

/// How far hover has gone on `h` (0..1).
fn lift(sw: &SettingsWindow, h: Hit, now: f64) -> f32 {
    let still = if sw.hover == h { 1.0 } else { 0.0 };
    hit_key(h).map_or(still, |k| sw.tweens.get(k, now, still)).clamp(0.0, 1.2)
}

fn pressed(sw: &SettingsWindow, h: Hit) -> bool {
    sw.press == Some(h)
}

/// A state layer: hover `k`, and a little more while pressed.
fn state(p: &mut Painter, r: Rect, radius: f32, on: Color, k: f32, down: bool) {
    let a = 0.08 * k.clamp(0.0, 1.0) + if down { 0.06 } else { 0.0 };
    if a > 0.0 {
        p.fill_round(r, radius, on.with_alpha(a));
    }
}

/// Draw `f` at opacity `o` (in a layer while fading).
fn faded(p: &mut Painter, area: Rect, o: f32, f: impl FnOnce(&mut Painter)) {
    if o <= 0.001 {
        return;
    }
    let layered = o < 0.999 && p.push_round_clip(area, 0.0, o);
    f(p);
    if layered {
        p.pop_layer();
    }
}

/// How far card `i` of the page has come in, 0..1.
fn enter(sw: &SettingsWindow, l: &Look, i: usize) -> f32 {
    let Some(t0) = sw.entered else { return 1.0 };
    let u = ((l.now - t0 - stagger(i, 0.045, 0.35) as f64) / ENTER_SECS) as f32;
    Easing::EmphasizedDecelerate.at(u.clamp(0.0, 1.0))
}

fn sym(c: char) -> String {
    c.to_string()
}

impl Shell {
    pub fn settings_paint(&mut self, hwnd: HWND) {
        let t0 = Instant::now();
        shell::validate_paint(hwnd);
        let theme = wex_core::access::files_theme(&self.cfg);
        let anim = self.animations;
        let table = model::table(&self.cfg_raw);
        let seed = self.current_seed();
        let wifi = self.wifi_state();
        let user = super::startmenu::user_name();
        let first = super::startmenu::first_name();
        let account = super::account::get().map(|a| a.subtitle.clone()).unwrap_or_else(|| "Local account".into());
        let Some(sw) = self.sw(hwnd) else { return };
        let now = mat::now();
        // Hover: the old target settles as the new one lifts.
        if sw.shown_hover != sw.hover {
            let (secs, ease, out) =
                if anim { (0.22, Easing::SPRING_FAST, Easing::Standard) } else { (0.0, Easing::Linear, Easing::Linear) };
            if let Some(k) = hit_key(sw.shown_hover) {
                sw.tweens.toward(k, now, 1.0, 0.0, secs, out);
            }
            if let Some(k) = hit_key(sw.hover) {
                sw.tweens.toward(k, now, 0.0, 1.0, secs, ease);
            }
            sw.shown_hover = sw.hover;
        }
        // Switches slide when their value changes (here or in the file).
        let secs = if anim { 0.32 } else { 0.0 };
        for row in &sw.layout.rows {
            let s = row.setting;
            if s.control != Control::Toggle {
                continue;
            }
            let v = model::value(&table, s);
            let path = s.path();
            if let (Some(old), Some(new)) = (sw.shown.get(&path), &v) {
                if old != new {
                    let (a, b) = if new.as_bool() { (0.0, 1.0) } else { (1.0, 0.0) };
                    sw.tweens.toward(value_key(s), now, a, b, secs, Easing::SPRING);
                }
            }
            if let Some(v) = v {
                sw.shown.insert(path, v);
            }
        }
        let wifi_on = Value::Bool(wifi.0 == Some(true));
        if let Some(old) = sw.shown.get("wifi") {
            if *old != wifi_on {
                let (a, b) = if wifi_on.as_bool() { (0.0, 1.0) } else { (1.0, 0.0) };
                sw.tweens.toward(WIFI_KEY, now, a, b, secs, Easing::SPRING);
            }
        }
        sw.shown.insert("wifi".into(), wifi_on);
        let look = Look {
            th: &theme,
            m: &theme.tokens.m,
            family: theme.font_family.clone(),
            dark: theme.tokens.dark,
            now,
            table,
            seed,
            wifi,
            user,
            first,
            account,
        };
        let mut surface = sw.surface.clone();
        let result = surface.draw(|p| paint(p, sw, &look));
        sw.stats.paints += 1;
        sw.stats.last_paint_ms = t0.elapsed().as_secs_f64() * 1000.0;
        let entering = sw.entered.is_some_and(|t| now - t < ENTER_SECS + 0.5);
        if !entering {
            sw.entered = None;
        }
        if sw.tweens.running(now) || entering {
            shell::invalidate(hwnd);
        }
        if let Err(e) = result {
            self.render_failed("settings", &e);
        }
    }
}

fn paint(p: &mut Painter, sw: &mut SettingsWindow, l: &Look) {
    let f = sw.frame.clone();
    let m = l.m;
    p.clear(Color::TRANSPARENT);
    let full = Rect::new(0.0, 0.0, f.w, f.h);
    // The glass, the chrome and the panel stay put: drawn once, then copied.
    let key = format!("settings|{:?}|{:?}|{:?}|{:?}|{}", f.panel, l.chrome(), l.panel(), (f.w, f.h), l.dark);
    p.cached_layer(&key, full, |p| {
        if p.backdrop(full, 0.0) {
            p.fill_rect(full, l.chrome().with_alpha(0.86));
        } else {
            p.fill_rect(full, l.chrome());
        }
        mat::shadow(p, f.panel, PANEL_R, l.dark, 0.8);
        p.fill_round(f.panel, PANEL_R, l.panel());
    });
    paint_account(p, sw, l);
    paint_search(p, sw, l);
    paint_nav(p, sw, l);
    paint_top(p, sw, l);
    paint_head(p, sw, l);
    p.push_clip(f.content);
    let home = !sw.searching() && sw.page == PageId::Home;
    if home {
        paint_home(p, sw, l);
    }
    paint_groups(p, sw, l);
    paint_links(p, sw, l);
    paint_edit_config(p, sw, l);
    paint_crashes(p, sw, l);
    paint_edges(p, sw, l);
    if sw.searching() && sw.groups.is_empty() && sw.links.is_empty() {
        let r = Rect::new(f.content.x, f.content.y + 40.0, f.content.w, 40.0);
        let text = format!("No settings match \u{201C}{}\u{201D}", sw.query());
        p.text(&text, r, &l.t(15.0, Weight::Normal).align(Align::Center), m.on_surface_variant);
    }
    paint_focus(p, sw, l);
    p.pop_clip();
    paint_scrollbar(p, sw, l);
}

/// The account card at the top of the rail.
fn paint_account(p: &mut Painter, sw: &SettingsWindow, l: &Look) {
    let m = l.m;
    let r = sw.frame.account;
    let k = lift(sw, Hit::Account, l.now);
    p.fill_round(r, 22.0, l.button());
    state(p, r, 22.0, m.on_surface, k, pressed(sw, Hit::Account));
    let av = Rect::new(r.x + 12.0, r.y + 12.0, 40.0, 40.0);
    match &sw.avatar {
        Some(b) => p.bitmap(b, av, 1.0),
        None => {
            p.fill_circle(av.x + 20.0, av.y + 20.0, 20.0, m.tertiary_container);
            let initial: String = l.user.chars().next().map(|c| c.to_uppercase().collect()).unwrap_or_default();
            p.text(&initial, av, &l.t(17.0, Weight::Medium).align(Align::Center), m.on_tertiary_container);
        }
    }
    let tx = av.right() + 12.0;
    let tw = (r.right() - 36.0 - tx).max(0.0);
    p.text(&l.user, Rect::new(tx, r.y + 12.0, tw, 22.0), &l.t(15.0, Weight::Medium), m.on_surface);
    p.text(&l.account, Rect::new(tx, r.y + 33.0, tw, 18.0), &l.t(12.0, Weight::Normal), m.on_surface_variant);
    p.text(&sym(symbols::CHEVRON_RIGHT), Rect::new(r.right() - 34.0, r.y, 24.0, r.h), &mat::sym(20.0), m.on_surface_variant);
}

fn paint_search(p: &mut Painter, sw: &mut SettingsWindow, l: &Look) {
    let m = l.m;
    let r = sw.frame.search;
    let focused = sw.focus == Focus::Search && sw.focused;
    let k = lift(sw, Hit::Search, l.now);
    p.fill_round(r, r.h / 2.0, if l.dark { m.surface_container_highest } else { m.surface_container_high });
    state(p, r, r.h / 2.0, m.on_surface, k * 0.6, false);
    if focused {
        p.stroke_round(r, r.h / 2.0, m.primary, 2.0);
    }
    p.text(&sym(symbols::SEARCH), Rect::new(r.x + 12.0, r.y, 24.0, r.h), &mat::sym(20.0), m.on_surface_variant);
    let field = Rect::new(r.x + 36.0, r.y, r.w - 36.0 - if sw.searching() { 36.0 } else { 8.0 }, r.h);
    let caret = sw.caret_on;
    sw.search.paint_text(p, field, l.th, focused, caret);
    if sw.searching() {
        let c = Rect::new(r.right() - 38.0, r.y + 6.0, 32.0, 32.0);
        let kc = lift(sw, Hit::SearchClear, l.now);
        state(p, c, 16.0, m.on_surface, kc, pressed(sw, Hit::SearchClear));
        p.text(&sym(symbols::CLOSE), c, &mat::sym(18.0), m.on_surface_variant);
    }
}

fn paint_nav(p: &mut Painter, sw: &SettingsWindow, l: &Look) {
    let m = l.m;
    let f = &sw.frame;
    let current = PAGES.iter().position(|p| p.id == sw.page).unwrap_or(0);
    // The chosen page's pill slides to it.
    if !sw.searching() {
        let at = sw.tweens.get(RAIL, l.now, current as f32);
        let (a, b) = (at.floor() as usize, (at.ceil() as usize).min(f.nav.len().saturating_sub(1)));
        if let (Some(ra), Some(rb)) = (f.nav.get(a), f.nav.get(b)) {
            let y = mat::lerp(ra.y, rb.y, at - at.floor());
            p.fill_round(Rect::new(ra.x, y, ra.w, ra.h), ra.h / 2.0, m.secondary_container);
        }
    }
    for (i, (page, r)) in PAGES.iter().zip(&f.nav).enumerate() {
        let on = i == current && !sw.searching();
        let h = Hit::Nav(i);
        state(p, *r, r.h / 2.0, m.on_surface, if on { 0.0 } else { lift(sw, h, l.now) }, pressed(sw, h));
        let t = l.tint(page.tint);
        let d = 28.0f32.min(r.h - 2.0);
        let c = Rect::new(r.x + 8.0 + (28.0 - d) / 2.0, r.y + (r.h - d) / 2.0, d, d);
        p.fill_circle(c.x + d / 2.0, c.y + d / 2.0, d / 2.0, t.container);
        p.text(&sym(page.icon), c, &mat::sym_filled(16.0), t.on_container);
        let (fg, w) = if on { (m.on_secondary_container, Weight::Medium) } else { (m.on_surface, Weight::Normal) };
        p.text(page.title, Rect::new(r.x + 48.0, r.y, r.w - 56.0, r.h), &l.t(14.0, w), fg);
    }
}

/// Back, the breadcrumbs and the window buttons.
fn paint_top(p: &mut Painter, sw: &SettingsWindow, l: &Look) {
    let m = l.m;
    let f = &sw.frame;
    let can_back = !sw.history.is_empty() || sw.searching();
    let k = if can_back { lift(sw, Hit::Back, l.now) } else { 0.0 };
    p.fill_round(f.back, 18.0, l.button());
    state(p, f.back, 18.0, m.on_surface, k, pressed(sw, Hit::Back));
    p.text(&sym(symbols::ARROW_BACK), f.back, &mat::sym(20.0), if can_back { m.on_surface } else { m.on_surface.with_alpha(0.38) });
    let x = f.back.right() + 14.0;
    let base = l.t(14.0, Weight::Normal);
    let w1 = 62.0;
    p.text("Settings", Rect::new(x, f.back.y, w1, f.back.h), &base, m.on_surface_variant);
    p.text(&sym(symbols::CHEVRON_RIGHT), Rect::new(x + w1, f.back.y, 20.0, f.back.h), &mat::sym(16.0), m.on_surface_variant);
    p.text(&sw.title(), Rect::new(x + w1 + 22.0, f.back.y, 260.0, f.back.h), &l.t(14.0, Weight::Medium), m.on_surface);
    let zoomed = unsafe { windows::Win32::UI::WindowsAndMessaging::IsZoomed(sw.hwnd).as_bool() };
    let syms = [symbols::MINIMIZE, if zoomed { symbols::FILTER_NONE } else { symbols::CROP_SQUARE }, symbols::CLOSE];
    for (k, r) in f.caption.iter().enumerate() {
        let h = Hit::Caption(k);
        let v = lift(sw, h, l.now).clamp(0.0, 1.0);
        let close = k == 2;
        let (fill, fg) = if close {
            (m.error_container.mix(m.error, v), m.on_error_container.mix(m.on_error, v))
        } else {
            (l.button(), if sw.focused { m.on_surface } else { m.on_surface_variant })
        };
        let r2 = mat::scaled(*r, 1.0 + 0.05 * v);
        p.fill_round(r2, r2.h / 2.0, fill);
        if !close {
            state(p, r2, r2.h / 2.0, m.on_surface, v, pressed(sw, h));
        }
        p.text(&sym(syms[k]), r2, &mat::sym(18.0), fg);
    }
}

/// The page's title (a greeting on the home page), and light, dark, auto.
fn paint_head(p: &mut Painter, sw: &SettingsWindow, l: &Look) {
    let m = l.m;
    let f = &sw.frame;
    let home = !sw.searching() && sw.page == PageId::Home;
    let e = enter(sw, l, 0);
    let r = Rect::new(f.head.x, f.head.y + 10.0 * (1.0 - e), f.head.w, f.head.h);
    let (title, sub) = if home {
        (format!("Hello, {}", l.first), "Here is your PC at a glance.".to_owned())
    } else if sw.searching() {
        let n = sw.layout.rows.len() + sw.links.len();
        ("Search results".to_owned(), format!("{n} result{} for \u{201C}{}\u{201D}", if n == 1 { "" } else { "s" }, sw.query()))
    } else {
        let pg = model::page(sw.page);
        (pg.title.to_owned(), pg.subtitle.to_owned())
    };
    let title_w = if home { (f.mode[0].x - r.x - 16.0).max(0.0) } else { r.w };
    p.text(&title, Rect::new(r.x, r.y, title_w, 44.0), &l.t(34.0, Weight::Normal), m.on_surface.with_alpha(e.max(0.3)));
    p.text(&sub, Rect::new(r.x + 2.0, r.y + 46.0, title_w, 20.0), &l.t(13.5, Weight::Normal), m.on_surface_variant);
    if !home {
        return;
    }
    let mode = l.value(&model::MODE).map(|v| v.as_str().to_owned()).unwrap_or_default();
    let items = [("light", "Light", symbols::LIGHT_MODE), ("dark", "Dark", symbols::DARK_MODE), ("auto", "Auto", symbols::AUTO_AWESOME)];
    for (k, (v, label, icon)) in items.iter().enumerate() {
        let r = f.mode[k];
        let on = mode == *v;
        let h = Hit::Mode(k);
        // The outer corners round fully, the inner ones less.
        let radius = if k == 1 { 10.0 } else { r.h / 2.0 };
        let (fill, fg) = if on { (m.primary, m.on_primary) } else { (l.card(), m.on_surface) };
        p.fill_round(r, radius, fill);
        state(p, r, radius, fg, lift(sw, h, l.now), pressed(sw, h));
        p.text(&sym(*icon), Rect::new(r.x + 12.0, r.y, 20.0, r.h), &mat::sym_filled(17.0), fg);
        p.text(label, Rect::new(r.x + 36.0, r.y, r.w - 40.0, r.h), &l.t(13.5, Weight::Medium), fg);
    }
}

/// A Material 3 switch: `k` 0 off, 1 on (in between while it slides).
fn switch(p: &mut Painter, l: &Look, r: Rect, k: f32, hover: f32, enabled: bool) {
    let m = l.m;
    let k = k.clamp(0.0, 1.0);
    let a = if enabled { 1.0 } else { 0.38 };
    let track = m.surface_container_highest.mix(m.primary, k);
    p.fill_round(r, r.h / 2.0, track.with_alpha(a));
    if k < 1.0 {
        p.stroke_round(r, r.h / 2.0, m.outline.with_alpha((1.0 - k) * a), 2.0);
    }
    let d = mat::lerp(16.0, 24.0, k) + if enabled { 2.0 * hover.clamp(0.0, 1.0) } else { 0.0 };
    let cx = mat::lerp(r.x + 16.0, r.right() - 16.0, k);
    let cy = r.y + r.h / 2.0;
    if enabled && hover > 0.0 {
        p.fill_circle(cx, cy, 20.0, m.on_surface.with_alpha(0.08 * hover.clamp(0.0, 1.0)));
    }
    p.fill_circle(cx, cy, d / 2.0, m.outline.mix(m.on_primary, k).with_alpha(a));
    if k > 0.5 {
        let c = Rect::new(cx - 10.0, cy - 10.0, 20.0, 20.0);
        p.text(&sym(symbols::CHECK), c, &mat::sym(14.0), m.primary.with_alpha((k - 0.5) * 2.0 * a));
    }
}

fn paint_home(p: &mut Painter, sw: &SettingsWindow, l: &Look) {
    let h = sw.home.clone();
    let info = &sw.info;
    let clip = sw.frame.content;
    let cards = [h.device, h.update, h.tiles[0], h.tiles[1], h.tiles[2], h.tiles[3], h.color, h.wifi];
    for (i, c) in cards.iter().enumerate() {
        let e = enter(sw, l, i + 1);
        let mut r = sw.place(*c);
        r.y += 18.0 * (1.0 - e);
        if r.bottom() < clip.y || r.y > clip.bottom() {
            continue;
        }
        let area = Rect::new(r.x - 12.0, r.y - 12.0, r.w + 24.0, r.h + 24.0);
        faded(p, area, e, |p| match i {
            0 => paint_device(p, sw, l, r, info),
            1 => {
                let t = l.tint(model::tint::GREEN);
                let k = lift(sw, Hit::Update, l.now);
                let r2 = mat::scaled(r, 1.0 + 0.015 * k);
                p.fill_round(r2, wex_core::design::shape::CARD + 2.0, t.container);
                state(p, r2, wex_core::design::shape::CARD + 2.0, t.on_container, k, pressed(sw, Hit::Update));
                let mark = Rect::new(r2.x + 20.0, r2.y + 20.0, 48.0, 48.0);
                p.fill_round(mark, wex_core::design::shape::CONTROL + 2.0, t.fill);
                p.text(&sym(symbols::SYNC), mark, &mat::sym(24.0), t.on_fill);
                p.text(
                    "Windows Update",
                    Rect::new(r2.x + 20.0, r2.bottom() - 56.0, r2.w - 40.0, 24.0),
                    &l.t(17.0, Weight::Medium),
                    t.on_container,
                );
                p.text(
                    "Check for updates",
                    Rect::new(r2.x + 20.0, r2.bottom() - 32.0, r2.w - 40.0, 18.0),
                    &l.t(12.5, Weight::Normal),
                    t.on_container.with_alpha(0.8),
                );
            }
            2..=5 => paint_tile(p, sw, l, i - 2, r, info),
            6 => paint_color(p, sw, l, r),
            _ => paint_wifi(p, sw, l, r),
        });
    }
}

fn paint_device(p: &mut Painter, sw: &SettingsWindow, l: &Look, r: Rect, info: &super::settings::DeviceInfo) {
    let m = l.m;
    p.fill_round(r, wex_core::design::shape::CARD + 2.0, m.primary_container);
    let fg = m.on_primary_container;
    let x = r.x + 22.0;
    let text_w = if r.w > 460.0 { r.w * 0.55 } else { r.w - 44.0 };
    p.text(&sym(symbols::LAPTOP), Rect::new(x, r.y + 16.0, 18.0, 20.0), &mat::sym(16.0), fg);
    p.text("This device", Rect::new(x + 24.0, r.y + 16.0, text_w, 20.0), &l.t(12.5, Weight::Medium), fg);
    let name = if info.model.is_empty() { &info.computer } else { &info.model };
    p.text(name, Rect::new(x, r.y + 38.0, text_w, 32.0), &l.t(24.0, Weight::Normal), fg);
    let line = if info.model.is_empty() || info.computer.is_empty() {
        info.windows.clone()
    } else {
        format!("{} · {}", info.computer, info.windows)
    };
    p.text(&line, Rect::new(x, r.y + 70.0, text_w, 18.0), &l.t(12.0, Weight::Normal), fg.with_alpha(0.85));
    let [b0, b1] = device_buttons(sw.home.device);
    let o = Rect::new(r.x - sw.place(sw.home.device).x, r.y - sw.place(sw.home.device).y, 0.0, 0.0);
    let shift = |b: Rect| Rect::new(sw.place(b).x + o.x, sw.place(b).y + o.y, b.w, b.h);
    let (b0, b1) = (shift(b0), shift(b1));
    p.fill_round(b0, 18.0, m.primary);
    state(p, b0, 18.0, m.on_primary, lift(sw, Hit::Device(0), l.now), pressed(sw, Hit::Device(0)));
    p.text("Rename", b0, &l.t(13.5, Weight::Medium).align(Align::Center), m.on_primary);
    p.stroke_round(b1, 18.0, m.outline, 1.0);
    state(p, b1, 18.0, fg, lift(sw, Hit::Device(1), l.now), pressed(sw, Hit::Device(1)));
    p.text("System info", b1, &l.t(13.5, Weight::Medium).align(Align::Center), fg);
    // A little picture of a laptop, in the scheme's colours.
    if r.w > 460.0 {
        let sw_w = (r.w * 0.32).min(170.0);
        let screen = Rect::new(r.right() - 28.0 - sw_w, r.y + 20.0, sw_w, sw_w * 0.6);
        p.fill_round(screen, 12.0, m.primary);
        let sun = l.tint(model::tint::YELLOW);
        p.fill_circle(screen.right() - 26.0, screen.y + 24.0, 14.0, sun.fill);
        let hill = Rect::new(screen.x + screen.w * 0.25, screen.y + screen.h * 0.45, screen.w * 0.9, screen.h * 0.9);
        if p.push_round_clip(screen, 12.0, 1.0) {
            p.fill_circle(hill.x + hill.w / 2.0, hill.y + hill.h / 2.0, hill.w / 2.0, m.primary_container.with_alpha(0.9));
            p.pop_layer();
        }
        let pill = Rect::new(screen.x + 12.0, screen.bottom() - 34.0, screen.w * 0.45, 22.0);
        p.fill_round(pill, 11.0, l.tint(model::tint::RED).fill);
        p.fill_round(Rect::new(screen.x - 12.0, screen.bottom() + 8.0, screen.w + 24.0, 10.0), 5.0, m.on_primary_container);
    }
}

fn paint_tile(p: &mut Painter, sw: &SettingsWindow, l: &Look, i: usize, r: Rect, info: &super::settings::DeviceInfo) {
    let tints = [model::tint::YELLOW, model::tint::RED, model::tint::TEAL, model::tint::ORANGE];
    let labels = ["Display", "Sound", "Battery", "Storage"];
    let icons = [symbols::MONITOR, symbols::VOLUME_UP, symbols::BATTERY_FULL, symbols::STORAGE];
    let t = l.tint(tints[i]);
    let h = Hit::Tile(i);
    let k = lift(sw, h, l.now);
    let r2 = mat::scaled(r, 1.0 + 0.025 * k.clamp(0.0, 1.0));
    if k > 0.01 {
        mat::shadow(p, r2, 28.0, l.dark, 0.5 * k.clamp(0.0, 1.0));
    }
    p.fill_round(r2, wex_core::design::shape::CARD + 2.0, t.container);
    state(p, r2, wex_core::design::shape::CARD + 2.0, t.on_container, k * 0.5, pressed(sw, h));
    let c = Rect::new(r2.x + 16.0, r2.y + 16.0, 36.0, 36.0);
    p.fill_circle(c.x + 18.0, c.y + 18.0, 18.0, t.fill);
    p.text(&sym(icons[i]), c, &mat::sym_filled(18.0), t.on_fill);
    p.text(&sym(symbols::ARROW_OUTWARD), Rect::new(r2.right() - 40.0, r2.y + 16.0, 24.0, 24.0), &mat::sym(18.0), t.on_container);
    let (value, detail) = &info.tiles[i];
    let label = if detail.is_empty() { labels[i].to_owned() } else { format!("{} · {detail}", labels[i]) };
    p.text(
        &label,
        Rect::new(r2.x + 16.0, r2.bottom() - 52.0, r2.w - 32.0, 18.0),
        &l.t(12.0, Weight::Normal),
        t.on_container.with_alpha(0.85),
    );
    p.text(value, Rect::new(r2.x + 16.0, r2.bottom() - 34.0, r2.w - 32.0, 24.0), &l.t(18.5, Weight::Medium), t.on_container);
    if i == 3 && info.storage > 0.0 {
        let bar = Rect::new(r2.x + 64.0, r2.y + 30.0, (r2.w - 120.0).max(0.0), 8.0);
        if bar.w > 20.0 {
            p.fill_round(bar, 4.0, t.on_container.with_alpha(0.15));
            p.fill_round(Rect::new(bar.x, bar.y, bar.w * info.storage.clamp(0.02, 1.0), bar.h), 4.0, t.fill);
        }
    }
}

fn paint_color(p: &mut Painter, sw: &SettingsWindow, l: &Look, r: Rect) {
    let m = l.m;
    p.fill_round(r, wex_core::design::shape::CARD + 2.0, l.card());
    let sub = match l.seed {
        Some(0) => "Pulled from your wallpaper",
        Some(_) => "A colour of your choice",
        None => "From Windows' accent colour",
    };
    let tw = (seed_rects(sw.home.color)[0].x - sw.home.color.x - 32.0).max(80.0);
    p.text("Dynamic colour", Rect::new(r.x + 20.0, r.y + 16.0, tw, 22.0), &l.t(15.0, Weight::Medium), m.on_surface);
    p.text(sub, Rect::new(r.x + 20.0, r.y + 39.0, tw, 18.0), &l.t(12.5, Weight::Normal), m.on_surface_variant);
    let dy = r.y - sw.place(sw.home.color).y;
    for (k, s) in seed_rects(sw.home.color).iter().enumerate() {
        let s = sw.place(*s);
        let s = Rect::new(s.x, s.y + dy, s.w, s.h);
        let h = Hit::Seed(k);
        let v = lift(sw, h, l.now).clamp(0.0, 1.0);
        let chosen = l.seed == Some(k);
        let (cx, cy, rad) = (s.x + s.w / 2.0, s.y + s.h / 2.0, s.w / 2.0 * (1.0 + 0.06 * v));
        if chosen {
            p.fill_circle(cx, cy, rad + 5.0, m.primary);
            p.fill_circle(cx, cy, rad + 2.5, l.card());
        }
        let fill = if k == 0 { m.primary_container } else { Color::parse(model::SEEDS[k - 1].1).unwrap_or(m.primary) };
        p.fill_circle(cx, cy, rad, fill);
        let on = if k == 0 {
            m.on_primary_container
        } else if luminance(fill) > 0.5 {
            Color::BLACK
        } else {
            Color::WHITE
        };
        if chosen {
            p.text(&sym(symbols::CHECK), s, &mat::sym(18.0), on);
        } else if k == 0 {
            p.text(&sym(symbols::WALLPAPER), s, &mat::sym(17.0), on);
        }
    }
}

fn luminance(c: Color) -> f32 {
    0.2126 * c.r + 0.7152 * c.g + 0.0722 * c.b
}

fn paint_wifi(p: &mut Painter, sw: &SettingsWindow, l: &Look, r: Rect) {
    let m = l.m;
    p.fill_round(r, wex_core::design::shape::CARD + 2.0, l.card());
    let (on, net) = &l.wifi;
    let c = Rect::new(r.x + 16.0, r.y + (r.h - 40.0) / 2.0, 40.0, 40.0);
    p.fill_circle(c.x + 20.0, c.y + 20.0, 20.0, m.primary_container);
    p.text(&sym(if *on == Some(false) { symbols::WIFI_OFF } else { symbols::WIFI }), c, &mat::sym(20.0), m.on_primary_container);
    let tx = c.right() + 12.0;
    let tw = (r.right() - 84.0 - tx).max(0.0);
    let sub = match on {
        None => "No Wi-Fi adapter".to_owned(),
        Some(false) => "Off".to_owned(),
        Some(true) if net.is_empty() => "Not connected".to_owned(),
        Some(true) => net.clone(),
    };
    p.text("Wi-Fi", Rect::new(tx, r.y + 18.0, tw, 20.0), &l.t(15.0, Weight::Medium), m.on_surface);
    p.text(&sub, Rect::new(tx, r.y + 39.0, tw, 18.0), &l.t(12.5, Weight::Normal), m.on_surface_variant);
    let dy = r.y - sw.place(sw.home.wifi).y;
    let s = sw.place(wifi_switch(sw.home.wifi));
    let s = Rect::new(s.x, s.y + dy, s.w, s.h);
    let k = sw.tweens.get(WIFI_KEY, l.now, if *on == Some(true) { 1.0 } else { 0.0 });
    switch(p, l, s, k, lift(sw, Hit::Wifi, l.now), on.is_some());
}

/// The cards of settings.
fn paint_groups(p: &mut Painter, sw: &SettingsWindow, l: &Look) {
    let m = l.m;
    let clip = sw.frame.content;
    for (gi, (g, gl)) in sw.groups.iter().zip(&sw.layout.groups).enumerate() {
        let e = enter(sw, l, gi + 1);
        let dy = 18.0 * (1.0 - e);
        let mut card = sw.place(gl.rect);
        card.y += dy;
        if card.bottom() < clip.y || card.y > clip.bottom() {
            continue;
        }
        let area = Rect::new(card.x - 8.0, card.y - 8.0, card.w + 16.0, card.h + 16.0);
        faded(p, area, e, |p| {
            p.fill_round(card, wex_core::design::shape::CARD + 2.0, l.card());
            let mut t = sw.place(gl.title);
            t.y += dy;
            p.text(&g.title, t, &l.t(14.0, Weight::Medium), m.primary);
            let mut first = true;
            for (i, row) in sw.layout.rows.iter().enumerate().filter(|(_, r)| r.group == gi) {
                let mut rr = sw.place(row.rect);
                rr.y += dy;
                if !first {
                    p.line(rr.x + 8.0, rr.y, rr.right() - 8.0, rr.y, m.outline_variant.with_alpha(0.6), 1.0);
                }
                first = false;
                paint_row(p, sw, l, i, dy);
            }
        });
    }
}

fn paint_row(p: &mut Painter, sw: &SettingsWindow, l: &Look, i: usize, dy: f32) {
    let m = l.m;
    let row = &sw.layout.rows[i];
    let s = row.setting;
    let at = |r: Rect| {
        let r = sw.place(r);
        Rect::new(r.x, r.y + dy, r.w, r.h)
    };
    let rr = at(row.rect);
    let text = at(row.text);
    let h = Hit::Control(i);
    if s.control == Control::Toggle {
        state(p, rr, 16.0, m.on_surface, lift(sw, h, l.now) * 0.6, false);
    }
    p.text(s.title, Rect::new(text.x, text.y + 12.0, text.w, 22.0), &l.t(14.5, Weight::Normal), m.on_surface);
    p.text(s.help, Rect::new(text.x, text.y + 34.0, text.w, 18.0), &l.t(12.5, Weight::Normal), m.on_surface_variant);
    let v = l.value(s);
    let c = at(row.control);
    match s.control {
        Control::Toggle => {
            let on = v.as_ref().is_some_and(|v| v.as_bool());
            let k = sw.tweens.get(value_key(s), l.now, if on { 1.0 } else { 0.0 });
            switch(p, l, c, k, lift(sw, h, l.now), true);
        }
        Control::Choice(opts) => {
            let cur = v.as_ref().map(|v| v.as_str().to_owned()).unwrap_or_default();
            let pop = sw.tweens.get(value_key(s), l.now, 1.0).clamp(0.0, 1.2);
            for (k, (o, chip)) in opts.iter().zip(&row.chips).enumerate() {
                let on = cur == o.0;
                let hk = Hit::Chip(i, k);
                let r = at(*chip);
                let r = if on { mat::scaled(r, 0.9 + 0.1 * pop) } else { r };
                let radius = 10.0;
                if on {
                    p.fill_round(r, radius, m.secondary_container);
                } else {
                    p.stroke_round(r, radius, m.outline_variant, 1.0);
                }
                state(p, r, radius, m.on_surface, lift(sw, hk, l.now), pressed(sw, hk));
                let fg = if on { m.on_secondary_container } else { m.on_surface };
                let mut x = r.x + 16.0;
                if on {
                    p.text(&sym(symbols::CHECK), Rect::new(x - 2.0, r.y, 18.0, r.h), &mat::sym(16.0), fg);
                    x += 18.0;
                } else {
                    x += 9.0;
                }
                p.text(o.1, Rect::new(x, r.y, (r.right() - x - 8.0).max(0.0), r.h), &l.t(13.0, Weight::Medium), fg);
            }
        }
        Control::Slider { .. } => {
            let now = match sw.drag {
                Some((d, x)) if d == i => x,
                _ => v.as_ref().map(|v| v.as_f64()).unwrap_or(0.0),
            };
            let u = model::fraction(s.control, now);
            let label = model::shown(s, &Value::Num(now));
            let beside = c.x > text.x + 40.0;
            if beside {
                p.text(
                    &label,
                    Rect::new(c.x - 60.0, c.y, 52.0, c.h),
                    &l.t(13.0, Weight::Medium).align(Align::Trailing),
                    m.on_surface_variant,
                );
            }
            let track = Rect::new(c.x + 4.0, c.y + c.h / 2.0 - 8.0, c.w - 8.0, 16.0);
            let tx = track.x + 6.0 + (track.w - 12.0) * u;
            let hk = lift(sw, h, l.now).clamp(0.0, 1.0);
            let thin = Rect::new(track.x, track.y + 5.0, track.w, 6.0);
            p.fill_round(thin, 3.0, l.th.tokens.control_stroke.with_alpha(0.6));
            p.fill_round(Rect::new(thin.x, thin.y, (tx - thin.x).max(6.0), thin.h), 3.0, l.th.tokens.accent);
            let kr = 9.0 + 1.5 * hk;
            mat::shadow(p, Rect::new(tx - kr, c.y + c.h / 2.0 - kr, kr * 2.0, kr * 2.0), kr, l.dark, 0.6);
            p.fill_circle(tx, c.y + c.h / 2.0, kr, Color::WHITE);
            p.fill_circle(tx, c.y + c.h / 2.0, kr * 0.45, l.th.tokens.accent);
            if !beside || sw.drag.is_some_and(|d| d.0 == i) {
                // The value over the thumb.
                let bubble = Rect::new(tx - 24.0, c.y - 30.0, 48.0, 26.0);
                if sw.drag.is_some_and(|d| d.0 == i) {
                    p.fill_round(bubble, 13.0, m.inverse_surface);
                    p.text(&label, bubble, &l.t(12.5, Weight::Medium).align(Align::Center), m.inverse_on_surface);
                } else {
                    p.text(
                        &label,
                        Rect::new(c.right() - 60.0, text.y + 12.0, 60.0, 22.0),
                        &l.t(13.0, Weight::Medium).align(Align::Trailing),
                        m.on_surface_variant,
                    );
                }
            }
        }
        Control::Text { placeholder } => {
            let editing = sw.focus == Focus::Field(i);
            let k = lift(sw, h, l.now);
            p.fill_round(c, 12.0, l.panel());
            if editing && sw.focused {
                p.stroke_round(c, 12.0, m.primary, 2.0);
            } else {
                p.stroke_round(c, 12.0, m.outline.mix(m.on_surface, k * 0.5), 1.0);
            }
            let inner = Rect::new(c.x + 4.0, c.y, c.w - 8.0, c.h);
            if editing {
                // Drawn by its text box (painted after: see paint_focus).
            } else {
                let value = v.as_ref().map(|v| v.as_str().to_owned()).unwrap_or_default();
                let (t, col) =
                    if value.is_empty() { (placeholder.to_owned(), m.on_surface_variant.with_alpha(0.7)) } else { (value, m.on_surface) };
                p.text(&t, Rect::new(inner.x + 10.0, inner.y, inner.w - 20.0, inner.h), &l.t(13.5, Weight::Normal), col);
            }
        }
    }
}

/// Windows' own Settings pages.
fn paint_links(p: &mut Painter, sw: &SettingsWindow, l: &Look) {
    let m = l.m;
    if sw.links.is_empty() {
        return;
    }
    let clip = sw.frame.content;
    if !sw.groups.is_empty() {
        if let Some(first) = sw.link_rects.first() {
            let r = sw.place(*first);
            p.text("Windows settings", Rect::new(r.x + 4.0, r.y - 30.0, 300.0, 22.0), &l.t(14.0, Weight::Medium), m.primary);
        }
    }
    let base = sw.groups.len() + 1;
    for (k, (&li, rect)) in sw.links.iter().zip(&sw.link_rects).enumerate() {
        let Some(link) = model::LINKS.get(li) else { continue };
        let e = enter(sw, l, base + k / 3);
        let mut r = sw.place(*rect);
        r.y += 16.0 * (1.0 - e);
        if r.bottom() < clip.y || r.y > clip.bottom() {
            continue;
        }
        let h = Hit::Link(k);
        let v = lift(sw, h, l.now);
        let area = Rect::new(r.x - 8.0, r.y - 8.0, r.w + 16.0, r.h + 16.0);
        faded(p, area, e, |p| {
            let r2 = mat::scaled(r, 1.0 + 0.02 * v.clamp(0.0, 1.0));
            p.fill_round(r2, wex_core::design::shape::CARD + 2.0, l.card());
            state(p, r2, wex_core::design::shape::CARD + 2.0, m.on_surface, v, pressed(sw, h));
            let t = l.tint(link.tint);
            let c = Rect::new(r2.x + 18.0, r2.y + (r2.h - 44.0) / 2.0, 44.0, 44.0);
            p.fill_round(c, wex_core::design::shape::CONTROL + 2.0, t.container);
            p.text(&sym(link.icon), c, &mat::sym(20.0), t.on_container);
            let tx = c.right() + 14.0;
            let tw = (r2.right() - 44.0 - tx).max(0.0);
            p.text(link.title, Rect::new(tx, r2.y + r2.h / 2.0 - 22.0, tw, 22.0), &l.t(14.5, Weight::Medium), m.on_surface);
            p.text(link.help, Rect::new(tx, r2.y + r2.h / 2.0 + 1.0, tw, 18.0), &l.t(12.5, Weight::Normal), m.on_surface_variant);
            p.text(
                &sym(symbols::ARROW_OUTWARD),
                Rect::new(r2.right() - 38.0, r2.y + 14.0, 22.0, 22.0),
                &mat::sym(18.0),
                m.on_surface_variant,
            );
        });
    }
}

fn paint_edit_config(p: &mut Painter, sw: &SettingsWindow, l: &Look) {
    if sw.edit_config.h <= 0.0 {
        return;
    }
    let m = l.m;
    let r = sw.place(sw.edit_config);
    let h = Hit::EditConfig;
    p.stroke_round(r, r.h / 2.0, m.outline, 1.0);
    state(p, r, r.h / 2.0, m.primary, lift(sw, h, l.now), pressed(sw, h));
    p.text(&sym(symbols::CODE), Rect::new(r.x + 16.0, r.y, 22.0, r.h), &mat::sym(18.0), m.primary);
    p.text("Edit config.toml", Rect::new(r.x + 44.0, r.y, r.w - 56.0, r.h), &l.t(13.5, Weight::Medium), m.primary);
}

/// The Shell page's crash reports: a summary, the last few, and buttons.
fn paint_crashes(p: &mut Painter, sw: &SettingsWindow, l: &Look) {
    use super::settings::{crash_buttons, crash_row, crash_summary, now_secs, CRASH_BUTTONS, CRASH_ROWS};
    if sw.crash_card.h <= 0.0 {
        return;
    }
    let m = l.m;
    let card = sw.place(sw.crash_card);
    let clip = sw.frame.content;
    if card.bottom() < clip.y - 40.0 || card.y > clip.bottom() {
        return;
    }
    p.text("Crash reports", Rect::new(card.x + 4.0, card.y - 30.0, card.w, 24.0), &l.t(14.0, Weight::Medium), m.primary);
    p.fill_round(card, wex_core::design::shape::CARD + 2.0, l.card());
    let none = sw.crashes.is_empty();
    let (icon, tone) = if none { (symbols::CHECK_CIRCLE, m.primary) } else { (symbols::ERROR, m.error) };
    p.fill_round(Rect::new(card.x + 20.0, card.y + 18.0, 40.0, 40.0), 20.0, tone.with_alpha(0.14));
    p.text(&sym(icon), Rect::new(card.x + 20.0, card.y + 18.0, 40.0, 40.0), &mat::sym(22.0).align(Align::Center), tone);
    let head = if none { "Everything has run without crashing".to_string() } else { "Something crashed".to_string() };
    p.text(&head, Rect::new(card.x + 74.0, card.y + 16.0, card.w - 96.0, 22.0), &l.t(14.5, Weight::Medium), m.on_surface);
    p.text(
        &crash_summary(&sw.crashes),
        Rect::new(card.x + 74.0, card.y + 38.0, card.w - 96.0, 20.0),
        &l.t(12.5, Weight::Normal),
        m.on_surface_variant,
    );
    let now = now_secs();
    for (k, (_, r)) in sw.crashes.iter().take(CRASH_ROWS).enumerate() {
        let row = sw.place(crash_row(sw.crash_card, k));
        p.line(row.x, row.y, row.right(), row.y, m.outline_variant.with_alpha(0.6), 1.0);
        let when = wex_core::crash::ago(r.when, now);
        let ww = 120.0_f32.min(row.w * 0.3);
        p.text(&r.title(), Rect::new(row.x, row.y, row.w - ww - 8.0, row.h), &l.t(13.0, Weight::Normal), m.on_surface);
        p.text(
            &when,
            Rect::new(row.right() - ww, row.y, ww, row.h),
            &l.t(12.5, Weight::Normal).align(Align::Trailing),
            m.on_surface_variant,
        );
    }
    let icons = [symbols::FOLDER_OPEN, symbols::CONTENT_COPY, symbols::DELETE];
    for (k, r) in crash_buttons(sw.crash_card, sw.crashes.len()).into_iter().enumerate() {
        let r = sw.place(r);
        let h = Hit::Crash(k);
        p.stroke_round(r, r.h / 2.0, m.outline, 1.0);
        state(p, r, r.h / 2.0, m.primary, lift(sw, h, l.now), pressed(sw, h));
        p.text(&sym(icons[k]), Rect::new(r.x + 14.0, r.y, 22.0, r.h), &mat::sym(18.0), m.primary);
        p.text(CRASH_BUTTONS[k], Rect::new(r.x + 40.0, r.y, r.w - 48.0, r.h), &l.t(13.5, Weight::Medium), m.primary);
    }
}

/// The Taskbar page's edges card: each monitor's taskbar edge.
fn paint_edges(p: &mut Painter, sw: &SettingsWindow, l: &Look) {
    use super::settings::{chip_states, edge_chips, edge_row, MON_CHIPS, TOGGLE_CHIP};
    if sw.edges_card.h <= 0.0 {
        return;
    }
    let m = l.m;
    let card = sw.place(sw.edges_card);
    let clip = sw.frame.content;
    if card.bottom() < clip.y - 40.0 || card.y > clip.bottom() {
        return;
    }
    p.text("Monitors", Rect::new(card.x + 4.0, card.y - 30.0, card.w, 24.0), &l.t(14.0, Weight::Medium), m.primary);
    p.fill_round(card, wex_core::design::shape::CARD + 2.0, l.card());
    let help = if sw.monitors.len() > 1 {
        "Each monitor's taskbar can have its own edge, style, clock and search"
    } else {
        "One monitor: its taskbar follows the settings above"
    };
    p.text(
        "Taskbar on each monitor",
        Rect::new(card.x + 22.0, card.y + 14.0, card.w - 44.0, 22.0),
        &l.t(14.5, Weight::Medium),
        m.on_surface,
    );
    p.text(help, Rect::new(card.x + 22.0, card.y + 36.0, card.w - 44.0, 20.0), &l.t(12.5, Weight::Normal), m.on_surface_variant);
    let tc: wex_core::config::TaskbarConfig = l.table.get("taskbar").cloned().and_then(|v| v.try_into().ok()).unwrap_or_default();
    for (i, mon) in sw.monitors.iter().enumerate() {
        let row = sw.place(edge_row(sw.edges_card, &sw.monitors, i));
        p.line(row.x, row.y, row.right(), row.y, m.outline_variant.with_alpha(0.6), 1.0);
        if mon.primary {
            p.text(&mon.label, Rect::new(row.x, row.y, row.w * 0.6, row.h), &l.t(13.5, Weight::Normal), m.on_surface);
            p.text(
                "Follows the settings above",
                Rect::new(row.x, row.y, row.w, row.h),
                &l.t(12.5, Weight::Normal).align(Align::Trailing),
                m.on_surface_variant,
            );
            continue;
        }
        let chips = edge_chips(sw.edges_card, &sw.monitors, i);
        let on = chip_states(&tc, &mon.key);
        let line = 44.0;
        let label_w = chips.get(TOGGLE_CHIP).map_or(row.w, |c| sw.place(*c).x - row.x - 8.0);
        p.text(&mon.label, Rect::new(row.x, row.y, label_w, line), &l.t(13.5, Weight::Medium), m.on_surface);
        let caption = l.t(12.5, Weight::Normal);
        p.text("Edge", Rect::new(row.x, row.y + line, 80.0, line), &caption, m.on_surface_variant);
        p.text("Style", Rect::new(row.x, row.y + 2.0 * line, 80.0, line), &caption, m.on_surface_variant);
        // A hidden taskbar's other chips are dimmed.
        let shown = on[TOGGLE_CHIP];
        for (k, c) in chips.into_iter().enumerate() {
            let r = sw.place(c);
            let h = Hit::EdgeChip(i, k);
            let toggle = k >= TOGGLE_CHIP;
            let dim = if !shown && k != TOGGLE_CHIP { 0.45 } else { 1.0 };
            if on[k] {
                let fill = if toggle { m.primary_container } else { m.secondary_container };
                p.fill_round(r, 12.0, fill.with_alpha(fill.a * dim));
            } else {
                p.stroke_round(r, 12.0, m.outline_variant.with_alpha(m.outline_variant.a * dim), 1.0);
            }
            state(p, r, 12.0, m.on_surface, lift(sw, h, l.now), pressed(sw, h));
            let fg = match (on[k], toggle) {
                (true, true) => m.on_primary_container,
                (true, false) => m.on_secondary_container,
                _ => m.on_surface_variant,
            };
            let text = if toggle && on[k] { format!("\u{2713} {}", MON_CHIPS[k]) } else { MON_CHIPS[k].to_owned() };
            p.text(&text, r, &l.t(13.0, Weight::Medium).align(Align::Center), fg.with_alpha(fg.a * dim));
        }
    }
}

/// The keyboard focus ring, and the text field being edited.
fn paint_focus(p: &mut Painter, sw: &mut SettingsWindow, l: &Look) {
    if let Focus::Field(i) = sw.focus {
        if let Some(row) = sw.layout.rows.get(i) {
            let c = sw.place(row.control);
            let inner = Rect::new(c.x + 4.0, c.y, c.w - 8.0, c.h);
            let (focused, caret) = (sw.focused, sw.caret_on);
            sw.field.paint_text(p, inner, l.th, focused, caret);
        }
    }
    let Some(k) = sw.kfocus else { return };
    let items = sw.focusables();
    let Some((h, r)) = items.get(k) else { return };
    let radius = match h {
        Hit::Seed(_) => r.w / 2.0 + 4.0,
        Hit::Chip(..) => 12.0,
        Hit::Tile(_) | Hit::Update | Hit::Link(_) => 30.0,
        _ => r.h / 2.0 + 3.0,
    };
    let ring = Rect::new(r.x - 3.0, r.y - 3.0, r.w + 6.0, r.h + 6.0);
    p.stroke_round(ring, radius, l.m.primary, 2.5);
}

fn paint_scrollbar(p: &mut Painter, sw: &SettingsWindow, l: &Look) {
    let max = sw.max_scroll();
    if max <= 0.0 {
        return;
    }
    let c = sw.frame.content;
    let track_h = c.h - 16.0;
    let thumb = (track_h * c.h / sw.content_h.max(1.0)).clamp(32.0, track_h);
    let y = c.y + 8.0 + (track_h - thumb) * (sw.scroll / max);
    p.fill_round(Rect::new(c.right() - PANEL_GAP - 4.0, y, 4.0, thumb), 2.0, l.m.on_surface_variant.with_alpha(0.35));
}
