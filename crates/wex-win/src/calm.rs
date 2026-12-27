//! The calm control set: the few controls every surface draws
//! (docs/DESIGN.md). Each takes its colours from [`Tokens`], so light,
//! dark, any accent and high contrast come out the same everywhere, in the
//! shell, Task Manager and Media alike.
//!
//! - Buttons are rounded rectangles (radius [`shape::CONTROL`]): the one
//!   primary action is filled with the accent, the others are a quiet
//!   control fill with a hairline, or text alone.
//! - Chips are half-height pills; a chosen chip or option is an accent veil
//!   with accent text, never a tonal block.
//! - The chosen place in a navigation list is a neutral veil with a short
//!   accent bar.
//! - Fields are a control fill with a hairline that turns to the accent
//!   when focused.

use crate::gfx::{Align, Painter, TextStyle, Weight};
use wex_core::design::{shape, Tokens};
use wex_core::geom::Rect;
use wex_core::symbols;
use wex_core::Color;

/// How a control is being touched.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct State {
    pub hover: bool,
    pub down: bool,
    /// Cannot be used now: drawn faded.
    pub off: bool,
}

impl State {
    pub fn new(hover: bool, down: bool) -> State {
        State { hover, down, off: false }
    }

    pub fn off(mut self, off: bool) -> State {
        self.off = off;
        self
    }
}

/// What a button does, which decides how loud it is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    /// The one action a surface is for: filled with the accent.
    Primary,
    /// Any other action: a quiet control with a hairline.
    Secondary,
    /// Text only, a veil on hover (Cancel, links in a row).
    Quiet,
    /// Deletes or ends something for good.
    Danger,
}

fn faded(c: Color, st: State) -> Color {
    if st.off {
        c.with_alpha(c.a * 0.4)
    } else {
        c
    }
}

/// A control's own text: Segoe UI Variable at `size`, semibold, centred.
pub fn label(family: &str, size: f32) -> TextStyle {
    TextStyle::new(family, size).weight(Weight::SemiBold).align(Align::Center)
}

/// A line symbol at `size`, centred.
pub fn sym(size: f32) -> TextStyle {
    TextStyle::new(symbols::FONT, size).align(Align::Center)
}

/// A filled symbol at `size`, centred: for what is on or chosen.
pub fn sym_filled(size: f32) -> TextStyle {
    TextStyle::new(symbols::FONT_FILLED, size).align(Align::Center)
}

/// The fill and text colour of a button of `kind`.
pub fn button_colors(kind: Kind, st: State, t: &Tokens) -> (Color, Color) {
    let (fill, fg) = match kind {
        Kind::Primary => {
            let fill = if st.down && !st.off {
                t.accent_pressed
            } else if st.hover && !st.off {
                t.accent_hover
            } else {
                t.accent
            };
            (fill, t.text_on_accent)
        }
        Kind::Secondary => (if st.hover && !st.off { t.control_hover } else { t.control }, t.text),
        Kind::Quiet => (Color::TRANSPARENT, t.text),
        Kind::Danger => {
            let base = t.critical;
            let fill = if st.down && !st.off {
                base.mix(Color::BLACK, 0.12)
            } else if st.hover && !st.off {
                base.mix(Color::WHITE, 0.08)
            } else {
                base
            };
            (fill, t.m.on_error)
        }
    };
    (faded(fill, st), faded(fg, st))
}

/// A button's background alone (for buttons that hold a symbol, or a
/// symbol and a label laid out by the caller).
pub fn button_back(p: &mut Painter, r: Rect, kind: Kind, st: State, t: &Tokens) -> Color {
    let radius = shape::CONTROL.min(r.h / 2.0);
    let (fill, fg) = button_colors(kind, st, t);
    p.fill_round(r, radius, fill);
    match kind {
        Kind::Secondary => {
            p.stroke_round(r.inset(0.5, 0.5), radius - 0.5, faded(t.control_stroke, st), 1.0);
            if st.down && !st.off {
                p.fill_round(r, radius, t.subtle_pressed);
            }
        }
        Kind::Quiet if !st.off => {
            if st.down {
                p.fill_round(r, radius, t.subtle_pressed);
            } else if st.hover {
                p.fill_round(r, radius, t.subtle_hover);
            }
        }
        _ => {}
    }
    if t.high_contrast && kind != Kind::Primary {
        p.stroke_round(r.inset(0.5, 0.5), radius - 0.5, if st.hover { t.accent } else { t.control_stroke }, 1.0);
    }
    fg
}

/// A button with a label, centred, in `font` (see [`label`]).
pub fn button(p: &mut Painter, r: Rect, text: &str, font: &TextStyle, kind: Kind, st: State, t: &Tokens) {
    let fg = button_back(p, r, kind, st, t);
    p.text(text, r, font, fg);
}

