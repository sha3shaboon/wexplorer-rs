//! Drawing the island's hub (M35): the frame of each layout (a tab row, a
//! card deck with its neighbours peeking, a side rail of round buttons)
//! and the nine pages inside it. Each page is drawn into the body rect
//! its layout gives it, in the page's own colour, on the island's glass.
//!
//! The frame is laid out at the hub's final size and mapped onto the
//! capsule as it grows, so the rail and the deck's neighbours split off
//! the capsule as it opens.

use std::cell::RefCell;
use std::rc::Rc;

use windows::Win32::Graphics::Direct2D::ID2D1Bitmap1;

use wex_core::config::Theme;
use wex_core::hub::{self, Layout, Page};
use wex_core::i18n::{tr, tr_fmt};
use wex_core::island::Look;
use wex_core::meters::{self, Series};
use wex_core::prayer::{self, Prayer, Times};
use wex_core::timers;
use wex_core::{symbols, Color, Rect};
use wex_win::gfx::{Align, Painter, Weight};
use wex_win::notebox::NoteBox;

use super::island_paint::{self as ip, circle_button, dim, faint, ink, pill_button, ring, white, Part, View};
use super::mat;

/// A page's own colour.
pub fn color(page: Page) -> Color {
    let c = match page {
        Page::Shelf => Color::rgba(1.0, 0.435, 0.525, 1.0),
        Page::Clipboard => Color::rgba(0.36, 0.88, 0.78, 1.0),
        Page::Day => Color::rgba(1.0, 0.77, 0.42, 1.0),
        Page::Prayer => ip::VIOLET,
        Page::Playing => Color::rgba(1.0, 0.56, 0.69, 1.0),
        Page::Focus => Color::rgba(1.0, 0.62, 0.35, 1.0),
        Page::Devices => ip::BLUE,
        Page::Note => Color::rgba(0.8, 0.9, 0.42, 1.0),
        Page::System => ip::GREEN,
    };
    if ip::light() {
        c.mix(Color::BLACK, 0.25)
    } else {
        c
    }
}

pub struct Tile {
    pub id: u64,
    pub label: String,
    pub glyph: char,
    pub icon: Option<ID2D1Bitmap1>,
}

pub struct ClipTile {
    pub text: String,
    pub glyph: char,
    pub age: String,
}

pub struct DayView {
    pub times: Option<Times>,
    /// Local hours now.
    pub now: f64,
    pub h12: bool,
    pub method: String,
    pub place: String,
}

pub struct DeviceRow {
    pub name: String,
    pub glyph: char,
    pub battery: Option<u8>,
    pub charging: bool,
}

pub struct SystemView {
    pub cpu: f32,
    pub mem: f32,
    pub down: u64,
    pub up: u64,
    pub cpu_line: Series,
    pub mem_line: Series,
    pub net_line: Series,
    pub net_scale: f32,
}

/// What the open hub shows.
#[derive(Default)]
pub struct HubView {
    pub layout: Layout,
    pub pages: Vec<Page>,
    pub page: usize,
    pub shelf: Vec<Tile>,
    pub shelf_total: usize,
    pub shelf_size: String,
    pub clips: Vec<ClipTile>,
    pub day: Option<DayView>,
    pub devices: Vec<DeviceRow>,
    /// The scratch note's box (shared with the hub's state).
    pub note: Option<Rc<RefCell<NoteBox>>>,
    pub typing: bool,
    /// The note's colours on the island's glass.
    pub theme: Option<Theme>,
    pub system: Option<SystemView>,
}

/// `r` laid out in `laid`, mapped onto the capsule now at `cur`.
fn map(r: Rect, laid: Rect, cur: Rect) -> Rect {
    let (kx, ky) = (cur.w / laid.w.max(1.0), cur.h / laid.h.max(1.0));
    Rect::new(cur.x + (r.x - laid.x) * kx, cur.y + (r.y - laid.y) * ky, r.w * kx, r.h * ky)
}

/// The glass behind the hub: one capsule (tabs), the card with its
/// neighbours (deck), or the rail and the page apart (rail).
pub fn backdrop(p: &mut Painter, h: &HubView, look: Look, laid: Rect, cur: Rect, alpha: f32) {
    let n = h.pages.len();
    let f = hub::frame(h.layout, n, laid);
    let rim = h.pages.get(h.page).map(|pg| color(*pg));
    match h.layout {
        Layout::Deck => {
            let peek = |p: &mut Painter, x: f32| {
                let r = Rect::new(x, f.panel.y + 14.0, f.panel.w, f.panel.h - 28.0);
                ip::capsule(p, look, map(r, laid, cur), alpha * 0.5, None);
            };
            if h.page > 0 {
                peek(p, f.panel.x - hub::DECK_PEEK);
            }
            if h.page + 1 < n {
                peek(p, f.panel.x + hub::DECK_PEEK);
            }
            ip::capsule(p, look, map(f.panel, laid, cur), alpha, rim);
        }
        Layout::Rail => {
            if let Some(rail) = f.rail {
                ip::capsule(p, look, map(rail, laid, cur), alpha, None);
            }
            ip::capsule(p, look, map(f.panel, laid, cur), alpha, rim);
        }
        _ => ip::capsule(p, look, cur, alpha, rim),
    }
}

