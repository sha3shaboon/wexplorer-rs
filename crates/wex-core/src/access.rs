//! Accessibility settings applied to the configuration: high contrast
//! colors, right-to-left layout and open animations.

use crate::config::{Backdrop, Config, Follow};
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
    /// The display language reads right to left.
    pub rtl: bool,
}

/// The configuration to draw with: `raw` as loaded, with the system's (or
/// the configured) accessibility settings applied.
pub fn effective(raw: &Config, sys: &SystemAccess) -> Config {
    let mut cfg = raw.clone();
    let a = &raw.accessibility;
    cfg.theme.rtl = a.direction.is_rtl(sys.rtl);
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

/// Opaque system colors everywhere, and no see-through backdrops.
pub fn apply_high_contrast(cfg: &mut Config, p: &HcPalette) {
    let t = &mut cfg.theme;
    t.high_contrast = true;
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
    use crate::config::Direction;

    #[test]
    fn high_contrast_follows_system_and_config() {
        let raw = Config::default();
        let off = SystemAccess { animations: true, ..Default::default() };
        let on = SystemAccess { high_contrast: Some(HcPalette::black()), animations: true, rtl: false };
        assert_eq!(effective(&raw, &off), raw);
        let hc = effective(&raw, &on);
        assert!(hc.theme.high_contrast);
        assert_eq!(hc.taskbar.backdrop, Backdrop::None);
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
}
