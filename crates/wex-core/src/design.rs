//! Design tokens: the colors every surface draws with, worked out from the
//! light or dark mode and the accent color. The Windows layer reads the
//! mode and the accent from the system (or the config forces them); the
//! surfaces never pick colors of their own, so light, dark, any accent and
//! high contrast all come out consistent.

use crate::access::HcPalette;
use crate::Color;

fn hex(s: &str) -> Color {
    Color::parse(s).expect("design token color")
}

fn white(a: f32) -> Color {
    Color::WHITE.with_alpha(a)
}

fn black(a: f32) -> Color {
    Color::BLACK.with_alpha(a)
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

    // States.
    pub critical: Color,
    pub caution: Color,
    pub success: Color,
}

impl Default for Tokens {
    fn default() -> Self {
        Tokens::new(true, &AccentPalette::default(), None)
    }
}

impl Tokens {
    /// Tokens for `dark` or light mode with the accent `palette`; `accent`
    /// (from the config) replaces the palette's fill color exactly.
    pub fn new(dark: bool, palette: &AccentPalette, accent: Option<Color>) -> Tokens {
        let fill = accent.unwrap_or(if dark { palette.light2 } else { palette.dark1 });
        let on_accent = if fill.contrast(Color::BLACK) >= fill.contrast(Color::WHITE) { Color::BLACK } else { Color::WHITE };
        let text_accent = match accent {
            Some(a) => readable_against(a, if dark { hex("#2C2C2C") } else { hex("#FAFAFA") }),
            None if dark => palette.light3,
            None => palette.dark2,
        };
        if dark {
            Tokens {
                dark,
                high_contrast: false,
                text: Color::WHITE,
                text_secondary: white(0.786),
                text_tertiary: white(0.545),
                text_disabled: white(0.363),
                text_accent,
                text_on_accent: on_accent,
                accent: fill,
                accent_hover: fill.with_alpha(0.9),
                accent_pressed: fill.with_alpha(0.8),
                base: hex("#1C1C1CD0"),
                flyout: hex("#2C2C2CF8"),
                content: hex("#1C1C1C"),
                chrome: Color::rgba(0.10, 0.10, 0.10, 0.55),
                toolbar: Color::rgba(0.17, 0.17, 0.17, 0.92),
                pane: white(0.035),
                card: white(0.05),
                card_hover: white(0.08),
                smoke: black(0.30),
                subtle_hover: white(0.08),
                subtle_pressed: white(0.15),
                subtle_selected: white(0.09),
                control: white(0.06),
                control_hover: white(0.09),
                control_stroke: white(0.19),
                stroke: white(0.14),
                divider: white(0.08),
                focus: Color::WHITE,
                shadow: black(0.35),
                rim: white(0.26),
                sheen: 0.07,
                critical: hex("#FF99A4"),
                caution: hex("#FCE100"),
                success: hex("#6CCB5F"),
            }
        } else {
            Tokens {
                dark,
                high_contrast: false,
                text: black(0.894),
                text_secondary: black(0.62),
                text_tertiary: black(0.45),
                text_disabled: black(0.36),
                text_accent,
                text_on_accent: on_accent,
                accent: fill,
                accent_hover: fill.with_alpha(0.9),
                accent_pressed: fill.with_alpha(0.8),
                base: hex("#F3F3F3D8"),
                flyout: hex("#FAFAFAF8"),
                content: hex("#FFFFFF"),
                chrome: Color::rgba(0.93, 0.93, 0.93, 0.60),
                toolbar: Color::rgba(0.98, 0.98, 0.98, 0.92),
                pane: white(0.40),
                card: white(0.70),
                card_hover: white(0.90),
                smoke: black(0.30),
                subtle_hover: black(0.06),
                subtle_pressed: black(0.10),
                subtle_selected: black(0.07),
                control: white(0.70),
                control_hover: white(0.50),
                control_stroke: black(0.15),
                stroke: black(0.10),
                divider: black(0.08),
                focus: black(0.894),
                shadow: black(0.14),
                rim: white(0.85),
                sheen: 0.30,
                critical: hex("#C42B1C"),
                caution: hex("#9D5D00"),
                success: hex("#0F7B0F"),
            }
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
            critical: p.hotlight,
            caution: p.hotlight,
            success: p.highlight,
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
        thin(&mut self.base, 0.42);
        thin(&mut self.flyout, if self.dark { 0.50 } else { 0.47 });
        thin(&mut self.content, 0.30);
        thin(&mut self.toolbar, 0.30);
        thin(&mut self.chrome, 0.25);
        self
    }

    /// What a translucent surface looks like over a typical backdrop for
    /// the mode (for contrast checks and for drawing without a backdrop).
    pub fn solid(&self, surface: Color) -> Color {
        surface.over(if self.dark { hex("#202020") } else { hex("#E8E8E8") })
    }
}

/// `color`, or a shade of it that reads as text on `background` (WCAG AA).
fn readable_against(color: Color, background: Color) -> Color {
    let dark_bg = background.luminance() < 0.5;
    let target = if dark_bg { Color::WHITE } else { Color::BLACK };
    (0..=10).map(|i| color.mix(target, i as f32 / 10.0)).find(|c| c.contrast(background) >= 4.5).unwrap_or(target)
}

#[cfg(test)]
mod tests {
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
                // A configured accent is used exactly, and its text still reads.
                let c = Tokens::new(dark, &p, Some(Color::parse(base).unwrap()));
                assert_eq!(c.accent, Color::parse(base).unwrap());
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
            assert_eq!(t.opaque().sheen, 0.0);
        }
        let hc = Tokens::high_contrast(&crate::access::HcPalette::black());
        assert_eq!(hc.glassy(1.0), hc);
    }

    #[test]
    fn opaque_drops_translucency() {
        let t = Tokens::new(true, &AccentPalette::default(), None).opaque();
        assert_eq!(t.base.a, 1.0);
        assert_eq!(t.flyout.a, 1.0);
    }
}
