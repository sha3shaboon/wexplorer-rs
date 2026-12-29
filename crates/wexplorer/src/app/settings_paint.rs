//! Drawing the Settings app (see `settings`): a tonal rail with the account,
//! search and the pages; the page in a rounded panel. Hover and switches
//! move on springs, pages come in staggered, and nothing animates while
//! still.

use std::time::Instant;
use wex_core::i18n::{tr, tr_fmt};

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

    /// Cards on the panel: a neutral veil, no hue and no shadow.
    fn card(&self) -> Color {
        self.m.on_surface.with_alpha(if self.dark { 0.05 } else { 0.035 })
    }

    /// Buttons and fields on the rail: a quiet control fill.
    fn button(&self) -> Color {
        self.th.tokens.control
    }

    fn tk(&self) -> &wex_core::design::Tokens {
        &self.th.tokens
    }

    /// A section's label: semibold, in the text colour.
    fn section(&self) -> TextStyle {
        self.t(13.5, Weight::SemiBold)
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
        let account = super::account::get().map(|a| a.subtitle.clone()).unwrap_or_else(|| tr("Local account").into());
        let Some(sw) = self.sw(hwnd) else { return };
        let now = mat::now();
        // Hover: the old target settles as the new one lifts.
        if sw.shown_hover != sw.hover {
            let (secs, ease, out) = mat::hover_motion(anim);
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
            p.fill_rect(full, wex_win::calm::window_tint(l.tk()));
        } else {
            p.fill_rect(full, l.chrome());
        }
        mat::shadow(p, f.panel, PANEL_R, l.dark, 0.8);
        p.fill_round(f.panel, PANEL_R, wex_win::calm::panel_tint(l.tk(), l.panel()));
        p.stroke_round(f.panel.inset(0.5, 0.5), PANEL_R - 0.5, l.th.tokens.stroke, 1.0);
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
    paint_themes(p, sw, l);
    paint_groups(p, sw, l);
    paint_links(p, sw, l);
    paint_edit_config(p, sw, l);
    paint_crashes(p, sw, l);
    paint_compat(p, sw, l);
    paint_edges(p, sw, l);
    if sw.searching() && sw.groups.is_empty() && sw.links.is_empty() {
        let r = Rect::new(f.content.x, f.content.y + 40.0, f.content.w, 40.0);
        let text = tr_fmt("No settings match \u{201C}{query}\u{201D}", &[("query", &sw.query())]);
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
    let rr = wex_core::design::shape::CARD;
    p.fill_round(r, rr, l.button());
    p.stroke_round(r.inset(0.5, 0.5), rr - 0.5, l.tk().control_stroke, 1.0);
    state(p, r, rr, m.on_surface, k, pressed(sw, Hit::Account));
    let av = Rect::new(r.x + 12.0, r.y + 12.0, 40.0, 40.0);
    match &sw.avatar {
        Some(b) => p.bitmap(b, av, 1.0),
        None => {
            p.fill_circle(av.x + 20.0, av.y + 20.0, 20.0, wex_win::calm::accent_veil(l.tk()));
            let initial: String = l.user.chars().next().map(|c| c.to_uppercase().collect()).unwrap_or_default();
            p.text(&initial, av, &l.t(17.0, Weight::SemiBold).align(Align::Center), wex_win::calm::on_accent_veil(l.tk()));
        }
    }
    let tx = av.right() + 12.0;
    let tw = (r.right() - 36.0 - tx).max(0.0);
    p.text(&l.user, Rect::new(tx, r.y + 12.0, tw, 22.0), &l.t(14.0, Weight::SemiBold), m.on_surface);
    p.text(&l.account, Rect::new(tx, r.y + 33.0, tw, 18.0), &l.t(12.0, Weight::Normal), m.on_surface_variant);
    p.text(&sym(symbols::CHEVRON_RIGHT), Rect::new(r.right() - 34.0, r.y, 24.0, r.h), &mat::sym(20.0), m.on_surface_variant);
}

fn paint_search(p: &mut Painter, sw: &mut SettingsWindow, l: &Look) {
    let m = l.m;
    let r = sw.frame.search;
    let focused = sw.focus == Focus::Search && sw.focused;
    let k = lift(sw, Hit::Search, l.now);
    wex_win::calm::field(p, r, r.h / 2.0, focused, k > 0.5, l.tk());
    p.text(&sym(symbols::SEARCH), Rect::new(r.x + 12.0, r.y, 24.0, r.h), &mat::sym(20.0), m.on_surface_variant);
    let field = Rect::new(r.x + 36.0, r.y, r.w - 36.0 - if sw.searching() { 36.0 } else { 8.0 }, r.h);
    let caret = sw.caret_on;
    sw.search.paint_text(p, field, l.th, focused, caret);
    if sw.searching() {
        let c = Rect::new(r.right() - 38.0, r.y + 6.0, 32.0, 32.0);
        let kc = lift(sw, Hit::SearchClear, l.now);
        state(p, c, wex_core::design::shape::SMALL, m.on_surface, kc, pressed(sw, Hit::SearchClear));
        p.text(&sym(symbols::CLOSE), c, &mat::sym(18.0), m.on_surface_variant);
    }
}

fn paint_nav(p: &mut Painter, sw: &SettingsWindow, l: &Look) {
    let m = l.m;
    let f = &sw.frame;
    let current = PAGES.iter().position(|p| p.id == sw.page).unwrap_or(0);
    // The chosen page's veil, with its accent bar, slides to it.
    if !sw.searching() {
        let at = sw.tweens.get(RAIL, l.now, current as f32);
        let (a, b) = (at.floor() as usize, (at.ceil() as usize).min(f.nav.len().saturating_sub(1)));
        if let (Some(ra), Some(rb)) = (f.nav.get(a), f.nav.get(b)) {
            let y = mat::lerp(ra.y, rb.y, at - at.floor());
            wex_win::calm::nav_back(p, Rect::new(ra.x, y, ra.w, ra.h), true, wex_win::calm::State::default(), l.tk());
        }
    }
    for (i, (page, r)) in PAGES.iter().zip(&f.nav).enumerate() {
        let on = i == current && !sw.searching();
        let h = Hit::Nav(i);
        state(p, *r, wex_core::design::shape::CONTROL, m.on_surface, if on { 0.0 } else { lift(sw, h, l.now) }, pressed(sw, h));
        // Each page's symbol in its own colour, on nothing.
        let t = l.tint(page.tint);
        let c = Rect::new(r.x + 12.0, r.y, 24.0, r.h);
        let style = if on { mat::sym_filled(19.0) } else { mat::sym(19.0) };
        p.text(&sym(page.icon), c, &style, t.fill);
        let (fg, w) = if on { (m.on_surface, Weight::SemiBold) } else { (m.on_surface, Weight::Normal) };
        p.text(tr(page.title), Rect::new(r.x + 46.0, r.y, r.w - 54.0, r.h), &l.t(13.5, w), fg);
    }
}

/// Back, the breadcrumbs and the window buttons.
fn paint_top(p: &mut Painter, sw: &SettingsWindow, l: &Look) {
    let m = l.m;
    let f = &sw.frame;
    let can_back = !sw.history.is_empty() || sw.searching();
    let k = if can_back { lift(sw, Hit::Back, l.now) } else { 0.0 };
    state(p, f.back, wex_core::design::shape::SMALL, m.on_surface, k, pressed(sw, Hit::Back));
    p.text(&sym(symbols::ARROW_BACK), f.back, &mat::sym(20.0), if can_back { m.on_surface } else { m.on_surface.with_alpha(0.38) });
    let x = f.back.right() + 14.0;
    let base = l.t(14.0, Weight::Normal);
    let w1 = 62.0;
    p.text(tr("Settings"), Rect::new(x, f.back.y, w1, f.back.h), &base, m.on_surface_variant);
    p.text(&sym(symbols::CHEVRON_RIGHT), Rect::new(x + w1, f.back.y, 20.0, f.back.h), &mat::sym(16.0), m.on_surface_variant);
    p.text(&sw.title(), Rect::new(x + w1 + 22.0, f.back.y, 260.0, f.back.h), &l.t(14.0, Weight::Medium), m.on_surface);
    let zoomed = unsafe { windows::Win32::UI::WindowsAndMessaging::IsZoomed(sw.hwnd).as_bool() };
    let syms = [symbols::MINIMIZE, if zoomed { symbols::FILTER_NONE } else { symbols::CROP_SQUARE }, symbols::CLOSE];
    for (k, r) in f.caption.iter().enumerate() {
        let h = Hit::Caption(k);
        let v = lift(sw, h, l.now).clamp(0.0, 1.0);
        let close = k == 2;
        let rest = if sw.focused { m.on_surface } else { m.on_surface_variant };
        let rr = wex_core::design::shape::SMALL;
        let fg = if close {
            p.fill_round(*r, rr, l.tk().critical.with_alpha(v));
            rest.mix(m.on_error, v)
        } else {
            state(p, *r, rr, m.on_surface, v, pressed(sw, h));
            rest
        };
        p.text(&sym(syms[k]), *r, &mat::sym(18.0), fg);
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
        (tr_fmt("Hello, {name}", &[("name", &l.first)]), tr("Here is your PC at a glance.").to_owned())
    } else if sw.searching() {
        let n = sw.layout.rows.len() + sw.links.len();
        let found = if n == 1 { tr("1 result for \u{201C}{query}\u{201D}") } else { tr("{n} results for \u{201C}{query}\u{201D}") };
        (tr("Search results").to_owned(), wex_core::i18n::fill(found, &[("n", &n), ("query", &sw.query())]))
    } else {
        let pg = model::page(sw.page);
        (tr(pg.title).to_owned(), tr(pg.subtitle).to_owned())
    };
    let title_w = if home { (f.mode[0].x - r.x - 16.0).max(0.0) } else { r.w };
    p.text(&title, Rect::new(r.x, r.y, title_w, 44.0), &l.t(28.0, Weight::SemiBold), m.on_surface.with_alpha(e.max(0.3)));
    p.text(&sub, Rect::new(r.x + 2.0, r.y + 46.0, title_w, 20.0), &l.t(13.5, Weight::Normal), m.on_surface_variant);
    if !home {
        return;
    }
    let mode = l.value(&model::MODE).map(|v| v.as_str().to_owned()).unwrap_or_default();
    let items = [
        ("light", tr("Light"), symbols::LIGHT_MODE),
        ("dark", tr("Dark"), symbols::DARK_MODE),
        ("auto", tr("Auto"), symbols::AUTO_AWESOME),
    ];
    for (k, (v, label, icon)) in items.iter().enumerate() {
        let r = f.mode[k];
        let on = mode == *v;
        let h = Hit::Mode(k);
        let st = wex_win::calm::State::new(lift(sw, h, l.now) > 0.5, pressed(sw, h));
        let fg = wex_win::calm::option_back(p, r, on, st, l.tk());
        let style = if on { mat::sym_filled(17.0) } else { mat::sym(17.0) };
        p.text(&sym(*icon), Rect::new(r.x + 12.0, r.y, 20.0, r.h), &style, fg);
        p.text(label, Rect::new(r.x + 36.0, r.y, r.w - 40.0, r.h), &l.t(13.5, Weight::Medium), fg);
    }
}

/// A calm switch, 40 by 20 in the middle of `r`: `k` 0 off, 1 on (in
/// between while it slides).
fn switch(p: &mut Painter, l: &Look, r: Rect, k: f32, hover: f32, enabled: bool) {
    let tk = l.tk();
    let k = k.clamp(0.0, 1.0);
    let a = if enabled { 1.0 } else { 0.38 };
    let hv = if enabled { hover.clamp(0.0, 1.0) } else { 0.0 };
    let (w, h) = (40.0f32.min(r.w), 20.0f32.min(r.h));
    let t = Rect::new(r.right() - w - (r.w - w) / 2.0, r.y + (r.h - h) / 2.0, w, h);
    let off_fill = tk.control.mix(tk.control_hover, hv);
    let on_fill = tk.accent.mix(tk.accent_hover, hv);
    p.fill_round(t, h / 2.0, off_fill.mix(on_fill, k).with_alpha(a));
    if k < 1.0 {
        p.stroke_round(t.inset(0.5, 0.5), h / 2.0 - 0.5, tk.text_secondary.with_alpha((1.0 - k) * a), 1.0);
    }
    let d = mat::lerp(12.0, 14.0, k) + 2.0 * hv;
    let cx = mat::lerp(t.x + h / 2.0, t.right() - h / 2.0, k);
    let cy = t.y + h / 2.0;
    p.fill_circle(cx, cy, d / 2.0, tk.text_secondary.mix(tk.text_on_accent, k).with_alpha(a));
}

fn paint_home(p: &mut Painter, sw: &SettingsWindow, l: &Look) {
    let h = sw.home.clone();
    let info = &sw.info;
    let clip = sw.frame.content;
    if h.welcome.h > 0.0 {
        let e = enter(sw, l, 0);
        let mut r = sw.place(h.welcome);
        r.y += 18.0 * (1.0 - e);
        if r.bottom() >= clip.y && r.y <= clip.bottom() {
            let area = Rect::new(r.x - 12.0, r.y - 12.0, r.w + 24.0, r.h + 24.0);
            faded(p, area, e, |p| paint_welcome(p, sw, l, r));
        }
    }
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
                p.fill_round(r2, wex_core::design::shape::CARD + 2.0, l.card());
                state(p, r2, wex_core::design::shape::CARD + 2.0, l.m.on_surface, k, pressed(sw, Hit::Update));
                let mark = Rect::new(r2.x + 20.0, r2.y + 20.0, 40.0, 40.0);
                p.fill_round(mark, wex_core::design::shape::CONTROL, t.container);
                p.text(&sym(symbols::SYNC), mark, &mat::sym(21.0), t.on_container);
                p.text(
                    tr("Windows Update"),
                    Rect::new(r2.x + 20.0, r2.bottom() - 56.0, r2.w - 40.0, 24.0),
                    &l.t(15.0, Weight::SemiBold),
                    l.m.on_surface,
                );
                p.text(
                    tr("Check for updates"),
                    Rect::new(r2.x + 20.0, r2.bottom() - 32.0, r2.w - 40.0, 18.0),
                    &l.t(12.5, Weight::Normal),
                    l.m.on_surface_variant,
                );
            }
            2..=5 => paint_tile(p, sw, l, i - 2, r, info),
            6 => paint_color(p, sw, l, r),
            _ => paint_wifi(p, sw, l, r),
        });
    }
}

