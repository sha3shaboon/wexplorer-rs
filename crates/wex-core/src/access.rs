//! Accessibility settings applied to the configuration: high contrast
//! colors, right-to-left layout and open animations.

use crate::config::{Backdrop, ColorSource, Config, Explicit, Follow, GlassSource, Theme, ThemeMode};
use crate::design::{AccentPalette, Tokens};
use crate::geom::Rect;
use crate::Color;

/// The system's high contrast colors (`GetSysColor`).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct HcPalette {
    pub window: Color,
    pub window_text: Color,
    pub highlight: Color,
    pub highlight_text: Color,
    pub button_face: Color,
    pub button_text: Color,
    pub gray_text: Color,
    pub hotlight: Color,
}

impl HcPalette {
    /// "High Contrast Black": what Windows uses when no colors can be read.
    pub fn black() -> HcPalette {
        let c = |v: u32| Color::from_u32_rgba(v << 8 | 0xFF);
        HcPalette {
            window: c(0x000000),
            window_text: c(0xFFFFFF),
            highlight: c(0x1AEBFF),
            highlight_text: c(0x000000),
            button_face: c(0x000000),
            button_text: c(0xFFFFFF),
            gray_text: c(0x3FF23F),
            hotlight: c(0xFFFF00),
        }
    }
}

/// What the system says, gathered by the Windows layer.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct SystemAccess {
    /// Some when high contrast is on.
    pub high_contrast: Option<HcPalette>,
    /// Animation effects are on.
    pub animations: bool,
    /// The language wexplorer shows reads right to left (M27).
    pub rtl: bool,
    /// Light or dark mode, the accent color, transparency.
    pub look: SystemLook,
    /// A touch PC in tablet posture (no keyboard to hand).
    pub tablet: bool,
}

/// Settings > Personalization > Colors.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct SystemLook {
    /// "Choose your default Windows mode": light (taskbar, Start, flyouts).
    pub light_system: bool,
    /// "Choose your default app mode": light (windows).
    pub light_apps: bool,
    /// The accent color and its shades; None means Windows' default blue.
    pub accent: Option<AccentPalette>,
    /// "Transparency effects" is off.
    pub no_transparency: bool,
    /// The colour Material picks from the wallpaper (None until it is read).
    pub wallpaper_color: Option<crate::Color>,
    /// The wallpaper is bright on the left, where the clock and the
    /// desktop's names are (false until it is read).
    pub wallpaper_light: bool,
}

/// The configuration to draw with: `raw` as loaded, with the system's (or
/// the configured) accessibility settings applied.
pub fn effective(raw: &Config, sys: &SystemAccess) -> Config {
    let mut cfg = raw.clone();
    let a = &raw.accessibility;
    cfg.theme.rtl = a.direction.is_rtl(sys.rtl);
    cfg.surface.active = raw.surface.mode.resolve(sys.tablet);
    apply_look(&mut cfg, raw, &sys.look);
    let hc_on = a.high_contrast.resolve(sys.high_contrast.is_some());
    if hc_on {
        apply_high_contrast(&mut cfg, &sys.high_contrast.unwrap_or_else(HcPalette::black));
    }
    cfg
}

/// Animations to use, as the configuration and the system say. Following
/// the system, high contrast (system or forced) turns them off too; forcing
/// them on wins.
pub fn animations(raw: &Config, sys: &SystemAccess) -> bool {
    let a = &raw.accessibility;
    match a.animations {
        Follow::On => true,
        Follow::Off => false,
        Follow::Auto => sys.animations && !a.high_contrast.resolve(sys.high_contrast.is_some()),
    }
}

