//! Drawing folder windows. Only what is on screen is laid out and drawn:
//! the item loop runs over `Layout::visible`, so the cost of a frame does
//! not grow with the size of the folder.

use std::time::{Duration, Instant};

use windows::Win32::Foundation::HWND;

use wex_core::config::Theme;
use wex_core::files::entry::{civil, format_datetime, size_kb, size_short, status_text};
use wex_core::files::nav::{self, Crumb};
use wex_core::files::view::{HeaderHit, PAD};
use wex_core::files::{Column, Entry, ViewMode};
use wex_core::{Color, Point, Rect};
use wex_win::gfx::{Align, Gfx, Painter, TextStyle, Weight};

use super::fileops;
use super::fm::{breadcrumbs, fm_rename_rect, CmdButton, Focus, FolderWindow, Hit, Press, PreviewContent, NAV_ROW};
use super::folder::icon_key;
use super::shell::{self, Shell};

/// How long a status message stays.
const STATUS_FOR: Duration = Duration::from_secs(6);

struct Styles {
    text: TextStyle,
    dim: TextStyle,
    right: TextStyle,
    center: TextStyle,
    label: TextStyle,
    title: TextStyle,
    glyph: TextStyle,
    glyph_small: TextStyle,
    mono: TextStyle,
}

impl Styles {
    fn new(th: &Theme, glyphs: &str) -> Styles {
        let f = &th.font_family;
        let s = th.font_size;
        Styles {
            text: TextStyle::new(f, s),
            dim: TextStyle::new(f, s - 0.5),
            right: TextStyle::new(f, s - 0.5).align(Align::Trailing),
            center: TextStyle::new(f, s).align(Align::Center),
            label: TextStyle::new(f, s).wrapped().align(Align::Center),
            title: TextStyle::new(f, s + 2.0).weight(Weight::SemiBold),
            glyph: TextStyle::new(glyphs, 14.0).align(Align::Center),
            glyph_small: TextStyle::new(glyphs, 10.0).align(Align::Center),
            mono: TextStyle::new("Cascadia Mono", s - 1.0).wrapped(),
        }
    }
}

/// Where the breadcrumbs go in the address bar.
struct CrumbLayout {
    /// The "more" button for crumbs that did not fit, and the crumb it goes to.
    overflow: Option<(Rect, usize)>,
    /// (crumb index, label rect, separator rect).
    items: Vec<(usize, Rect, Rect)>,
}

const CRUMB_PAD: f32 = 8.0;
const CRUMB_SEP: f32 = 18.0;
const CRUMB_MORE: f32 = 28.0;

fn crumb_layout(gfx: &Gfx, style: &TextStyle, crumbs: &[Crumb], area: Rect) -> CrumbLayout {
    let widths: Vec<f32> = crumbs.iter().map(|c| gfx.measure(&c.label, style).0.ceil() + 2.0 * CRUMB_PAD + CRUMB_SEP).collect();
    let first = nav::fit_crumbs(&widths, area.w - 12.0, CRUMB_MORE);
    let mut x = area.x + 6.0;
    let (y, h) = (area.y + 4.0, area.h - 8.0);
    let mut out = CrumbLayout { overflow: None, items: Vec::new() };
    if first > 0 {
        out.overflow = Some((Rect::new(x, y, CRUMB_MORE - 4.0, h), first - 1));
        x += CRUMB_MORE;
    }
    for (i, w) in widths.iter().enumerate().skip(first) {
        let label = Rect::new(x, y, (w - CRUMB_SEP).min(area.right() - 6.0 - x).max(0.0), h);
        let sep = Rect::new(label.right(), y, CRUMB_SEP, h);
        out.items.push((i, label, sep));
        x += w;
    }
    out
}

/// The breadcrumb under `p`, if any (None: the empty part of the address bar).
pub fn crumb_at(sh: &Shell, fw: &FolderWindow, p: Point) -> Option<usize> {
    let t = fw.tab();
    let mut labels = fw.drive_labels.clone();
    let crumbs = breadcrumbs(&t.loc, &mut labels, &t.title);
    let style = TextStyle::new(&sh.cfg.theme.font_family, sh.cfg.theme.font_size);
    let lay = crumb_layout(&sh.gfx, &style, &crumbs, fw.frame.address);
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
        let glyphs = self.glyph_font();
        let can_paste = fileops::can_paste();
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
        let styles = Styles::new(&theme, &glyphs);
        let mut surface = fw.surface.clone();
        let result = surface.draw(|p| paint(p, fw, &theme, &styles, &crumbs, can_paste));
        let ms = t0.elapsed().as_secs_f64() * 1000.0;
        fw.stats.paints += 1;
        fw.stats.last_paint_ms = ms;
        fw.stats.max_paint_ms = fw.stats.max_paint_ms.max(ms);
        if let Err(e) = result {
            self.render_failed("folder window", &e);
        }
    }
}