/// The welcome card: hello, the keys to start with, and the way back.
fn paint_welcome(p: &mut Painter, sw: &SettingsWindow, l: &Look, r: Rect) {
    let m = l.m;
    let t = l.tint(model::tint::BLUE);
    let radius = wex_core::design::shape::CARD + 2.0;
    p.fill_round(r, radius, t.container.with_alpha(0.55));
    p.stroke_round(r.inset(0.5, 0.5), radius - 0.5, t.fill.with_alpha(0.35), 1.0);
    let x = r.x + 22.0;
    p.text(&sym(symbols::AUTO_AWESOME), Rect::new(x, r.y + 18.0, 26.0, 28.0), &mat::sym_filled(22.0), t.fill);
    p.text(tr("Welcome to wexplorer"), Rect::new(x + 34.0, r.y + 18.0, r.w - 80.0, 28.0), &l.t(19.0, Weight::SemiBold), m.on_surface);
    p.text(
        tr("A few keys to start with. Everything here can be changed in these settings."),
        Rect::new(x, r.y + 48.0, r.w - 44.0, 20.0),
        &l.t(12.5, Weight::Normal),
        m.on_surface_variant,
    );
    // Shift the content-space rects by the card's entrance offset.
    let home = sw.place(sw.home.welcome);
    let (dx, dy) = (r.x - home.x, r.y - home.y);
    let shift = |b: Rect| {
        let b = sw.place(b);
        Rect::new(b.x + dx, b.y + dy, b.w, b.h)
    };
    let key_font = l.t(12.5, Weight::SemiBold);
    let what_font = l.t(12.5, Weight::Normal);
    for ((keys, what), k) in model::WELCOME_KEYS.iter().zip(model::welcome_keys(sw.home.welcome)) {
        let k = shift(k);
        p.fill_round(k, k.h / 2.0, l.card());
        let kw = (p.gfx.measure(keys, &key_font).0 + 20.0).min(k.w * 0.55);
        let cap = Rect::new(k.x + 4.0, k.y + 4.0, kw, k.h - 8.0);
        p.fill_round(cap, cap.h / 2.0, t.container);
        p.text(keys, cap, &key_font.clone().align(Align::Center), t.on_container);
        p.text(tr(what), Rect::new(cap.right() + 10.0, k.y, k.right() - cap.right() - 16.0, k.h), &what_font, m.on_surface);
    }
    let font = wex_win::calm::label(&l.family, 13.0);
    let [b0, b1] = model::welcome_buttons(sw.home.welcome);
    for (k, (b, text, kind)) in [
        (shift(b0), tr("Got it"), wex_win::calm::Kind::Primary),
        (shift(b1), tr("Switch to Windows Explorer"), wex_win::calm::Kind::Secondary),
    ]
    .into_iter()
    .enumerate()
    {
        let st = wex_win::calm::State::new(lift(sw, Hit::Welcome(k), l.now) > 0.5, pressed(sw, Hit::Welcome(k)));
        wex_win::calm::button(p, b, text, &font, kind, st, l.tk());
    }
}

