//! Drawing folder windows, in the Material look: a tonal rail with the
//! places, a top bar of round buttons and pills, and the folder in a
//! rounded panel with filter chips, as cards or rows.
//!
//! Only what is on screen is laid out and drawn: the item loop runs over
//! `Layout::visible`, so the cost of a frame does not grow with the size of
//! the folder. Hover and press move with springs, and items rise in when a
//! folder opens; frames are only drawn while something moves.

use std::time::{Duration, Instant};

use windows::Win32::Foundation::HWND;

use wex_core::config::Theme;
use wex_core::files::entry::{civil, format_datetime, group_digits, size_kb, size_short, status_text, UNIX_EPOCH_TICKS};
use wex_core::files::nav::{self, Crumb};
use wex_core::files::view::{HeaderHit, PAD};
use wex_core::files::{Column, Entry, Kind, ViewMode};
use wex_core::material::{Scheme, Tint};
use wex_core::motion::{stagger, Easing};
use wex_core::shape::Shape;
use wex_core::{symbols, Color, Point, Rect};
use wex_win::gfx::{Align, Gfx, Painter, TextStyle, Weight};

use super::fileops;
use super::fm::{breadcrumbs, fm_rename_rect, CmdButton, Focus, FolderWindow, Hit, Press, PreviewContent, NAV_ROW, PANEL_R};
use super::folder::{icon_key, icon_only_key};
use super::mat;
use super::shell::{self, Shell};

/// How long a status message stays.
const STATUS_FOR: Duration = Duration::from_secs(6);
/// How long the items take to rise in.
const ENTER_SECS: f64 = 0.45;

struct Styles {
    family: String,
    text: TextStyle,
    dim: TextStyle,
    right: TextStyle,
    center: TextStyle,
    label: TextStyle,
    mono: TextStyle,
}

impl Styles {
    fn new(th: &Theme) -> Styles {
        let f = &th.font_family;
        let s = th.font_size;
        Styles {
            family: f.clone(),
            text: TextStyle::new(f, s),
            dim: TextStyle::new(f, s - 0.5),
            right: TextStyle::new(f, s - 0.5).align(Align::Trailing),
            center: TextStyle::new(f, s).align(Align::Center),
            label: TextStyle::new(f, s).wrapped().align(Align::Center),
            mono: TextStyle::new("Cascadia Mono", s - 1.0).wrapped(),
        }
    }

    fn t(&self, size: f32, weight: Weight) -> TextStyle {
        mat::text(&self.family, size, weight)
    }
}

/// Everything a frame's drawing shares.
struct Look<'a> {
    th: &'a Theme,
    m: &'a Scheme,
    st: &'a Styles,
    dark: bool,
    now: f64,
    can_paste: bool,
}

impl Look<'_> {
    /// The rail and top bar.
    fn chrome(&self) -> Color {
        self.m.surface_container
    }

    /// The panel the folder sits in.
    fn panel(&self) -> Color {
        if self.dark {
            self.m.surface
        } else {
            self.m.surface_container_lowest
        }
    }

    /// Round buttons on the chrome.
    fn button(&self) -> Color {
        if self.dark {
            self.m.surface_container_high
        } else {
            self.m.surface_container_lowest
        }
    }

    /// A field or card on the panel.
    fn raised(&self) -> Color {
        if self.dark {
            self.m.surface_container_high
        } else {
            self.m.surface_container
        }
    }

    fn tint(&self, key: &str) -> Tint {
        mat::tint_of(&self.th.tokens, key)
    }
}

/// The key a hover animation runs under, for what can be hovered.
pub fn hit_key(h: Hit) -> Option<u32> {
    Some(match h {
        Hit::Item(i) => 100_000 + i as u32,
        Hit::Nav(i) | Hit::NavToggle(i) => 1_000 + i as u32,
        Hit::Cmd(c) => 2_000 + CmdButton::ALL.iter().position(|x| *x == c).unwrap_or(0) as u32,
        Hit::Chip(k) => 3_000 + Kind::ALL.iter().position(|x| *x == k).unwrap_or(0) as u32,
        Hit::ViewSeg(k) => 3_100 + k as u32,
        Hit::Tab(i) | Hit::TabClose(i) => 4_000 + i as u32,
        Hit::Back => 5_001,
        Hit::Forward => 5_002,
        Hit::Up => 5_003,
        Hit::Search => 5_004,
        Hit::Address => 5_005,
        Hit::Caption(k) => 5_010 + k as u32,
        Hit::NavMore => 5_020,
        Hit::Settings => 5_021,
        Hit::Storage => 5_022,
        Hit::NewTab => 5_023,
        Hit::OpCancel => 5_024,
        Hit::ClearSel => 5_025,
        Hit::Crumb(i) => 6_000 + i as u32,
        _ => return None,
    })
}

/// How far hover has gone on `h` (0..1).
fn lift(fw: &FolderWindow, h: Hit, now: f64) -> f32 {
    let still = if fw.hover == h { 1.0 } else { 0.0 };
    hit_key(h).map_or(still, |k| fw.tweens.get(k, now, still)).clamp(0.0, 1.2)
}

/// Where the breadcrumbs go in the address bar.
struct CrumbLayout {
    /// The "more" button for crumbs that did not fit, and the crumb it goes to.
    overflow: Option<(Rect, usize)>,
    /// (crumb index, label rect, separator rect).
    items: Vec<(usize, Rect, Rect)>,
}

const CRUMB_PAD: f32 = 12.0;
const CRUMB_SEP: f32 = 20.0;
const CRUMB_MORE: f32 = 32.0;

fn crumb_layout(gfx: &Gfx, style: &TextStyle, crumbs: &[Crumb], area: Rect) -> CrumbLayout {
    let widths: Vec<f32> = crumbs.iter().map(|c| gfx.measure(&c.label, style).0.ceil() + 2.0 * CRUMB_PAD + CRUMB_SEP).collect();
    let first = nav::fit_crumbs(&widths, area.w - 12.0, CRUMB_MORE);
    let mut x = area.x + 4.0;
    let (y, h) = (area.y + 4.0, area.h - 8.0);
    let mut out = CrumbLayout { overflow: None, items: Vec::new() };
    if first > 0 {
        out.overflow = Some((Rect::new(x, y, CRUMB_MORE - 4.0, h), first - 1));
        x += CRUMB_MORE;
    }
    for (i, w) in widths.iter().enumerate().skip(first) {
        let label = Rect::new(x, y, (w - CRUMB_SEP).min(area.right() - 4.0 - x).max(0.0), h);
        let sep = Rect::new(label.right(), y, CRUMB_SEP, h);
        out.items.push((i, label, sep));
        x += w;
    }
    out
}

fn crumb_style(sh: &Shell) -> TextStyle {
    mat::text(&sh.cfg.theme.font_family, sh.cfg.theme.font_size, Weight::Medium)
}

/// The breadcrumb under `p`, if any (None: the empty part of the address bar).
pub fn crumb_at(sh: &Shell, fw: &FolderWindow, p: Point) -> Option<usize> {
    let t = fw.tab();
    let mut labels = fw.drive_labels.clone();
    let crumbs = breadcrumbs(&t.loc, &mut labels, &t.title);
    let lay = crumb_layout(&sh.gfx, &crumb_style(sh), &crumbs, fw.frame.address);
    if let Some((r, i)) = lay.overflow {
        if r.contains(p) {
            return Some(i);
        }
    }
    lay.items.iter().find(|(_, r, _)| r.contains(p)).map(|(i, _, _)| *i)
}

