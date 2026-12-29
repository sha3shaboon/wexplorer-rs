//! Material You colour: a whole light or dark scheme made from one source
//! colour (the wallpaper's, or the accent), using Google's Material colour
//! utilities. Every surface draws with these roles (see `design.rs`).

use material_colors::color::Rgb;
use material_colors::dynamic_color::{DynamicScheme, Variant};
use material_colors::hct::Hct;
use material_colors::palette::TonalPalette;
use material_colors::quantize::{Quantizer, QuantizerCelebi};
use material_colors::score::Score;
use serde::{Deserialize, Serialize};

use crate::Color;

/// How colourful the scheme is (Material's scheme variants).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum SchemeStyle {
    /// Calm, the source colour's hue with little chroma (Android's default).
    #[default]
    TonalSpot,
    /// Colourful.
    Vibrant,
    /// Playful, hues shifted away from the source.
    Expressive,
    /// Close to the source colour itself.
    Fidelity,
    /// Greys only.
    Neutral,
}

impl SchemeStyle {
    /// The next style, for a button that cycles through them.
    pub fn next(self) -> SchemeStyle {
        match self {
            SchemeStyle::TonalSpot => SchemeStyle::Vibrant,
            SchemeStyle::Vibrant => SchemeStyle::Expressive,
            SchemeStyle::Expressive => SchemeStyle::Fidelity,
            SchemeStyle::Fidelity => SchemeStyle::Neutral,
            SchemeStyle::Neutral => SchemeStyle::TonalSpot,
        }
    }

    /// The name the config file uses.
    pub fn key(self) -> &'static str {
        match self {
            SchemeStyle::TonalSpot => "tonal_spot",
            SchemeStyle::Vibrant => "vibrant",
            SchemeStyle::Expressive => "expressive",
            SchemeStyle::Fidelity => "fidelity",
            SchemeStyle::Neutral => "neutral",
        }
    }

    /// For people: "Calm".
    pub fn label(self) -> &'static str {
        match self {
            SchemeStyle::TonalSpot => "Calm",
            SchemeStyle::Vibrant => "Vivid",
            SchemeStyle::Expressive => "Bold",
            SchemeStyle::Fidelity => "True to source",
            SchemeStyle::Neutral => "Grey",
        }
    }

    fn variant(self) -> Variant {
        match self {
            SchemeStyle::TonalSpot => Variant::TonalSpot,
            SchemeStyle::Vibrant => Variant::Vibrant,
            SchemeStyle::Expressive => Variant::Expressive,
            SchemeStyle::Fidelity => Variant::Fidelity,
            SchemeStyle::Neutral => Variant::Neutral,
        }
    }
}

/// The Material colour roles.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Scheme {
    pub dark: bool,
    pub primary: Color,
    pub on_primary: Color,
    pub primary_container: Color,
    pub on_primary_container: Color,
    pub secondary: Color,
    pub on_secondary: Color,
    pub secondary_container: Color,
    pub on_secondary_container: Color,
    pub tertiary: Color,
    pub on_tertiary: Color,
    pub tertiary_container: Color,
    pub on_tertiary_container: Color,
    pub error: Color,
    pub on_error: Color,
    pub error_container: Color,
    pub on_error_container: Color,
    pub surface: Color,
    pub surface_dim: Color,
    pub surface_bright: Color,
    pub surface_container_lowest: Color,
    pub surface_container_low: Color,
    pub surface_container: Color,
    pub surface_container_high: Color,
    pub surface_container_highest: Color,
    pub on_surface: Color,
    pub on_surface_variant: Color,
    pub outline: Color,
    pub outline_variant: Color,
    pub inverse_surface: Color,
    pub inverse_on_surface: Color,
    pub inverse_primary: Color,
    pub scrim: Color,
    pub shadow: Color,
}

/// A colour family for one kind of thing (an app, a folder, a widget): a
/// strong fill with its content colour, and a soft container with its own.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Tint {
    pub fill: Color,
    pub on_fill: Color,
    pub container: Color,
    pub on_container: Color,
}

/// The tint families, in the order [`Scheme::tints`] gives them.
pub const TINT_NAMES: [&str; 6] = ["yellow", "blue", "red", "green", "teal", "orange"];
const TINT_HUES: [f64; 6] = [95.0, 275.0, 10.0, 145.0, 200.0, 55.0];