fn paint_device(p: &mut Painter, sw: &SettingsWindow, l: &Look, r: Rect, info: &super::settings::DeviceInfo) {
    let m = l.m;
    p.fill_round(r, wex_core::design::shape::CARD + 2.0, l.card());
    let fg = m.on_surface;
    let x = r.x + 22.0;
    let text_w = if r.w > 460.0 { r.w * 0.55 } else { r.w - 44.0 };
    p.text(&sym(symbols::LAPTOP), Rect::new(x, r.y + 16.0, 18.0, 20.0), &mat::sym(16.0), m.on_surface_variant);
    p.text(tr("This device"), Rect::new(x + 24.0, r.y + 16.0, text_w, 20.0), &l.t(12.5, Weight::Medium), m.on_surface_variant);
    let name = if info.model.is_empty() { &info.computer } else { &info.model };
    p.text(name, Rect::new(x, r.y + 38.0, text_w, 32.0), &l.t(22.0, Weight::SemiBold), fg);
    let line = if info.model.is_empty() || info.computer.is_empty() {
        info.windows.clone()
    } else {
        format!("{} · {}", info.computer, info.windows)
    };
    p.text(&line, Rect::new(x, r.y + 70.0, text_w, 18.0), &l.t(12.0, Weight::Normal), m.on_surface_variant);
    let [b0, b1] = device_buttons(sw.home.device);
    let o = Rect::new(r.x - sw.place(sw.home.device).x, r.y - sw.place(sw.home.device).y, 0.0, 0.0);
    let shift = |b: Rect| Rect::new(sw.place(b).x + o.x, sw.place(b).y + o.y, b.w, b.h);
    let (b0, b1) = (shift(b0), shift(b1));
    let font = wex_win::calm::label(&l.family, 13.0);
    for (k, (b, text, kind)) in
        [(b0, tr("Rename"), wex_win::calm::Kind::Primary), (b1, tr("System info"), wex_win::calm::Kind::Secondary)].into_iter().enumerate()
    {
        let st = wex_win::calm::State::new(lift(sw, Hit::Device(k), l.now) > 0.5, pressed(sw, Hit::Device(k)));
        wex_win::calm::button(p, b, text, &font, kind, st, l.tk());
    }
    // A little picture of a laptop, in the scheme's colours.
    if r.w > 460.0 {
        let sw_w = (r.w * 0.32).min(170.0);
        let screen = Rect::new(r.right() - 28.0 - sw_w, r.y + 20.0, sw_w, sw_w * 0.6);
        p.fill_round(screen, 12.0, m.primary);
        let sun = l.tint(model::tint::YELLOW);
        p.fill_circle(screen.right() - 26.0, screen.y + 24.0, 14.0, sun.fill);
        let hill = Rect::new(screen.x + screen.w * 0.25, screen.y + screen.h * 0.45, screen.w * 0.9, screen.h * 0.9);
        if p.push_round_clip(screen, 12.0, 1.0) {
            p.fill_circle(hill.x + hill.w / 2.0, hill.y + hill.h / 2.0, hill.w / 2.0, m.on_primary.with_alpha(0.35));
            p.pop_layer();
        }
        let pill = Rect::new(screen.x + 12.0, screen.bottom() - 34.0, screen.w * 0.45, 22.0);
        p.fill_round(pill, 11.0, l.tint(model::tint::RED).fill);
        p.fill_round(Rect::new(screen.x - 12.0, screen.bottom() + 8.0, screen.w + 24.0, 10.0), 5.0, m.on_surface_variant.with_alpha(0.6));
    }
}

