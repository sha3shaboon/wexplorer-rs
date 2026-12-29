//! Design tokens: the colors every surface draws with, worked out from the
//! light or dark mode and the accent color. The Windows layer reads the
//! mode and the accent from the system (or the config forces them); the
//! surfaces never pick colors of their own, so light, dark, any accent and
//! high contrast all come out consistent.

use crate::access::HcPalette;
use crate::material::{Scheme, SchemeStyle, Tint};
use crate::Color;

fn hex(s: &str) -> Color {
    Color::parse(s).expect("design token color")
}

/// The accent color and its lighter and darker shades, as Windows keeps
/// them (`HKCU\...\Explorer\Accent\AccentPalette`).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct AccentPalette {
    pub light3: Color,
    pub light2: Color,
    pub light1: Color,
    pub base: Color,
    pub dark1: Color,
    pub dark2: Color,
    pub dark3: Color,
}

impl Default for AccentPalette {
    /// Windows' default blue.
    fn default() -> Self {
        AccentPalette {
            light3: hex("#99EBFF"),
            light2: hex("#4CC2FF"),
            light1: hex("#0091F8"),
            base: hex("#0078D4"),
            dark1: hex("#005FB8"),
            dark2: hex("#004C87"),
            dark3: hex("#003E92"),
        }
    }
}

impl AccentPalette {
    /// Shades made from one color, for an accent the config names.
    pub fn from_base(base: Color) -> Self {
        let base = base.with_alpha(1.0);
        let up = |t: f32| base.mix(Color::WHITE, t);
        let down = |t: f32| base.mix(Color::BLACK, t);
        AccentPalette {
            light3: up(0.70),
            light2: up(0.45),
            light1: up(0.22),
            base,
            dark1: down(0.20),
            dark2: down(0.38),
            dark3: down(0.52),
        }
    }

    /// The registry's `AccentPalette` value: eight RGBA colors, lightest
    /// first (the eighth is unused).
    pub fn from_registry(bytes: &[u8]) -> Option<Self> {
        if bytes.len() < 28 {
            return None;
        }
        let c = |i: usize| Color::rgba(bytes[i * 4] as f32 / 255.0, bytes[i * 4 + 1] as f32 / 255.0, bytes[i * 4 + 2] as f32 / 255.0, 1.0);
        Some(AccentPalette { light3: c(0), light2: c(1), light1: c(2), base: c(3), dark1: c(4), dark2: c(5), dark3: c(6) })
    }
}

/// Every color a surface uses, by role.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Tokens {
    pub dark: bool,
    pub high_contrast: bool,

    // Text.
    pub text: Color,
    pub text_secondary: Color,
    pub text_tertiary: Color,
    pub text_disabled: Color,
    /// Links and accented text.
    pub text_accent: Color,
    /// Text on an accent fill.
    pub text_on_accent: Color,

    // Accent fills (buttons, toggles on, selection markers).
    pub accent: Color,
    pub accent_hover: Color,
    pub accent_pressed: Color,

    // Surfaces, back to front.
    /// The taskbar (translucent: the backdrop shows through).
    pub base: Color,
    /// Menus, flyouts, Start, quick settings.
    pub flyout: Color,
    /// Window content (the file manager's list), opaque.
    pub content: Color,
    /// Window chrome around the content (tabs, title).
    pub chrome: Color,
    /// A toolbar on the chrome.
    pub toolbar: Color,
    /// Side panes (navigation, preview).
    pub pane: Color,
    /// A card or tile inside a surface.
    pub card: Color,
    pub card_hover: Color,
    /// Dims what is behind an overlay (Task View).
    pub smoke: Color,

    // Fills for things without a background of their own.
    pub subtle_hover: Color,
    pub subtle_pressed: Color,
    pub subtle_selected: Color,
    /// Text boxes and buttons.
    pub control: Color,
    pub control_hover: Color,
    pub control_stroke: Color,

    // Lines.
    /// The edge of a flyout or card.
    pub stroke: Color,
    pub divider: Color,
    pub focus: Color,
    pub shadow: Color,
    /// The lit top edge of a glass surface (its rim fades to `stroke`).
    pub rim: Color,
    /// How strongly light catches a glass surface's top (white, 0 to 1).
    pub sheen: f32,

    /// A group of controls on glass (a soft veil over the surface), and its
    /// hover and pressed states.
    pub group: Color,
    pub group_hover: Color,
    pub group_pressed: Color,

    /// Sunshine: weather symbols and other warm marks (an amber that stays
    /// bright in light mode, where the yellow family turns olive).
    pub warm: Color,

    // States.
    pub critical: Color,
    pub caution: Color,
    pub success: Color,

    /// The Material colour roles everything above comes from.
    pub m: Scheme,
    /// Colour families for apps, folders and widgets ([`crate::material::TINT_NAMES`]).
    pub tints: [Tint; 6],
}