fn paint(p: &mut Painter, fw: &mut FolderWindow, th: &Theme, st: &Styles, crumbs: &[Crumb], can_paste: bool) {
    let f = fw.frame.clone();
    let h = f.status.bottom();
    let x0 = f.nav.right();
    // Glass on the left over the blurred wallpaper (or the window's system
    // backdrop), more solid content on the right.
    p.clear(Color::TRANSPARENT);
    if p.backdrop(Rect::new(0.0, 0.0, f.w, h), 0.0) {
        // Like Mica: the wallpaper's colours, toned towards the mode so text reads.
        let veil = if th.tokens.dark { Color::rgba(0.125, 0.125, 0.125, 0.6) } else { Color::rgba(0.953, 0.953, 0.953, 0.5) };
        p.fill_rect(Rect::new(0.0, 0.0, f.w, h), veil);
    }
    p.fill_rect(Rect::new(0.0, 0.0, x0, h), th.tokens.pane);
    let content = Rect::new(x0, 0.0, f.w - x0, h);
    p.fill_rect(content, th.tokens.content);
    // Glass: light catching the content's top, and its lit edge on the pane.
    let t = &th.tokens;
    p.fill_round_gradient(content, 0.0, 0.0, 120.0, Color::WHITE.with_alpha(t.sheen * 0.6), Color::WHITE.with_alpha(0.0));
    p.line(x0 + 0.5, 0.0, x0 + 0.5, h, t.rim.with_alpha(t.rim.a * 0.6), 1.0);
    p.line(x0 + 0.5, 0.0, x0 + 0.5, h, th.tokens.divider, 1.0);
    paint_nav_header(p, fw, th, st);
    paint_caption(p, fw, th, st);
    paint_tabs(p, fw, th, st);
    paint_toolbar(p, fw, th, st, crumbs);
    paint_commands(p, fw, th, st, can_paste);
    p.line(x0, f.header.y - 0.5, f.w, f.header.y - 0.5, th.tokens.divider, 1.0);
    paint_nav(p, fw, th, st);
    paint_settings(p, fw, th, st);
    if fw.mode == ViewMode::Details {
        paint_header(p, fw, th, st);
    }
    paint_items(p, fw, th, st);
    paint_scrollbar(p, fw, th);
    if fw.preview_on && f.preview.w > 0.0 {
        paint_preview(p, fw, th, st);
    }
    paint_status(p, fw, th, st);
    paint_op_card(p, fw, th, st);
}

/// A long copy, move or delete: how far, how fast, how long to go.
fn paint_op_card(p: &mut Painter, fw: &FolderWindow, th: &Theme, st: &Styles) {
    let Some(op) = fw.op.as_ref().filter(|o| o.shown()) else { return };
    let f = &fw.frame;
    let c = super::fm::op_card_rect(f);
    if c.w < 200.0 || c.y < f.items.y {
        return;
    }
    p.fill_round(Rect::new(c.x - 1.0, c.y + 2.0, c.w + 2.0, c.h + 2.0), 9.0, th.tokens.shadow.with_alpha(th.tokens.shadow.a * 0.6));
    p.fill_round(c, 8.0, th.tokens.solid(th.tokens.flyout));
    p.stroke_round(c.inset(0.5, 0.5), 8.0, th.tokens.stroke, 1.0);
    let frac = op.progress.fraction();
    let pct = format!("{}", (frac * 100.0).floor() as u32);
    let big = TextStyle::new(&st.text.family, 36.0).weight(Weight::Light);
    let pw = p.gfx.measure(&pct, &big).0;
    p.text(&pct, Rect::new(c.x + 16.0, c.y + 10.0, pw + 2.0, 46.0), &big, th.foreground);
    p.text("%", Rect::new(c.x + 18.0 + pw, c.y + 24.0, 20.0, 28.0), &st.text, th.foreground);
    let title = TextStyle::new(&st.text.family, st.text.size).wrapped().align(Align::Trailing);
    let tx = c.x + 40.0 + pw;
    p.text(&op.title, Rect::new(tx, c.y + 14.0, (c.right() - 16.0 - tx).max(0.0), 40.0), &title, th.foreground_dim);
    // Speed by how far it got, as an area; a marker where it is now.
    let g = Rect::new(c.x + 16.0, c.y + 62.0, c.w - 32.0, 50.0);
    p.fill_rect(g, th.tokens.control);
    let n = 72;
    let cw = g.w / n as f32;
    for (i, v) in op.progress.speed_profile(n).into_iter().enumerate() {
        if v > 0.0 {
            let h = (g.h - 6.0) * v.max(0.08);
            p.fill_rect(Rect::new(g.x + i as f32 * cw, g.bottom() - h, cw + 0.5, h), th.accent.with_alpha(0.45));
        }
    }
    p.fill_rect(Rect::new(g.x, g.bottom() - 2.0, g.w * frac, 2.0), th.accent);
    let mx = g.x + g.w * frac;
    p.fill_circle(mx, g.y + 6.0, 4.5, th.accent);
    p.fill_circle(mx, g.y + 6.0, 2.5, th.tokens.solid(th.tokens.flyout));
    let left = match op.progress.eta(3.0) {
        Some(s) => format!("Time remaining: {}", wex_core::files::progress::remaining_text(s).to_lowercase()),
        None => "Working out the time remaining…".into(),
    };
    let cb = super::fm::op_cancel_rect(f);
    p.text(&left, Rect::new(c.x + 16.0, cb.y, (cb.x - c.x - 24.0).max(0.0), cb.h), &st.dim, th.foreground_dim);
    let hot = fw.hover == Hit::OpCancel;
    p.fill_round(cb, 4.0, if hot { th.tokens.control_hover } else { th.tokens.control });
    p.stroke_round(cb.inset(0.5, 0.5), 4.0, th.tokens.control_stroke, 1.0);
    p.text("Cancel", cb, &st.center, th.foreground);
}