/// The tokens for the configured (or the system's) mode and accent, and the
/// themed colors the file does not set taken from them.
pub fn apply_look(cfg: &mut Config, raw: &Config, look: &SystemLook) {
    let (shell_dark, apps_dark) = match raw.theme.mode {
        ThemeMode::Auto => (!look.light_system, !look.light_apps),
        ThemeMode::Light => (false, false),
        ThemeMode::Dark => (true, true),
    };
    let palette = look.accent.unwrap_or_default();
    // The scheme's source: the accent the file sets, else the wallpaper's
    // colour (or Windows' accent colour, as configured).
    let source = if raw.explicit.has("theme.accent") {
        raw.theme.accent
    } else {
        match (raw.theme.color_source, look.wallpaper_color) {
            (ColorSource::Wallpaper, Some(c)) => c,
            _ => palette.base,
        }
    };
    let solid = match raw.theme.transparency {
        Follow::On => false,
        Follow::Off => true,
        Follow::Auto => look.no_transparency,
    };
    let make = |dark: bool| {
        let own = if dark { raw.theme.dark } else { raw.theme.light };
        let mut t = Tokens::material(dark, own.accent.unwrap_or(source), raw.theme.scheme);
        if let Some(s) = own.surface {
            t = t.with_surface(s);
        }
        if let Some(g) = raw.theme.glass_tint {
            t = t.with_glass_tint(g, raw.theme.glass_tint_strength);
        }
        if solid {
            t.opaque()
        } else {
            t.glassy(raw.theme.glass)
        }
    };
    let tokens = make(shell_dark);
    cfg.theme.solid = solid;
    cfg.theme.light_wallpaper = look.wallpaper_light;
    cfg.theme.tokens = tokens;
    cfg.theme.files = make(apps_dark);

    let x = &raw.explicit;
    theme_colors(&mut cfg.theme, &tokens, x);
    let set = |key: &str, slot: &mut crate::Color, value: crate::Color| {
        if !x.has(key) {
            *slot = value;
        }
    };
    let b = &mut cfg.taskbar;
    set("taskbar.background", &mut b.background, tokens.base);
    set("taskbar.item_hover", &mut b.item_hover, tokens.subtle_hover);
    set("taskbar.item_active", &mut b.item_active, tokens.subtle_pressed);
    set("taskbar.item_flash", &mut b.item_flash, tokens.caution.with_alpha(0.65));
    set("taskbar.indicator", &mut b.indicator, tokens.accent);
    // Glass over the wallpaper is drawn by the shell: no system blur under it.
    let wallpaper_glass = !solid && raw.theme.glass_source == GlassSource::Wallpaper;
    cfg.theme.wallpaper_glass = wallpaper_glass;
    if wallpaper_glass || (solid && !x.has("taskbar.backdrop")) {
        b.backdrop = Backdrop::None;
    }
}

/// The theme's named colors from `tokens`, except those the file sets.
fn theme_colors(t: &mut Theme, tokens: &Tokens, x: &Explicit) {
    let set = |key: &str, slot: &mut crate::Color, value: crate::Color| {
        if !x.has(key) {
            *slot = value;
        }
    };
    set("theme.foreground", &mut t.foreground, tokens.text);
    set("theme.foreground_dim", &mut t.foreground_dim, tokens.text_secondary);
    set("theme.accent", &mut t.accent, tokens.accent);
    set("theme.menu_background", &mut t.menu_background, tokens.flyout);
    set("theme.menu_border", &mut t.menu_border, tokens.stroke);
    set("theme.menu_hover", &mut t.menu_hover, tokens.subtle_hover);
    set("theme.input_background", &mut t.input_background, tokens.control);
    set("theme.input_border", &mut t.input_border, tokens.control_stroke);
    set("theme.selection", &mut t.selection, tokens.accent.with_alpha(0.45));
    set("theme.error", &mut t.error, tokens.critical);
}

/// The theme for folder windows, which follow Windows' app mode rather
/// than the shell's (the two can differ: dark taskbar, light apps).
pub fn files_theme(cfg: &Config) -> Theme {
    let mut t = cfg.theme.clone();
    if !t.high_contrast {
        let files = t.files;
        t.tokens = files;
        theme_colors(&mut t, &files, &cfg.explicit);
    }
    t
}

/// Opaque system colors everywhere, and no see-through backdrops.
pub fn apply_high_contrast(cfg: &mut Config, p: &HcPalette) {
    let t = &mut cfg.theme;
    t.high_contrast = true;
    t.wallpaper_glass = false;
    t.tokens = Tokens::high_contrast(p);
    t.files = t.tokens;
    t.foreground = p.window_text;
    t.foreground_dim = p.gray_text;
    t.accent = p.highlight;
    t.menu_background = p.window;
    t.menu_border = p.window_text;
    t.menu_hover = p.highlight;
    t.input_background = p.window;
    t.input_border = p.window_text;
    t.selection = p.highlight;
    t.error = p.hotlight;
    let b = &mut cfg.taskbar;
    b.background = p.button_face;
    b.backdrop = Backdrop::None;
    b.item_hover = p.highlight.with_alpha(0.5);
    b.item_active = p.highlight;
    b.item_flash = p.hotlight;
    b.indicator = p.highlight;
    cfg.desktop.background = p.window;
}

/// Coefficients (constant, linear, quadratic, cubic; time in seconds) of an
/// ease-out cubic from `from` to `to` over `secs`, the form
/// DirectComposition animations take.
pub fn ease_out_cubic(from: f32, to: f32, secs: f32) -> [f32; 4] {
    let d = to - from;
    let t = secs.max(0.001);
    [from, 3.0 * d / t, -3.0 * d / (t * t), d / (t * t * t)]
}