impl Default for Tokens {
    fn default() -> Self {
        Tokens::new(true, &AccentPalette::default(), None)
    }
}

/// One type scale for every surface (DIPs). Nothing that is read is
/// smaller than [`ty::CAPTION`]; the badges' counts, inside their dots, are
/// the one exception.
pub mod ty {
    /// Secondary lines, labels under icons, timestamps.
    pub const CAPTION: f32 = 12.0;
    /// Everything else that is read: list rows, buttons, menu items.
    pub const BODY: f32 = 14.0;
    /// Names that lead a row or a card.
    pub const BODY_LARGE: f32 = 16.0;
    /// A surface's heading.
    pub const SUBTITLE: f32 = 20.0;
    /// A page's heading.
    pub const TITLE: f32 = 28.0;
    /// Big figures: a clock, a temperature.
    pub const DISPLAY: f32 = 40.0;

    /// `size` on the scale, as every text helper draws it: the badges'
    /// tiny counts (under 10) are kept as they are.
    pub fn snap(size: f32) -> f32 {
        if size < 10.0 {
            size
        } else {
            nearest(size)
        }
    }

    /// The step of the scale nearest to `size` (sizes past the scale, such
    /// as the desktop's clock, are kept).
    pub fn nearest(size: f32) -> f32 {
        match size {
            s if s < 13.0 => CAPTION,
            s if s < 15.0 => BODY,
            s if s < 18.0 => BODY_LARGE,
            s if s < 24.0 => SUBTITLE,
            s if s < 34.0 => TITLE,
            s if s <= 44.0 => DISPLAY,
            s => s,
        }
    }
}

/// Spacing (DIPs), on a 4-DIP grid.
pub mod space {
    pub const XS: f32 = 4.0;
    pub const S: f32 = 8.0;
    pub const M: f32 = 12.0;
    pub const L: f32 = 16.0;
    pub const XL: f32 = 24.0;
    pub const XXL: f32 = 32.0;
}

/// Corner radii (DIPs): one per level, each nested one smaller than the
/// one around it.
pub mod shape {
    /// Large surfaces: Start, quick settings, windows.
    pub const SURFACE: f32 = 22.0;
    /// Groups and cards inside a surface.
    pub const CARD: f32 = 14.0;
    /// Controls: buttons, fields, tiles.
    pub const CONTROL: f32 = 10.0;
    /// Small containers: icon squares, chips' inner parts.
    pub const SMALL: f32 = 8.0;
    /// Fully round ends (pills, buttons): half the height.
    pub fn pill(h: f32) -> f32 {
        h / 2.0
    }
}

/// The most colourful a surface is let be (text on it stays calm).
const SURFACE_CHROMA: f64 = 40.0;

impl Tokens {
    /// Tokens for `dark` or light mode made from the accent `palette` (or
    /// `accent`, from the config) as Material's source colour.
    pub fn new(dark: bool, palette: &AccentPalette, accent: Option<Color>) -> Tokens {
        Tokens::material(dark, accent.unwrap_or(palette.base), SchemeStyle::TonalSpot)
    }