fn to_rgb(c: Color) -> Rgb {
    let b = |v: f32| (v.clamp(0.0, 1.0) * 255.0).round() as u8;
    Rgb::new(b(c.r), b(c.g), b(c.b))
}

fn from_rgb(c: Rgb) -> Color {
    Color::rgba(c.red as f32 / 255.0, c.green as f32 / 255.0, c.blue as f32 / 255.0, 1.0)
}

/// `c`'s hue, chroma and tone (Material's HCT).
pub fn hct(c: Color) -> (f64, f64, f64) {
    let h = Hct::new(to_rgb(c));
    (h.get_hue(), h.get_chroma(), h.get_tone())
}

/// The colour of `hue`, `chroma` and `tone` (chroma is cut to what the tone
/// can hold), with `alpha`.
pub fn from_hct(hue: f64, chroma: f64, tone: f64, alpha: f32) -> Color {
    from_rgb(Rgb::from(Hct::from(hue.rem_euclid(360.0), chroma.max(0.0), tone.clamp(0.0, 100.0)))).with_alpha(alpha)
}

impl Scheme {
    /// The scheme made from `source` for `dark` or light mode.
    pub fn new(source: Color, dark: bool, style: SchemeStyle) -> Scheme {
        let s = DynamicScheme::by_variant(to_rgb(source), &style.variant(), dark, None);
        let c = from_rgb;
        Scheme {
            dark,
            primary: c(s.primary()),
            on_primary: c(s.on_primary()),
            primary_container: c(s.primary_container()),
            on_primary_container: c(s.on_primary_container()),
            secondary: c(s.secondary()),
            on_secondary: c(s.on_secondary()),
            secondary_container: c(s.secondary_container()),
            on_secondary_container: c(s.on_secondary_container()),
            tertiary: c(s.tertiary()),
            on_tertiary: c(s.on_tertiary()),
            tertiary_container: c(s.tertiary_container()),
            on_tertiary_container: c(s.on_tertiary_container()),
            error: c(s.error()),
            on_error: c(s.on_error()),
            error_container: c(s.error_container()),
            on_error_container: c(s.on_error_container()),
            surface: c(s.surface()),
            surface_dim: c(s.surface_dim()),
            surface_bright: c(s.surface_bright()),
            surface_container_lowest: c(s.surface_container_lowest()),
            surface_container_low: c(s.surface_container_low()),
            surface_container: c(s.surface_container()),
            surface_container_high: c(s.surface_container_high()),
            surface_container_highest: c(s.surface_container_highest()),
            on_surface: c(s.on_surface()),
            on_surface_variant: c(s.on_surface_variant()),
            outline: c(s.outline()),
            outline_variant: c(s.outline_variant()),
            inverse_surface: c(s.inverse_surface()),
            inverse_on_surface: c(s.inverse_on_surface()),
            inverse_primary: c(s.inverse_primary()),
            scrim: c(s.scrim()),
            shadow: c(s.shadow()),
        }
    }

    /// The tint families (yellow, blue, red, green, teal, orange), each
    /// nudged towards `source` so they sit well with the scheme.
    pub fn tints(source: Color, dark: bool) -> [Tint; 6] {
        let src = Hct::new(to_rgb(source));
        TINT_HUES.map(|hue| {
            // Move a little towards the source hue (Material's harmonize, gentler).
            let diff = ((src.get_hue() - hue + 540.0) % 360.0) - 180.0;
            let h = (hue + diff.clamp(-15.0, 15.0) * 0.5 + 360.0) % 360.0;
            let p = TonalPalette::from_hue_and_chroma(h, if (60.0..=110.0).contains(&hue) { 60.0 } else { 48.0 });
            let t = |tone: i32| from_rgb(p.tone(tone));
            if dark {
                Tint { fill: t(80), on_fill: t(20), container: t(30), on_container: t(90) }
            } else {
                Tint { fill: t(40), on_fill: t(100), container: t(90), on_container: t(10) }
            }
        })
    }
}