impl Shell {
    pub fn fm_paint(&mut self, hwnd: HWND) {
        let t0 = Instant::now();
        shell::validate_paint(hwnd);
        let theme = wex_core::access::files_theme(&self.cfg);
        let can_paste = fileops::can_paste();
        let anim = self.animations;
        let Some(fw) = self.fm(hwnd) else { return };
        Shell::fm_want_icons(fw);
        let crumbs = {
            let (loc, title) = (fw.tab().loc.clone(), fw.tab().title.clone());
            breadcrumbs(&loc, &mut fw.drive_labels, &title)
        };
        // Keep an open rename box on its item when the view scrolls or reflows.
        if let Some(key) = fw.rename.as_ref().map(|r| r.key.clone()) {
            let t = fw.tab();
            if let Some(i) = (0..t.shown.len()).find(|&i| t.entry(i).is_some_and(|e| e.key == key)) {
                let r = fm_rename_rect(fw, i);
                if let Some(rn) = &mut fw.rename {
                    rn.rect = r;
                }
            }
        }
        // Hover: the old target settles back as the new one lifts.
        let now = mat::now();
        if fw.shown_hover != fw.hover {
            let (secs, ease, out) =
                if anim { (0.22, Easing::SPRING_FAST, Easing::Standard) } else { (0.0, Easing::Linear, Easing::Linear) };
            if let Some(k) = hit_key(fw.shown_hover) {
                fw.tweens.toward(k, now, 1.0, 0.0, secs, out);
            }
            if let Some(k) = hit_key(fw.hover) {
                fw.tweens.toward(k, now, 0.0, 1.0, secs, ease);
            }
            fw.shown_hover = fw.hover;
        }
        // The selection bar slides in over the chips.
        let selecting = fw.tab().sel.count() > 0;
        if selecting != fw.sel_bar {
            fw.sel_bar = selecting;
            let (from, to) = if selecting { (0.0, 1.0) } else { (1.0, 0.0) };
            let secs = if anim { 0.28 } else { 0.0 };
            fw.tweens.toward(SELBAR, now, from, to, secs, Easing::SPRING_FAST);
        }
        if selecting {
            fw.sel_last = fw.tab().sel.count();
        }
        // A folder's first items rise in.
        let t = fw.tab();
        if t.generation != fw.entered_gen && !t.shown.is_empty() {
            fw.entered_gen = t.generation;
            fw.chip_moved = anim.then_some(now);
        }
        let styles = Styles::new(&theme);
        let look = Look { th: &theme, m: &theme.tokens.m, st: &styles, dark: theme.tokens.dark, now, can_paste };
        let mut surface = fw.surface.clone();
        let result = surface.draw(|p| paint(p, fw, &look, &crumbs));
        let ms = t0.elapsed().as_secs_f64() * 1000.0;
        fw.stats.paints += 1;
        fw.stats.last_paint_ms = ms;
        fw.stats.max_paint_ms = fw.stats.max_paint_ms.max(ms);
        let entering = fw.chip_moved.is_some_and(|t| now - t < ENTER_SECS + 0.6);
        if !entering {
            fw.chip_moved = None;
        }
        if fw.tweens.running(now) || entering {
            shell::invalidate(hwnd);
        }
        if let Err(e) = result {
            self.render_failed("folder window", &e);
        }
    }
}

fn paint(p: &mut Painter, fw: &mut FolderWindow, l: &Look, crumbs: &[Crumb]) {
    let f = fw.frame.clone();
    let h = f.panel.bottom() + super::fm::PANEL_GAP;
    let m = l.m;
    // Tonal over glass: the wallpaper's colours show faintly through the
    // chrome; the panel is solid so the items read.
    p.clear(Color::TRANSPARENT);
    let full = Rect::new(0.0, 0.0, f.w, h);
    if p.backdrop(full, 0.0) {
        p.fill_rect(full, l.chrome().with_alpha(0.86));
    } else {
        p.fill_rect(full, l.chrome());
    }
    mat::shadow(p, f.panel, PANEL_R, l.dark, 0.8);
    p.fill_round(f.panel, PANEL_R, l.panel());
    paint_rail_header(p, fw, l);
    paint_new(p, fw, l);
    paint_nav(p, fw, l);
    paint_storage(p, fw, l);
    paint_caption(p, fw, l);
    paint_tabs(p, fw, l);
    paint_toolbar(p, fw, l, crumbs);
    paint_panel_head(p, fw, l);
    paint_row(p, fw, l);
    if fw.mode == ViewMode::Details {
        paint_header(p, fw, l);
    }
    paint_items(p, fw, l);
    paint_scrollbar(p, fw, l);
    if fw.preview_on && f.preview.w > 0.0 {
        paint_preview(p, fw, l);
    }
    paint_status(p, fw, l);
    paint_op_card(p, fw, l);
    let _ = m;
}

fn pressed(fw: &FolderWindow, h: Hit) -> bool {
    matches!(&fw.press, Some(Press::Button(b)) if *b == h)
}

/// A state layer over `r` for hover (`k`) and press.
fn state(p: &mut Painter, r: Rect, radius: f32, on: Color, k: f32, down: bool) {
    let a = 0.08 * k.clamp(0.0, 1.0) + if down { 0.06 } else { 0.0 };
    if a > 0.0 {
        p.fill_round(r, radius, on.with_alpha(a));
    }
}

/// A round icon button: `fill` (may be transparent) under a state layer.
#[allow(clippy::too_many_arguments)]
fn round_button(p: &mut Painter, fw: &FolderWindow, l: &Look, r: Rect, h: Hit, sym: char, fill: Color, fg: Color, enabled: bool) {
    let k = if enabled { lift(fw, h, l.now) } else { 0.0 };
    let r2 = mat::scaled(r, 1.0 + 0.04 * k);
    p.fill_round(r2, r2.h / 2.0, fill);
    state(p, r2, r2.h / 2.0, l.m.on_surface, k, enabled && pressed(fw, h));
    let c = if enabled { fg } else { fg.with_alpha(0.38) };
    p.text(&sym.to_string(), r2, &mat::sym(20.0), c);
}

/// The app's mark and name over the rail, with settings and options.
fn paint_rail_header(p: &mut Painter, fw: &FolderWindow, l: &Look) {
    let f = &fw.frame;
    let m = l.m;
    let r = f.nav_header;
    let mark = Rect::new(r.x + 18.0, r.y + (r.h - 36.0) / 2.0, 36.0, 36.0);
    p.fill_round(mark, 11.0, m.primary);
    p.text(&symbols::FOLDER.to_string(), mark, &mat::sym_filled(20.0), m.on_primary);
    let name = Rect::new(mark.right() + 12.0, r.y, (f.settings.x - mark.right() - 16.0).max(0.0), r.h);
    p.text("Files", name, &l.st.t(20.0, Weight::Medium), m.on_surface);
    round_button(p, fw, l, f.settings, Hit::Settings, symbols::SETTINGS, Color::TRANSPARENT, m.on_surface_variant, true);
    round_button(p, fw, l, f.nav_more, Hit::NavMore, symbols::MORE_VERT, Color::TRANSPARENT, m.on_surface_variant, true);
}

/// The New button: a tonal FAB at the top of the rail.
fn paint_new(p: &mut Painter, fw: &FolderWindow, l: &Look) {
    let Some(&(_, r)) = fw.frame.cmds.iter().find(|(c, _)| *c == CmdButton::New) else { return };
    let m = l.m;
    let enabled = fw.cmd_enabled(CmdButton::New, l.can_paste);
    let h = Hit::Cmd(CmdButton::New);
    let k = if enabled { lift(fw, h, l.now) } else { 0.0 };
    let r2 = mat::scaled(r, 1.0 + 0.03 * k);
    mat::shadow(p, r2, 16.0, l.dark, 1.0 + k);
    p.fill_round(r2, 16.0, m.primary_container);
    state(p, r2, 16.0, m.on_primary_container, k, pressed(fw, h));
    let fg = if enabled { m.on_primary_container } else { m.on_primary_container.with_alpha(0.38) };
    p.text(&symbols::ADD.to_string(), Rect::new(r2.x + 14.0, r2.y, 26.0, r2.h), &mat::sym(24.0), fg);
    p.text("New", Rect::new(r2.x + 48.0, r2.y, r2.w - 54.0, r2.h), &l.st.t(15.0, Weight::Medium), fg);
}

/// Minimize, maximize/restore and close, as circles.
fn paint_caption(p: &mut Painter, fw: &FolderWindow, l: &Look) {
    let m = l.m;
    let zoomed = unsafe { windows::Win32::UI::WindowsAndMessaging::IsZoomed(fw.hwnd).as_bool() };
    let syms = [symbols::MINIMIZE, if zoomed { symbols::FILTER_NONE } else { symbols::CROP_SQUARE }, symbols::CLOSE];
    for (k, r) in fw.frame.caption.iter().enumerate() {
        let h = Hit::Caption(k);
        let close = k == 2;
        let v = lift(fw, h, l.now);
        let (fill, fg) = if close {
            let fill = m.error_container.mix(m.error, v.clamp(0.0, 1.0));
            (fill, m.on_error_container.mix(m.on_error, v.clamp(0.0, 1.0)))
        } else {
            (l.button(), if fw.focused { m.on_surface } else { m.on_surface_variant })
        };
        let r2 = mat::scaled(*r, 1.0 + 0.05 * v);
        p.fill_round(r2, r2.h / 2.0, fill);
        if !close {
            state(p, r2, r2.h / 2.0, m.on_surface, v, pressed(fw, h));
        }
        p.text(&syms[k].to_string(), r2, &mat::sym(18.0), fg);
    }
}