    /// The tokens: a calm scheme made from `source` (see [`Scheme::calm`]).
    pub fn material(dark: bool, source: Color, style: SchemeStyle) -> Tokens {
        let m = Scheme::calm(source, dark, style);
        let tints = Scheme::calm_tints(source, dark);
        let ink = if dark { Color::WHITE } else { Color::BLACK };
        let state = |c: Color, a: f32| c.mix(m.on_surface, a);
        Tokens {
            dark,
            high_contrast: false,
            text: m.on_surface,
            text_secondary: m.on_surface_variant,
            text_tertiary: m.on_surface_variant.with_alpha(0.72),
            text_disabled: m.on_surface.with_alpha(0.36),
            text_accent: if dark { m.primary.mix(Color::WHITE, 0.12) } else { m.primary.mix(Color::BLACK, 0.08) },
            text_on_accent: m.on_primary,
            accent: m.primary,
            accent_hover: m.primary.mix(m.on_primary, 0.08),
            accent_pressed: m.primary.mix(m.on_primary, 0.14),
            // Light glass is a white frost over the brightened wallpaper;
            // dark glass a smoky one.
            base: if dark { m.surface_container } else { m.surface_bright },
            flyout: if dark { m.surface_container } else { m.surface_bright },
            content: m.surface,
            chrome: if dark { m.surface_container } else { m.surface_bright },
            toolbar: m.surface_container_low,
            pane: if dark { m.surface_container } else { m.surface_bright },
            card: m.surface_container_high,
            card_hover: state(m.surface_container_high, 0.06),
            smoke: Color::BLACK.with_alpha(if dark { 0.40 } else { 0.22 }),
            subtle_hover: ink.with_alpha(if dark { 0.07 } else { 0.05 }),
            subtle_pressed: ink.with_alpha(if dark { 0.04 } else { 0.08 }),
            subtle_selected: m.secondary_container,
            control: if dark { Color::WHITE.with_alpha(0.07) } else { Color::WHITE.with_alpha(0.75) },
            control_hover: if dark { Color::WHITE.with_alpha(0.10) } else { Color::WHITE.with_alpha(0.9) },
            control_stroke: ink.with_alpha(if dark { 0.12 } else { 0.10 }),
            stroke: ink.with_alpha(if dark { 0.10 } else { 0.09 }),
            divider: ink.with_alpha(if dark { 0.08 } else { 0.07 }),
            focus: m.on_surface,
            shadow: Color::BLACK.with_alpha(if dark { 0.36 } else { 0.14 }),
            rim: Color::WHITE.with_alpha(if dark { 0.12 } else { 0.95 }),
            // Light catches the top of light glass.
            sheen: if dark { 0.0 } else { 0.22 },
            group: if dark { Color::WHITE.with_alpha(0.055) } else { Color::WHITE.with_alpha(0.55) },
            group_hover: if dark { Color::WHITE.with_alpha(0.085) } else { Color::WHITE.with_alpha(0.75) },
            group_pressed: if dark { Color::WHITE.with_alpha(0.04) } else { Color::WHITE.with_alpha(0.40) },
            warm: Scheme::warm(dark),
            critical: m.error,
            caution: tints[0].fill,
            success: tints[3].fill,
            m,
            tints,
        }
    }