impl Scheme {
    /// The calm scheme: near-neutral surfaces with a trace of `source`'s
    /// hue, one accent of moderate colour, and quiet containers. Every
    /// surface's colours come from here (the Material roles are kept as
    /// names; `style` only changes how colourful the accent is).
    pub fn calm(source: Color, dark: bool, style: SchemeStyle) -> Scheme {
        let src = Hct::new(to_rgb(source));
        let hue = src.get_hue();
        let (accent_chroma, neutral_chroma) = match style {
            SchemeStyle::Neutral => (6.0, 0.0),
            SchemeStyle::TonalSpot => (src.get_chroma().clamp(34.0, 52.0), 3.0),
            SchemeStyle::Vibrant | SchemeStyle::Expressive => (src.get_chroma().clamp(52.0, 76.0), 5.0),
            SchemeStyle::Fidelity => (src.get_chroma().max(24.0), 3.0),
        };
        let accent = TonalPalette::from_hue_and_chroma(hue, accent_chroma);
        let soft = TonalPalette::from_hue_and_chroma(hue, (accent_chroma * 0.42).min(20.0));
        let neutral = TonalPalette::from_hue_and_chroma(hue, neutral_chroma);
        let neutral_v = TonalPalette::from_hue_and_chroma(hue, neutral_chroma * 2.0);
        let third = TonalPalette::from_hue_and_chroma((hue + 50.0) % 360.0, (accent_chroma * 0.8).max(6.0));
        let red = TonalPalette::from_hue_and_chroma(25.0, 64.0);
        let t = |p: &TonalPalette, tone: i32| from_rgb(p.tone(tone));
        if dark {
            Scheme {
                dark,
                primary: t(&accent, 72),
                on_primary: t(&accent, 10),
                primary_container: t(&soft, 30),
                on_primary_container: t(&soft, 92),
                secondary: t(&soft, 76),
                on_secondary: t(&soft, 12),
                secondary_container: t(&soft, 24),
                on_secondary_container: t(&soft, 92),
                tertiary: t(&third, 76),
                on_tertiary: t(&third, 12),
                tertiary_container: t(&third, 28),
                on_tertiary_container: t(&third, 92),
                error: t(&red, 72),
                on_error: t(&red, 12),
                error_container: t(&red, 28),
                on_error_container: t(&red, 92),
                surface: t(&neutral, 9),
                surface_dim: t(&neutral, 7),
                surface_bright: t(&neutral, 22),
                surface_container_lowest: t(&neutral, 6),
                surface_container_low: t(&neutral, 11),
                surface_container: t(&neutral, 13),
                surface_container_high: t(&neutral, 17),
                surface_container_highest: t(&neutral, 21),
                on_surface: t(&neutral, 95),
                on_surface_variant: t(&neutral_v, 72),
                outline: t(&neutral_v, 46),
                outline_variant: t(&neutral_v, 26),
                inverse_surface: t(&neutral, 92),
                inverse_on_surface: t(&neutral, 16),
                inverse_primary: t(&accent, 42),
                scrim: Color::BLACK,
                shadow: Color::BLACK,
            }
        } else {
            Scheme {
                dark,
                primary: t(&accent, 44),
                on_primary: t(&accent, 100),
                primary_container: t(&soft, 90),
                on_primary_container: t(&soft, 18),
                secondary: t(&soft, 42),
                on_secondary: t(&soft, 100),
                secondary_container: t(&soft, 91),
                on_secondary_container: t(&soft, 16),
                tertiary: t(&third, 42),
                on_tertiary: t(&third, 100),
                tertiary_container: t(&third, 91),
                on_tertiary_container: t(&third, 16),
                error: t(&red, 44),
                on_error: t(&red, 100),
                error_container: t(&red, 92),
                on_error_container: t(&red, 18),
                surface: t(&neutral, 98),
                surface_dim: t(&neutral, 91),
                surface_bright: t(&neutral, 99),
                surface_container_lowest: t(&neutral, 100),
                surface_container_low: t(&neutral, 97),
                surface_container: t(&neutral, 95),
                surface_container_high: t(&neutral, 93),
                surface_container_highest: t(&neutral, 90),
                on_surface: t(&neutral, 10),
                on_surface_variant: t(&neutral_v, 38),
                outline: t(&neutral_v, 62),
                outline_variant: t(&neutral_v, 87),
                inverse_surface: t(&neutral, 18),
                inverse_on_surface: t(&neutral, 95),
                inverse_primary: t(&accent, 78),
                scrim: Color::BLACK,
                shadow: Color::BLACK,
            }
        }
    }

    /// Sunshine amber for weather symbols.
    pub fn warm(dark: bool) -> Color {
        let p = TonalPalette::from_hue_and_chroma(78.0, 70.0);
        from_rgb(p.tone(if dark { 82 } else { 72 }))
    }