fn paint_tile(p: &mut Painter, sw: &SettingsWindow, l: &Look, i: usize, r: Rect, info: &super::settings::DeviceInfo) {
    let tints = [model::tint::YELLOW, model::tint::RED, model::tint::TEAL, model::tint::ORANGE];
    let labels = [tr("Display"), tr("Sound"), tr("Battery"), tr("Storage")];
    let icons = [symbols::MONITOR, symbols::VOLUME_UP, symbols::BATTERY_FULL, symbols::STORAGE];
    let t = l.tint(tints[i]);
    let h = Hit::Tile(i);
    let k = lift(sw, h, l.now);
    let r2 = mat::scaled(r, 1.0 + 0.025 * k.clamp(0.0, 1.0));
    p.fill_round(r2, wex_core::design::shape::CARD + 2.0, l.card());
    state(p, r2, wex_core::design::shape::CARD + 2.0, l.m.on_surface, k, pressed(sw, h));
    // Colour only on the small square.
    let c = Rect::new(r2.x + 16.0, r2.y + 16.0, 36.0, 36.0);
    p.fill_round(c, wex_core::design::shape::CONTROL, t.container);
    p.text(&sym(icons[i]), c, &mat::sym(19.0), t.on_container);
    p.text(&sym(symbols::ARROW_OUTWARD), Rect::new(r2.right() - 40.0, r2.y + 16.0, 24.0, 24.0), &mat::sym(18.0), l.m.on_surface_variant);
    let (value, detail) = &info.tiles[i];
    let label = if detail.is_empty() { labels[i].to_owned() } else { format!("{} · {detail}", labels[i]) };
    p.text(&label, Rect::new(r2.x + 16.0, r2.bottom() - 52.0, r2.w - 32.0, 18.0), &l.t(12.0, Weight::Normal), l.m.on_surface_variant);
    p.text(value, Rect::new(r2.x + 16.0, r2.bottom() - 34.0, r2.w - 32.0, 24.0), &l.t(17.0, Weight::SemiBold), l.m.on_surface);
    if i == 3 && info.storage > 0.0 {
        let bar = Rect::new(r2.x + 64.0, r2.y + 30.0, (r2.w - 120.0).max(0.0), 8.0);
        if bar.w > 20.0 {
            wex_win::calm::bar(p, Rect::new(bar.x, bar.y + 1.0, bar.w, 6.0), info.storage.clamp(0.02, 1.0), Some(t.fill), l.tk());
        }
    }
}