    /// The system's high contrast colors in every role: opaque, no tints.
    pub fn high_contrast(p: &HcPalette) -> Tokens {
        Tokens {
            dark: p.window.luminance() < 0.5,
            high_contrast: true,
            text: p.window_text,
            text_secondary: p.window_text,
            text_tertiary: p.gray_text,
            text_disabled: p.gray_text,
            text_accent: p.hotlight,
            text_on_accent: p.highlight_text,
            accent: p.highlight,
            accent_hover: p.highlight,
            accent_pressed: p.highlight,
            base: p.button_face,
            flyout: p.window,
            content: p.window,
            chrome: p.window,
            toolbar: p.button_face,
            pane: p.window,
            card: p.button_face,
            card_hover: p.highlight,
            smoke: p.window.with_alpha(0.6),
            subtle_hover: p.highlight.with_alpha(0.5),
            subtle_pressed: p.highlight,
            subtle_selected: p.highlight,
            control: p.window,
            control_hover: p.window,
            control_stroke: p.window_text,
            stroke: p.window_text,
            divider: p.window_text,
            focus: p.window_text,
            shadow: Color::TRANSPARENT,
            rim: p.window_text,
            sheen: 0.0,
            group: p.button_face,
            group_hover: p.highlight,
            group_pressed: p.highlight,
            warm: p.window_text,
            critical: p.hotlight,
            caution: p.hotlight,
            success: p.highlight,
            m: Scheme {
                dark: p.window.luminance() < 0.5,
                primary: p.highlight,
                on_primary: p.highlight_text,
                primary_container: p.highlight,
                on_primary_container: p.highlight_text,
                secondary: p.highlight,
                on_secondary: p.highlight_text,
                secondary_container: p.highlight,
                on_secondary_container: p.highlight_text,
                tertiary: p.hotlight,
                on_tertiary: p.window,
                tertiary_container: p.button_face,
                on_tertiary_container: p.window_text,
                error: p.hotlight,
                on_error: p.window,
                error_container: p.button_face,
                on_error_container: p.window_text,
                surface: p.window,
                surface_dim: p.window,
                surface_bright: p.window,
                surface_container_lowest: p.window,
                surface_container_low: p.window,
                surface_container: p.window,
                surface_container_high: p.button_face,
                surface_container_highest: p.button_face,
                on_surface: p.window_text,
                on_surface_variant: p.window_text,
                outline: p.window_text,
                outline_variant: p.window_text,
                inverse_surface: p.window_text,
                inverse_on_surface: p.window,
                inverse_primary: p.highlight,
                scrim: p.window,
                shadow: Color::TRANSPARENT,
            },
            tints: [Tint { fill: p.highlight, on_fill: p.highlight_text, container: p.button_face, on_container: p.window_text }; 6],
        }
    }

    /// Surfaces made opaque ("Transparency effects" off in Windows).
    pub fn opaque(mut self) -> Tokens {
        let back = if self.dark { hex("#202020") } else { hex("#E8E8E8") };
        for c in [&mut self.base, &mut self.flyout, &mut self.chrome, &mut self.toolbar, &mut self.pane] {
            *c = c.over(back);
        }
        self.sheen = 0.0;
        self
    }

    /// Glass: the surfaces' tints thinned by `amount` (0 keeps them as
    /// they are, 1 is the most see-through that keeps text readable over a
    /// blurred backdrop), so the blur behind them shows.
    pub fn glassy(mut self, amount: f32) -> Tokens {
        if self.high_contrast {
            return self;
        }
        let g = amount.clamp(0.0, 1.0);
        let thin = |c: &mut Color, drop: f32| *c = c.with_alpha((c.a - drop * g).max(0.0));
        // The outer surfaces turn to tinted glass; cards on them stay solid.
        // Light glass can be thinner: what shows through it is the
        // brightened wallpaper (`glass::brighten`), so dark text still reads.
        let light = if self.dark { 0.0 } else { 0.18 };
        thin(&mut self.base, 0.42 + light);
        thin(&mut self.flyout, 0.42 + light);
        thin(&mut self.pane, 0.45 + light);
        thin(&mut self.chrome, 0.40 + light);
        thin(&mut self.content, 0.15);
        thin(&mut self.toolbar, 0.10);
        self
    }