fn paint_tabs(p: &mut Painter, fw: &FolderWindow, l: &Look) {
    let f = &fw.frame;
    if f.tabs.h <= 0.0 {
        return;
    }
    let m = l.m;
    let n = fw.tabs.len();
    let tw = f.tab_w(n);
    p.push_clip(f.tabs);
    for (i, t) in fw.tabs.list.iter().enumerate() {
        let r = f.tab_rect(i, tw);
        let active = i == fw.tabs.active;
        let k = lift(fw, Hit::Tab(i), l.now);
        if active {
            p.fill_round(r, r.h / 2.0, m.secondary_container);
        } else {
            p.fill_round(r, r.h / 2.0, l.button().with_alpha(0.6));
            state(p, r, r.h / 2.0, m.on_surface, k, pressed(fw, Hit::Tab(i)));
        }
        let fg = if active { m.on_secondary_container } else { m.on_surface_variant };
        let sym = if t.loading { symbols::HOURGLASS_TOP } else { symbols::FOLDER };
        p.text(&sym.to_string(), Rect::new(r.x + 8.0, r.y, 24.0, r.h), &mat::sym_filled(16.0), fg);
        let close = active || k > 0.05;
        let title_w = r.w - 38.0 - if close { 30.0 } else { 8.0 };
        let title = if t.title.is_empty() { "…" } else { t.title.as_str() };
        p.text(title, Rect::new(r.x + 36.0, r.y, title_w.max(0.0), r.h), &l.st.t(13.0, Weight::Medium), fg);
        if close {
            let c = f.tab_close(i, tw);
            if fw.hover == Hit::TabClose(i) {
                p.fill_round(c, c.h / 2.0, fg.with_alpha(if pressed(fw, Hit::TabClose(i)) { 0.18 } else { 0.1 }));
            }
            p.text(&symbols::CLOSE.to_string(), c, &mat::sym(16.0), fg);
        }
    }
    let plus = f.new_tab(n, tw);
    round_button(p, fw, l, plus, Hit::NewTab, symbols::ADD, Color::TRANSPARENT, m.on_surface_variant, true);
    p.pop_clip();
}

fn paint_toolbar(p: &mut Painter, fw: &mut FolderWindow, l: &Look, crumbs: &[Crumb]) {
    let f = fw.frame.clone();
    let m = l.m;
    let (can_back, can_fwd, up) = {
        let t = fw.tab();
        (t.history.can_back(), t.history.can_forward(), nav::parent(&t.loc).is_some())
    };
    for (r, s, enabled, h) in [
        (f.back, symbols::ARROW_BACK, can_back, Hit::Back),
        (f.forward, symbols::ARROW_FORWARD, can_fwd, Hit::Forward),
        (f.up, symbols::ARROW_UPWARD, up, Hit::Up),
    ] {
        round_button(p, fw, l, r, h, s, l.button(), m.on_surface, enabled);
    }
    // The path: crumbs, the current folder in a pill; a text box while editing.
    let focused = fw.focused;
    let (focus, caret) = (fw.focus, fw.caret_on);
    let th = l.th;
    if let Some(a) = &mut fw.address {
        p.fill_round(f.address, f.address.h / 2.0, l.button());
        p.stroke_round(f.address, f.address.h / 2.0, m.primary, 2.0);
        a.paint_text(p, f.address.inset(8.0, 0.0), th, focused && focus == Focus::Address, caret);
    } else {
        let style = mat::text(&l.st.family, th.font_size, Weight::Medium);
        let lay = crumb_layout(p.gfx, &style, crumbs, f.address);
        p.push_clip(f.address);
        if let Some((r, i)) = lay.overflow {
            state(p, r, r.h / 2.0, m.on_surface, lift(fw, Hit::Crumb(i), l.now), false);
            p.text(&symbols::MORE_HORIZ.to_string(), r, &mat::sym(18.0), m.on_surface_variant);
        }
        let last = crumbs.len().saturating_sub(1);
        for (i, r, sep) in &lay.items {
            let here = *i == last;
            if here {
                p.fill_round(*r, r.h / 2.0, m.secondary_container);
            }
            state(p, *r, r.h / 2.0, m.on_surface, lift(fw, Hit::Crumb(*i), l.now), pressed(fw, Hit::Crumb(*i)));
            let label = Rect::new(r.x + CRUMB_PAD, r.y, (r.w - 2.0 * CRUMB_PAD).max(0.0), r.h);
            let c = if here { m.on_secondary_container } else { m.on_surface_variant };
            p.text(&crumbs[*i].label, label, &style, c);
            if !here {
                p.text(&symbols::CHEVRON_RIGHT.to_string(), *sep, &mat::sym(16.0), m.on_surface_variant.with_alpha(0.7));
            }
        }
        p.pop_clip();
    }
    // Search: a pill with the glass in front.
    let searching = focused && focus == Focus::Search;
    let s = f.search;
    p.fill_round(s, s.h / 2.0, l.button());
    state(p, s, s.h / 2.0, m.on_surface, lift(fw, Hit::Search, l.now) * 0.6, false);
    if searching {
        p.stroke_round(s, s.h / 2.0, m.primary, 2.0);
    }
    p.text(&symbols::SEARCH.to_string(), Rect::new(s.x + 8.0, s.y, 28.0, s.h), &mat::sym(20.0), m.on_surface_variant);
    let title = fw.tab().title.clone();
    fw.search.placeholder = if title.is_empty() { "Search".into() } else { format!("Search in {title}") };
    fw.search.paint_text(p, Rect::new(s.x + 34.0, s.y, (s.w - 44.0).max(0.0), s.h), th, searching, caret);
}

/// The places: pills, the current one filled.
fn paint_nav(p: &mut Painter, fw: &FolderWindow, l: &Look) {
    let f = &fw.frame;
    let m = l.m;
    p.push_clip(f.nav);
    let cur = fw.tab().loc.trim_end_matches('\\').to_lowercase();
    let label = l.st.t(14.0, Weight::Medium);
    for (i, row) in super::fm::nav_rows(fw) {
        let n = &fw.nav[i];
        if row.bottom() < f.nav.y || row.y > f.nav.bottom() {
            continue;
        }
        let header = n.group.is_some_and(|g| g.header);
        let indent = if n.is_child() { 10.0 } else { 0.0 };
        let r = Rect::new(f.nav.x + 12.0 + indent, row.y + 2.0, f.nav.w - 24.0 - indent, NAV_ROW - 4.0);
        let here = n.loc.trim_end_matches('\\').to_lowercase() == cur;
        let k = lift(fw, Hit::Nav(i), l.now);
        if here {
            p.fill_round(r, r.h / 2.0, m.secondary_container);
        }
        state(p, r, r.h / 2.0, m.on_surface, k, pressed(fw, Hit::Nav(i)));
        let fg = if here { m.on_secondary_container } else { m.on_surface_variant };
        let sym = symbols::from_fluent(n.glyph).unwrap_or(symbols::FOLDER);
        let style = if here { mat::sym_filled(20.0) } else { mat::sym(20.0) };
        let icon = Rect::new(r.x + 10.0, r.y, 28.0, r.h);
        let icon_c = if header && n.glyph == '\u{E734}' { l.tint("yellow").fill } else { fg };
        p.text(&sym.to_string(), icon, &style, icon_c);
        let tail = if header { 34.0 } else { 8.0 };
        let text_c = if here { m.on_secondary_container } else { m.on_surface };
        p.text(&n.label, Rect::new(icon.right() + 8.0, r.y, (r.right() - tail - icon.right() - 8.0).max(0.0), r.h), &label, text_c);
        if let Some(g) = n.group.filter(|g| g.header) {
            let open = !fw.nav_collapsed.contains(&g.id);
            let c = Rect::new(r.right() - 32.0, r.y + 2.0, 28.0, r.h - 4.0);
            state(p, c, c.h / 2.0, m.on_surface, lift(fw, Hit::NavToggle(i), l.now), false);
            let s = if open { symbols::EXPAND_MORE } else { symbols::CHEVRON_RIGHT };
            p.text(&s.to_string(), c, &mat::sym(18.0), m.on_surface_variant);
        }
    }
    p.pop_clip();
}