/// `state`: (hovered, pressed).
fn button(p: &mut Painter, r: Rect, glyph: char, enabled: bool, state: (bool, bool), th: &Theme, st: &Styles) {
    let (hover, pressed) = state;
    if enabled && pressed {
        p.fill_round(r, 4.0, th.tokens.subtle_pressed);
    } else if enabled && hover {
        p.fill_round(r, 4.0, th.tokens.subtle_hover);
    }
    let c = if enabled { th.foreground } else { th.foreground.with_alpha(0.3) };
    p.text(&glyph.to_string(), r, &st.glyph, c);
}

fn pressed(fw: &FolderWindow, h: Hit) -> bool {
    matches!(&fw.press, Some(Press::Button(b)) if *b == h)
}

/// "File Explorer" and the options button over the navigation pane.
fn paint_nav_header(p: &mut Painter, fw: &FolderWindow, th: &Theme, st: &Styles) {
    let f = &fw.frame;
    let r = f.nav_header;
    p.text("\u{EC50}", Rect::new(r.x + 12.0, r.y, 24.0, r.h), &st.glyph, th.accent);
    p.text("File Explorer", Rect::new(r.x + 42.0, r.y, (f.nav_more.x - r.x - 46.0).max(0.0), r.h), &st.text, th.foreground);
    button(p, f.nav_more, '\u{E712}', true, (fw.hover == Hit::NavMore, pressed(fw, Hit::NavMore)), th, st);
}

/// Minimize, maximize/restore and close in the top right corner.
fn paint_caption(p: &mut Painter, fw: &FolderWindow, th: &Theme, st: &Styles) {
    let zoomed = unsafe { windows::Win32::UI::WindowsAndMessaging::IsZoomed(fw.hwnd).as_bool() };
    let glyphs = ['\u{E921}', if zoomed { '\u{E923}' } else { '\u{E922}' }, '\u{E8BB}'];
    for (k, r) in fw.frame.caption.iter().enumerate() {
        let (hover, down) = (fw.hover == Hit::Caption(k), pressed(fw, Hit::Caption(k)));
        let close = k == 2;
        let fg = if close && (hover || down) {
            p.fill_rect(*r, if down { th.tokens.critical.with_alpha(0.8) } else { Color::rgba(0.77, 0.17, 0.11, 1.0) });
            Color::WHITE
        } else {
            if down {
                p.fill_rect(*r, th.tokens.subtle_pressed);
            } else if hover {
                p.fill_rect(*r, th.tokens.subtle_hover);
            }
            if fw.focused {
                th.foreground
            } else {
                th.foreground_dim
            }
        };
        p.text(&glyphs[k].to_string(), *r, &st.glyph_small, fg);
    }
}

/// Settings at the foot of the navigation pane.
fn paint_settings(p: &mut Painter, fw: &FolderWindow, th: &Theme, st: &Styles) {
    let f = &fw.frame;
    let r = f.settings.inset(6.0, 6.0);
    if fw.hover == Hit::Settings {
        p.fill_round(r, 4.0, if pressed(fw, Hit::Settings) { th.tokens.subtle_pressed } else { th.tokens.subtle_hover });
    }
    p.line(f.settings.x + 14.0, f.settings.y + 0.5, f.settings.right() - 14.0, f.settings.y + 0.5, th.tokens.divider, 1.0);
    p.text("\u{E713}", Rect::new(r.x + 8.0, r.y, 24.0, r.h), &st.glyph, th.foreground_dim);
    p.text("Settings", Rect::new(r.x + 38.0, r.y, (r.w - 42.0).max(0.0), r.h), &st.text, th.foreground);
}

fn paint_tabs(p: &mut Painter, fw: &FolderWindow, th: &Theme, st: &Styles) {
    let f = &fw.frame;
    let n = fw.tabs.len();
    let tw = f.tab_w(n);
    p.push_clip(f.tabs);
    for (i, t) in fw.tabs.list.iter().enumerate() {
        let r = f.tab_rect(i, tw);
        let active = i == fw.tabs.active;
        let hover = matches!(fw.hover, Hit::Tab(j) | Hit::TabClose(j) if j == i);
        if active {
            p.fill_round(r, 6.0, th.tokens.subtle_selected);
        } else if hover {
            p.fill_round(r, 6.0, th.tokens.subtle_hover);
        } else if i + 1 != fw.tabs.active && i + 1 < n {
            p.line(r.right() + 1.5, r.y + 7.0, r.right() + 1.5, r.bottom() - 7.0, th.tokens.divider, 1.0);
        }
        let fg = if active { th.foreground } else { th.foreground_dim };
        let glyph = if t.loading { '\u{E895}' } else { '\u{E8B7}' };
        p.text(&glyph.to_string(), Rect::new(r.x + 6.0, r.y, 24.0, r.h - 2.0), &st.glyph, fg);
        let close = active || hover;
        let title_w = r.w - 34.0 - if close { 28.0 } else { 6.0 };
        let title = if t.title.is_empty() { "…" } else { t.title.as_str() };
        p.text(title, Rect::new(r.x + 32.0, r.y, title_w.max(0.0), r.h - 2.0), &st.text, fg);
        if close {
            let c = f.tab_close(i, tw);
            if fw.hover == Hit::TabClose(i) {
                p.fill_round(c, 4.0, if pressed(fw, Hit::TabClose(i)) { th.tokens.subtle_pressed } else { th.tokens.subtle_hover });
            }
            p.text("\u{E711}", c, &st.glyph_small, fg);
        }
    }
    let plus = f.new_tab(n, tw);
    button(p, plus, '\u{E710}', true, (fw.hover == Hit::NewTab, pressed(fw, Hit::NewTab)), th, st);
    p.pop_clip();
}