/// The hub's frame and its open page, laid out in `r`.
pub fn hub(p: &mut Painter, v: &View, h: &HubView, r: Rect, a: f32, hover: Option<Part>, hot: &mut Vec<(Rect, Part)>) {
    let n = h.pages.len();
    let f = hub::frame(h.layout, n, r);
    hot.push((f.panel, Part::HubBody));
    if let Some(rail) = f.rail {
        hot.push((rail, Part::HubBody));
    }
    if a <= 0.01 || n == 0 {
        return;
    }
    let page = h.pages[h.page.min(n - 1)];
    let c = color(page);
    let hv = |x: Part| hover == Some(x);
    match h.layout {
        Layout::Deck => {
            // The neighbours peeking at the sides turn the page too.
            if h.page > 0 {
                hot.push((Rect::new(r.x, f.panel.y + 14.0, hub::DECK_PEEK, f.panel.h - 28.0), Part::HubPrev));
            }
            if h.page + 1 < n {
                hot.push((Rect::new(f.panel.right(), f.panel.y + 14.0, hub::DECK_PEEK, f.panel.h - 28.0), Part::HubNext));
            }
            let sq = Rect::new(f.head.x, f.head.y + 2.0, 28.0, 28.0);
            p.fill_round(sq, 9.0, c.with_alpha(a));
            p.text(&page.symbol().to_string(), sq, &mat::sym_filled(17.0), ink().with_alpha(a));
            let title = Rect::new(sq.right() + 10.0, f.head.y, f.head.w - 120.0, f.head.h);
            p.text(page.name(), title, &v.text(16.0, Weight::SemiBold), white().with_alpha(a));
            let b = |i: f32| Rect::new(f.head.right() - 30.0 - i * 34.0, f.head.y + 2.0, 28.0, 28.0);
            let prev = h.page > 0;
            let next = h.page + 1 < n;
            circle_button(
                p,
                b(1.0),
                symbols::CHEVRON_LEFT,
                faint().with_alpha(a),
                white().with_alpha(if prev { a } else { a * 0.3 }),
                hv(Part::HubPrev),
                18.0,
            );
            circle_button(
                p,
                b(0.0),
                symbols::CHEVRON_RIGHT,
                faint().with_alpha(a),
                white().with_alpha(if next { a } else { a * 0.3 }),
                hv(Part::HubNext),
                18.0,
            );
            if prev {
                hot.push((b(1.0), Part::HubPrev));
            }
            if next {
                hot.push((b(0.0), Part::HubNext));
            }
        }
        Layout::Rail => {
            if let Some(rail) = f.rail {
                for (i, (b, pg)) in hub::rail_buttons(rail, n).into_iter().zip(&h.pages).enumerate() {
                    let on = i == h.page;
                    let pc = color(*pg);
                    let (fill, glyph) =
                        if on { (pc, ink()) } else { (if hv(Part::HubPage(i)) { faint() } else { Color::TRANSPARENT }, white()) };
                    p.fill_circle(b.x + b.w / 2.0, b.y + b.h / 2.0, b.w / 2.0, fill.with_alpha(fill.a * a));
                    let style = if on { mat::sym_filled(18.0) } else { mat::sym(18.0) };
                    p.text(&pg.symbol().to_string(), b, &style, (if on { glyph } else { glyph.with_alpha(0.75) }).with_alpha(a));
                    hot.push((b, Part::HubPage(i)));
                }
            }
            p.fill_circle(f.head.x + 4.0, f.head.y + f.head.h / 2.0, 4.0, c.with_alpha(a));
            p.text(
                page.name(),
                Rect::new(f.head.x + 16.0, f.head.y, f.head.w - 16.0, f.head.h),
                &v.text(15.0, Weight::SemiBold),
                white().with_alpha(a),
            );
        }
        _ => {
            // Icons along the top; the open page's carries its name.
            let mut x = f.head.x;
            let label = v.text(13.0, Weight::SemiBold);
            for (i, pg) in h.pages.iter().enumerate() {
                let on = i == h.page;
                let pc = color(*pg);
                let w = if on { 40.0 + p.gfx.measure(pg.name(), &label).0 } else { 34.0 };
                let b = Rect::new(x, f.head.y, w, f.head.h);
                if on {
                    p.fill_round(b, b.h / 2.0, pc.with_alpha(0.2 * a));
                    p.text(&pg.symbol().to_string(), Rect::new(b.x + 8.0, b.y, 20.0, b.h), &mat::sym_filled(17.0), pc.with_alpha(a));
                    p.text(pg.name(), Rect::new(b.x + 31.0, b.y, w - 36.0, b.h), &label, pc.mix(white(), 0.35).with_alpha(a));
                } else {
                    if hv(Part::HubPage(i)) {
                        p.fill_round(b, b.h / 2.0, faint().with_alpha(a));
                    }
                    p.text(&pg.symbol().to_string(), b, &mat::sym(18.0), dim().with_alpha(a));
                }
                hot.push((b, Part::HubPage(i)));
                x += w + 4.0;
            }
        }
    }
    if let Some(foot) = f.foot {
        for (i, (d, on)) in hub::dots(foot, n, h.page).into_iter().enumerate() {
            p.fill_round(d, d.h / 2.0, if on { c.with_alpha(a) } else { white().with_alpha(0.22 * a) });
            hot.push((d.inset(-3.0, -5.0), Part::HubPage(i)));
        }
    }
    let b = f.body;
    match page {
        Page::Shelf => shelf(p, v, h, b, c, a, hover, hot),
        Page::Clipboard => clipboard(p, v, h, b, c, a, hover, hot),
        Page::Day => day(p, v, h, b, c, a, hover, hot),
        Page::Prayer => prayer_page(p, v, h, b, c, a),
        Page::Playing => playing(p, v, b, c, a, hover, hot),
        Page::Focus => focus(p, v, b, c, a, hover, hot),
        Page::Devices => devices(p, v, h, b, c, a, hover, hot),
        Page::Note => note(p, v, h, b, c, a, hot),
        Page::System => system(p, v, h, b, c, a),
    }
}