/// The system drive at the foot of the rail: how full it is.
fn paint_storage(p: &mut Painter, fw: &mut FolderWindow, l: &Look) {
    let r = fw.frame.storage;
    if r.h <= 0.0 {
        return;
    }
    let m = l.m;
    let root = std::env::var("SystemDrive").map(|d| format!("{d}\\")).unwrap_or_else(|_| "C:\\".into());
    if !fw.drive_space.contains_key(&root) {
        let v = super::fm::drive_space(&root);
        fw.drive_space.insert(root.clone(), v);
    }
    let k = lift(fw, Hit::Storage, l.now);
    let r2 = mat::scaled(r, 1.0 + 0.02 * k);
    p.fill_round(r2, 20.0, l.raised());
    state(p, r2, 20.0, m.on_surface, k, pressed(fw, Hit::Storage));
    let x = r2.x + 16.0;
    p.text(&symbols::COMPUTER.to_string(), Rect::new(x - 2.0, r2.y + 12.0, 22.0, 22.0), &mat::sym(18.0), m.on_surface_variant);
    p.text("This PC", Rect::new(x + 26.0, r2.y + 12.0, r2.w - 50.0, 22.0), &l.st.t(13.5, Weight::Medium), m.on_surface);
    let bar = Rect::new(x, r2.y + 44.0, r2.w - 32.0, 8.0);
    p.fill_round(bar, 4.0, m.surface_container_highest);
    let text = match fw.drive_space.get(&root).copied().flatten() {
        Some((free, total)) => {
            let used = 1.0 - free as f32 / total.max(1) as f32;
            let c = if used >= 0.9 { m.error } else { m.primary };
            p.fill_round(Rect::new(bar.x, bar.y, (bar.w * used).max(8.0), bar.h), 4.0, c);
            format!("{} of {} used", size_short(total - free), size_short(total))
        }
        None => "Local disk".into(),
    };
    p.text(&text, Rect::new(x, bar.bottom() + 4.0, r2.w - 32.0, 20.0), &l.st.t(12.0, Weight::Normal), m.on_surface_variant);
}

/// The folder's name, what it holds, then sort, view and more.
fn paint_panel_head(p: &mut Painter, fw: &FolderWindow, l: &Look) {
    let f = &fw.frame;
    let m = l.m;
    let t = fw.tab();
    let e = enter(fw, l, 0);
    let r = Rect::new(f.title.x, f.title.y + 8.0 * (1.0 - e), f.title.w, f.title.h);
    let title = if t.title.is_empty() { "…" } else { t.title.as_str() };
    p.text(title, Rect::new(r.x, r.y, r.w, 42.0), &l.st.t(32.0, Weight::Normal), m.on_surface.with_alpha(e.max(0.3)));
    let files: Vec<&Entry> = t.shown.iter().filter_map(|&k| t.all.get(k)).collect();
    let n = files.len();
    let bytes: u64 = files.iter().filter(|e| !e.folder).map(|e| e.size).sum();
    let mut sub = format!("{} item{}", group_digits(n as u64), if n == 1 { "" } else { "s" });
    if bytes > 0 {
        sub.push_str(&format!(" · {}", size_short(bytes)));
    }
    if t.loading {
        sub.push_str(" · Loading…");
    } else if t.kind != Kind::All {
        sub.push_str(&format!(" · {}", t.kind.label()));
    }
    p.text(&sub, Rect::new(r.x + 2.0, r.y + 44.0, r.w, 20.0), &l.st.t(13.0, Weight::Normal), m.on_surface_variant);
    // Sort: an outlined pill naming the column.
    for (c, b) in &f.cmds {
        let h = Hit::Cmd(*c);
        let k = lift(fw, h, l.now);
        match c {
            CmdButton::Sort => {
                p.stroke_round(*b, b.h / 2.0, m.outline_variant, 1.0);
                state(p, *b, b.h / 2.0, m.on_surface, k, pressed(fw, h));
                let arrow = if fw.sort.descending { symbols::KEYBOARD_ARROW_DOWN } else { symbols::KEYBOARD_ARROW_UP };
                p.text(&arrow.to_string(), Rect::new(b.x + 10.0, b.y, 24.0, b.h), &mat::sym(18.0), m.on_surface_variant);
                p.text(fw.sort.column.title(), Rect::new(b.x + 38.0, b.y, b.w - 46.0, b.h), &l.st.t(13.5, Weight::Medium), m.on_surface);
            }
            CmdButton::View => round_button(p, fw, l, *b, h, symbols::TUNE, l.raised(), m.on_surface_variant, true),
            CmdButton::More => round_button(p, fw, l, *b, h, symbols::MORE_VERT, l.raised(), m.on_surface_variant, true),
            _ => {}
        }
    }
    // Cards or rows, side by side.
    for (k, r) in f.view_seg.iter().enumerate() {
        let on = (k == 0 && fw.mode == ViewMode::Cards) || (k == 1 && fw.mode == ViewMode::Details);
        let radius = r.h / 2.0;
        // Each half is rounded on its outer side only: a pill cut in two.
        let outer = if k == 0 { Rect::new(r.x, r.y, r.w + radius, r.h) } else { Rect::new(r.x - radius, r.y, r.w + radius, r.h) };
        p.push_clip(*r);
        p.fill_round(outer, radius, if on { m.primary } else { l.raised() });
        state(p, outer, radius, if on { m.on_primary } else { m.on_surface }, lift(fw, Hit::ViewSeg(k), l.now), false);
        p.pop_clip();
        let s = if k == 0 { symbols::GRID_VIEW } else { symbols::VIEW_LIST };
        let fg = if on { m.on_primary } else { m.on_surface_variant };
        p.text(&s.to_string(), Rect::new(r.x + if k == 0 { 4.0 } else { -4.0 }, r.y, r.w, r.h), &mat::sym_filled(20.0), fg);
    }
}

fn kind_symbol(k: Kind) -> char {
    match k {
        Kind::All => symbols::CHECK,
        Kind::Folders => symbols::FOLDER,
        Kind::Images => symbols::IMAGE,
        Kind::Documents => symbols::DESCRIPTION,
        Kind::Videos => symbols::MOVIE,
        Kind::Music => symbols::MUSIC_NOTE,
    }
}

/// The filter chips.
/// The tween of the selection bar (0: the chips, 1: the bar).
const SELBAR: u32 = 7_000;

/// Draw `f` at opacity `o` (nothing when it is clear).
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

/// The chips' row. With a selection, a tonal bar with the count and every
/// action that works takes its place: the two cross-fade as they slide.
fn paint_row(p: &mut Painter, fw: &FolderWindow, l: &Look) {
    let f = &fw.frame;
    let selecting = fw.tab().sel.count() > 0;
    let k = fw.tweens.get(SELBAR, l.now, if selecting { 1.0 } else { 0.0 }).clamp(0.0, 1.0);
    let area = Rect::new(f.row.x - 8.0, f.row.y - 8.0, f.row.w + 16.0, f.row.h + 16.0);
    faded(p, area, 1.0 - k, |p| {
        paint_chips(p, fw, l, 10.0 * k);
        if !selecting {
            paint_actions(p, fw, l, false);
        }
    });
    faded(p, area, k, |p| {
        let m = l.m;
        let dy = -10.0 * (1.0 - k);
        let bar = Rect::new(f.row.x, f.row.y + dy, f.row.w, f.row.h);
        p.fill_round(bar, bar.h / 2.0, m.secondary_container);
        let x = Rect::new(f.clear_sel.x, f.clear_sel.y + dy, f.clear_sel.w, f.clear_sel.h);
        round_button(p, fw, l, x, Hit::ClearSel, symbols::CLOSE, Color::TRANSPARENT, m.on_secondary_container, true);
        let n = fw.sel_last;
        let text = format!("{} selected", group_digits(n as u64));
        let tr = Rect::new(x.right() + 6.0, bar.y, (bar.w * 0.5).max(0.0), bar.h);
        p.text(&text, tr, &l.st.t(14.0, Weight::Medium), m.on_secondary_container);
        if selecting {
            paint_actions(p, fw, l, true);
        }
    });
}