/// A button with a symbol before its label.
#[allow(clippy::too_many_arguments)]
pub fn button_with(p: &mut Painter, r: Rect, glyph: char, text: &str, font: &TextStyle, kind: Kind, st: State, t: &Tokens) {
    let fg = button_back(p, r, kind, st, t);
    let gs = (font.size + 5.0).round();
    let tw = p.gfx.measure(text, font).0;
    let w = gs + 6.0 + tw;
    let x = r.x + ((r.w - w) / 2.0).max(10.0);
    p.text(&glyph.to_string(), Rect::new(x, r.y, gs, r.h), &sym(gs), fg);
    let mut f = font.clone();
    f.align = Align::Leading;
    p.text(text, Rect::new(x + gs + 6.0, r.y, r.right() - x - gs - 6.0, r.h), &f, fg);
}

/// A symbol-only button: no fill until hovered. `color` overrides the
/// symbol's colour (secondary text by default).
pub fn icon_button(p: &mut Painter, r: Rect, glyph: char, size: f32, st: State, t: &Tokens, color: Option<Color>) {
    let radius = shape::SMALL.min(r.h / 2.0);
    if !st.off {
        if st.down {
            p.fill_round(r, radius, t.subtle_pressed);
        } else if st.hover {
            p.fill_round(r, radius, t.subtle_hover);
        }
    }
    let fg = color.unwrap_or(if st.hover { t.text } else { t.text_secondary });
    p.text(&glyph.to_string(), r, &sym(size), faded(fg, st));
}

/// The veil behind a chosen option, chip or row: the accent, faint.
pub fn accent_veil(t: &Tokens) -> Color {
    if t.high_contrast {
        t.accent
    } else {
        t.accent.with_alpha(if t.dark { 0.20 } else { 0.13 })
    }
}

/// Text on [`accent_veil`].
pub fn on_accent_veil(t: &Tokens) -> Color {
    if t.high_contrast {
        t.text_on_accent
    } else {
        t.text_accent
    }
}

/// The veil behind the chosen place in a list or navigation pane.
pub fn chosen_veil(t: &Tokens) -> Color {
    if t.high_contrast {
        t.subtle_selected
    } else {
        t.text.with_alpha(if t.dark { 0.085 } else { 0.065 })
    }
}

/// The background of an option in a row of choices (Light, Dark, Auto):
/// a quiet control with a hairline, or the accent veil when chosen.
/// Returns the text colour.
pub fn option_back(p: &mut Painter, r: Rect, on: bool, st: State, t: &Tokens) -> Color {
    let radius = shape::CONTROL.min(r.h / 2.0);
    if on {
        p.fill_round(r, radius, faded(accent_veil(t), st));
        p.stroke_round(r.inset(0.5, 0.5), radius - 0.5, faded(t.accent.with_alpha(if t.high_contrast { 1.0 } else { 0.45 }), st), 1.0);
        if st.hover && !st.off && !t.high_contrast {
            p.fill_round(r, radius, t.subtle_hover);
        }
        faded(on_accent_veil(t), st)
    } else {
        button_back(p, r, Kind::Secondary, st, t)
    }
}

/// An option with its label (and a check when chosen).
pub fn option(p: &mut Painter, r: Rect, text: &str, font: &TextStyle, on: bool, st: State, t: &Tokens) {
    let fg = option_back(p, r, on, st, t);
    if on {
        let gs = (font.size + 4.0).round();
        let tw = p.gfx.measure(text, font).0;
        let w = gs + 4.0 + tw;
        let x = r.x + ((r.w - w) / 2.0).max(8.0);
        p.text(&symbols::CHECK.to_string(), Rect::new(x, r.y, gs, r.h), &sym(gs), fg);
        let mut f = font.clone();
        f.align = Align::Leading;
        p.text(text, Rect::new(x + gs + 4.0, r.y, r.right() - x - gs - 4.0, r.h), &f, fg);
    } else {
        p.text(text, r, font, fg);
    }
}

