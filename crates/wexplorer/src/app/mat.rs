//! Drawing helpers every surface shares: islands of glass with one soft
//! shadow and a lit rim, apps as their own pictures, line icons, and the
//! clock painted tweens run on.

use std::cell::Cell;
use std::time::Instant;

use wex_core::design::Tokens;
use wex_core::material::Tint;
use wex_core::shape;
use wex_core::{symbols, Color, Rect};
use wex_win::gfx::{Align, Painter, TextStyle, Weight};
use windows::Win32::Graphics::Direct2D::ID2D1Bitmap1;

thread_local! {
    static EPOCH: Cell<Option<Instant>> = const { Cell::new(None) };
}

/// Seconds since the shell started: the clock painted tweens run on.
pub fn now() -> f64 {
    EPOCH.with(|e| {
        let start = e.get().unwrap_or_else(|| {
            let n = Instant::now();
            e.set(Some(n));
            n
        });
        start.elapsed().as_secs_f64()
    })
}

/// Line icons at `size` DIPs, centred.
pub fn sym(size: f32) -> TextStyle {
    TextStyle::new(symbols::FONT, size).align(Align::Center)
}

/// Filled icons at `size` DIPs, centred: for what is on or chosen.
pub fn sym_filled(size: f32) -> TextStyle {
    TextStyle::new(symbols::FONT_FILLED, size).align(Align::Center)
}

pub fn text(family: &str, size: f32, weight: Weight) -> TextStyle {
    // Every size lands on the one type scale.
    TextStyle::new(family, wex_core::design::ty::snap(size)).weight(weight)
}

/// One soft shadow under a rounded shape: a few faint layers, each wider
/// and lower than the last, so it reads as a single blur below the shape.
pub fn shadow(p: &mut Painter, r: Rect, radius: f32, dark: bool, strength: f32) {
    wex_win::calm::shadow(p, r, radius, dark, strength);
}

/// An island: glass (the blurred wallpaper) under a quiet tint, one soft
/// shadow and a hairline rim, lit at the top.
pub fn island(p: &mut Painter, r: Rect, radius: f32, tint: Color, t: &Tokens) {
    if !t.high_contrast {
        shadow(p, r, radius, t.dark, 1.0);
    }
    p.glass(r, radius, tint, t.rim, t.stroke, t.sheen);
}

/// A taskbar island: glass under a quiet tint and one soft shadow, with no
/// rim round it (an outline reads as a border at the screen's edge).
pub fn island_clear(p: &mut Painter, r: Rect, radius: f32, tint: Color, t: &Tokens) {
    if t.high_contrast {
        // High contrast keeps its outline: the edge must show.
        return island(p, r, radius, tint, t);
    }
    shadow(p, r, radius, t.dark, 1.0);
    p.backdrop(r, radius);
    p.fill_round(r, radius, tint);
    if t.sheen > 0.0 {
        let h = (r.h * 0.6).min(160.0);
        p.fill_round_gradient(r, radius, r.y, r.y + h, Color::WHITE.with_alpha(t.sheen), Color::WHITE.with_alpha(0.0));
    }
}

/// The Start mark of the lens and the shelf: a ring with a dot of the
/// accent at its lower end.
pub fn ring_mark(p: &mut Painter, r: Rect, ink: Color, accent: Color, ring_bg: Color) {
    let (cx, cy) = (r.x + r.w / 2.0, r.y + r.h / 2.0);
    let rad = (r.w.min(r.h) * 0.25).max(5.0);
    let w = (rad * 0.24).clamp(1.6, 3.0);
    p.stroke_circle(cx, cy, rad, ink, w);
    let (dx, dy) = (cx + rad * 0.72, cy + rad * 0.72);
    let d = (rad * 0.42).max(2.5);
    p.fill_circle(dx, dy, d + w, ring_bg);
    p.fill_circle(dx, dy, d, accent);
}

/// A group of controls on glass: a soft veil, lighter on hover.
pub fn group(p: &mut Painter, r: Rect, radius: f32, t: &Tokens, hover: f32) {
    p.fill_round(r, radius, t.group);
    if hover > 0.0 {
        p.fill_round(r, radius, t.group_hover.with_alpha((t.group_hover.a - t.group.a).max(0.0) * hover));
    }
}

/// What stands for an app: a symbol, or its own picture.
#[derive(Clone)]
pub enum Mark {
    Symbol(char),
    Picture(ID2D1Bitmap1),
    /// The first letter of its name.
    Letter(String),
}