    /// The surfaces in `color`'s hue and colourfulness: its darkness (in
    /// light mode, lightness) moves them only as far as keeps text readable.
    pub fn with_surface(mut self, color: Color) -> Tokens {
        if self.high_contrast {
            return self;
        }
        let (hue, chroma, tone) = crate::material::hct(color);
        let chroma = chroma.min(SURFACE_CHROMA);
        let reference = crate::material::hct(self.content).2;
        let target = if self.dark { tone.clamp(0.0, 18.0) } else { tone.clamp(90.0, 100.0) };
        let shift = target - reference;
        for c in [
            &mut self.base,
            &mut self.flyout,
            &mut self.content,
            &mut self.chrome,
            &mut self.toolbar,
            &mut self.pane,
            &mut self.card,
            &mut self.card_hover,
        ] {
            let t = crate::material::hct(*c).2;
            *c = crate::material::from_hct(hue, chroma, t + shift, c.a);
        }
        self
    }

    /// The glass surfaces (taskbar, flyouts, panes, window chrome) washed
    /// with `color`'s hue, `strength` (0 to 1) of its colourfulness; their
    /// darkness stays, so text reads as before.
    pub fn with_glass_tint(mut self, color: Color, strength: f32) -> Tokens {
        if self.high_contrast || strength <= 0.0 {
            return self;
        }
        let (hue, chroma, _) = crate::material::hct(color);
        let chroma = (chroma * strength.clamp(0.0, 1.0) as f64).min(SURFACE_CHROMA);
        for c in [&mut self.base, &mut self.flyout, &mut self.pane, &mut self.chrome] {
            let (_, own, t) = crate::material::hct(*c);
            *c = crate::material::from_hct(hue, chroma.max(own * (1.0 - strength as f64)), t, c.a);
        }
        self
    }