fn paint_chips(p: &mut Painter, fw: &FolderWindow, l: &Look, dy: f32) {
    let m = l.m;
    let cur = fw.tab().kind;
    let style = l.st.t(13.0, Weight::Medium);
    let compact = fw.frame.compact_chips;
    for (k, r) in &fw.frame.chips {
        let r = &Rect::new(r.x, r.y + dy, r.w, r.h);
        let on = *k == cur;
        let h = Hit::Chip(*k);
        let v = lift(fw, h, l.now);
        let radius = 10.0;
        if on {
            p.fill_round(*r, radius, m.secondary_container);
        } else {
            p.stroke_round(*r, radius, m.outline_variant, 1.0);
        }
        state(p, *r, radius, m.on_surface, v, false);
        let fg = if on { m.on_secondary_container } else { m.on_surface_variant };
        let show_icon = !compact && (on || *k != Kind::All);
        let sym = if on { symbols::CHECK } else { kind_symbol(*k) };
        let mut x = r.x + 12.0;
        if show_icon {
            p.text(&sym.to_string(), Rect::new(x - 2.0, r.y, 20.0, r.h), &mat::sym(16.0), fg);
            x += 20.0;
        }
        let tc = if on { m.on_secondary_container } else { m.on_surface };
        p.text(k.label(), Rect::new(x, r.y, (r.right() - x - 6.0).max(0.0), r.h), &style, tc);
    }
}

/// Select, cut, copy, paste, rename and delete: circles at the end of the
/// chips' row, shown when they can be used (`on_bar`: over the selection bar).
fn paint_actions(p: &mut Painter, fw: &FolderWindow, l: &Look, on_bar: bool) {
    let m = l.m;
    for (c, r) in &fw.actions(l.can_paste) {
        let (sym, danger) = match c {
            CmdButton::Select => (symbols::SELECT_ALL, false),
            CmdButton::Cut => (symbols::CONTENT_CUT, false),
            CmdButton::Copy => (symbols::CONTENT_COPY, false),
            CmdButton::Paste => (symbols::CONTENT_PASTE, false),
            CmdButton::Rename => (symbols::DRIVE_FILE_RENAME_OUTLINE, false),
            CmdButton::Delete => (symbols::DELETE, true),
            _ => continue,
        };
        let fg = match (danger, on_bar) {
            (true, _) => m.error,
            (false, true) => m.on_secondary_container,
            (false, false) => m.on_surface_variant,
        };
        round_button(p, fw, l, *r, Hit::Cmd(*c), sym, Color::TRANSPARENT, fg, true);
    }
}

/// How far item slot `i` (0 = the title) has risen in, 0..1.
fn enter(fw: &FolderWindow, l: &Look, i: usize) -> f32 {
    let Some(t0) = fw.chip_moved else { return 1.0 };
    let u = ((l.now - t0 - stagger(i, 0.03, 0.4) as f64) / ENTER_SECS) as f32;
    Easing::EmphasizedDecelerate.at(u.clamp(0.0, 1.0))
}

fn paint_header(p: &mut Painter, fw: &FolderWindow, l: &Look) {
    let f = &fw.frame;
    let m = l.m;
    let st = l.st;
    let t = fw.tab();
    p.push_clip(f.header);
    let ox = f.header.x + PAD - t.layout.scroll_x;
    let fg = m.on_surface_variant;
    let dim = st.t(12.5, Weight::Medium);
    let right = dim.clone().align(Align::Trailing);
    for (i, c) in fw.columns.list.iter().enumerate() {
        let x = ox + fw.columns.x(i);
        let r = Rect::new(x, f.header.y, c.width, f.header.h);
        if fw.hover == Hit::Header(HeaderHit::Column(i)) {
            let down = matches!(fw.press, Some(Press::Sort(j)) if j == i);
            state(p, r.inset(2.0, 3.0), 10.0, m.on_surface, 1.0, down);
        }
        let style = if c.column.right_aligned() { &right } else { &dim };
        let text_r = if c.column.right_aligned() {
            Rect::new(x + 22.0, r.y, (c.width - 32.0).max(0.0), r.h)
        } else {
            Rect::new(x + if i == 0 { 40.0 } else { 10.0 }, r.y, (c.width - 32.0).max(0.0), r.h)
        };
        p.text(c.column.title(), text_r, style, fg);
        if fw.sort.column == c.column {
            let s = if fw.sort.descending { symbols::EXPAND_MORE } else { symbols::EXPAND_LESS };
            let ar =
                if c.column.right_aligned() { Rect::new(x + 4.0, r.y, 16.0, r.h) } else { Rect::new(r.right() - 22.0, r.y, 18.0, r.h) };
            p.text(&s.to_string(), ar, &mat::sym(16.0), m.primary);
        }
    }
    p.pop_clip();
    p.line(
        f.header.x + 8.0,
        f.header.bottom() - 0.5,
        f.header.right() - 8.0,
        f.header.bottom() - 0.5,
        m.outline_variant.with_alpha(0.6),
        1.0,
    );
}

/// The selection and hover of a row or cell (not cards).
#[allow(clippy::too_many_arguments)]
fn item_background(p: &mut Painter, r: Rect, radius: f32, selected: bool, k: f32, focus: bool, window_focused: bool, l: &Look) {
    let m = l.m;
    if selected {
        let c = if window_focused { m.secondary_container } else { m.surface_container_high };
        p.fill_round(r, radius, c);
    }
    state(p, r, radius, m.on_surface, k, false);
    if focus && window_focused {
        p.stroke_round(r, radius, m.primary.with_alpha(if selected { 0.7 } else { 0.4 }), 1.5);
    }
}

/// A short "when": "12 min ago", "Yesterday", "4 days ago", or a date.
fn when(ft: u64, offset: i64) -> String {
    if ft == 0 {
        return String::new();
    }
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0);
    let then = ft.saturating_sub(UNIX_EPOCH_TICKS) / 10_000_000;
    if then <= now && now - then < 7 * 86_400 {
        return wex_core::start::ago(now - then);
    }
    let d = civil(ft, offset);
    const MONTHS: [&str; 12] = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];
    format!("{} {} {}", d.day, MONTHS[(d.month as usize).clamp(1, 12) - 1], d.year)
}