    /// The tint families, muted: they tell kinds apart without shouting.
    pub fn calm_tints(source: Color, dark: bool) -> [Tint; 6] {
        let src = Hct::new(to_rgb(source));
        TINT_HUES.map(|hue| {
            let diff = ((src.get_hue() - hue + 540.0) % 360.0) - 180.0;
            let h = (hue + diff.clamp(-15.0, 15.0) * 0.5 + 360.0) % 360.0;
            let strong = TonalPalette::from_hue_and_chroma(h, 40.0);
            let quiet = TonalPalette::from_hue_and_chroma(h, 18.0);
            let t = |p: &TonalPalette, tone: i32| from_rgb(p.tone(tone));
            if dark {
                Tint { fill: t(&strong, 74), on_fill: t(&strong, 12), container: t(&quiet, 26), on_container: t(&quiet, 88) }
            } else {
                Tint { fill: t(&strong, 46), on_fill: t(&strong, 100), container: t(&quiet, 92), on_container: t(&quiet, 22) }
            }
        })
    }
}

/// The colour a wallpaper's scheme should be made from: Material's pick of
/// the most suitable colour of the picture (premultiplied BGRA, `stride`
/// bytes per row). None for an empty or fully transparent picture.
pub fn source_color(px: &[u8], w: usize, h: usize, stride: usize) -> Option<Color> {
    // A few thousand pixels are plenty.
    let step = ((w * h) as f64 / 4096.0).sqrt().max(1.0) as usize;
    let mut pixels = Vec::new();
    for y in (0..h).step_by(step) {
        for x in (0..w).step_by(step) {
            let p = &px[y * stride + x * 4..y * stride + x * 4 + 4];
            if p[3] < 255 {
                continue;
            }
            pixels.push(Rgb::new(p[2], p[1], p[0]));
        }
    }
    if pixels.is_empty() {
        return None;
    }
    let result = QuantizerCelebi::quantize(&pixels, 128);
    let ranked = Score::score(&result.color_to_count, Some(1), None, None);
    ranked.first().map(|&c| from_rgb(c))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn schemes_follow_the_source_and_mode() {
        let blue = Color::parse("#3F51B5").unwrap();
        let light = Scheme::new(blue, false, SchemeStyle::TonalSpot);
        let dark = Scheme::new(blue, true, SchemeStyle::TonalSpot);
        assert!(light.surface.luminance() > 0.8 && dark.surface.luminance() < 0.05);
        assert!(light.primary.b > light.primary.r, "a blue source gives a blue primary: {:?}", light.primary);
        // Content colours read on their containers.
        for s in [light, dark] {
            assert!(s.on_primary.contrast(s.primary) >= 4.5);
            assert!(s.on_surface.contrast(s.surface_container) >= 7.0);
            assert!(s.on_secondary_container.contrast(s.secondary_container) >= 4.5);
        }
        // Containers step up from the surface.
        assert!(light.surface_container_highest.luminance() < light.surface_container_low.luminance());
        assert!(dark.surface_container_highest.luminance() > dark.surface_container_low.luminance());
    }

    #[test]
    fn tints_are_readable_families() {
        let src = Color::parse("#3F51B5").unwrap();
        for dark in [false, true] {
            let t = Scheme::tints(src, dark);
            for x in t {
                assert!(x.on_container.contrast(x.container) >= 4.5, "{x:?}");
                assert!(x.on_fill.contrast(x.fill) >= 3.0, "{x:?}");
            }
            // Yellow is yellow, blue is blue.
            assert!(t[0].container.r > t[0].container.b && t[1].container.b > t[1].container.r);
        }
    }

    #[test]
    fn source_from_a_picture() {
        // Mostly teal with a little grey: teal wins.
        let (w, h) = (40, 30);
        let mut px = vec![0u8; w * h * 4];
        for (i, p) in px.chunks_exact_mut(4).enumerate() {
            let c = if i % 10 == 0 { [128, 128, 128, 255] } else { [150, 140, 20, 255] };
            p.copy_from_slice(&c);
        }
        let c = source_color(&px, w, h, w * 4).unwrap();
        assert!(c.g > c.r && c.b > c.r, "{c:?}");
        assert_eq!(source_color(&[0; 16], 2, 2, 8), None);
    }
}