fn paint_color(p: &mut Painter, sw: &SettingsWindow, l: &Look, r: Rect) {
    let m = l.m;
    p.fill_round(r, wex_core::design::shape::CARD + 2.0, l.card());
    let sub = match l.seed {
        Some(0) => tr("Pulled from your wallpaper"),
        Some(_) => tr("A colour of your choice"),
        None => tr("From Windows' accent colour"),
    };
    let tw = (seed_rects(sw.home.color)[0].x - sw.home.color.x - 32.0).max(80.0);
    p.text(tr("Dynamic colour"), Rect::new(r.x + 20.0, r.y + 16.0, tw, 22.0), &l.t(14.5, Weight::SemiBold), m.on_surface);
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
            p.fill_circle(cx, cy, rad + 5.0, l.tk().accent);
            p.fill_circle(cx, cy, rad + 2.5, l.card());
        }
        let fill =
            if k == 0 { l.tk().group_hover.mix(l.tk().accent, 0.25) } else { Color::parse(model::SEEDS[k - 1].1).unwrap_or(m.primary) };
        p.fill_circle(cx, cy, rad, fill);
        let on = if k == 0 {
            m.on_surface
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
    p.fill_round(c, wex_core::design::shape::CONTROL, wex_win::calm::accent_veil(l.tk()));
    p.text(
        &sym(if *on == Some(false) { symbols::WIFI_OFF } else { symbols::WIFI }),
        c,
        &mat::sym(20.0),
        wex_win::calm::on_accent_veil(l.tk()),
    );
    let tx = c.right() + 12.0;
    let tw = (r.right() - 84.0 - tx).max(0.0);
    let sub = match on {
        None => tr("No Wi-Fi adapter").to_owned(),
        Some(false) => tr("Off").to_owned(),
        Some(true) if net.is_empty() => tr("Not connected").to_owned(),
        Some(true) => net.clone(),
    };
    p.text("Wi-Fi", Rect::new(tx, r.y + 18.0, tw, 20.0), &l.t(14.5, Weight::SemiBold), m.on_surface);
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
            p.text(&g.title, t, &l.section(), m.on_surface);
            let mut first = true;
            for (i, row) in sw.layout.rows.iter().enumerate().filter(|(_, r)| r.group == gi) {
                let mut rr = sw.place(row.rect);
                rr.y += dy;
                if !first {
                    p.line(rr.x + 8.0, rr.y, rr.right() - 8.0, rr.y, l.tk().divider, 1.0);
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
        state(p, rr, wex_core::design::shape::CONTROL, m.on_surface, lift(sw, h, l.now) * 0.6, false);
    }
    p.text(tr(s.title), Rect::new(text.x, text.y + 12.0, text.w, 22.0), &l.t(14.5, Weight::Normal), m.on_surface);
    p.text(tr(s.help), Rect::new(text.x, text.y + 34.0, text.w, 18.0), &l.t(12.5, Weight::Normal), m.on_surface_variant);
    let v = l.value(s);
    let c = at(row.control);
    if sw.explicit.has(&s.path()) {
        // Back to the default.
        let r = at(row.reset);
        let hk = Hit::Reset(i);
        let st = wex_win::calm::State::new(lift(sw, hk, l.now) > 0.5, pressed(sw, hk));
        let fg = wex_win::calm::option_back(p, r, false, st, l.tk());
        p.text(&sym(symbols::UNDO), r, &mat::sym(16.0).align(Align::Center), fg);
    }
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
                let st = wex_win::calm::State::new(lift(sw, hk, l.now) > 0.5, pressed(sw, hk));
                let fg = wex_win::calm::option_back(p, r, on, st, l.tk());
                let mut x = r.x + 16.0;
                if on {
                    p.text(&sym(symbols::CHECK), Rect::new(x - 2.0, r.y, 18.0, r.h), &mat::sym(16.0), fg);
                    x += 18.0;
                } else {
                    x += 9.0;
                }
                p.text(
                    wex_core::settings::option_label(s, o),
                    Rect::new(x, r.y, (r.right() - x - 8.0).max(0.0), r.h),
                    &l.t(13.0, Weight::Medium),
                    fg,
                );
            }
        }
        Control::Color(opts) => {
            let cur = v.as_ref().map(|v| v.as_str().to_owned()).unwrap_or_default();
            let chosen = model::swatch_index(opts, &cur);
            let pop = sw.tweens.get(value_key(s), l.now, 1.0).clamp(0.0, 1.2);
            for (k, (o, chip)) in opts.iter().zip(&row.chips).enumerate() {
                let on = k == chosen;
                let hk = Hit::Chip(i, k);
                let r = at(*chip);
                let hover = lift(sw, hk, l.now).clamp(0.0, 1.0);
                let Some(col) = Color::parse(o.0) else {
                    // "Automatic": a chip like a choice's.
                    let st = wex_win::calm::State::new(hover > 0.5, pressed(sw, hk));
                    let fg = wex_win::calm::option_back(p, r, on, st, l.tk());
                    p.text(
                        wex_core::settings::option_label(s, o),
                        Rect::new(r.x, r.y, r.w, r.h),
                        &l.t(13.0, Weight::Medium).align(Align::Center),
                        fg,
                    );
                    continue;
                };
                let (cx, cy) = (r.x + r.w / 2.0, r.y + r.h / 2.0);
                let full = r.h / 2.0;
                if on {
                    p.arc(cx, cy, full - 1.0, 0.0, 360.0, m.on_surface, 2.0);
                } else if hover > 0.0 {
                    p.arc(cx, cy, full - 1.0, 0.0, 360.0, m.on_surface_variant.with_alpha(0.5 * hover), 1.5);
                }
                let dot = if on { (full - 5.0) * (0.92 + 0.08 * pop) } else { full - 3.0 - (1.0 - hover) };
                p.fill_circle(cx, cy, dot, col);
                // White on a light card, black on a dark one: an edge keeps it visible.
                p.arc(cx, cy, dot, 0.0, 360.0, l.tk().control_stroke, 1.0);
                if on {
                    let ink = if col.luminance() > 0.4 { Color::BLACK } else { Color::WHITE };
                    p.text(&sym(symbols::CHECK), r, &mat::sym(16.0).align(Align::Center), ink);
                }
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
                    wex_win::calm::hint(p, bubble, &label, &l.t(12.5, Weight::Medium).align(Align::Center));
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
            wex_win::calm::field(p, c, wex_core::design::shape::CONTROL, editing && sw.focused, k > 0.5, l.tk());
            let inner = Rect::new(c.x + 4.0, c.y, c.w - 8.0, c.h);
            if editing {
                // Drawn by its text box (painted after: see paint_focus).
            } else {
                let value = v.as_ref().map(|v| v.as_str().to_owned()).unwrap_or_default();
                let (t, col) = if value.is_empty() {
                    (tr(placeholder).to_owned(), m.on_surface_variant.with_alpha(0.7))
                } else {
                    (value, m.on_surface)
                };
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
            p.text(tr("Windows settings"), Rect::new(r.x + 4.0, r.y - 30.0, 300.0, 22.0), &l.section(), m.on_surface);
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
            p.fill_round(c, wex_core::design::shape::CONTROL, t.container);
            p.text(&sym(link.icon), c, &mat::sym(20.0), t.on_container);
            let tx = c.right() + 14.0;
            let tw = (r2.right() - 44.0 - tx).max(0.0);
            p.text(tr(link.title), Rect::new(tx, r2.y + r2.h / 2.0 - 22.0, tw, 22.0), &l.t(14.5, Weight::Medium), m.on_surface);
            p.text(tr(link.help), Rect::new(tx, r2.y + r2.h / 2.0 + 1.0, tw, 18.0), &l.t(12.5, Weight::Normal), m.on_surface_variant);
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
    let st = wex_win::calm::State::new(lift(sw, h, l.now) > 0.5, pressed(sw, h));
    let font = wex_win::calm::label(&l.family, 13.0);
    wex_win::calm::button_with(p, r, symbols::CODE, tr("Edit config.toml"), &font, wex_win::calm::Kind::Secondary, st, l.tk());
    let _ = m;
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
    p.text(tr("Crash reports"), Rect::new(card.x + 4.0, card.y - 30.0, card.w, 24.0), &l.section(), m.on_surface);
    p.fill_round(card, wex_core::design::shape::CARD + 2.0, l.card());
    let none = sw.crashes.is_empty();
    let (icon, tone) = if none { (symbols::CHECK_CIRCLE, l.tk().success) } else { (symbols::ERROR, l.tk().critical) };
    p.fill_round(Rect::new(card.x + 20.0, card.y + 18.0, 40.0, 40.0), wex_core::design::shape::CONTROL, tone.with_alpha(0.14));
    p.text(&sym(icon), Rect::new(card.x + 20.0, card.y + 18.0, 40.0, 40.0), &mat::sym(22.0).align(Align::Center), tone);
    let head = if none { tr("Everything has run without crashing").to_string() } else { tr("Something crashed").to_string() };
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
        p.line(row.x, row.y, row.right(), row.y, l.tk().divider, 1.0);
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
        let st = wex_win::calm::State::new(lift(sw, h, l.now) > 0.5, pressed(sw, h));
        let font = wex_win::calm::label(&l.family, 13.0);
        wex_win::calm::button_with(p, r, icons[k], tr(CRASH_BUTTONS[k]), &font, wex_win::calm::Kind::Secondary, st, l.tk());
    }
}

/// The Windows compatibility page (M26): each feature built on an
/// undocumented part of Windows, whether it works, and if not why and what
/// to do instead.
fn paint_compat(p: &mut Painter, sw: &SettingsWindow, l: &Look) {
    use super::settings::{compat_row, compat_summary};
    use wex_core::guard::Status;
    if sw.compat_card.h <= 0.0 {
        return;
    }
    let m = l.m;
    let card = sw.place(sw.compat_card);
    let clip = sw.frame.content;
    if card.bottom() < clip.y - 40.0 || card.y > clip.bottom() {
        return;
    }
    p.text(tr("Checked at start"), Rect::new(card.x + 4.0, card.y - 30.0, card.w, 24.0), &l.section(), m.on_surface);
    p.fill_round(card, wex_core::design::shape::CARD + 2.0, l.card());
    let (all_fine, summary) = compat_summary(&sw.compat);
    let (icon, tone) = if all_fine { (symbols::CHECK_CIRCLE, l.tk().success) } else { (symbols::WARNING, l.tk().caution) };
    p.fill_round(Rect::new(card.x + 20.0, card.y + 18.0, 40.0, 40.0), wex_core::design::shape::CONTROL, tone.with_alpha(0.14));
    p.text(&sym(icon), Rect::new(card.x + 20.0, card.y + 18.0, 40.0, 40.0), &mat::sym(22.0).align(Align::Center), tone);
    let head = if all_fine { tr("Everything wexplorer relies on answers as it should") } else { tr("A Windows update changed something") };
    p.text(head, Rect::new(card.x + 74.0, card.y + 16.0, card.w - 96.0, 22.0), &l.t(14.5, Weight::Medium), m.on_surface);
    p.text(&summary, Rect::new(card.x + 74.0, card.y + 38.0, card.w - 96.0, 20.0), &l.t(12.5, Weight::Normal), m.on_surface_variant);
    for (k, (g, s)) in sw.compat.iter().enumerate() {
        let row = sw.place(compat_row(sw.compat_card, k));
        if row.bottom() < clip.y || row.y > clip.bottom() {
            continue;
        }
        p.line(row.x, row.y, row.right(), row.y, l.tk().divider, 1.0);
        let chip_w = 104.0;
        let (label, tone) = match s {
            Status::Working(_) => (tr("Working"), l.tk().success),
            Status::Hidden { .. } => (tr("Turned off"), l.tk().caution),
            Status::Untested => (tr("Not checked"), m.on_surface_variant),
        };
        let chip = Rect::new(row.right() - chip_w, row.y + 12.0, chip_w, 24.0);
        p.fill_round(chip, 12.0, tone.with_alpha(0.14));
        p.text(label, chip, &l.t(12.0, Weight::Medium).align(Align::Center), tone);
        p.text(g.title(), Rect::new(row.x, row.y + 8.0, row.w - chip_w - 12.0, 22.0), &l.t(13.5, Weight::Medium), m.on_surface);
        let line = match s {
            Status::Hidden { reason, .. } => format!("{reason} {}", g.fallback()),
            other => other.detail().to_owned(),
        };
        p.text(&line, Rect::new(row.x, row.y + 30.0, row.w - chip_w - 12.0, 32.0), &l.t(12.0, Weight::Normal), m.on_surface_variant);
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
    p.text(tr("Monitors"), Rect::new(card.x + 4.0, card.y - 30.0, card.w, 24.0), &l.section(), m.on_surface);
    p.fill_round(card, wex_core::design::shape::CARD + 2.0, l.card());
    let help = if sw.monitors.len() > 1 {
        tr("Each monitor's taskbar can have its own edge, style, clock and search")
    } else {
        tr("One monitor: its taskbar follows the settings above")
    };
    p.text(
        tr("Taskbar on each monitor"),
        Rect::new(card.x + 22.0, card.y + 14.0, card.w - 44.0, 22.0),
        &l.t(14.5, Weight::Medium),
        m.on_surface,
    );
    p.text(help, Rect::new(card.x + 22.0, card.y + 36.0, card.w - 44.0, 20.0), &l.t(12.5, Weight::Normal), m.on_surface_variant);
    let tc: wex_core::config::TaskbarConfig = l.table.get("taskbar").cloned().and_then(|v| v.try_into().ok()).unwrap_or_default();
    for (i, mon) in sw.monitors.iter().enumerate() {
        let row = sw.place(edge_row(sw.edges_card, &sw.monitors, i));
        p.line(row.x, row.y, row.right(), row.y, l.tk().divider, 1.0);
        if mon.primary {
            p.text(&mon.label, Rect::new(row.x, row.y, row.w * 0.6, row.h), &l.t(13.5, Weight::Normal), m.on_surface);
            p.text(
                tr("Follows the settings above"),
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
        p.text(tr("Edge"), Rect::new(row.x, row.y + line, 80.0, line), &caption, m.on_surface_variant);
        p.text(tr("Style"), Rect::new(row.x, row.y + 2.0 * line, 80.0, line), &caption, m.on_surface_variant);
        // A hidden taskbar's other chips are dimmed.
        let shown = on[TOGGLE_CHIP];
        for (k, c) in chips.into_iter().enumerate() {
            let r = sw.place(c);
            let h = Hit::EdgeChip(i, k);
            let toggle = k >= TOGGLE_CHIP;
            let dim = !shown && k != TOGGLE_CHIP;
            let st = wex_win::calm::State::new(lift(sw, h, l.now) > 0.5, pressed(sw, h)).off(dim);
            let font = l.t(13.0, Weight::Medium).align(Align::Center);
            if toggle {
                wex_win::calm::option(p, r, tr(MON_CHIPS[k]), &font, on[k], st, l.tk());
            } else {
                let fg = wex_win::calm::option_back(p, r, on[k], st, l.tk());
                p.text(tr(MON_CHIPS[k]), r, &font, fg);
            }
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
        Hit::Search => r.h / 2.0 + 3.0,
        Hit::Tile(_) | Hit::Update | Hit::Link(_) => wex_core::design::shape::CARD + 5.0,
        _ => wex_core::design::shape::CONTROL + 3.0,
    };
    let ring = Rect::new(r.x - 3.0, r.y - 3.0, r.w + 6.0, r.h + 6.0);
    p.stroke_round(ring, radius, l.tk().focus, 2.0);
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

/// The Personalization page's Themes card: the look now and each theme as
/// a small picture of a desktop in its colours and shape, to apply with a
/// click, and buttons to open a theme file, save the look as one, and open
/// the Themes folder.
fn paint_themes(p: &mut Painter, sw: &SettingsWindow, l: &Look) {
    use super::settings::{theme_buttons, theme_note_rect, theme_tiles, THEME_BUTTONS};
    if sw.themes_card.h <= 0.0 {
        return;
    }
    let m = l.m;
    let card = sw.place(sw.themes_card);
    let clip = sw.frame.content;
    if card.bottom() < clip.y - 40.0 || card.y > clip.bottom() {
        return;
    }
    p.fill_round(card, wex_core::design::shape::CARD + 2.0, l.card());
    p.text(tr("Themes"), Rect::new(card.x + 20.0, card.y + 16.0, 220.0, 36.0), &l.t(16.0, Weight::Medium), m.on_surface);
    let icons = [symbols::FILE_OPEN, symbols::SAVE, symbols::FOLDER_OPEN];
    for (k, r) in theme_buttons(sw.themes_card).into_iter().enumerate() {
        let r = sw.place(r);
        let hk = Hit::ThemeButton(k);
        let st = wex_win::calm::State::new(lift(sw, hk, l.now) > 0.5, pressed(sw, hk));
        let fg = wex_win::calm::option_back(p, r, false, st, l.tk());
        p.text(&sym(icons[k]), Rect::new(r.x + 12.0, r.y, 20.0, r.h), &mat::sym(16.0), fg);
        p.text(tr(THEME_BUTTONS[k]), Rect::new(r.x + 36.0, r.y, r.w - 42.0, r.h), &l.t(13.0, Weight::Medium), fg);
    }
    let rects = theme_tiles(sw.themes_card, sw.themes.len());
    let tiles = sw.now_tile.iter().chain(sw.themes.iter());
    for (k, (t, r)) in tiles.zip(rects).enumerate() {
        let r = sw.place(r);
        if r.bottom() < clip.y || r.y > clip.bottom() {
            continue;
        }
        let hk = if k == 0 { Hit::None } else { Hit::Theme(k - 1) };
        let hover = if k == 0 { 0.0 } else { lift(sw, hk, l.now).clamp(0.0, 1.0) };
        let pic = Rect::new(r.x, r.y, r.w, r.h - 34.0);
        theme_picture(p, pic, t);
        if t.in_use {
            p.stroke_round(pic.inset(-3.0, -3.0), wex_core::design::shape::CONTROL + 3.0, l.th.tokens.accent, 2.0);
        } else if hover > 0.0 {
            p.stroke_round(
                pic.inset(-3.0, -3.0),
                wex_core::design::shape::CONTROL + 3.0,
                m.on_surface_variant.with_alpha(0.5 * hover),
                1.5,
            );
        }
        let name_r = Rect::new(r.x + 2.0, pic.bottom() + 6.0, r.w - 4.0, 22.0);
        let (name, weight) =
            if k == 0 { (t.entry.file.name.as_str(), Weight::Medium) } else { (t.entry.file.name.as_str(), Weight::Normal) };
        if t.in_use {
            p.text(&sym(symbols::CHECK), Rect::new(name_r.x, name_r.y, 18.0, name_r.h), &mat::sym(16.0), l.th.tokens.text_accent);
            p.text(name, Rect::new(name_r.x + 20.0, name_r.y, name_r.w - 20.0, name_r.h), &l.t(13.0, Weight::Medium), m.on_surface);
        } else {
            p.text(name, name_r, &l.t(13.0, weight), if k == 0 { m.on_surface_variant } else { m.on_surface });
        }
    }
    if !sw.theme_note.is_empty() {
        let r = sw.place(theme_note_rect(sw.themes_card));
        p.text(&sw.theme_note, r, &l.t(12.5, Weight::Normal), m.on_surface_variant);
    }
}

/// A small desktop in a theme's colours and shape: its wallpaper (or what
/// moves there), a window with text and a switch, and the taskbar.
fn theme_picture(p: &mut Painter, r: Rect, t: &super::settings::ThemeTile) {
    let k = &t.tokens;
    // Corners as the theme has them (the painter applies the look in use).
    let own = |radius: f32| radius * t.roundness / wex_win::gfx::roundness().max(0.01);
    let back_top = k.m.primary_container.mix(k.content, 0.25);
    let back_bottom = k.m.tertiary_container.mix(k.content, 0.45);
    p.fill_round_gradient(r, own(wex_core::design::shape::CONTROL), r.y, r.bottom(), back_top, back_bottom);
    if let Some(what) = t.moving {
        let badge = Rect::new(r.right() - 30.0, r.y + 6.0, 24.0, 24.0);
        p.fill_circle(badge.x + 12.0, badge.y + 12.0, 12.0, Color::BLACK.with_alpha(0.25));
        p.text(&sym(symbols::PLAY_ARROW), badge, &mat::sym(16.0).align(Align::Center), Color::WHITE);
        let _ = what;
    }
    // A window.
    let win = Rect::new(r.x + 12.0, r.y + 12.0, (r.w * 0.62).min(120.0), r.h - 48.0);
    p.fill_round(win, own(8.0), k.solid(k.flyout));
    p.stroke_round(win, own(8.0), k.stroke, 1.0);
    let style = TextStyle::new(&t.family, 11.0);
    p.text("Aa", Rect::new(win.x + 8.0, win.y + 4.0, win.w - 16.0, 18.0), &style.weight(Weight::Medium), k.text);
    p.fill_round(Rect::new(win.x + 8.0, win.y + 24.0, win.w * 0.6, 4.0), 2.0, k.text_secondary.with_alpha(0.6));
    p.fill_round(Rect::new(win.x + 8.0, win.y + 32.0, win.w * 0.42, 4.0), 2.0, k.text_secondary.with_alpha(0.4));
    // A switch, on.
    let sw = Rect::new(win.right() - 30.0, win.bottom() - 18.0, 22.0, 12.0);
    p.fill_round(sw, own(6.0), k.accent);
    p.fill_circle(sw.right() - 6.0, sw.y + 6.0, 4.0, k.text_on_accent);
    // The taskbar.
    let bar = Rect::new(r.x + r.w * 0.2, r.bottom() - 24.0, r.w * 0.6, 16.0);
    p.fill_round(bar, own(8.0), k.solid(k.base));
    for i in 0..4 {
        let c = if i == 1 { k.accent } else { k.text_secondary.with_alpha(0.55) };
        p.fill_round(Rect::new(bar.x + 10.0 + i as f32 * 16.0, bar.y + 4.0, 8.0, 8.0), own(2.5), c);
    }
}