fn paint_toolbar(p: &mut Painter, fw: &mut FolderWindow, th: &Theme, st: &Styles, crumbs: &[Crumb]) {
    let f = fw.frame.clone();
    let t = fw.tab();
    let up = nav::parent(&t.loc).is_some();
    let buttons = [
        (f.back, '\u{E72B}', t.history.can_back(), Hit::Back),
        (f.forward, '\u{E72A}', t.history.can_forward(), Hit::Forward),
        (f.up, '\u{E74A}', up, Hit::Up),
        (f.refresh, '\u{E72C}', true, Hit::Refresh),
    ];
    for (r, g, enabled, h) in buttons {
        button(p, r, g, enabled, (fw.hover == h, pressed(fw, h)), th, st);
    }
    // Address: a text box while editing, breadcrumbs otherwise.
    let focused = fw.focused;
    let (focus, caret) = (fw.focus, fw.caret_on);
    if let Some(a) = &mut fw.address {
        a.paint(p, f.address, th, focused && focus == Focus::Address, caret);
    } else {
        p.fill_round(f.address, th.corner_radius, th.input_background);
        p.stroke_round(f.address, th.corner_radius, th.input_border, 1.0);
        let lay = crumb_layout(p.gfx, &st.text, crumbs, f.address);
        p.push_clip(f.address.inset(1.0, 1.0));
        if let Some((r, i)) = lay.overflow {
            if fw.hover == Hit::Crumb(i) {
                p.fill_round(r, 4.0, th.tokens.subtle_hover);
            }
            p.text("\u{E76B}", r, &st.glyph_small, th.foreground_dim);
        }
        let last = crumbs.len().saturating_sub(1);
        for (i, r, sep) in &lay.items {
            if fw.hover == Hit::Crumb(*i) {
                p.fill_round(*r, 4.0, if pressed(fw, Hit::Crumb(*i)) { th.tokens.subtle_pressed } else { th.tokens.subtle_hover });
            }
            let label = Rect::new(r.x + CRUMB_PAD, r.y, (r.w - 2.0 * CRUMB_PAD).max(0.0), r.h);
            p.text(&crumbs[*i].label, label, &st.text, th.foreground);
            if *i != last {
                p.text("\u{E76C}", *sep, &st.glyph_small, th.foreground_dim);
            }
        }
        p.pop_clip();
    }
    let searching = focused && focus == Focus::Search;
    fw.search.paint(p, f.search, th, searching, caret);
    if fw.search.edit.text().is_empty() {
        let g = Rect::new(f.search.right() - 30.0, f.search.y, 24.0, f.search.h);
        p.text("\u{E721}", g, &st.glyph, th.foreground_dim);
    }
}

fn paint_commands(p: &mut Painter, fw: &FolderWindow, th: &Theme, st: &Styles, can_paste: bool) {
    let t = fw.tab();
    let n = t.sel.count();
    let shell_loc = t.is_shell();
    let virt = n > 0 && t.selected_entries().iter().any(|e| e.key.starts_with("::"));
    for (c, r) in &fw.frame.cmds {
        let enabled = match c {
            CmdButton::New => !shell_loc,
            CmdButton::Cut | CmdButton::Copy | CmdButton::Delete => n > 0 && !virt,
            CmdButton::Rename => n == 1 && !virt,
            CmdButton::Paste => can_paste && !shell_loc,
            _ => true,
        };
        let hover = fw.hover == Hit::Cmd(*c);
        if enabled && pressed(fw, Hit::Cmd(*c)) {
            p.fill_round(*r, 4.0, th.tokens.subtle_pressed);
        } else if enabled && hover {
            p.fill_round(*r, 4.0, th.tokens.subtle_hover);
        }
        let fg = if enabled { th.foreground } else { th.foreground.with_alpha(0.3) };
        let (g, label) = c.look();
        let gc = if *c == CmdButton::New && enabled { th.accent } else { fg };
        p.text(&g.to_string(), Rect::new(r.x + 8.0, r.y, 24.0, r.h), &st.glyph, gc);
        if !label.is_empty() {
            p.text(label, Rect::new(r.x + 36.0, r.y, r.w - 38.0, r.h), &st.text, fg);
        }
        if c.dropdown() {
            p.text("\u{E70D}", Rect::new(r.right() - 20.0, r.y, 14.0, r.h), &st.glyph_small, th.foreground_dim);
        }
        if c.divider_after() {
            let x = r.right() + 7.5;
            p.line(x, r.y + 8.0, x, r.bottom() - 8.0, th.tokens.divider, 1.0);
        }
    }
}