    /// What a translucent surface looks like over a typical backdrop for
    /// the mode (for contrast checks and for drawing without a backdrop).
    pub fn solid(&self, surface: Color) -> Color {
        surface.over(if self.dark { hex("#202020") } else { hex("#E8E8E8") })
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn the_type_scale_has_a_floor_and_keeps_big_figures() {
        assert_eq!(ty::nearest(9.5), ty::CAPTION);
        assert_eq!(ty::nearest(12.5), ty::CAPTION);
        assert_eq!(ty::nearest(13.0), ty::BODY);
        assert_eq!(ty::nearest(16.0), ty::BODY_LARGE);
        assert_eq!(ty::nearest(22.0), ty::SUBTITLE);
        assert_eq!(ty::nearest(26.0), ty::TITLE);
        assert_eq!(ty::nearest(40.0), ty::DISPLAY);
        assert_eq!(ty::nearest(108.0), 108.0);
    }

    use super::*;

    fn check_readable(t: &Tokens) {
        for (name, surface) in [("flyout", t.flyout), ("base", t.base), ("content", t.content), ("toolbar", t.toolbar)] {
            let bg = t.solid(surface);
            let text = t.text.over(bg);
            assert!(text.contrast(bg) >= 7.0, "{} text on {name}: {}", if t.dark { "dark" } else { "light" }, text.contrast(bg));
            let sec = t.text_secondary.over(bg);
            assert!(sec.contrast(bg) >= 4.5, "secondary text on {name}: {}", sec.contrast(bg));
            let acc = t.text_accent.over(bg);
            assert!(acc.contrast(bg) >= 4.5, "accent text on {name}: {}", acc.contrast(bg));
        }
        assert!(t.text_on_accent.contrast(t.accent) >= 4.5, "text on accent: {}", t.text_on_accent.contrast(t.accent));
    }

    #[test]
    fn default_palettes_are_readable() {
        check_readable(&Tokens::new(true, &AccentPalette::default(), None));
        check_readable(&Tokens::new(false, &AccentPalette::default(), None));
    }

    #[test]
    fn any_accent_stays_readable() {
        for base in ["#E81123", "#FFB900", "#107C10", "#881798", "#000000", "#FFFFFF", "#0099BC", "#7A7574"] {
            let p = AccentPalette::from_base(Color::parse(base).unwrap());
            for dark in [true, false] {
                let t = Tokens::new(dark, &p, None);
                assert!(t.text_on_accent.contrast(t.accent) >= 4.5, "{base} dark={dark}");
                // A configured accent is the scheme's source, and its text still reads.
                let c = Tokens::new(dark, &p, Some(Color::parse(base).unwrap()));
                let bg = c.solid(c.flyout);
                assert!(c.text_accent.over(bg).contrast(bg) >= 4.5, "{base} dark={dark} accent text");
            }
        }
    }

    #[test]
    fn registry_palette() {
        let mut bytes = Vec::new();
        for i in 0..8u8 {
            bytes.extend_from_slice(&[i * 30, 0x10, 0x20, 0x00]);
        }
        let p = AccentPalette::from_registry(&bytes).unwrap();
        assert_eq!(p.base, Color::rgba(90.0 / 255.0, 16.0 / 255.0, 32.0 / 255.0, 1.0));
        assert!(AccentPalette::from_registry(&bytes[..20]).is_none());
    }

    #[test]
    fn high_contrast_is_opaque_system_colors() {
        let p = HcPalette::black();
        let t = Tokens::high_contrast(&p);
        assert_eq!(t.text, p.window_text);
        assert_eq!(t.base.a, 1.0);
        assert!(t.high_contrast && t.dark);
    }

    #[test]
    fn glass_stays_readable() {
        for dark in [true, false] {
            let t = Tokens::new(dark, &AccentPalette::default(), None);
            let g = t.glassy(1.0);
            assert!(g.flyout.a < t.flyout.a && g.base.a < t.base.a && g.content.a < 1.0);
            // Over an average blurred wallpaper (mid grey), text still reads.
            for surface in [g.flyout, g.base, g.content] {
                let bg = surface.over(hex("#808080"));
                assert!(g.text.over(bg).contrast(bg) >= 4.5, "dark {dark}: {}", g.text.over(bg).contrast(bg));
            }
            assert_eq!(t.glassy(0.0), t);
            assert_eq!(g.card, t.card, "cards stay solid on glass");
        }
        let hc = Tokens::high_contrast(&crate::access::HcPalette::black());
        assert_eq!(hc.glassy(1.0), hc);
    }

    #[test]
    fn any_surface_colour_stays_readable() {
        for surface in ["#FFFFFF", "#000000", "#FF0000", "#00FF00", "#2040FF", "#F3EDE4", "#101418", "#FFD700"] {
            let s = Color::parse(surface).unwrap();
            for dark in [true, false] {
                let t = Tokens::new(dark, &AccentPalette::default(), None).with_surface(s);
                assert_eq!(t.dark, dark);
                check_readable(&t);
                check_readable(&t.glassy(0.75));
                let g = Tokens::new(dark, &AccentPalette::default(), None).with_glass_tint(s, 1.0);
                check_readable(&g);
            }
        }
        // A dark surface colour in dark mode is taken as it is (near enough).
        let t = Tokens::new(true, &AccentPalette::default(), None).with_surface(hex("#000000"));
        assert!(t.content.luminance() < 0.002, "{:?}", t.content);
        // Its hue shows.
        let red = Tokens::new(false, &AccentPalette::default(), None).with_surface(hex("#F0D0D0"));
        assert!(red.content.r > red.content.b + 0.02, "{:?}", red.content);
        // Translucency is kept.
        let g = Tokens::new(true, &AccentPalette::default(), None).glassy(1.0);
        assert_eq!(g.with_surface(hex("#203040")).flyout.a, g.flyout.a);
        assert_eq!(g.with_glass_tint(hex("#203040"), 0.0), g);
    }

    #[test]
    fn opaque_drops_translucency() {
        let t = Tokens::new(true, &AccentPalette::default(), None).opaque();
        assert_eq!(t.base.a, 1.0);
        assert_eq!(t.flyout.a, 1.0);
    }
}