/// A quiet line in the middle of an empty page.
fn empty(p: &mut Painter, v: &View, b: Rect, glyph: char, c: Color, text: &str, a: f32) {
    let cy = b.y + b.h / 2.0;
    p.text(&glyph.to_string(), Rect::new(b.x, cy - 34.0, b.w, 32.0), &mat::sym(26.0), c.with_alpha(0.8 * a));
    p.text(text, Rect::new(b.x, cy + 2.0, b.w, 22.0), &v.text(13.0, Weight::Normal).align(Align::Center), dim().with_alpha(a));
}

/// A small button with a label at the foot of a page.
#[allow(clippy::too_many_arguments)]
fn chip(
    p: &mut Painter,
    v: &View,
    x_right: f32,
    y: f32,
    label: &str,
    part: Part,
    a: f32,
    hover: Option<Part>,
    hot: &mut Vec<(Rect, Part)>,
) -> f32 {
    let style = v.text(13.0, Weight::SemiBold);
    let w = p.gfx.measure(label, &style).0 + 26.0;
    let r = Rect::new(x_right - w, y, w, 26.0);
    pill_button(p, v, r, label, faint().with_alpha(a), white().with_alpha(a), hover == Some(part));
    hot.push((r, part));
    r.x - 8.0
}

#[allow(clippy::too_many_arguments)]
fn shelf(p: &mut Painter, v: &View, h: &HubView, b: Rect, c: Color, a: f32, hover: Option<Part>, hot: &mut Vec<(Rect, Part)>) {
    if h.shelf.is_empty() {
        empty(p, v, b, symbols::INBOX, c, tr("Drag files to the island to keep them here"), a);
        return;
    }
    let foot_y = b.bottom() - 26.0;
    let gap = 10.0;
    let tw = (b.w - 3.0 * gap) / 4.0;
    let th = foot_y - 8.0 - b.y;
    for (i, t) in h.shelf.iter().enumerate() {
        let r = Rect::new(b.x + i as f32 * (tw + gap), b.y, tw, th);
        let part = Part::ShelfItem(t.id);
        let fill = if hover == Some(part) { white().with_alpha(0.16) } else { faint() };
        p.fill_round(r, 16.0, fill.with_alpha(fill.a * a));
        let ir = Rect::new(r.x + (r.w - 40.0) / 2.0, r.y + 12.0, 40.0, 40.0);
        match &t.icon {
            Some(bmp) => p.icon(bmp, ir, a),
            None => p.text(&t.glyph.to_string(), ir, &mat::sym(30.0), c.with_alpha(a)),
        }
        p.text(
            &t.label,
            Rect::new(r.x + 8.0, ir.bottom() + 6.0, r.w - 16.0, 18.0),
            &v.text(12.0, Weight::Medium).align(Align::Center),
            white().with_alpha(a),
        );
        hot.push((r, part));
    }
    let count = if h.shelf_size.is_empty() {
        tr_fmt("{n} on the shelf", &[("n", &h.shelf_total)])
    } else {
        tr_fmt("{n} on the shelf \u{00B7} {size}", &[("n", &h.shelf_total), ("size", &h.shelf_size)])
    };
    p.text(&count, Rect::new(b.x + 2.0, foot_y, b.w / 2.0, 26.0), &v.text(12.5, Weight::Normal), dim().with_alpha(a));
    let x = chip(p, v, b.right(), foot_y, tr("Clear all"), Part::ShelfClear, a, hover, hot);
    chip(p, v, x, foot_y, tr("Show all"), Part::ShelfAll, a, hover, hot);
}

#[allow(clippy::too_many_arguments)]
fn clipboard(p: &mut Painter, v: &View, h: &HubView, b: Rect, c: Color, a: f32, hover: Option<Part>, hot: &mut Vec<(Rect, Part)>) {
    let foot_y = b.bottom() - 26.0;
    chip(p, v, b.right(), foot_y, tr("Full history"), Part::ClipsOpen, a, hover, hot);
    if h.clips.is_empty() {
        empty(p, v, Rect::new(b.x, b.y, b.w, foot_y - b.y), symbols::CONTENT_PASTE, c, tr("What you copy shows here"), a);
        return;
    }
    p.text(
        tr("Click one to copy it again"),
        Rect::new(b.x + 2.0, foot_y, b.w / 2.0, 26.0),
        &v.text(12.5, Weight::Normal),
        dim().with_alpha(a),
    );
    let gap = 10.0;
    let cw = (b.w - 3.0 * gap) / 4.0;
    let ch = foot_y - 8.0 - b.y;
    for (i, clip) in h.clips.iter().enumerate() {
        let r = Rect::new(b.x + i as f32 * (cw + gap), b.y, cw, ch);
        let part = Part::Clip(i);
        let fill = if hover == Some(part) { white().with_alpha(0.16) } else { faint() };
        p.fill_round(r, 14.0, fill.with_alpha(fill.a * a));
        if i == 0 {
            p.stroke_round(r.inset(0.5, 0.5), 13.5, c.with_alpha(0.7 * a), 1.0);
        }
        let inner = r.inset(10.0, 9.0);
        p.text(&clip.glyph.to_string(), Rect::new(inner.x, inner.y, 18.0, 18.0), &mat::sym(15.0), c.with_alpha(a));
        let age = if i == 0 { tr("Latest").to_string() } else { clip.age.clone() };
        p.text(&age, Rect::new(inner.x + 22.0, inner.y, inner.w - 22.0, 18.0), &v.text(11.0, Weight::Medium), dim().with_alpha(a));
        p.text(
            &clip.text,
            Rect::new(inner.x, inner.y + 24.0, inner.w, inner.h - 24.0),
            &v.text(12.5, Weight::Normal).wrapped(),
            white().with_alpha(a),
        );
        hot.push((r, part));
    }
}