fn paint_nav(p: &mut Painter, fw: &FolderWindow, th: &Theme, st: &Styles) {
    let f = &fw.frame;
    p.push_clip(f.nav);
    let cur = fw.tab().loc.trim_end_matches('\\').to_lowercase();
    let npx = (16.0 * fw.scale()).round() as u32;
    for (i, row) in super::fm::nav_rows(fw) {
        let n = &fw.nav[i];
        if row.bottom() < f.nav.y || row.y > f.nav.bottom() {
            continue;
        }
        if n.gap {
            p.line(f.nav.x + 14.0, row.y - 6.5, f.nav.right() - 14.0, row.y - 6.5, th.tokens.divider, 1.0);
        }
        let r = Rect::new(f.nav.x + 6.0, row.y + 1.0, f.nav.w - 12.0, NAV_ROW - 2.0);
        let here = n.loc.trim_end_matches('\\').to_lowercase() == cur;
        if here {
            p.fill_round(r, 4.0, th.tokens.subtle_selected);
            p.stroke_round(r.inset(0.5, 0.5), 4.0, th.tokens.stroke, 1.0);
            p.fill_round(Rect::new(r.x, r.y + (r.h - 16.0) / 2.0, 3.0, 16.0), 1.5, th.accent);
        } else if fw.hover == Hit::Nav(i) || fw.hover == Hit::NavToggle(i) {
            p.fill_round(r, 4.0, if pressed(fw, Hit::Nav(i)) { th.tokens.subtle_pressed } else { th.tokens.subtle_hover });
        }
        let indent = if n.is_child() { 16.0 } else { 0.0 };
        let icon = Rect::new(r.x + 10.0 + indent, r.y + (r.h - 16.0) / 2.0, 16.0, 16.0);
        let e = Entry { key: n.loc.clone(), file_name: n.loc.clone(), folder: true, attrs: 0x1, ..Default::default() };
        let header = n.group.is_some_and(|g| g.header);
        match fw.icons.get(&icon_key(&e, npx, false)).filter(|_| !header || n.loc == wex_core::files::nav::THIS_PC) {
            Some(Some(b)) => p.bitmap(b, icon, 1.0),
            _ => {
                let c = if header && n.glyph == '\u{E734}' { th.tokens.caution } else { th.foreground_dim };
                p.text(&n.glyph.to_string(), icon.inset(-4.0, -4.0), &st.glyph, c)
            }
        }
        let text_x = icon.right() + 12.0;
        let tail = if header { 30.0 } else { 6.0 };
        p.text(&n.label, Rect::new(text_x, r.y, (r.right() - tail - text_x).max(0.0), r.h), &st.text, th.foreground);
        if let Some(g) = n.group.filter(|g| g.header) {
            let open = !fw.nav_collapsed.contains(&g.id);
            let c = Rect::new(r.right() - 28.0, r.y + 2.0, 24.0, r.h - 4.0);
            if fw.hover == Hit::NavToggle(i) {
                p.fill_round(c, 4.0, th.tokens.subtle_hover);
            }
            p.text(if open { "\u{E70D}" } else { "\u{E76C}" }, c, &st.glyph_small, th.foreground_dim);
        }
    }
    p.pop_clip();
}

fn paint_header(p: &mut Painter, fw: &FolderWindow, th: &Theme, st: &Styles) {
    let f = &fw.frame;
    let t = fw.tab();
    p.push_clip(f.header);
    let ox = f.header.x + PAD - t.layout.scroll_x;
    let fg = th.tokens.text_secondary;
    for (i, c) in fw.columns.list.iter().enumerate() {
        let x = ox + fw.columns.x(i);
        let r = Rect::new(x, f.header.y, c.width, f.header.h);
        if fw.hover == Hit::Header(HeaderHit::Column(i)) {
            let pressed = matches!(fw.press, Some(Press::Sort(j)) if j == i);
            p.fill_rect(r, if pressed { th.tokens.subtle_pressed } else { th.tokens.subtle_hover });
        }
        let style = if c.column.right_aligned() { &st.right } else { &st.dim };
        let text_r = if c.column.right_aligned() {
            Rect::new(x + 22.0, r.y, (c.width - 32.0).max(0.0), r.h)
        } else {
            Rect::new(x + if i == 0 { 32.0 } else { 10.0 }, r.y, (c.width - 32.0).max(0.0), r.h)
        };
        p.text(c.column.title(), text_r, style, fg);
        if fw.sort.column == c.column {
            let g = if fw.sort.descending { "\u{E70D}" } else { "\u{E70E}" };
            let ar =
                if c.column.right_aligned() { Rect::new(x + 4.0, r.y, 16.0, r.h) } else { Rect::new(r.right() - 20.0, r.y, 16.0, r.h) };
            p.text(g, ar, &st.glyph_small, fg);
        }
        p.line(r.right() - 0.5, r.y + 8.0, r.right() - 0.5, r.bottom() - 8.0, th.tokens.divider, 1.0);
    }
    p.pop_clip();
    p.line(f.header.x, f.header.bottom() - 0.5, f.header.right(), f.header.bottom() - 0.5, th.tokens.divider, 1.0);
}