fn paint_items(p: &mut Painter, fw: &mut FolderWindow, l: &Look) {
    let f = fw.frame.clone();
    let m = l.m;
    let st = l.st;
    p.push_clip(f.items);
    let px = fw.icon_px();
    let thumbs = fw.mode.thumbnails();
    let mode = fw.mode;
    let ic = mode.icon();
    let offset = fw.utc_offset_min;
    let renaming = fw.rename.as_ref().map(|r| r.key.clone());
    // Drives in This PC show how full they are.
    if matches!(mode, ViewMode::Tiles | ViewMode::Cards) && fw.tab().loc == wex_core::files::nav::THIS_PC {
        let t = fw.tabs.current();
        let roots: Vec<String> = t
            .layout
            .visible()
            .filter_map(|i| t.entry(i))
            .map(|e| e.key.clone())
            .filter(|k| k.len() == 3 && k.ends_with(":\\") && !fw.drive_space.contains_key(k))
            .collect();
        for r in roots {
            let v = super::fm::drive_space(&r);
            fw.drive_space.insert(r, v);
        }
    }
    let fw = &*fw;
    let spaces = &fw.drive_space;
    let t = fw.tabs.current();
    let line_h = p.gfx.measure("Ag", &st.text).1;
    let this_pc = t.loc == wex_core::files::nav::THIS_PC;
    // Group headings: "Folders", "Files"; This PC's "Devices and drives".
    let headers = t.layout.group_headers();
    let head_style = st.t(14.0, Weight::Medium);
    for (k, &(first, hr)) in headers.iter().enumerate() {
        let r = Rect::new(f.items.x + hr.x, f.items.y + hr.y, hr.w, hr.h);
        if r.bottom() < f.items.y || r.y > f.items.bottom() {
            continue;
        }
        let end = headers.get(k + 1).map_or(t.layout.count, |h| h.0);
        let label = if this_pc {
            let group = t.entry(first).map_or(0, |e| wex_core::files::nav::this_pc_group(&e.key));
            format!("{} ({})", wex_core::files::nav::THIS_PC_GROUPS[group], end - first)
        } else if t.entry(first).is_some_and(|e| e.folder) {
            "Folders".to_owned()
        } else {
            "Files".to_owned()
        };
        p.text(&label, Rect::new(r.x + 8.0, r.y + 10.0, r.w - 16.0, r.h - 14.0), &head_style, m.primary);
    }
    let first_visible = t.layout.visible().start;
    for i in t.layout.visible() {
        let Some(e) = t.entry(i) else { continue };
        let lr = t.layout.rect(i);
        let rise = enter(fw, l, 1 + i - first_visible);
        let r = Rect::new(f.items.x + lr.x, f.items.y + lr.y + 14.0 * (1.0 - rise), lr.w, lr.h);
        let selected = t.sel.contains(i);
        let focus = t.sel.focus == Some(i);
        let k = lift(fw, Hit::Item(i), l.now).max(if fw.drop_hover == Some(i) { 1.0 } else { 0.0 });
        let faded = fw.cut.contains(&e.key.to_lowercase()) || e.hidden();
        let opacity = if faded { 0.5 } else { 1.0 } * rise;
        let fg = m.on_surface.with_alpha(opacity);
        let key = icon_key(e, px, thumbs);
        let icon = fw.icons.get(&key).and_then(|b| b.as_ref());
        let draw_icon = |p: &mut Painter, at: Rect| match icon {
            Some(b) => p.icon(b, at, opacity),
            None => {
                let s = if e.folder { symbols::FOLDER } else { symbols::for_file(&e.ext()) };
                p.text(&s.to_string(), at, &mat::sym_filled((at.w * 0.8).max(12.0)), m.on_surface_variant.with_alpha(0.6 * opacity));
            }
        };
        let is_renaming = renaming.as_deref() == Some(e.key.as_str());
        match mode {
            ViewMode::Cards => {
                let drive = spaces.get(&e.key).copied().flatten();
                // A picture only if it is the file's own (not its type's icon).
                let picture = icon.filter(|_| thumbs && key.contains("|t|") && !fw.icons.contains_key(&icon_only_key(&key)));
                paint_card(p, fw, l, CardItem { e, r, selected, focus, k, opacity, picture, drive, renaming: is_renaming });
            }
            ViewMode::Details => {
                let row = Rect::new(r.x, r.y + 1.0, fw.columns.total().max(f.items.w - 2.0 * PAD), r.h - 2.0);
                item_background(p, row, row.h / 2.0, selected, k, focus, fw.focused, l);
                for (ci, c) in fw.columns.list.iter().enumerate() {
                    let x = r.x + fw.columns.x(ci);
                    match c.column {
                        Column::Name => {
                            draw_icon(p, Rect::new(x + 14.0, r.y + (r.h - 16.0) / 2.0, 16.0, 16.0));
                            if !is_renaming {
                                p.text(&e.name, Rect::new(x + 40.0, r.y, (c.width - 44.0).max(0.0), r.h), &st.text, fg);
                            }
                        }
                        other => {
                            let text = match other {
                                Column::Modified => date(e.modified, offset),
                                Column::Created => date(e.created, offset),
                                Column::Kind => e.kind_or_ext().into_owned(),
                                Column::Size if !e.folder && !e.key.starts_with("::") => size_kb(e.size),
                                _ => String::new(),
                            };
                            let style = if other.right_aligned() { &st.right } else { &st.dim };
                            let tr = Rect::new(x + 10.0, r.y, (c.width - 20.0).max(0.0), r.h);
                            p.text(&text, tr, style, m.on_surface_variant.with_alpha(opacity));
                        }
                    }
                }
            }
            ViewMode::Tiles => {
                let cell = r.inset(3.0, 3.0);
                item_background(p, cell, 16.0, selected, k, focus, fw.focused, l);
                draw_icon(p, Rect::new(r.x + (r.h - ic) / 2.0, r.y + (r.h - ic) / 2.0, ic, ic));
                if !is_renaming {
                    let x = r.x + r.h;
                    let w = r.w - r.h - 8.0;
                    p.text(&e.name, Rect::new(x, r.y + 8.0, w, line_h + 4.0), &st.text, fg);
                    if let Some(Some((free, total))) = spaces.get(&e.key) {
                        let used = 1.0 - *free as f32 / *total as f32;
                        let bar = Rect::new(x, r.y + 8.0 + line_h + 6.0, w.min(200.0), 6.0);
                        p.fill_round(bar, 3.0, m.surface_container_highest);
                        let c = if used >= 0.9 { m.error } else { m.primary };
                        p.fill_round(Rect::new(bar.x, bar.y, (bar.w * used).max(6.0), bar.h), 3.0, c);
                        let label = format!("{} free of {}", size_short(*free), size_short(*total));
                        p.text(&label, Rect::new(x, bar.bottom() + 3.0, w, line_h + 2.0), &st.dim, m.on_surface_variant);
                    } else {
                        p.text(&e.kind_or_ext(), Rect::new(x, r.y + 8.0 + line_h + 2.0, w, line_h + 2.0), &st.dim, m.on_surface_variant);
                        if !e.folder {
                            p.text(
                                &size_kb(e.size),
                                Rect::new(x, r.y + 8.0 + 2.0 * line_h + 2.0, w, line_h + 2.0),
                                &st.dim,
                                m.on_surface_variant,
                            );
                        }
                    }
                }
            }
            _ => {
                let cell = r.inset(3.0, 3.0);
                item_background(p, cell, 16.0, selected, k, focus, fw.focused, l);
                draw_icon(p, Rect::new(r.x + (r.w - ic) / 2.0, r.y + 8.0, ic, ic));
                if !is_renaming {
                    let ly = r.y + 8.0 + ic + 4.0;
                    let w = r.w - 8.0;
                    // Selected and focused: the whole name; otherwise two lines.
                    let full = selected && focus;
                    let max_h = if full { 1000.0 } else { line_h * 2.0 + 1.0 };
                    if let Ok(layout) = p.gfx.layout(&e.name, &st.label, w, max_h) {
                        if !full {
                            p.push_clip(Rect::new(r.x, ly - 1.0, r.w, max_h + 2.0));
                        } else {
                            let mut tm = windows::Win32::Graphics::DirectWrite::DWRITE_TEXT_METRICS::default();
                            unsafe {
                                let _ = layout.GetMetrics(&mut tm);
                            }
                            if tm.height > line_h * 2.0 + 1.0 {
                                let bg = Rect::new(r.x + 4.0 + (w - tm.width) / 2.0 - 4.0, ly - 1.0, tm.width + 8.0, tm.height + 2.0);
                                p.fill_round(bg, 8.0, m.secondary_container);
                            }
                        }
                        p.text_layout(&layout, r.x + 4.0, ly, fg);
                        if !full {
                            p.pop_clip();
                        }
                    }
                }
            }
        }
    }
    if t.shown.is_empty() {
        let msg = if let Some(e) = &t.error {
            e.clone()
        } else if t.loading {
            "Working on it…".to_owned()
        } else if !t.filter.is_empty() {
            "No items match your search.".to_owned()
        } else if t.kind != Kind::All {
            format!("No {} here.", t.kind.label().to_lowercase())
        } else {
            "This folder is empty.".to_owned()
        };
        let c = Rect::new(f.items.x + f.items.w / 2.0 - 40.0, f.items.y + 40.0, 80.0, 80.0);
        p.fill_shape(c, Shape::Cookie9, m.secondary_container, 0.0);
        let s = if t.loading { symbols::HOURGLASS_TOP } else { symbols::FOLDER_OPEN };
        p.text(&s.to_string(), c, &mat::sym_filled(34.0), m.on_secondary_container);
        p.text(
            &msg,
            Rect::new(f.items.x, c.bottom() + 16.0, f.items.w, 28.0),
            &st.t(15.0, Weight::Medium).align(Align::Center),
            m.on_surface_variant,
        );
    }
    if let Some(b) = fw.band {
        let lay = &t.layout;
        let r = Rect::new(f.items.x + b.x - lay.scroll_x, f.items.y + b.y - lay.scroll_y, b.w, b.h);
        p.fill_round(r, 6.0, m.primary.with_alpha(0.16));
        p.stroke_round(r, 6.0, m.primary.with_alpha(0.8), 1.0);
    }
    p.pop_clip();
}

struct CardItem<'a> {
    e: &'a Entry,
    /// The card's cell.
    r: Rect,
    selected: bool,
    focus: bool,
    /// Hover, 0..1.
    k: f32,
    opacity: f32,
    /// The file's thumbnail.
    picture: Option<&'a windows::Win32::Graphics::Direct2D::ID2D1Bitmap1>,
    /// Free and total bytes, for a drive.
    drive: Option<(u64, u64)>,
    renaming: bool,
}