/// The sun's path across `r`: the horizon, the arc (dim below it), today's
/// marks, and the sun where it is now.
#[allow(clippy::too_many_arguments)]
fn sun_arc(p: &mut Painter, v: &View, d: &DayView, t: &Times, r: Rect, c: Color, a: f32, marks: &[(f64, String, String)]) {
    let (Some(rise), Some(set)) = (t.sunrise(), t.sunset) else { return };
    let (from, to) = (rise - 1.6, set + 1.6);
    let base = r.y + r.h * 0.62;
    let ah = r.h * 0.5;
    let x_of = |h: f64| r.x + ((h - from) / (to - from)) as f32 * r.w;
    let pts = t.sun.arc(from, to, 56);
    let above: Vec<(f32, f32)> = pts.iter().map(|(f, e)| (r.x + f * r.w, base - e.max(0.0) * ah)).collect();
    let below: Vec<(f32, f32)> = pts.iter().map(|(f, e)| (r.x + f * r.w, base - e.min(0.0) * ah * 0.6)).collect();
    p.line(r.x, base, r.right(), base, white().with_alpha(0.18 * a), 1.0);
    p.polyline(&below, white().with_alpha(0.16 * a), 2.0);
    p.polyline(&above, c.with_alpha(0.85 * a), 2.5);
    if (from..=to).contains(&d.now) {
        let e = t.sun.elevation(d.now) / t.sun.highest().max(8.0);
        let y = if e >= 0.0 { base - e as f32 * ah } else { base - e as f32 * ah * 0.6 };
        let x = x_of(d.now);
        p.fill_circle(x, y, 9.0, c.with_alpha(0.25 * a));
        p.fill_circle(x, y, 5.5, c.with_alpha(a));
    }
    // Labels under the horizon, moved apart where they would touch.
    let style = v.text(11.0, Weight::Medium).align(Align::Center);
    let mut last_right = f32::MIN;
    for (h, name, time) in marks {
        let cx = x_of(*h).clamp(r.x + 26.0, r.right() - 26.0);
        let w = 56.0;
        let x = (cx - w / 2.0).max(last_right + 4.0);
        let y = base + 8.0;
        p.fill_circle(x_of(*h), base, 2.5, white().with_alpha(0.55 * a));
        p.text(name, Rect::new(x, y, w, 14.0), &style, dim().with_alpha(a));
        p.text(time, Rect::new(x, y + 14.0, w, 15.0), &v.text(11.5, Weight::SemiBold).align(Align::Center), white().with_alpha(a));
        last_right = x + w;
    }
}

#[allow(clippy::too_many_arguments)]
fn day(p: &mut Painter, v: &View, h: &HubView, b: Rect, c: Color, a: f32, hover: Option<Part>, hot: &mut Vec<(Rect, Part)>) {
    let left = Rect::new(b.x, b.y, 200.0, b.h);
    let g = &v.glance;
    let d = h.day.as_ref();
    let times = d.and_then(|d| d.times.as_ref());
    match (d, times.and_then(|t| t.sunrise().zip(t.sunset))) {
        (Some(d), Some((rise, set))) => {
            let (what, at) = if d.now < rise {
                (tr("Sunrise"), rise)
            } else if d.now < set {
                (tr("Sunset"), set)
            } else {
                (tr("Sunrise"), rise + 24.0)
            };
            p.text(
                &format!("{what} \u{00B7} {}", prayer::clock(at, d.h12)),
                Rect::new(left.x, left.y, left.w, 18.0),
                &v.text(12.5, Weight::Medium),
                dim().with_alpha(a),
            );
            p.text(
                &tr_fmt("in {time}", &[("time", &prayer::until(d.now, at))]),
                Rect::new(left.x, left.y + 18.0, left.w, 32.0),
                &v.text(22.0, Weight::Light),
                white().with_alpha(a),
            );
        }
        _ => {
            p.text(&g.time, Rect::new(left.x, left.y + 2.0, left.w, 32.0), &v.text(24.0, Weight::Light), white().with_alpha(a));
            p.text(&g.date, Rect::new(left.x, left.y + 34.0, left.w, 18.0), &v.text(12.5, Weight::Normal), dim().with_alpha(a));
        }
    }
    let mut y = left.y + 60.0;
    if let Some((sym, deg, word, _)) = &g.weather {
        let wr = Rect::new(left.x - 6.0, y - 3.0, left.w, 26.0);
        if hover == Some(Part::Weather) {
            p.fill_round(wr, 13.0, faint().with_alpha(a));
        }
        p.text(&sym.to_string(), Rect::new(left.x, y, 20.0, 20.0), &mat::sym(17.0), ip::sun().with_alpha(a));
        p.text(
            &format!("{deg} {word}"),
            Rect::new(left.x + 26.0, y, left.w - 30.0, 20.0),
            &v.text(13.0, Weight::Medium),
            white().with_alpha(a),
        );
        hot.push((wr, Part::Weather));
        y += 30.0;
    }
    if let Some((what, when)) = &g.next {
        let nr = Rect::new(left.x - 6.0, y - 3.0, left.w, 40.0);
        if hover == Some(Part::Agenda) {
            p.fill_round(nr, 12.0, faint().with_alpha(a));
        }
        p.fill_round(Rect::new(left.x, y, 3.0, 34.0), 1.5, ip::BLUE.with_alpha(a));
        p.text(when, Rect::new(left.x + 10.0, y, left.w - 14.0, 16.0), &v.text(11.5, Weight::SemiBold), dim().with_alpha(a));
        p.text(what, Rect::new(left.x + 10.0, y + 16.0, left.w - 14.0, 18.0), &v.text(13.0, Weight::Medium), white().with_alpha(a));
        hot.push((nr, Part::Agenda));
    }
    let arc = Rect::new(left.right() + 16.0, b.y + 4.0, b.right() - left.right() - 16.0, b.h - 8.0);
    match (d, times) {
        (Some(d), Some(t)) => {
            let mut marks = Vec::new();
            if let Some(r) = t.sunrise() {
                marks.push((r, tr("Sunrise").to_string(), prayer::clock(r, d.h12)));
            }
            marks.push((t.sun.noon, tr("Noon").to_string(), prayer::clock(t.sun.noon, d.h12)));
            if let Some(s) = t.sunset {
                marks.push((s, tr("Sunset").to_string(), prayer::clock(s, d.h12)));
            }
            sun_arc(p, v, d, t, arc, c, a, &marks);
        }
        _ => {
            empty(p, v, arc, symbols::WB_TWILIGHT, c, tr("Turn on the weather, or set a place for prayer times, to see the sun's path"), a)
        }
    }
}