/// How an app is drawn for its name and target (path, AUMID).
pub fn mark(symbols_on: bool, name: &str, target: &str, picture: Option<ID2D1Bitmap1>) -> Mark {
    if symbols_on {
        if let Some(c) = symbols::for_app(name, target) {
            return Mark::Symbol(c);
        }
    }
    match picture {
        Some(b) => Mark::Picture(b),
        None => Mark::Letter(name.chars().find(|c| c.is_alphanumeric()).map(|c| c.to_uppercase().collect()).unwrap_or_default()),
    }
}

/// The tinted family an app's shape takes.
pub fn tint_of(t: &Tokens, key: &str) -> Tint {
    t.tints[shape::tint_for_key(key)]
}

/// A notification button's fill and text: the first is filled with the
/// accent, the others quiet; `hint-buttonStyle` makes one green or red.
pub fn button_colors(t: &Tokens, style: wex_core::toast::ButtonStyle, first: bool) -> (Color, Color) {
    use wex_core::toast::ButtonStyle;
    let m = &t.m;
    match style {
        ButtonStyle::Success => {
            let g = t.tints[3];
            (g.fill, g.on_fill)
        }
        ButtonStyle::Critical => (m.error, m.on_error),
        ButtonStyle::Default if first => (t.accent, t.text_on_accent),
        ButtonStyle::Default => (t.control, m.on_surface),
    }
}

/// How big an app's own picture is drawn inside a 48-DIP cell.
pub const PICTURE_IN_48: f32 = 30.0;

/// An app filling the square `r`: its own picture as it is, or a line
/// symbol or its first letter on a quiet rounded square. `lift` (0..1) is
/// hover; `dim` fades minimized apps.
#[allow(clippy::too_many_arguments)]
pub fn app(p: &mut Painter, r: Rect, key: &str, m: &Mark, t: &Tokens, family: &str, lift: f32, dim: bool) {
    let tint = tint_of(t, key);
    let alpha = if dim { 0.62 } else { 1.0 };
    let radius = (r.h * 0.28).round();
    if lift > 0.0 {
        p.fill_round(r, radius, t.subtle_hover.with_alpha(t.subtle_hover.a * 1.4 * lift));
    }
    let square = scaled(r, 0.72);
    match m {
        Mark::Symbol(c) => {
            p.fill_round(square, (square.h * 0.3).round(), tint.container.with_alpha(tint.container.a * alpha));
            p.text(&c.to_string(), square, &sym((square.h * 0.6).round()), tint.on_container.with_alpha(alpha));
        }
        Mark::Picture(b) => {
            let s = (r.h * PICTURE_IN_48 / 48.0).round();
            let ir = Rect::new((r.x + (r.w - s) / 2.0).round(), (r.y + (r.h - s) / 2.0).round(), s, s);
            p.icon(b, ir, alpha);
        }
        Mark::Letter(l) => {
            p.fill_round(square, (square.h * 0.3).round(), tint.container.with_alpha(tint.container.a * alpha));
            let st = TextStyle::new(family, (square.h * 0.48).round()).align(Align::Center).weight(Weight::SemiBold);
            p.text(l, square, &st, tint.on_container.with_alpha(alpha));
        }
    }
}

/// `r` grown (or shrunk) by `k` around its centre.
pub fn scaled(r: Rect, k: f32) -> Rect {
    let (w, h) = (r.w * k, r.h * k);
    Rect::new(r.x + (r.w - w) / 2.0, r.y + (r.h - h) / 2.0, w, h)
}

pub fn lerp(a: f32, b: f32, t: f32) -> f32 {
    a + (b - a) * t
}

/// The four rounded squares of the Start button.
pub fn start_glyph(p: &mut Painter, r: Rect, c: Color) {
    let sq = (r.w * 0.2).round().max(3.0);
    let gap = (r.w * 0.07).round().max(1.0);
    let ox = r.x + (r.w - 2.0 * sq - gap) / 2.0;
    let oy = r.y + (r.h - 2.0 * sq - gap) / 2.0;
    for (dx, dy) in [(0.0, 0.0), (1.0, 0.0), (0.0, 1.0), (1.0, 1.0)] {
        p.fill_round(Rect::new(ox + dx * (sq + gap), oy + dy * (sq + gap), sq, sq), sq * 0.3, c);
    }
}

/// How every surface answers the pointer: hover lifts and presses ease
/// in on a quick spring and out on the standard curve, in the same time
/// everywhere (instantly with animations off).
pub fn hover_motion(animations: bool) -> (f32, wex_core::motion::Easing, wex_core::motion::Easing) {
    use wex_core::motion::Easing;
    if animations {
        (HOVER_SECS, Easing::SPRING_FAST, Easing::Standard)
    } else {
        (0.0, Easing::Linear, Easing::Linear)
    }
}

/// The time a hover lift takes, everywhere.
pub const HOVER_SECS: f32 = 0.22;

