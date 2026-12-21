//! Drawing helpers for the Material look every surface shares: islands
//! over glass, apps as symbols in tonal shapes, symbol text, and the clock
//! painted tweens run on.

use std::cell::Cell;
use std::time::Instant;

use wex_core::design::Tokens;
use wex_core::material::Tint;
use wex_core::shape::{self, Shape};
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

/// Material symbols at `size` DIPs, centred.
pub fn sym(size: f32) -> TextStyle {
    TextStyle::new(symbols::FONT, size).align(Align::Center)
}

/// Filled Material symbols at `size` DIPs, centred.
pub fn sym_filled(size: f32) -> TextStyle {
    TextStyle::new(symbols::FONT_FILLED, size).align(Align::Center)
}

pub fn text(family: &str, size: f32, weight: Weight) -> TextStyle {
    TextStyle::new(family, size).weight(weight)
}

/// A soft shadow under a rounded shape: a few faint, growing layers.
pub fn shadow(p: &mut Painter, r: Rect, radius: f32, dark: bool, strength: f32) {
    let a = if dark { 0.10 } else { 0.05 } * strength;
    for i in 1..=4 {
        let g = i as f32 * 1.5;
        let rr = Rect::new(r.x - g * 0.5, r.y - g * 0.2 + g * 0.6, r.w + g, r.h + g * 0.6);
        p.fill_round(rr, radius + g * 0.5, Color::BLACK.with_alpha(a / i as f32));
    }
}

/// An island: glass (the blurred wallpaper) under a tonal tint, a soft
/// shadow and a hairline edge.
pub fn island(p: &mut Painter, r: Rect, radius: f32, tint: Color, t: &Tokens) {
    shadow(p, r, radius, t.dark, 1.0);
    p.backdrop(r, radius);
    p.fill_round(r, radius, tint);
    p.stroke_round(r, radius, t.m.outline_variant.with_alpha(if t.dark { 0.35 } else { 0.5 }), 1.0);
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
/// accent, the others tonal; `hint-buttonStyle` makes one green or red.
pub fn button_colors(t: &Tokens, style: wex_core::toast::ButtonStyle, first: bool) -> (Color, Color) {
    use wex_core::toast::ButtonStyle;
    let m = &t.m;
    match style {
        ButtonStyle::Success => {
            let g = t.tints[3];
            (g.fill, g.on_fill)
        }
        ButtonStyle::Critical => (m.error, m.on_error),
        ButtonStyle::Default if first => (m.primary, m.on_primary),
        ButtonStyle::Default => (m.secondary_container, m.on_secondary_container),
    }
}

/// How big an app's own picture is drawn inside a 48-DIP shape.
pub const PICTURE_IN_48: f32 = 30.0;

/// An app in its tonal shape, filling the square `r`. `lift` (0..1) is
/// hover: a state layer; `dim` fades minimized apps.
#[allow(clippy::too_many_arguments)]
pub fn app(p: &mut Painter, r: Rect, key: &str, m: &Mark, t: &Tokens, family: &str, lift: f32, dim: bool) {
    let tint = tint_of(t, key);
    let sh = Shape::for_key(key);
    let alpha = if dim { 0.7 } else { 1.0 };
    match m {
        Mark::Symbol(c) => {
            p.fill_shape(r, sh, tint.container.with_alpha(tint.container.a * alpha), 0.0);
            if lift > 0.0 {
                p.fill_shape(r, sh, tint.on_container.with_alpha(0.08 * lift), 0.0);
            }
            p.text(&c.to_string(), r, &sym_filled((r.h * 0.5).round()), tint.on_container.with_alpha(alpha));
        }
        Mark::Picture(b) => {
            // Its own colours on a neutral shape.
            p.fill_shape(r, sh, t.m.surface_container_highest.with_alpha(0.9 * alpha), 0.0);
            if lift > 0.0 {
                p.fill_shape(r, sh, t.m.on_surface.with_alpha(0.08 * lift), 0.0);
            }
            let s = (r.h * PICTURE_IN_48 / 48.0).round();
            let ir = Rect::new((r.x + (r.w - s) / 2.0).round(), (r.y + (r.h - s) / 2.0).round(), s, s);
            p.icon(b, ir, alpha);
        }
        Mark::Letter(l) => {
            p.fill_shape(r, sh, tint.container.with_alpha(tint.container.a * alpha), 0.0);
            if lift > 0.0 {
                p.fill_shape(r, sh, tint.on_container.with_alpha(0.08 * lift), 0.0);
            }
            let st = TextStyle::new(family, (r.h * 0.42).round()).align(Align::Center).weight(Weight::SemiBold);
            p.text(l, r, &st, tint.on_container.with_alpha(alpha));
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

/// The local hour (0..23).
pub fn local_hour() -> u32 {
    unsafe { windows::Win32::System::SystemInformation::GetLocalTime().wHour as u32 }
}