/// A card: folders (and drives) tinted, with their mark; files with a
/// preview over a footer that names them.
fn paint_card(p: &mut Painter, fw: &FolderWindow, l: &Look, c: CardItem) {
    let m = l.m;
    let st = l.st;
    let e = c.e;
    let r = mat::scaled(c.r.inset(6.0, 6.0), 1.0 + 0.015 * c.k);
    let radius = 24.0;
    let tint = l.tint(&e.name.to_lowercase());
    let a = c.opacity;
    let name_style = st.t(14.5, Weight::Medium);
    let meta_style = st.t(12.0, Weight::Normal);
    if c.k > 0.01 || c.selected {
        mat::shadow(p, r, radius, l.dark, 0.6 + c.k);
    }
    let when = when(e.modified, fw.utc_offset_min);
    if e.folder || c.drive.is_some() {
        p.fill_round(r, radius, tint.container.with_alpha(a));
        state(p, r, radius, tint.on_container, c.k, false);
        let mark = Rect::new(r.x + 16.0, r.y + 16.0, 40.0, 40.0);
        p.fill_shape(mark, Shape::Cookie9, tint.on_container.with_alpha(a), 0.0);
        let sym = if c.drive.is_some() || e.key.len() <= 3 { symbols::HARD_DRIVE } else { symbols::FOLDER };
        p.text(&sym.to_string(), mark, &mat::sym_filled(20.0), tint.container.with_alpha(a));
        if c.k > 0.05 {
            let more = Rect::new(r.right() - 44.0, r.y + 14.0, 32.0, 32.0);
            p.text(&symbols::MORE_VERT.to_string(), more, &mat::sym(20.0), tint.on_container.with_alpha(a * c.k.min(1.0)));
        }
        let fg = tint.on_container.with_alpha(a);
        if !c.renaming {
            p.text(&e.name, Rect::new(r.x + 16.0, r.bottom() - 52.0, r.w - 32.0, 22.0), &name_style, fg);
        }
        match c.drive {
            Some((free, total)) => {
                let used = 1.0 - free as f32 / total.max(1) as f32;
                let bar = Rect::new(r.x + 16.0, r.bottom() - 26.0, (r.w - 32.0) * 0.5, 6.0);
                p.fill_round(bar, 3.0, tint.on_container.with_alpha(0.18 * a));
                let col = if used >= 0.9 { m.error } else { tint.on_container };
                p.fill_round(Rect::new(bar.x, bar.y, (bar.w * used).max(6.0), bar.h), 3.0, col.with_alpha(a));
                let label = format!("{} free of {}", size_short(free), size_short(total));
                p.text(
                    &label,
                    Rect::new(bar.right() + 8.0, r.bottom() - 34.0, r.right() - bar.right() - 24.0, 22.0),
                    &meta_style,
                    fg.with_alpha(0.8 * a),
                );
            }
            None => {
                let meta = if when.is_empty() { e.kind_or_ext().into_owned() } else { when };
                p.text(&meta, Rect::new(r.x + 16.0, r.bottom() - 30.0, r.w - 32.0, 18.0), &meta_style, fg.with_alpha(0.8 * a));
            }
        }
    } else {
        // The preview: the picture itself, or shapes in the file's colours.
        let foot_h = 56.0;
        let top = Rect::new(r.x, r.y, r.w, r.h - foot_h);
        let clipped = p.push_round_clip(r, radius, a);
        p.fill_rect(r, l.raised());
        match c.picture {
            Some(b) => p.bitmap_cover(b, top, 1.0),
            None => {
                p.fill_rect(top, tint.container);
                let seed = e.name.bytes().fold(7u32, |h, b| h.wrapping_mul(31).wrapping_add(b as u32));
                let shapes = [Shape::Cookie9, Shape::Flower, Shape::Cookie12, Shape::SoftBurst, Shape::Clover4];
                let shape = shapes[(seed % shapes.len() as u32) as usize];
                let big = top.h * 1.05;
                let sx = if seed & 1 == 0 { top.right() - big * 0.75 } else { top.x + top.w * 0.45 };
                p.fill_shape(Rect::new(sx, top.y + top.h * 0.25, big, big), shape, tint.fill.with_alpha(0.55), (seed % 40) as f32);
                let pill = Rect::new(top.x - 20.0, top.y + top.h * 0.5, top.w * 0.55, top.h * 0.32);
                p.fill_round(pill, pill.h / 2.0, Color::WHITE.with_alpha(if l.dark { 0.12 } else { 0.85 }));
            }
        }
        let foot = Rect::new(r.x, top.bottom(), r.w, foot_h);
        p.fill_rect(foot, l.raised());
        state(p, r, radius, m.on_surface, c.k, false);
        if clipped {
            p.pop_layer();
        }
        let chip = Rect::new(foot.x + 12.0, foot.y + (foot_h - 32.0) / 2.0, 32.0, 32.0);
        p.fill_round(chip, 10.0, tint.container.with_alpha(a));
        p.text(&symbols::for_file(&e.ext()).to_string(), chip, &mat::sym_filled(18.0), tint.on_container.with_alpha(a));
        let tx = chip.right() + 10.0;
        let tw = (foot.right() - 12.0 - tx).max(0.0);
        if !c.renaming {
            p.text(&e.name, Rect::new(tx, foot.y + 9.0, tw, 20.0), &st.t(13.5, Weight::Medium), m.on_surface.with_alpha(a));
        }
        let meta = [size_short(e.size), when].into_iter().filter(|s| !s.is_empty()).collect::<Vec<_>>().join(" · ");
        p.text(&meta, Rect::new(tx, foot.y + 28.0, tw, 18.0), &meta_style, m.on_surface_variant.with_alpha(a));
    }
    if c.selected {
        p.stroke_round(r.inset(-2.0, -2.0), radius + 2.0, m.primary.with_alpha(a), 2.5);
    } else if c.focus && fw.focused {
        p.stroke_round(r.inset(-2.0, -2.0), radius + 2.0, m.primary.with_alpha(0.45 * a), 1.5);
    }
}

fn date(ft: u64, offset: i64) -> String {
    if ft == 0 {
        String::new()
    } else {
        format_datetime(civil(ft, offset))
    }
}

fn paint_scrollbar(p: &mut Painter, fw: &FolderWindow, l: &Look) {
    let lay = &fw.tab().layout;
    let track = fw.frame.scrollbar;
    if lay.max_scroll_y() <= 0.0 || track.h <= 0.0 {
        return;
    }
    let thumb = (track.h * lay.view_h / lay.content_h().max(1.0)).clamp(24.0, track.h);
    let top = track.y + (track.h - thumb) * (lay.scroll_y / lay.max_scroll_y());
    let active = fw.hover == Hit::Scrollbar || matches!(fw.press, Some(Press::Scroll { .. }));
    let w = if active { 6.0 } else { 4.0 };
    let a = if active { 0.6 } else { 0.35 };
    p.fill_round(Rect::new(track.right() - w - 3.0, top + 2.0, w, thumb - 4.0), w / 2.0, l.m.on_surface_variant.with_alpha(a));
}

