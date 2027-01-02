//! RGBA colors, parsed from `#RRGGBB` / `#RRGGBBAA` strings in the config.

use serde::{Deserialize, Deserializer, Serialize, Serializer};

#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Color {
    pub r: f32,
    pub g: f32,
    pub b: f32,
    pub a: f32,
}

impl Color {
    pub const TRANSPARENT: Color = Color::rgba(0.0, 0.0, 0.0, 0.0);
    pub const WHITE: Color = Color::rgba(1.0, 1.0, 1.0, 1.0);
    pub const BLACK: Color = Color::rgba(0.0, 0.0, 0.0, 1.0);

    pub const fn rgba(r: f32, g: f32, b: f32, a: f32) -> Self {
        Self { r, g, b, a }
    }

    pub fn from_u32_rgba(v: u32) -> Self {
        let c = |shift: u32| ((v >> shift) & 0xff) as f32 / 255.0;
        Self::rgba(c(24), c(16), c(8), c(0))
    }

    pub fn parse(s: &str) -> Option<Self> {
        let hex = s.strip_prefix('#')?;
        if !hex.chars().all(|c| c.is_ascii_hexdigit()) {
            return None;
        }
        let v = u32::from_str_radix(hex, 16).ok()?;
        match hex.len() {
            6 => Some(Self::from_u32_rgba((v << 8) | 0xff)),
            8 => Some(Self::from_u32_rgba(v)),
            3 => {
                let (r, g, b) = ((v >> 8) & 0xf, (v >> 4) & 0xf, v & 0xf);
                Some(Self::from_u32_rgba((r * 17) << 24 | (g * 17) << 16 | (b * 17) << 8 | 0xff))
            }
            _ => None,
        }
    }

    pub fn with_alpha(self, a: f32) -> Self {
        Self { a, ..self }
    }

    /// The colour made `f` times as opaque as it is (`with_alpha` sets
    /// the alpha outright, losing a colour's own transparency).
    pub fn fade(self, f: f32) -> Self {
        Self { a: self.a * f, ..self }
    }

    /// Linear blend towards `other` by `t` (0..=1).
    pub fn mix(self, other: Color, t: f32) -> Self {
        let l = |a: f32, b: f32| a + (b - a) * t;
        Self::rgba(l(self.r, other.r), l(self.g, other.g), l(self.b, other.b), l(self.a, other.a))
    }

    pub fn to_hex(self) -> String {
        let b = |v: f32| (v.clamp(0.0, 1.0) * 255.0).round() as u8;
        if b(self.a) == 255 {
            format!("#{:02X}{:02X}{:02X}", b(self.r), b(self.g), b(self.b))
        } else {
            format!("#{:02X}{:02X}{:02X}{:02X}", b(self.r), b(self.g), b(self.b), b(self.a))
        }
    }

    /// This color drawn over `under` (source-over), as an opaque-or-less result.
    pub fn over(self, under: Color) -> Color {
        let a = self.a + under.a * (1.0 - self.a);
        if a <= 0.0 {
            return Color::TRANSPARENT;
        }
        let c = |f: f32, b: f32| (f * self.a + b * under.a * (1.0 - self.a)) / a;
        Color::rgba(c(self.r, under.r), c(self.g, under.g), c(self.b, under.b), a)
    }

    /// WCAG relative luminance (alpha ignored).
    pub fn luminance(self) -> f32 {
        let lin = |v: f32| {
            let v = v.clamp(0.0, 1.0);
            if v <= 0.04045 {
                v / 12.92
            } else {
                ((v + 0.055) / 1.055).powf(2.4)
            }
        };
        0.2126 * lin(self.r) + 0.7152 * lin(self.g) + 0.0722 * lin(self.b)
    }

    /// WCAG contrast ratio between two opaque colors (1 to 21).
    pub fn contrast(self, other: Color) -> f32 {
        let (a, b) = (self.luminance(), other.luminance());
        let (hi, lo) = if a > b { (a, b) } else { (b, a) };
        (hi + 0.05) / (lo + 0.05)
    }

    /// `0xAABBGGRR`, the layout `ACCENT_POLICY::GradientColor` wants.
    pub fn to_abgr_u32(self) -> u32 {
        let b = |v: f32| (v.clamp(0.0, 1.0) * 255.0).round() as u32;
        b(self.a) << 24 | b(self.b) << 16 | b(self.g) << 8 | b(self.r)
    }
}

impl Serialize for Color {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        s.serialize_str(&self.to_hex())
    }
}

impl<'de> Deserialize<'de> for Color {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let s = String::deserialize(d)?;
        Color::parse(&s).ok_or_else(|| serde::de::Error::custom(format!("invalid color {s:?}, expected #RRGGBB or #RRGGBBAA")))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_forms() {
        assert_eq!(Color::parse("#FF0000"), Some(Color::rgba(1.0, 0.0, 0.0, 1.0)));
        assert_eq!(Color::parse("#00FF0080").unwrap().a, 128.0 / 255.0);
        assert_eq!(Color::parse("#fff"), Some(Color::WHITE));
        assert_eq!(Color::parse("FF0000"), None);
        assert_eq!(Color::parse("#GG0000"), None);
        assert_eq!(Color::parse("#FF00"), None);
    }

    #[test]
    fn hex_roundtrip() {
        for s in ["#1C1C1C", "#0078D4CC", "#FFFFFF"] {
            assert_eq!(Color::parse(s).unwrap().to_hex(), s);
        }
    }

    #[test]
    fn contrast_and_over() {
        assert!((Color::BLACK.contrast(Color::WHITE) - 21.0).abs() < 0.01);
        assert!((Color::WHITE.contrast(Color::WHITE) - 1.0).abs() < 0.001);
        let half = Color::WHITE.with_alpha(0.5).over(Color::BLACK);
        assert!((half.r - 0.5).abs() < 0.001 && half.a == 1.0);
        assert_eq!(Color::TRANSPARENT.over(Color::TRANSPARENT), Color::TRANSPARENT);
    }

    #[test]
    fn abgr() {
        assert_eq!(Color::parse("#11223344").unwrap().to_abgr_u32(), 0x44332211);
    }
}