fn item_background(p: &mut Painter, r: Rect, selected: bool, hover: bool, focus: bool, window_focused: bool, th: &Theme) {
    if selected {
        let c = if window_focused { th.accent.with_alpha(0.24) } else { th.tokens.subtle_pressed };
        p.fill_round(r, 4.0, c);
        if hover {
            p.fill_round(r, 4.0, th.tokens.subtle_hover);
        }
    } else if hover {
        p.fill_round(r, 4.0, th.tokens.subtle_hover);
    }
    if focus && window_focused {
        p.stroke_round(r.inset(0.5, 0.5), 4.0, th.tokens.focus.with_alpha(if selected { 0.45 } else { 0.30 }), 1.0);
    }
}

fn paint_items(p: &mut Painter, fw: &mut FolderWindow, th: &Theme, st: &Styles) {
    let f = fw.frame.clone();
    p.push_clip(f.items);
    let px = fw.icon_px();
    let thumbs = fw.mode.thumbnails();
    let mode = fw.mode;
    let ic = mode.icon();
    let offset = fw.utc_offset_min;
    let renaming = fw.rename.as_ref().map(|r| r.key.clone());
    // Drives in This PC show how full they are.
    if mode == ViewMode::Tiles && fw.tab().loc == wex_core::files::nav::THIS_PC {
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
    let spaces = &fw.drive_space;
    let t = fw.tabs.current();
    let line_h = p.gfx.measure("Ag", &st.text).1;
    // Group headers: "Devices and drives (3)" and a rule to the right.
    let headers = t.layout.group_headers();
    let head_style = st.text.clone().weight(Weight::SemiBold);
    for (k, &(first, hr)) in headers.iter().enumerate() {
        let r = Rect::new(f.items.x + hr.x, f.items.y + hr.y, hr.w, hr.h);
        if r.bottom() < f.items.y || r.y > f.items.bottom() {
            continue;
        }
        let end = headers.get(k + 1).map_or(t.layout.count, |h| h.0);
        let group = t.entry(first).map_or(0, |e| wex_core::files::nav::this_pc_group(&e.key));
        let label = format!("{} ({})", wex_core::files::nav::THIS_PC_GROUPS[group], end - first);
        let tw = p.gfx.measure(&label, &head_style).0;
        let tr = Rect::new(r.x + 8.0, r.y + 8.0, tw + 4.0, r.h - 8.0);
        p.text(&label, tr, &head_style, th.foreground);
        let ly = (tr.y + tr.h / 2.0).round() + 0.5;
        if tr.right() + 12.0 < r.right() - 8.0 {
            p.line(tr.right() + 12.0, ly, r.right() - 8.0, ly, th.tokens.divider, 1.0);
        }
    }
    for i in t.layout.visible() {
        let Some(e) = t.entry(i) else { continue };
        let lr = t.layout.rect(i);
        let r = Rect::new(f.items.x + lr.x, f.items.y + lr.y, lr.w, lr.h);
        let selected = t.sel.contains(i);
        let focus = t.sel.focus == Some(i);
        let hover = fw.hover == Hit::Item(i) || fw.drop_hover == Some(i);
        let faded = fw.cut.contains(&e.key.to_lowercase()) || e.hidden();
        let fg = if faded { th.foreground.with_alpha(0.55) } else { th.foreground };
        let opacity = if faded { 0.5 } else { 1.0 };
        let icon = fw.icons.get(&icon_key(e, px, thumbs)).and_then(|b| b.as_ref());
        let draw_icon = |p: &mut Painter, at: Rect| match icon {
            Some(b) => p.bitmap(b, at, opacity),
            None => {
                let g = if e.folder { "\u{E8B7}" } else { "\u{E7C3}" };
                let s = TextStyle::new(&st.glyph.family, (at.w * 0.8).max(10.0)).align(Align::Center);
                p.text(g, at, &s, th.foreground.with_alpha(0.35));
            }
        };
        let is_renaming = renaming.as_deref() == Some(e.key.as_str());
        match mode {
            ViewMode::Details => {
                let row = Rect::new(r.x, r.y + 1.0, fw.columns.total().max(f.items.w - 2.0 * PAD), r.h - 2.0);
                item_background(p, row, selected, hover, focus, fw.focused, th);
                for (ci, c) in fw.columns.list.iter().enumerate() {
                    let x = r.x + fw.columns.x(ci);
                    match c.column {
                        Column::Name => {
                            draw_icon(p, Rect::new(x + 8.0, r.y + (r.h - 16.0) / 2.0, 16.0, 16.0));
                            if !is_renaming {
                                p.text(&e.name, Rect::new(x + 32.0, r.y, (c.width - 36.0).max(0.0), r.h), &st.text, fg);
                            }
                        }
                        other => {
                            let text = match other {
                                Column::Modified => date(e.modified, offset),
                                Column::Created => date(e.created, offset),
                                Column::Kind => e.kind_or_ext(),
                                Column::Size if !e.folder && !e.key.starts_with("::") => size_kb(e.size),
                                _ => String::new(),
                            };
                            let style = if other.right_aligned() { &st.right } else { &st.dim };
                            let tr = Rect::new(x + 10.0, r.y, (c.width - 20.0).max(0.0), r.h);
                            p.text(&text, tr, style, if faded { fg } else { th.foreground_dim });
                        }
                    }
                }
            }
            ViewMode::Tiles => {
                let cell = r.inset(2.0, 2.0);
                item_background(p, cell, selected, hover, focus, fw.focused, th);
                draw_icon(p, Rect::new(r.x + (r.h - ic) / 2.0, r.y + (r.h - ic) / 2.0, ic, ic));
                if !is_renaming {
                    let x = r.x + r.h;
                    let w = r.w - r.h - 8.0;
                    p.text(&e.name, Rect::new(x, r.y + 8.0, w, line_h + 4.0), &st.text, fg);
                    if let Some(Some((free, total))) = spaces.get(&e.key) {
                        let used = 1.0 - *free as f32 / *total as f32;
                        let bar = Rect::new(x, r.y + 8.0 + line_h + 6.0, w.min(200.0), 5.0);
                        p.fill_round(bar, 2.5, th.tokens.control_stroke);
                        let c = if used >= 0.9 { th.tokens.critical } else { th.accent };
                        p.fill_round(Rect::new(bar.x, bar.y, (bar.w * used).max(5.0), bar.h), 2.5, c);
                        let label = format!("{} free of {}", size_short(*free), size_short(*total));
                        p.text(&label, Rect::new(x, bar.bottom() + 3.0, w, line_h + 2.0), &st.dim, th.foreground_dim);
                    } else {
                        p.text(&e.kind_or_ext(), Rect::new(x, r.y + 8.0 + line_h + 2.0, w, line_h + 2.0), &st.dim, th.foreground_dim);
                        if !e.folder {
                            p.text(
                                &size_kb(e.size),
                                Rect::new(x, r.y + 8.0 + 2.0 * line_h + 2.0, w, line_h + 2.0),
                                &st.dim,
                                th.foreground_dim,
                            );
                        }
                    }
                }
            }
            _ => {
                let cell = r.inset(2.0, 2.0);
                item_background(p, cell, selected, hover, focus, fw.focused, th);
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
                            let mut m = windows::Win32::Graphics::DirectWrite::DWRITE_TEXT_METRICS::default();
                            unsafe {
                                let _ = layout.GetMetrics(&mut m);
                            }
                            if m.height > line_h * 2.0 + 1.0 {
                                let bg = Rect::new(r.x + 4.0 + (w - m.width) / 2.0 - 3.0, ly - 1.0, m.width + 6.0, m.height + 2.0);
                                p.fill_round(bg, 3.0, th.accent.with_alpha(0.24).over(th.tokens.content));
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
        } else {
            "This folder is empty.".to_owned()
        };
        p.text(&msg, Rect::new(f.items.x, f.items.y + 24.0, f.items.w, 28.0), &st.center, th.foreground_dim);
    }
    if let Some(b) = fw.band {
        let l = &t.layout;
        let r = Rect::new(f.items.x + b.x - l.scroll_x, f.items.y + b.y - l.scroll_y, b.w, b.h);
        p.fill_rect(r, th.accent.with_alpha(0.2));
        p.stroke_round(r, 0.0, th.accent.with_alpha(0.8), 1.0);
    }
    p.pop_clip();
    let caret = fw.caret_on;
    if let Some(rn) = &mut fw.rename {
        let r = rn.rect;
        p.fill_round(r, 3.0, th.tokens.solid(th.tokens.flyout));
        rn.text.paint(p, r, th, true, caret);
    }
}

fn date(ft: u64, offset: i64) -> String {
    if ft == 0 {
        String::new()
    } else {
        format_datetime(civil(ft, offset))
    }
}

fn paint_scrollbar(p: &mut Painter, fw: &FolderWindow, th: &Theme) {
    let l = &fw.tab().layout;
    let track = fw.frame.scrollbar;
    if l.max_scroll_y() <= 0.0 || track.h <= 0.0 {
        return;
    }
    let thumb = (track.h * l.view_h / l.content_h().max(1.0)).clamp(24.0, track.h);
    let top = track.y + (track.h - thumb) * (l.scroll_y / l.max_scroll_y());
    let active = fw.hover == Hit::Scrollbar || matches!(fw.press, Some(Press::Scroll { .. }));
    let w = if active { 6.0 } else { 3.0 };
    let a = if active { 0.55 } else { 0.35 };
    p.fill_round(Rect::new(track.right() - w - 3.0, top + 2.0, w, thumb - 4.0), w / 2.0, th.tokens.text.with_alpha(a));
}

fn paint_preview(p: &mut Painter, fw: &FolderWindow, th: &Theme, st: &Styles) {
    let f = &fw.frame;
    p.fill_rect(f.preview, th.tokens.solid(th.tokens.pane));
    p.line(f.preview.x + 0.5, f.preview.y, f.preview.x + 0.5, f.preview.bottom(), th.tokens.divider, 1.0);
    let inner = f.preview.inset(16.0, 16.0);
    let t = fw.tab();
    let n = t.sel.count();
    let Some(ps) = &fw.preview else {
        let msg = if n > 1 { format!("{n} items selected") } else { "Select a file to preview.".to_owned() };
        p.text(&msg, Rect::new(inner.x, inner.y + inner.h * 0.4, inner.w, 28.0), &st.center, th.foreground_dim);
        return;
    };
    let entry = t.sel.first().and_then(|i| t.entry(i)).filter(|e| e.key == ps.key);
    p.push_clip(f.preview);
    let mut y = inner.y;
    match &ps.content {
        PreviewContent::Loading => {
            p.text("Loading the preview…", Rect::new(inner.x, inner.y + inner.h * 0.4, inner.w, 28.0), &st.center, th.foreground_dim);
            y = inner.bottom();
        }
        PreviewContent::Image(b, iw, ih) => {
            let max = (inner.w, inner.h * 0.65);
            let k = (max.0 / iw.max(1.0)).min(max.1 / ih.max(1.0)).min(1.0);
            let (w, h) = (iw * k, ih * k);
            p.bitmap(b, Rect::new(inner.x + (inner.w - w) / 2.0, y, w, h), 1.0);
            y += h + 16.0;
        }
        PreviewContent::Text(s) => {
            let r = Rect::new(inner.x, y, inner.w, inner.h * 0.7);
            p.fill_round(r.inset(-8.0, -8.0), 4.0, th.tokens.subtle_pressed);
            p.push_clip(r);
            p.text(s, r, &st.mono, th.foreground);
            p.pop_clip();
            y += r.h + 20.0;
        }
        PreviewContent::Nothing => {
            let px = fw.icon_px();
            let thumbs = fw.mode.thumbnails();
            let s = 96.0;
            let icon = Rect::new(inner.x + (inner.w - s) / 2.0, y + 24.0, s, s);
            if let Some(Some(b)) = entry.and_then(|e| fw.icons.get(&icon_key(e, px, thumbs))) {
                p.bitmap(b, icon, 1.0);
            } else {
                let g = TextStyle::new(&st.glyph.family, 64.0).align(Align::Center);
                let glyph = if entry.is_some_and(|e| e.folder) { "\u{E8B7}" } else { "\u{E7C3}" };
                p.text(glyph, icon, &g, th.foreground_dim);
            }
            y = icon.bottom() + 24.0;
        }
    }
    if let Some(e) = entry {
        if !matches!(ps.content, PreviewContent::Loading) {
            let line = p.gfx.measure("Ag", &st.text).1 + 6.0;
            p.text(&e.name, Rect::new(inner.x, y, inner.w, line + 4.0), &st.title, th.foreground);
            y += line + 8.0;
            let mut facts = vec![("Type", e.kind_or_ext())];
            if !e.folder {
                facts.push(("Size", size_kb(e.size)));
            }
            facts.push(("Modified", date(e.modified, fw.utc_offset_min)));
            facts.push(("Created", date(e.created, fw.utc_offset_min)));
            for (k, v) in facts {
                if v.is_empty() || y + line > inner.bottom() {
                    continue;
                }
                p.text(k, Rect::new(inner.x, y, 80.0, line), &st.dim, th.foreground_dim);
                p.text(&v, Rect::new(inner.x + 84.0, y, inner.w - 84.0, line), &st.dim, th.foreground);
                y += line;
            }
        }
    }
    p.pop_clip();
}

fn paint_status(p: &mut Painter, fw: &FolderWindow, th: &Theme, st: &Styles) {
    let f = &fw.frame;
    p.line(f.status.x, f.status.y + 0.5, f.w, f.status.y + 0.5, th.tokens.divider, 1.0);
    let x0 = f.status.x;
    let t = fw.tab();
    let n = t.sel.count();
    let bytes = if n > 0 {
        let sel = t.selected_entries();
        (!sel.iter().any(|e| e.folder)).then(|| sel.iter().map(|e| e.size).sum())
    } else {
        None
    };
    let (mut left, right) = status_text(t.shown.len(), n, bytes);
    if t.loading && t.incoming.is_none() {
        left.push_str("  ·  loading…");
    }
    let lw = p.gfx.measure(&left, &st.dim).0;
    p.text(&left, Rect::new(x0 + 14.0, f.status.y, lw + 4.0, f.status.h), &st.dim, th.foreground_dim);
    let mut x = x0 + 14.0 + lw + 24.0;
    if !right.is_empty() {
        if x > x0 + 14.0 + 24.0 {
            p.line(x - 12.0, f.status.y + 8.0, x - 12.0, f.status.bottom() - 8.0, th.tokens.divider, 1.0);
        }
        let rw = p.gfx.measure(&right, &st.dim).0;
        p.text(&right, Rect::new(x, f.status.y, rw + 4.0, f.status.h), &st.dim, th.foreground_dim);
        x += rw + 24.0;
    }
    // Right side: a running operation, else the last message.
    let end = f.w - 14.0;
    if let Some((label, frac)) = &fw.progress {
        let bar = Rect::new(end - 140.0, f.status.y + (f.status.h - 4.0) / 2.0, 140.0, 4.0);
        p.fill_round(bar, 2.0, th.tokens.control_stroke);
        if *frac > 0.0 {
            p.fill_round(Rect::new(bar.x, bar.y, bar.w * frac.clamp(0.0, 1.0), bar.h), 2.0, th.accent);
        }
        let lr = Rect::new(x.max(bar.x - 260.0), f.status.y, (bar.x - 12.0 - x.max(bar.x - 260.0)).max(0.0), f.status.h);
        p.text(label, lr, &st.right, th.foreground);
    } else if let Hit::Cmd(c) = fw.hover {
        p.text(c.tip(), Rect::new(x, f.status.y, (end - x).max(0.0), f.status.h), &st.right, th.foreground_dim);
    } else if let Some((msg, at)) = &fw.status {
        if at.elapsed() < STATUS_FOR {
            p.text(msg, Rect::new(x, f.status.y, (end - x).max(0.0), f.status.h), &st.right, th.foreground);
        }
    }
}