fn prayer_page(p: &mut Painter, v: &View, h: &HubView, b: Rect, c: Color, a: f32) {
    let Some(d) = h.day.as_ref() else { return };
    let Some(t) = d.times.as_ref() else {
        empty(p, v, b, symbols::MOSQUE, c, tr("Set a place in Settings, or turn on the weather, for prayer times"), a);
        return;
    };
    let left = Rect::new(b.x, b.y, 190.0, b.h);
    let next = t.next_after(d.now, false);
    match next {
        Some((pr, at)) => {
            p.text(tr("Next"), Rect::new(left.x, left.y, left.w, 18.0), &v.text(12.5, Weight::Medium), dim().with_alpha(a));
            p.text(
                &format!("{} {}", pr.name(), prayer::clock(at, d.h12)),
                Rect::new(left.x, left.y + 18.0, left.w, 32.0),
                &v.text(22.0, Weight::Light),
                white().with_alpha(a),
            );
            p.text(
                &tr_fmt("in {time}", &[("time", &prayer::until(d.now, at))]),
                Rect::new(left.x, left.y + 52.0, left.w, 20.0),
                &v.text(13.5, Weight::SemiBold),
                c.mix(white(), 0.3).with_alpha(a),
            );
        }
        None => {
            let fajr = t.get(Prayer::Fajr).map(|f| prayer::clock(f, d.h12)).unwrap_or_default();
            p.text(tr("Tomorrow"), Rect::new(left.x, left.y, left.w, 18.0), &v.text(12.5, Weight::Medium), dim().with_alpha(a));
            p.text(
                &format!("{} {fajr}", Prayer::Fajr.name()),
                Rect::new(left.x, left.y + 18.0, left.w, 32.0),
                &v.text(22.0, Weight::Light),
                white().with_alpha(a),
            );
        }
    }
    let sub = if d.place.is_empty() { d.method.clone() } else { format!("{} \u{00B7} {}", d.method, d.place) };
    p.text(&sub, Rect::new(left.x, left.bottom() - 18.0, left.w, 18.0), &v.text(11.5, Weight::Normal), dim().with_alpha(0.8 * a));
    // The day's six times, the next one lit.
    let grid = Rect::new(left.right() + 14.0, b.y + 2.0, b.right() - left.right() - 14.0, b.h - 4.0);
    let (cols, gap) = (3usize, 8.0);
    let cw = (grid.w - gap * (cols - 1) as f32) / cols as f32;
    let rh = (grid.h - gap) / 2.0;
    for (i, (pr, at)) in t.list().into_iter().enumerate() {
        let r = Rect::new(grid.x + (i % cols) as f32 * (cw + gap), grid.y + (i / cols) as f32 * (rh + gap), cw, rh);
        let is_next = next.is_some_and(|n| n.0 == pr);
        let past = at <= d.now && !is_next;
        let fill = if is_next { c.with_alpha(0.28) } else { faint() };
        p.fill_round(r, 14.0, fill.with_alpha(fill.a * a));
        let ink_a = if past { 0.5 } else { 1.0 };
        let glyph = if pr == Prayer::Sunrise { symbols::WB_TWILIGHT } else { symbols::MOSQUE };
        p.text(
            &glyph.to_string(),
            Rect::new(r.x + 10.0, r.y + 10.0, 16.0, 16.0),
            &mat::sym(13.0),
            (if is_next { c.mix(white(), 0.3) } else { dim() }).with_alpha(a * ink_a),
        );
        p.text(pr.name(), Rect::new(r.x + 30.0, r.y + 9.0, r.w - 36.0, 18.0), &v.text(12.0, Weight::Medium), dim().with_alpha(a * ink_a));
        p.text(
            &prayer::clock(at, d.h12),
            Rect::new(r.x + 10.0, r.bottom() - 30.0, r.w - 16.0, 24.0),
            &v.text(17.0, Weight::SemiBold),
            white().with_alpha(a * ink_a),
        );
    }
}