/// The value of [`ease_out_cubic`]'s polynomial at `t` seconds.
pub fn eval_cubic(c: [f32; 4], t: f32) -> f32 {
    c[0] + c[1] * t + c[2] * t * t + c[3] * t * t * t
}

/// `r` mirrored inside a surface `width` wide (right-to-left layout).
pub fn mirror(r: Rect, width: f32) -> Rect {
    Rect::new(width - r.x - r.w, r.y, r.w, r.h)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::{Direction, SurfaceConfig};

    #[test]
    fn look_follows_windows_unless_configured() {
        let raw = Config::default();
        let dark = SystemAccess::default();
        let light = SystemAccess { look: SystemLook { light_system: true, light_apps: false, ..Default::default() }, ..Default::default() };
        let d = effective(&raw, &dark);
        assert!(d.theme.tokens.dark && d.theme.files.dark);
        let l = effective(&raw, &light);
        assert!(!l.theme.tokens.dark, "the shell follows Windows mode");
        assert!(l.theme.files.dark, "folder windows follow the apps' mode");
        assert_eq!(l.theme.foreground, l.theme.tokens.text);
        assert_eq!(l.taskbar.background, l.theme.tokens.base);
        // Forced mode wins over Windows.
        let forced = Config::from_toml("[theme]\nmode = \"dark\"\n").unwrap();
        assert!(effective(&forced, &light).theme.tokens.dark);
        // A color the file sets is kept in either mode; the accent drives the tokens.
        let own = Config::from_toml("[theme]\naccent = \"#E81123\"\nforeground = \"#123456\"\n").unwrap();
        let o = effective(&own, &light);
        assert_eq!(o.theme.foreground, Color::parse("#123456").unwrap());
        // A red source: the scheme's primary is red too.
        let a = o.theme.tokens.accent;
        assert!(a.r > a.g && a.r > a.b, "{a:?}");
        assert_eq!(o.taskbar.indicator, a);
        // The Windows accent when the file sets none.
        let purple = AccentPalette::from_base(Color::parse("#881798").unwrap());
        let sys = SystemAccess { look: SystemLook { accent: Some(purple), ..Default::default() }, ..Default::default() };
        let p = effective(&raw, &sys).theme.accent;
        assert!(p.r > p.g && p.b > p.g, "a purple scheme: {p:?}");
        // Material You: the wallpaper's colour wins over the accent, unless configured.
        let wall = SystemAccess {
            look: SystemLook { accent: Some(purple), wallpaper_color: Some(Color::parse("#2E7D32").unwrap()), ..Default::default() },
            ..Default::default()
        };
        let g = effective(&raw, &wall).theme.accent;
        assert!(g.g > g.r && g.g > g.b, "a green wallpaper: {g:?}");
        let acc = Config::from_toml("[theme]\ncolor_source = \"accent\"\n").unwrap();
        let a = effective(&acc, &wall).theme.accent;
        assert!(a.r > a.g && a.b > a.g, "the accent when asked: {a:?}");
        // Glass by default, even with Windows' Transparency effects off.
        let solid = SystemAccess { look: SystemLook { no_transparency: true, ..Default::default() }, ..Default::default() };
        let g = effective(&raw, &solid);
        assert!(g.taskbar.background.a < 0.8 && g.theme.menu_background.a < 0.8, "{:?}", g.taskbar.background);
        assert!(g.theme.wallpaper_glass);
        assert_eq!(g.taskbar.backdrop, Backdrop::None, "the shell draws the blur itself");
        // glass_source = "system" leaves the blur to Windows.
        let sys_glass = Config::from_toml("[theme]\nglass_source = \"system\"\n").unwrap();
        let y = effective(&sys_glass, &solid);
        assert!(!y.theme.wallpaper_glass);
        assert_ne!(y.taskbar.backdrop, Backdrop::None);
        // transparency = "auto" follows that setting: opaque, no backdrop.
        let auto = Config::from_toml("[theme]\ntransparency = \"auto\"\n").unwrap();
        let s = effective(&auto, &solid);
        assert_eq!(s.taskbar.background.a, 1.0);
        assert_eq!(s.taskbar.backdrop, Backdrop::None);
        assert!(!s.theme.wallpaper_glass);
        assert!(effective(&auto, &light).taskbar.background.a < 0.8);
        // "off" is solid whatever Windows says; glass = 0 keeps the tints.
        let off = Config::from_toml("[theme]\ntransparency = \"off\"\n").unwrap();
        assert_eq!(effective(&off, &light).theme.menu_background.a, 1.0);
        let none = Config::from_toml("[theme]\nglass = 0.0\n").unwrap();
        assert!(effective(&none, &light).theme.menu_background.a > 0.95);
    }

    #[test]
    fn folder_windows_use_the_apps_mode() {
        // Light taskbar, dark apps: folder windows get dark colors.
        let sys = SystemAccess { look: SystemLook { light_system: true, light_apps: false, ..Default::default() }, ..Default::default() };
        let cfg = effective(&Config::default(), &sys);
        let f = files_theme(&cfg);
        assert!(f.tokens.dark && !cfg.theme.tokens.dark);
        assert_eq!(f.foreground, f.tokens.text);
        assert_ne!(f.foreground, cfg.theme.foreground);
        // A color the file sets applies to both.
        let own = Config::from_toml("[theme]\nforeground = \"#123456\"\n").unwrap();
        let f = files_theme(&effective(&own, &sys));
        assert_eq!(f.foreground, Color::parse("#123456").unwrap());
        // High contrast stays as it is.
        let hc = SystemAccess { high_contrast: Some(HcPalette::black()), ..sys };
        let cfg = effective(&Config::default(), &hc);
        assert_eq!(files_theme(&cfg), cfg.theme);
    }

    #[test]
    fn high_contrast_follows_system_and_config() {
        let raw = Config::default();
        let off = SystemAccess { animations: true, ..Default::default() };
        let on = SystemAccess { high_contrast: Some(HcPalette::black()), animations: true, ..Default::default() };
        assert!(!effective(&raw, &off).theme.high_contrast);
        let hc = effective(&raw, &on);
        assert!(hc.theme.high_contrast);
        assert_eq!(hc.taskbar.backdrop, Backdrop::None);
        assert!(!hc.theme.wallpaper_glass);
        assert_eq!(hc.theme.foreground, HcPalette::black().window_text);
        assert_eq!(hc.taskbar.background.a, 1.0);
        assert!(animations(&raw, &off));
        assert!(!animations(&raw, &on));
        let mut forced = raw.clone();
        forced.accessibility.high_contrast = Follow::On;
        assert!(effective(&forced, &off).theme.high_contrast);
        forced.accessibility.high_contrast = Follow::Off;
        assert!(!effective(&forced, &on).theme.high_contrast);
        forced.accessibility.animations = Follow::Off;
        assert!(!animations(&forced, &off));
        // Forced high contrast turns system-following animations off; forcing them on wins.
        let mut hc_forced = raw.clone();
        hc_forced.accessibility.high_contrast = Follow::On;
        assert!(!animations(&hc_forced, &off));
        hc_forced.accessibility.animations = Follow::On;
        assert!(animations(&hc_forced, &on));
    }

    #[test]
    fn direction() {
        let mut raw = Config::default();
        let rtl = SystemAccess { rtl: true, ..Default::default() };
        assert!(effective(&raw, &rtl).theme.rtl);
        assert!(!effective(&raw, &SystemAccess::default()).theme.rtl);
        raw.accessibility.direction = Direction::Ltr;
        assert!(!effective(&raw, &rtl).theme.rtl);
        raw.accessibility.direction = Direction::Rtl;
        assert!(effective(&raw, &SystemAccess::default()).theme.rtl);
        assert_eq!(mirror(Rect::new(10.0, 2.0, 30.0, 4.0), 100.0), Rect::new(60.0, 2.0, 30.0, 4.0));
    }

    #[test]
    fn easing() {
        let c = ease_out_cubic(16.0, 0.0, 0.2);
        assert!((eval_cubic(c, 0.0) - 16.0).abs() < 1e-4);
        assert!(eval_cubic(c, 0.2).abs() < 1e-3);
        // Fast at first, slow at the end.
        assert!(eval_cubic(c, 0.1) < 4.0);
        let o = ease_out_cubic(0.0, 1.0, 0.15);
        assert!((eval_cubic(o, 0.15) - 1.0).abs() < 1e-3);
    }

    #[test]
    fn surface_mode_follows_the_posture() {
        let mut raw = Config::default();
        let mut sys = SystemAccess::default();
        assert!(!effective(&raw, &sys).surface.active);
        sys.tablet = true;
        let cfg = effective(&raw, &sys);
        assert!(cfg.surface.active && cfg.surface.collapsible());
        assert_eq!(cfg.surface.zoom(), 1.25);
        raw.surface.mode = Follow::Off;
        assert!(!effective(&raw, &sys).surface.active);
        assert_eq!(effective(&raw, &sys).surface.zoom(), 1.0);
        raw.surface.mode = Follow::On;
        raw.surface.scale = 9.0;
        sys.tablet = false;
        let cfg = effective(&raw, &sys);
        assert!(cfg.surface.active);
        assert_eq!(cfg.surface.zoom(), SurfaceConfig::MAX_SCALE);
    }
}