/// A chip: a half-height pill, a quiet control when off and the accent
/// veil when on, with an optional symbol before the label.
#[allow(clippy::too_many_arguments)]
pub fn chip(p: &mut Painter, r: Rect, text: &str, font: &TextStyle, glyph: Option<char>, on: bool, st: State, t: &Tokens) {
    let radius = r.h / 2.0;
    let fg = if on {
        p.fill_round(r, radius, faded(accent_veil(t), st));
        if st.hover && !st.off && !t.high_contrast {
            p.fill_round(r, radius, t.subtle_hover);
        }
        faded(on_accent_veil(t), st)
    } else {
        p.fill_round(r, radius, faded(if st.hover { t.control_hover } else { t.control }, st));
        p.stroke_round(r.inset(0.5, 0.5), radius - 0.5, faded(t.control_stroke, st), 1.0);
        faded(t.text, st)
    };
    let mut f = font.clone();
    match glyph {
        Some(g) => {
            let gs = (font.size + 4.0).round();
            let tw = p.gfx.measure(text, font).0;
            let w = gs + 5.0 + tw;
            let x = r.x + ((r.w - w) / 2.0).max(10.0);
            let style = if on { sym_filled(gs) } else { sym(gs) };
            p.text(&g.to_string(), Rect::new(x, r.y, gs, r.h), &style, fg);
            f.align = Align::Leading;
            p.text(text, Rect::new(x + gs + 5.0, r.y, r.right() - x - gs - 5.0, r.h), &f, fg);
        }
        None => {
            f.align = Align::Center;
            p.text(text, r, &f, fg);
        }
    }
}

/// The background of a place in a navigation list: a veil with a short
/// accent bar at the leading edge when chosen, a lighter veil on hover.
pub fn nav_back(p: &mut Painter, r: Rect, chosen: bool, st: State, t: &Tokens) {
    let radius = shape::CONTROL.min(r.h / 2.0);
    if chosen {
        p.fill_round(r, radius, chosen_veil(t));
        let bh = (r.h * 0.42).round().max(12.0);
        p.fill_round(Rect::new(r.x + 3.0, r.y + (r.h - bh) / 2.0, 3.0, bh), 1.5, t.accent);
    } else if st.down {
        p.fill_round(r, radius, t.subtle_pressed);
    } else if st.hover {
        p.fill_round(r, radius, t.subtle_hover);
    }
}

/// A text field's frame: a control fill with a hairline that turns to the
/// accent while it has focus.
pub fn field(p: &mut Painter, r: Rect, radius: f32, focused: bool, hover: bool, t: &Tokens) {
    p.fill_round(r, radius, if hover && !focused { t.control_hover } else { t.control });
    if focused {
        p.stroke_round(r.inset(0.75, 0.75), radius - 0.75, t.accent, 1.5);
    } else {
        p.stroke_round(r.inset(0.5, 0.5), radius - 0.5, t.control_stroke, 1.0);
    }
}

/// A switch: a pill track, filled with the accent when on.
pub fn switch(p: &mut Painter, r: Rect, on: bool, st: State, t: &Tokens) {
    let radius = r.h / 2.0;
    let cy = r.y + r.h / 2.0;
    if on {
        p.fill_round(r, radius, faded(if st.hover { t.accent_hover } else { t.accent }, st));
        let k = radius - 4.0 + if st.hover { 1.0 } else { 0.0 };
        p.fill_circle(r.right() - radius, cy, k, faded(t.text_on_accent, st));
    } else {
        p.fill_round(r, radius, faded(if st.hover { t.control_hover } else { t.control }, st));
        p.stroke_round(r.inset(0.5, 0.5), radius - 0.5, faded(t.text_secondary, st), 1.0);
        let k = radius - 6.0 + if st.hover { 1.0 } else { 0.0 };
        p.fill_circle(r.x + radius, cy, k, faded(t.text_secondary, st));
    }
}

/// A card or group on a surface: a soft veil, no shadow, lighter on hover.
pub fn card(p: &mut Painter, r: Rect, radius: f32, hover: bool, t: &Tokens) {
    p.fill_round(r, radius, if hover { t.group_hover } else { t.group });
    if t.high_contrast {
        p.stroke_round(r.inset(0.5, 0.5), radius - 0.5, t.stroke, 1.0);
    }
}

/// A whole window or popup drawn as glass: the blurred wallpaper under the
/// flyout tint, with the lit rim.
pub fn surface(p: &mut Painter, r: Rect, radius: f32, t: &Tokens) {
    p.glass(r, radius, t.flyout.with_alpha(if t.high_contrast { 1.0 } else { t.flyout.a.min(0.86) }), t.rim, t.stroke, t.sheen);
}

/// A thin progress bar or meter: a faint track with the accent (or
/// `color`) filling `fraction` of it.
pub fn bar(p: &mut Painter, r: Rect, fraction: f32, color: Option<Color>, t: &Tokens) {
    let radius = r.h / 2.0;
    p.fill_round(r, radius, t.text.with_alpha(if t.dark { 0.12 } else { 0.10 }));
    let f = fraction.clamp(0.0, 1.0);
    if f > 0.0 {
        p.fill_round(Rect::new(r.x, r.y, (r.w * f).max(r.h), r.h), radius, color.unwrap_or(t.accent));
    }
}