fn playing(p: &mut Painter, v: &View, b: Rect, c: Color, a: f32, hover: Option<Part>, hot: &mut Vec<(Rect, Part)>) {
    let Some(m) = v.media.as_ref() else {
        empty(p, v, b, symbols::MUSIC_NOTE, c, tr("Nothing playing"), a);
        return;
    };
    let art = Rect::new(b.x, b.y + (b.h - 76.0) / 2.0, 76.0, 76.0);
    match &m.art {
        Some(bmp) => {
            if p.push_round_clip(art, 16.0, a) {
                p.bitmap_cover(bmp, art, 1.0);
                p.pop_layer();
            }
        }
        None => {
            p.fill_round(art, 16.0, c.with_alpha(0.18 * a));
            p.text(&symbols::MUSIC_NOTE.to_string(), art, &mat::sym_filled(32.0), c.with_alpha(a));
        }
    }
    let x = art.right() + 16.0;
    let controls_w = 150.0;
    let tw = b.right() - x - controls_w - 10.0;
    let title = if m.title.is_empty() { m.app.clone() } else { m.title.clone() };
    p.text(&title, Rect::new(x, art.y + 6.0, tw, 22.0), &v.text(16.0, Weight::SemiBold), white().with_alpha(a));
    p.text(&m.artist, Rect::new(x, art.y + 29.0, tw, 20.0), &v.text(13.0, Weight::Normal), dim().with_alpha(a));
    p.text(&m.app, Rect::new(x, art.y + 50.0, tw - 30.0, 18.0), &v.text(11.5, Weight::Normal), dim().with_alpha(0.7 * a));
    ip::bars(p, Rect::new(x + tw - 20.0, art.y + 52.0, 20.0, 14.0), c.with_alpha(a), v.t, m.playing);
    let cy = b.y + b.h / 2.0;
    let cx = b.right() - controls_w / 2.0;
    let [px, _, nx] = wex_core::i18n::transport_order([-52.0, 0.0, 52.0], p.mirrored());
    let side = |dx: f32| Rect::new(cx + dx - 18.0, cy - 18.0, 36.0, 36.0);
    let off = |on: bool| if on { a } else { 0.35 * a };
    circle_button(
        p,
        side(px),
        symbols::SKIP_PREVIOUS,
        Color::TRANSPARENT,
        white().with_alpha(off(m.can_prev)),
        hover == Some(Part::Prev),
        24.0,
    );
    hot.push((side(px), Part::Prev));
    let big = Rect::new(cx - 24.0, cy - 24.0, 48.0, 48.0);
    circle_button(
        p,
        big,
        if m.playing { symbols::PAUSE } else { symbols::PLAY_ARROW },
        white().with_alpha(a),
        ink().with_alpha(a),
        hover == Some(Part::Toggle),
        28.0,
    );
    hot.push((big, Part::Toggle));
    circle_button(
        p,
        side(nx),
        symbols::SKIP_NEXT,
        Color::TRANSPARENT,
        white().with_alpha(off(m.can_next)),
        hover == Some(Part::Next),
        24.0,
    );
    hot.push((side(nx), Part::Next));
}

fn focus(p: &mut Painter, v: &View, b: Rect, c: Color, a: f32, hover: Option<Part>, hot: &mut Vec<(Rect, Part)>) {
    let cy = b.y + b.h / 2.0;
    let (cx, radius) = (b.x + 48.0, 42.0);
    let (frac, big, sub) = match (v.focus, v.timer.as_ref()) {
        (Some((left, all)), _) => (1.0 - left as f32 / all.max(1) as f32, timers::clock(left, false), tr("Focus").to_string()),
        (None, Some(t)) => (
            t.progress(v.now_ms),
            timers::clock(t.left_ms(v.now_ms), false),
            if t.label.is_empty() { tr("Timer").to_string() } else { t.label.clone() },
        ),
        _ => (0.0, "25:00".to_string(), tr("Ready").to_string()),
    };
    ring(p, cx, cy, radius, frac, c.with_alpha(a), 6.0);
    p.text(
        &big,
        Rect::new(cx - radius, cy - 14.0, radius * 2.0, 24.0),
        &v.text(17.0, Weight::SemiBold).align(Align::Center),
        white().with_alpha(a),
    );
    p.text(
        &sub,
        Rect::new(cx - radius, cy + 9.0, radius * 2.0, 16.0),
        &v.text(11.0, Weight::Medium).align(Align::Center),
        dim().with_alpha(a),
    );
    // What can be started, in two rows.
    let x0 = cx + radius + 28.0;
    let w = b.right() - x0;
    let bw = (w - 10.0) / 2.0;
    let row = |i: f32| cy - 38.0 + i * 44.0;
    let focus_label = if v.focus.is_some() { tr("End focus") } else { tr("Focus 25 min") };
    let buttons: [(Rect, &str, Part, bool); 4] = [
        (Rect::new(x0, row(0.0), bw, 34.0), focus_label, Part::FocusToggle, true),
        (Rect::new(x0 + bw + 10.0, row(0.0), bw, 34.0), tr("Timer 5 min"), Part::TimerFor(5), false),
        (Rect::new(x0, row(1.0), bw, 34.0), tr("Timer 10 min"), Part::TimerFor(10), false),
        (
            Rect::new(x0 + bw + 10.0, row(1.0), bw, 34.0),
            if v.stopwatch.running() { tr("Stop stopwatch") } else { tr("Stopwatch") },
            Part::SwToggle,
            false,
        ),
    ];
    for (r, label, part, lead) in buttons {
        let (fill, fg) = if lead { (c.with_alpha(0.3), c.mix(white(), 0.4)) } else { (faint(), white()) };
        pill_button(p, v, r, label, fill.with_alpha(fill.a * a), fg.with_alpha(a), hover == Some(part));
        hot.push((r, part));
    }
    if v.stopwatch.active() {
        let t = timers::clock(v.stopwatch.elapsed(v.now_ms), false);
        p.text(&t, Rect::new(x0, row(1.0) + 38.0, w, 16.0), &v.text(11.5, Weight::Medium).align(Align::Trailing), ip::CYAN.with_alpha(a));
    }
}