fn paint_preview(p: &mut Painter, fw: &FolderWindow, l: &Look) {
    let f = &fw.frame;
    let m = l.m;
    let st = l.st;
    p.fill_round(f.preview, 24.0, l.raised());
    let inner = f.preview.inset(18.0, 18.0);
    let t = fw.tab();
    let n = t.sel.count();
    let Some(ps) = &fw.preview else {
        let msg = if n > 1 { format!("{n} items selected") } else { "Select a file to preview.".to_owned() };
        p.text(&msg, Rect::new(inner.x, inner.y + inner.h * 0.4, inner.w, 28.0), &st.center, m.on_surface_variant);
        return;
    };
    let entry = t.sel.first().and_then(|i| t.entry(i)).filter(|e| e.key == ps.key);
    p.push_clip(f.preview);
    let mut y = inner.y;
    match &ps.content {
        PreviewContent::Loading => {
            p.text("Loading the preview…", Rect::new(inner.x, inner.y + inner.h * 0.4, inner.w, 28.0), &st.center, m.on_surface_variant);
            y = inner.bottom();
        }
        PreviewContent::Image(b, iw, ih) => {
            let max = (inner.w, inner.h * 0.65);
            let k = (max.0 / iw.max(1.0)).min(max.1 / ih.max(1.0)).min(1.0);
            let (w, h) = (iw * k, ih * k);
            let r = Rect::new(inner.x + (inner.w - w) / 2.0, y, w, h);
            if p.push_round_clip(r, 16.0, 1.0) {
                p.bitmap(b, r, 1.0);
                p.pop_layer();
            } else {
                p.bitmap(b, r, 1.0);
            }
            y += h + 16.0;
        }
        PreviewContent::Text(s) => {
            let r = Rect::new(inner.x, y, inner.w, inner.h * 0.7);
            p.fill_round(r.inset(-8.0, -8.0), 16.0, l.panel());
            p.push_clip(r);
            p.text(s, r, &st.mono, m.on_surface);
            p.pop_clip();
            y += r.h + 20.0;
        }
        PreviewContent::Nothing => {
            let s = super::fm::PREVIEW_ICON;
            let icon = Rect::new(inner.x + (inner.w - s) / 2.0, y + 24.0, s, s);
            // Its own big icon (asked for by `fm_want_icons`), else the list's.
            let big = entry.and_then(|e| fw.icons.get(&icon_key(e, fw.preview_icon_px(), false)));
            let small = entry.and_then(|e| fw.icons.get(&icon_key(e, fw.icon_px(), fw.mode.thumbnails())));
            if let Some(Some(b)) = big.or(small) {
                p.icon(b, icon, 1.0);
            } else {
                let tint = l.tint(&entry.map(|e| e.name.to_lowercase()).unwrap_or_default());
                p.fill_shape(icon, Shape::Cookie9, tint.container, 0.0);
                let sym = match entry {
                    Some(e) if e.folder => symbols::FOLDER,
                    Some(e) => symbols::for_file(&e.ext()),
                    None => symbols::DESCRIPTION,
                };
                p.text(&sym.to_string(), icon, &mat::sym_filled(44.0), tint.on_container);
            }
            y = icon.bottom() + 24.0;
        }
    }
    if let Some(e) = entry {
        if !matches!(ps.content, PreviewContent::Loading) {
            let line = p.gfx.measure("Ag", &st.text).1 + 6.0;
            p.text(&e.name, Rect::new(inner.x, y, inner.w, line + 6.0), &st.t(17.0, Weight::Medium), m.on_surface);
            y += line + 12.0;
            let mut facts = vec![("Type", e.kind_or_ext().into_owned())];
            if !e.folder {
                facts.push(("Size", size_kb(e.size)));
            }
            facts.push(("Modified", date(e.modified, fw.utc_offset_min)));
            facts.push(("Created", date(e.created, fw.utc_offset_min)));
            for (k, v) in facts {
                if v.is_empty() || y + line > inner.bottom() {
                    continue;
                }
                p.text(k, Rect::new(inner.x, y, 80.0, line), &st.dim, m.on_surface_variant);
                p.text(&v, Rect::new(inner.x + 84.0, y, inner.w - 84.0, line), &st.dim, m.on_surface);
                y += line;
            }
        }
    }
    p.pop_clip();
}

fn paint_status(p: &mut Painter, fw: &FolderWindow, l: &Look) {
    let f = &fw.frame;
    let m = l.m;
    let st = l.st;
    let x0 = f.status.x + 8.0;
    let t = fw.tab();
    let n = t.sel.count();
    let bytes = if n > 0 {
        let sel = t.selected_entries();
        (!sel.iter().any(|e| e.folder)).then(|| sel.iter().map(|e| e.size).sum())
    } else {
        None
    };
    let (left, right) = status_text(t.shown.len(), n, bytes);
    let lw = p.gfx.measure(&left, &st.dim).0;
    p.text(&left, Rect::new(x0, f.status.y, lw + 4.0, f.status.h), &st.dim, m.on_surface_variant);
    let mut x = x0 + lw + 20.0;
    if !right.is_empty() {
        let rw = p.gfx.measure(&right, &st.dim).0 + 24.0;
        let pill = Rect::new(x - 8.0, f.status.y + 3.0, rw, f.status.h - 6.0);
        p.fill_round(pill, pill.h / 2.0, m.secondary_container);
        p.text(&right, pill, &st.center.clone().align(Align::Center), m.on_secondary_container);
        x += rw + 12.0;
    }
    // Right side: a running operation, else the last message.
    let end = f.status.right() - 8.0;
    if let Some((label, frac)) = &fw.progress {
        let bar = Rect::new(end - 140.0, f.status.y + (f.status.h - 6.0) / 2.0, 140.0, 6.0);
        p.fill_round(bar, 3.0, m.surface_container_highest);
        if *frac > 0.0 {
            p.fill_round(Rect::new(bar.x, bar.y, (bar.w * frac.clamp(0.0, 1.0)).max(6.0), bar.h), 3.0, m.primary);
        }
        let lr = Rect::new(x.max(bar.x - 260.0), f.status.y, (bar.x - 12.0 - x.max(bar.x - 260.0)).max(0.0), f.status.h);
        p.text(label, lr, &st.right, m.on_surface);
    } else if let Hit::Cmd(c) = fw.hover {
        p.text(c.tip(), Rect::new(x, f.status.y, (end - x).max(0.0), f.status.h), &st.right, m.on_surface_variant);
    } else if let Some((msg, at)) = &fw.status {
        if at.elapsed() < STATUS_FOR {
            p.text(msg, Rect::new(x, f.status.y, (end - x).max(0.0), f.status.h), &st.right, m.on_surface);
        }
    }
}

/// A long copy, move or delete: how far, how fast, how long to go.
fn paint_op_card(p: &mut Painter, fw: &FolderWindow, l: &Look) {
    let Some(op) = fw.op.as_ref().filter(|o| o.shown()) else { return };
    let f = &fw.frame;
    let m = l.m;
    let st = l.st;
    let c = super::fm::op_card_rect(f);
    if c.w < 200.0 || c.y < f.items.y {
        return;
    }
    mat::shadow(p, c, 24.0, l.dark, 2.0);
    p.fill_round(c, 24.0, m.surface_container_high);
    let frac = op.progress.fraction();
    let pct = format!("{}", (frac * 100.0).floor() as u32);
    let big = st.t(38.0, Weight::Normal);
    let pw = p.gfx.measure(&pct, &big).0;
    p.text(&pct, Rect::new(c.x + 18.0, c.y + 10.0, pw + 2.0, 48.0), &big, m.on_surface);
    p.text("%", Rect::new(c.x + 20.0 + pw, c.y + 24.0, 20.0, 28.0), &st.text, m.on_surface_variant);
    let title = TextStyle::new(&st.family, st.text.size).wrapped().align(Align::Trailing);
    let tx = c.x + 42.0 + pw;
    p.text(&op.title, Rect::new(tx, c.y + 14.0, (c.right() - 18.0 - tx).max(0.0), 40.0), &title, m.on_surface_variant);
    // Speed by how far it got, as an area; a marker where it is now.
    let g = Rect::new(c.x + 18.0, c.y + 62.0, c.w - 36.0, 50.0);
    p.fill_round(g, 10.0, m.surface_container_highest);
    let n = 72;
    let cw = g.w / n as f32;
    for (i, v) in op.progress.speed_profile(n).into_iter().enumerate() {
        if v > 0.0 {
            let h = (g.h - 6.0) * v.max(0.08);
            p.fill_rect(Rect::new(g.x + i as f32 * cw, g.bottom() - h, cw + 0.5, h), m.primary.with_alpha(0.35));
        }
    }
    p.fill_round(Rect::new(g.x, g.bottom() - 3.0, (g.w * frac).max(3.0), 3.0), 1.5, m.primary);
    let mx = g.x + g.w * frac;
    p.fill_circle(mx, g.y + 6.0, 5.0, m.primary);
    p.fill_circle(mx, g.y + 6.0, 2.5, m.surface_container_high);
    let left = match op.progress.eta(3.0) {
        Some(s) => format!("Time remaining: {}", wex_core::files::progress::remaining_text(s).to_lowercase()),
        None => "Working out the time remaining…".into(),
    };
    let cb = super::fm::op_cancel_rect(f);
    p.text(&left, Rect::new(c.x + 18.0, cb.y, (cb.x - c.x - 26.0).max(0.0), cb.h), &st.dim, m.on_surface_variant);
    let k = lift(fw, Hit::OpCancel, l.now);
    p.fill_round(cb, cb.h / 2.0, m.secondary_container);
    state(p, cb, cb.h / 2.0, m.on_secondary_container, k, pressed(fw, Hit::OpCancel));
    p.text("Cancel", cb, &st.t(13.5, Weight::Medium).align(Align::Center), m.on_secondary_container);
}