/// Today's date in the user's language with a picture like
/// "dddd, d MMMM" ("Monday, 16 November").
pub fn date_as(picture: &str) -> String {
    use windows::core::HSTRING;
    use windows::Win32::Globalization::{GetDateFormatEx, ENUM_DATE_FORMATS_FLAGS};
    let mut buf = [0u16; 128];
    let n = unsafe {
        GetDateFormatEx(windows::core::PCWSTR::null(), ENUM_DATE_FORMATS_FLAGS(0), None, &HSTRING::from(picture), Some(&mut buf), None)
    };
    String::from_utf16_lossy(&buf[..(n.max(1) as usize - 1).min(buf.len())])
}

fn locale_info(what: u32) -> Option<String> {
    use windows::Win32::Globalization::GetLocaleInfoEx;
    let mut buf = [0u16; 96];
    let n = unsafe { GetLocaleInfoEx(windows::core::PCWSTR::null(), what, Some(&mut buf)) };
    let s = String::from_utf16_lossy(&buf[..(n.max(1) as usize - 1).min(buf.len())]);
    (!s.trim().is_empty()).then_some(s)
}

/// The region's picture for a month and day: "MMMM d" (US), "d MMMM"
/// (UK), "d. MMMM" (Germany), "M月d日" (China)...
pub fn month_day_picture() -> String {
    locale_info(windows::Win32::Globalization::LOCALE_SMONTHDAY).unwrap_or_else(|| "MMMM d".into())
}

/// The region's long date picture ("dddd, MMMM d, yyyy" in the US).
pub fn long_date_picture() -> String {
    locale_info(windows::Win32::Globalization::LOCALE_SLONGDATE).unwrap_or_else(|| "dddd, MMMM d, yyyy".into())
}

/// The weekday and the date the region's way: "Sunday, December 27",
/// "Sunday, 27 December", "Sonntag, 27. Dezember"; with `short`,
/// "Sun Dec 27".
pub fn weekday_date_picture(short: bool) -> String {
    let md = month_day_picture();
    if short {
        format!("ddd {}", md.replace("MMMM", "MMM"))
    } else {
        format!("dddd, {md}")
    }
}

/// Today's weekday and date, the region's way ("Sunday, December 27").
pub fn weekday_date() -> String {
    date_as(&weekday_date_picture(false))
}

/// A date and time in Windows' regional short formats ("12/27/2026
/// 1:58 PM", "27/12/2026 13:58"), as Explorer's details show them.
pub fn short_datetime(d: wex_core::files::entry::DateTime) -> String {
    use windows::core::PCWSTR;
    use windows::Win32::Foundation::SYSTEMTIME;
    use windows::Win32::Globalization::{GetTimeFormatEx, TIME_NOSECONDS};
    let (Ok(year), Ok(month), Ok(day)) = (u16::try_from(d.year), u16::try_from(d.month), u16::try_from(d.day)) else {
        return wex_core::files::entry::iso_datetime(d);
    };
    let st = SYSTEMTIME { wYear: year, wMonth: month, wDay: day, wHour: d.hour as u16, wMinute: d.minute as u16, ..Default::default() };
    let mut buf = [0u16; 64];
    let n = unsafe { GetTimeFormatEx(PCWSTR::null(), TIME_NOSECONDS, Some(&st), PCWSTR::null(), Some(&mut buf)) };
    if n <= 1 {
        return wex_core::files::entry::iso_datetime(d);
    }
    let time = String::from_utf16_lossy(&buf[..(n as usize - 1).min(buf.len())]);
    format!("{} {time}", short_date(year, month, day))
}

/// A date in Windows' regional short format ("27/12/2026", "2026/12/27",
/// "12/27/2026"...), as Explorer shows it.
pub fn short_date(year: u16, month: u16, day: u16) -> String {
    use windows::core::PCWSTR;
    use windows::Win32::Foundation::SYSTEMTIME;
    use windows::Win32::Globalization::{GetDateFormatEx, DATE_SHORTDATE};
    let st = SYSTEMTIME { wYear: year, wMonth: month, wDay: day, ..Default::default() };
    let mut buf = [0u16; 64];
    let n = unsafe { GetDateFormatEx(PCWSTR::null(), DATE_SHORTDATE, Some(&st), PCWSTR::null(), Some(&mut buf), None) };
    if n <= 1 {
        return format!("{day} {} {year}", wex_core::i18n::month_short(month as u32));
    }
    String::from_utf16_lossy(&buf[..(n as usize - 1).min(buf.len())])
}

/// The local hour (0..23).
pub fn local_hour() -> u32 {
    unsafe { windows::Win32::System::SystemInformation::GetLocalTime().wHour as u32 }
}