#[allow(clippy::too_many_arguments)]
fn devices(p: &mut Painter, v: &View, h: &HubView, b: Rect, c: Color, a: f32, hover: Option<Part>, hot: &mut Vec<(Rect, Part)>) {
    let foot_y = b.bottom() - 26.0;
    chip(p, v, b.right(), foot_y, tr("Bluetooth"), Part::BtSettings, a, hover, hot);
    if h.devices.is_empty() {
        empty(p, v, Rect::new(b.x, b.y, b.w, foot_y - b.y), symbols::DEVICES, c, tr("No devices connected"), a);
        return;
    }
    let rows = ((foot_y - 6.0 - b.y) / 30.0).floor().max(1.0) as usize;
    for (i, d) in h.devices.iter().take(rows).enumerate() {
        let y = b.y + i as f32 * 30.0;
        p.text(&d.glyph.to_string(), Rect::new(b.x, y + 3.0, 22.0, 22.0), &mat::sym(17.0), c.with_alpha(a));
        p.text(&d.name, Rect::new(b.x + 30.0, y, b.w - 190.0, 28.0), &v.text(13.5, Weight::Medium), white().with_alpha(a));
        let bar = Rect::new(b.right() - 130.0, y + 11.0, 80.0, 6.0);
        match d.battery {
            Some(pct) => {
                p.fill_round(bar, 3.0, faint().with_alpha(a));
                let low = pct <= 20;
                let fill = if low {
                    ip::RED
                } else if d.charging {
                    ip::GREEN
                } else {
                    white()
                };
                p.fill_round(Rect::new(bar.x, bar.y, bar.w * pct as f32 / 100.0, bar.h), 3.0, fill.with_alpha(a));
                let label = if d.charging { format!("{pct}% \u{26A1}") } else { format!("{pct}%") };
                p.text(
                    &label,
                    Rect::new(bar.right() + 8.0, y, 42.0, 28.0),
                    &v.text(12.5, Weight::SemiBold).align(Align::Trailing),
                    white().with_alpha(a),
                );
            }
            None => p.text(
                tr("Connected"),
                Rect::new(bar.x, y, 130.0, 28.0),
                &v.text(12.0, Weight::Normal).align(Align::Trailing),
                dim().with_alpha(a),
            ),
        }
    }
}

fn note(p: &mut Painter, v: &View, h: &HubView, b: Rect, c: Color, a: f32, hot: &mut Vec<(Rect, Part)>) {
    let field = b;
    let fill = if h.typing { white().with_alpha(0.12) } else { faint() };
    p.fill_round(field, 16.0, fill.with_alpha(fill.a * a));
    if h.typing {
        p.stroke_round(field.inset(0.5, 0.5), 15.5, c.with_alpha(0.8 * a), 1.0);
    }
    let text = field.inset(14.0, 10.0);
    if let (Some(nb), Some(theme)) = (h.note.as_ref(), h.theme.as_ref()) {
        nb.borrow_mut().paint(p, text, theme, h.typing, true);
    }
    let _ = v;
    hot.push((field, Part::NoteEdit));
}

fn system(p: &mut Painter, v: &View, h: &HubView, b: Rect, c: Color, a: f32) {
    let Some(s) = &h.system else {
        empty(p, v, b, symbols::MEMORY, c, tr("Reading\u{2026}"), a);
        return;
    };
    let gap = 12.0;
    let cw = (b.w - 2.0 * gap) / 3.0;
    let cols: [(&str, String, &Series, f32, Color); 3] = [
        (tr("Processor"), meters::percent(s.cpu), &s.cpu_line, 100.0, c),
        (tr("Memory"), meters::percent(s.mem), &s.mem_line, 100.0, ip::CYAN),
        (tr("Network"), format!("\u{2193} {}", meters::rate(s.down)), &s.net_line, s.net_scale, ip::BLUE),
    ];
    for (i, (name, value, line, full, col)) in cols.into_iter().enumerate() {
        let r = Rect::new(b.x + i as f32 * (cw + gap), b.y, cw, b.h);
        p.fill_round(r, 16.0, faint().with_alpha(faint().a * a));
        let inner = r.inset(12.0, 10.0);
        p.text(name, Rect::new(inner.x, inner.y, inner.w, 16.0), &v.text(12.0, Weight::Medium), dim().with_alpha(a));
        p.text(&value, Rect::new(inner.x, inner.y + 16.0, inner.w, 26.0), &v.text(18.0, Weight::SemiBold), white().with_alpha(a));
        let g = Rect::new(inner.x, inner.y + 48.0, inner.w, inner.h - 48.0);
        let pts: Vec<(f32, f32)> = line.points(g.w, g.h, full).into_iter().map(|(x, y)| (g.x + x, g.y + y)).collect();
        if pts.len() > 1 {
            p.polyline(&pts, col.with_alpha(a), 2.0);
        }
        if i == 2 {
            p.text(
                &format!("\u{2191} {}", meters::rate(s.up)),
                Rect::new(inner.x, inner.bottom() - 14.0, inner.w, 14.0),
                &v.text(11.0, Weight::Normal).align(Align::Trailing),
                dim().with_alpha(a),
            );
        }
    }
}

// ---- Drop targets ------------------------------------------------------

/// What the drop targets show.
pub struct DropView {
    pub layout: hub::DropLayout,
    pub targets: Vec<hub::Target>,
    /// Each target's label (a recent folder's is its name).
    pub names: Vec<String>,
    pub hover: Option<usize>,
    /// How far the rest on a group has come (0–1).
    pub spring: f32,
    /// What is dragged ("3 items").
    pub what: String,
    pub group: Option<hub::Target>,
    pub anchor: wex_core::island::Anchor,
}

/// A target's colour.
pub fn target_color(t: hub::Target) -> Color {
    use hub::Target as T;
    match t {
        T::Keep => color(Page::Shelf),
        T::Share => ip::BLUE,
        T::PathMove | T::CopyPath | T::MoveTo | T::Folder(_) => color(Page::Clipboard),
        T::Tools | T::Zip | T::Convert | T::Resize => color(Page::Focus),
        T::Back => white(),
    }
}

/// The fan's little capsule over its targets.
fn fan_head(r: Rect, anchor: wex_core::island::Anchor) -> Rect {
    let (w, h) = (300.0, 44.0);
    let x = r.x + (r.w - w) / 2.0;
    match anchor {
        wex_core::island::Anchor::Top => Rect::new(x, r.y, w, h),
        wex_core::island::Anchor::Bottom => Rect::new(x, r.bottom() - h, w, h),
    }
}