/// The square a file or app sits on when it has no picture of its own: a
/// soft field with a line symbol.
pub fn symbol_tile(p: &mut Painter, r: Rect, glyph: char, t: &Tokens) {
    let radius = shape::CONTROL.min(r.w / 4.0);
    p.fill_round(r, radius, t.group_hover);
    p.stroke_round(r.inset(0.5, 0.5), radius - 0.5, t.stroke, 1.0);
    p.text(&glyph.to_string(), r, &sym((r.h * 0.55).round()), t.text_secondary);
}

/// A whole top-level window as glass (its corners are rounded by Windows):
/// the blurred wallpaper under the window tint, or the tint alone where
/// there is no glass.
pub fn window(p: &mut Painter, r: Rect, t: &Tokens) {
    p.clear(Color::TRANSPARENT);
    if !t.high_contrast && p.backdrop(r, 0.0) {
        p.fill_rect(r, window_tint(t));
    } else {
        p.fill_rect(r, t.chrome);
    }
}

/// The tint a window's frame lays over the backdrop: smoky and nearly solid
/// in dark mode; in light mode a thin white frost over the brightened
/// wallpaper, so the frame reads as glass rather than a pale panel.
pub fn window_tint(t: &Tokens) -> Color {
    if t.dark {
        t.chrome.with_alpha(0.86)
    } else {
        t.chrome.with_alpha(0.52)
    }
}

/// The panel a window's content sits in, over its frame: solid in dark
/// mode, a dense white frost in light mode (the glass still shows faintly).
pub fn panel_tint(t: &Tokens, solid: Color) -> Color {
    if t.dark || t.high_contrast {
        solid
    } else {
        solid.with_alpha(0.80)
    }
}

/// One soft shadow under a rounded shape: a few faint layers, each wider
/// and lower than the last, so it reads as a single blur below the shape.
pub fn shadow(p: &mut Painter, r: Rect, radius: f32, dark: bool, strength: f32) {
    let total = if dark { 0.30 } else { 0.13 } * strength;
    const LAYERS: [(f32, f32, f32); 4] = [(2.0, 1.0, 0.34), (6.0, 3.0, 0.28), (12.0, 7.0, 0.22), (20.0, 12.0, 0.16)];
    for (spread, drop, share) in LAYERS {
        let rr = Rect::new(r.x - spread * 0.5, r.y + drop - spread * 0.25, r.w + spread, r.h + spread * 0.75);
        p.fill_round(rr, radius + spread * 0.5, Color::BLACK.with_alpha(total * share));
    }
}

/// A floating surface over something that is not the wallpaper (a frozen
/// screen, a video): the flyout tint made solid, one soft shadow and the
/// lit rim.
pub fn floating(p: &mut Painter, r: Rect, radius: f32, t: &Tokens) {
    if !t.high_contrast {
        shadow(p, r, radius, t.dark, 1.0);
    }
    p.fill_round(r, radius, t.flyout.with_alpha(1.0));
    p.stroke_round_gradient(r.inset(0.5, 0.5), radius - 0.5, t.rim, t.stroke, 1.0);
}

/// A short hint over anything (a screen being captured, a picture): dark
/// glass with light text, in light and dark mode alike, like the island.
pub fn hint(p: &mut Painter, r: Rect, text: &str, font: &TextStyle) {
    let radius = shape::CONTROL.min(r.h / 2.0);
    p.fill_round(r, radius, Color::rgba(0.07, 0.07, 0.08, 0.86));
    p.stroke_round(r.inset(0.5, 0.5), radius - 0.5, Color::WHITE.with_alpha(0.10), 1.0);
    p.text(text, r, font, Color::WHITE.with_alpha(0.94));
}

/// A toggle in a toolbar: a symbol on a quiet square, the accent veil and
/// accent symbol when on (`danger` uses the critical colour instead, for
/// recording).
#[allow(clippy::too_many_arguments)]
pub fn tool(p: &mut Painter, r: Rect, glyph: char, size: f32, on: bool, danger: bool, st: State, t: &Tokens) {
    let radius = shape::CONTROL.min(r.h / 2.0);
    let tone = if danger { t.critical } else { t.accent };
    if on {
        let veil = if t.high_contrast { tone } else { tone.with_alpha(if t.dark { 0.22 } else { 0.14 }) };
        p.fill_round(r, radius, veil);
    }
    if st.down {
        p.fill_round(r, radius, t.subtle_pressed);
    } else if st.hover {
        p.fill_round(r, radius, t.subtle_hover);
    }
    let fg = match (on, danger) {
        (true, _) if t.high_contrast => t.text_on_accent,
        (true, true) => t.critical,
        (true, false) => t.text_accent,
        _ => t.text,
    };
    let style = if on { sym_filled(size) } else { sym(size) };
    p.text(&glyph.to_string(), r, &style, faded(fg, st));
}