/// The glass behind the targets: one capsule, or (the fan) a small one
/// with each target its own.
pub fn drop_backdrop(p: &mut Painter, d: &DropView, look: Look, laid: Rect, cur: Rect, alpha: f32) {
    if d.layout != hub::DropLayout::Fan {
        ip::capsule(p, look, cur, alpha, d.hover.and_then(|i| d.targets.get(i)).map(|t| target_color(*t)));
        return;
    }
    ip::capsule(p, look, map(fan_head(laid, d.anchor), laid, cur), alpha, None);
    for (i, r) in hub::drop_rects(d.layout, d.targets.len(), laid, d.anchor).into_iter().enumerate() {
        let rim = (d.hover == Some(i)).then(|| target_color(d.targets[i]));
        ip::capsule(p, look, map(r, laid, cur), alpha, rim);
    }
}

/// The targets, laid out in `r`.
pub fn drops(p: &mut Painter, v: &View, d: &DropView, r: Rect, a: f32, hot: &mut Vec<(Rect, Part)>) {
    let rects = hub::drop_rects(d.layout, d.targets.len(), r, d.anchor);
    for (i, rect) in rects.iter().enumerate() {
        hot.push((*rect, Part::Drop(i)));
    }
    if a <= 0.01 {
        return;
    }
    if d.layout == hub::DropLayout::Fan {
        let head = fan_head(r, d.anchor);
        p.text(&symbols::INBOX.to_string(), Rect::new(head.x + 16.0, head.y, 22.0, head.h), &mat::sym(17.0), dim().with_alpha(a));
        p.text(&d.what, Rect::new(head.x + 44.0, head.y, head.w - 60.0, head.h), &v.text(13.5, Weight::SemiBold), white().with_alpha(a));
    }
    for (i, (rect, t)) in rects.iter().zip(&d.targets).enumerate() {
        let on = d.hover == Some(i);
        let c = target_color(*t);
        let name = d.names.get(i).map(String::as_str).unwrap_or_default();
        match d.layout {
            hub::DropLayout::Fan => {
                if on {
                    p.fill_round(rect.inset(2.0, 2.0), (rect.h - 4.0) / 2.0, c.with_alpha(0.3 * a));
                }
                let ir = Rect::new(rect.x + 10.0, rect.y + (rect.h - 26.0) / 2.0, 26.0, 26.0);
                p.fill_circle(ir.x + 13.0, ir.y + 13.0, 13.0, c.with_alpha((if on { 1.0 } else { 0.22 }) * a));
                p.text(&t.symbol().to_string(), ir, &mat::sym_filled(15.0), (if on { ink() } else { c }).with_alpha(a));
                p.text(
                    name,
                    Rect::new(ir.right() + 8.0, rect.y, rect.right() - ir.right() - 14.0, rect.h),
                    &v.text(12.5, Weight::SemiBold),
                    white().with_alpha(a),
                );
            }
            _ => {
                // A tile: a round icon, the name and a line under it.
                let big = rect.h >= 80.0;
                let tile = if on { rect.inset(-2.0, -2.0) } else { *rect };
                let fill = if on { c.with_alpha(0.28) } else { faint() };
                p.fill_round(tile, 18.0, fill.with_alpha(fill.a * a));
                if on {
                    p.stroke_round(tile.inset(0.5, 0.5), 17.5, c.with_alpha(0.9 * a), 1.5);
                }
                let (icon, size) = if big { (40.0, 20.0) } else { (30.0, 16.0) };
                let (ix, iy) = if big { (rect.x + 14.0, rect.y + 14.0) } else { (rect.x + 10.0, rect.y + (rect.h - icon) / 2.0) };
                let ir = Rect::new(ix, iy, icon, icon);
                p.fill_circle(ir.x + icon / 2.0, ir.y + icon / 2.0, icon / 2.0, c.with_alpha((if on { 1.0 } else { 0.22 }) * a));
                p.text(&t.symbol().to_string(), ir, &mat::sym_filled(size), (if on { ink() } else { c }).with_alpha(a));
                if t.is_group() || *t == hub::Target::Back {
                    // The rest fills a ring round the icon; then it opens.
                    if on && d.spring > 0.0 {
                        ring(p, ir.x + icon / 2.0, ir.y + icon / 2.0, icon / 2.0 + 4.0, d.spring, c.with_alpha(a), 2.5);
                    } else if t.is_group() {
                        let ch = Rect::new(rect.right() - 26.0, rect.y + 10.0, 18.0, 18.0);
                        p.text(&symbols::CHEVRON_RIGHT.to_string(), ch, &mat::sym(16.0), dim().with_alpha(a));
                    }
                }
                if big {
                    let ty = ir.bottom() + 8.0;
                    p.text(name, Rect::new(rect.x + 14.0, ty, rect.w - 20.0, 18.0), &v.text(13.5, Weight::SemiBold), white().with_alpha(a));
                    let hint = t.hint();
                    if !hint.is_empty() && ty + 36.0 <= rect.bottom() {
                        p.text(
                            hint,
                            Rect::new(rect.x + 14.0, ty + 18.0, rect.w - 20.0, 16.0),
                            &v.text(11.5, Weight::Normal),
                            dim().with_alpha(a),
                        );
                    }
                } else {
                    p.text(
                        name,
                        Rect::new(ir.right() + 8.0, rect.y, rect.right() - ir.right() - 12.0, rect.h),
                        &v.text(12.5, Weight::SemiBold),
                        white().with_alpha(a),
                    );
                }
            }
        }
    }
    // What is dragged, in the halves' corner.
    if d.layout == hub::DropLayout::Halves {
        if let Some(first) = rects.first() {
            let tr_ = Rect::new(first.x, first.bottom() - 26.0, first.w - 14.0, 18.0);
            p.text(&d.what, tr_, &v.text(11.5, Weight::Medium).align(Align::Trailing), dim().with_alpha(a));
        }
    }
    let _ = d.group;
}
