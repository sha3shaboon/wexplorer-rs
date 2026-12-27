//! The quick settings flyout's model: which tiles there are, how they and
//! the sliders are laid out, and the list pages (Wi-Fi networks, sound
//! outputs) behind a tile's chevron.

use crate::geom::Rect;
use crate::i18n::tr;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum TileKind {
    Wifi,
    Bluetooth,
    Airplane,
    NightLight,
    DarkMode,
    Focus,
    EnergySaver,
    Project,
    Accessibility,
    Surface,
    /// Keep awake: the PC doesn't sleep (a menu of durations behind the chevron).
    Awake,
}

impl TileKind {
    pub const ALL: [TileKind; 11] = [
        TileKind::Wifi,
        TileKind::Bluetooth,
        TileKind::Airplane,
        TileKind::NightLight,
        TileKind::DarkMode,
        TileKind::Focus,
        TileKind::EnergySaver,
        TileKind::Project,
        TileKind::Accessibility,
        TileKind::Surface,
        TileKind::Awake,
    ];

    /// The name used in the config's `[quick] tiles` list.
    pub fn key(self) -> &'static str {
        match self {
            TileKind::Wifi => "wifi",
            TileKind::Bluetooth => "bluetooth",
            TileKind::Airplane => "airplane",
            TileKind::NightLight => "night_light",
            TileKind::DarkMode => "dark_mode",
            TileKind::Focus => "focus",
            TileKind::EnergySaver => "energy_saver",
            TileKind::Project => "project",
            TileKind::Accessibility => "accessibility",
            TileKind::Surface => "surface",
            TileKind::Awake => "keep_awake",
        }
    }

    pub fn from_key(s: &str) -> Option<TileKind> {
        TileKind::ALL.into_iter().find(|k| k.key().eq_ignore_ascii_case(s.trim()))
    }

    pub fn label(self) -> &'static str {
        match self {
            TileKind::Wifi => "Wi-Fi",
            TileKind::Bluetooth => tr("Bluetooth"),
            TileKind::Airplane => tr("Airplane mode"),
            TileKind::NightLight => tr("Night light"),
            TileKind::DarkMode => tr("Dark mode"),
            TileKind::Focus => tr("Do not disturb"),
            TileKind::EnergySaver => tr("Energy saver"),
            TileKind::Project => tr("Project"),
            TileKind::Accessibility => tr("Accessibility"),
            TileKind::Surface => tr("Surface mode"),
            TileKind::Awake => tr("Keep awake"),
        }
    }

    /// Tiles that are switches (the rest open something).
    pub fn is_toggle(self) -> bool {
        !matches!(self, TileKind::Project | TileKind::Accessibility | TileKind::EnergySaver)
    }

    /// Tiles with a page behind a chevron.
    pub fn has_page(self) -> bool {
        matches!(self, TileKind::Wifi | TileKind::Bluetooth | TileKind::Awake)
    }

    /// Its Material symbol.
    pub fn symbol(self) -> char {
        use crate::symbols as s;
        match self {
            TileKind::Wifi => s::WIFI,
            TileKind::Bluetooth => s::BLUETOOTH,
            TileKind::Airplane => s::FLIGHT,
            TileKind::NightLight => s::BEDTIME,
            TileKind::DarkMode => s::DARK_MODE,
            TileKind::Focus => s::DO_NOT_DISTURB_ON,
            TileKind::EnergySaver => s::ENERGY_SAVINGS_LEAF,
            TileKind::Project => s::CAST,
            TileKind::Accessibility => s::ACCESSIBILITY_NEW,
            TileKind::Surface => s::TOUCH_APP,
            TileKind::Awake => s::COFFEE,
        }
    }

    /// Tiles drawn in the tertiary colour when on (the calm, evening ones).
    pub fn tertiary(self) -> bool {
        matches!(self, TileKind::NightLight | TileKind::DarkMode | TileKind::Focus)
    }

    /// Segoe Fluent / MDL2 glyph.
    pub fn glyph(self) -> u32 {
        match self {
            TileKind::Wifi => 0xE701,
            TileKind::Bluetooth => 0xE702,
            TileKind::Airplane => 0xE709,
            TileKind::NightLight => 0xF08C,
            TileKind::DarkMode => 0xE708,
            TileKind::Focus => 0xE7ED,
            TileKind::EnergySaver => 0xEBAA,
            TileKind::Project => 0xEBC6,
            TileKind::Accessibility => 0xE776,
            TileKind::Surface => 0xEBFC,
            TileKind::Awake => 0xEC32,
        }
    }
}

/// Tiles from the config's names, unknown and repeated ones dropped.
/// The tiles list config files were written with before surface mode: a
/// file with exactly this list gets the Surface mode tile too.
pub const TILES_BEFORE_SURFACE: [&str; 9] =
    ["wifi", "bluetooth", "airplane", "night_light", "dark_mode", "focus", "energy_saver", "project", "accessibility"];
/// The default tiles list before keep awake.
pub const TILES_BEFORE_AWAKE: [&str; 10] =
    ["wifi", "bluetooth", "airplane", "night_light", "dark_mode", "focus", "energy_saver", "project", "accessibility", "surface"];

pub fn tiles_from_config(names: &[String]) -> Vec<TileKind> {
    let mut out = Vec::new();
    // The old default lists get the tiles added since.
    let names = names.iter().map(String::as_str);
    if names.clone().eq(TILES_BEFORE_SURFACE) || names.clone().eq(TILES_BEFORE_AWAKE) {
        out.extend(TILES_BEFORE_SURFACE.iter().filter_map(|n| TileKind::from_key(n)));
        out.push(TileKind::Surface);
        out.push(TileKind::Awake);
        return out;
    }
    for n in names {
        if let Some(k) = TileKind::from_key(n) {
            if !out.contains(&k) {
                out.push(k);
            }
        }
    }
    out
}

/// What a tile shows.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TileState {
    pub kind: TileKind,
    pub on: bool,
    /// False when the hardware or the API isn't there (drawn disabled).
    pub available: bool,
    /// The second line under the label (a network name, "Off"…).
    pub detail: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TileRects {
    /// The whole pill.
    pub button: Rect,
    /// The part that toggles (all of it without a chevron).
    pub main: Rect,
    /// The chevron part, for tiles with a page.
    pub chevron: Option<Rect>,
    /// The symbol at the pill's start.
    pub icon: Rect,
    /// The name over the state ("Wi-Fi" / "Home_5G"), inside the pill.
    pub label: Rect,
}

/// An expressive slider: a thick bar whose filled part ends at a thumb.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SliderRow {
    /// The symbol at the bar's start (mute for volume).
    pub icon: Rect,
    /// The whole bar.
    pub track: Rect,
    /// The span the thumb moves along: x here maps to the level.
    pub span: Rect,
    /// The round button after the bar (sound outputs), when there is one.
    pub chevron: Option<Rect>,
}

impl SliderRow {
    /// Where the thumb sits for `level`.
    pub fn thumb_x(&self, level: f32) -> f32 {
        self.span.x + self.span.w * level.clamp(0.0, 1.0)
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct QuickLayout {
    /// "Quick settings" and the date under it.
    pub title: Rect,
    pub date: Rect,
    /// Round buttons at the header's end: edit the tiles, all settings.
    pub edit: Rect,
    pub settings: Rect,
    pub tiles: Vec<TileRects>,
    pub brightness: Option<SliderRow>,
    pub volume: Option<SliderRow>,
    /// The media card, when something plays.
    pub media: Option<Rect>,
    /// The bottom row: the battery pill, then cast and power.
    pub footer: Rect,
    pub battery: Rect,
    pub cast: Rect,
    pub power: Rect,
    pub width: f32,
    pub height: f32,
}

#[derive(Debug, Clone, Copy)]
pub struct QuickMetrics {
    pub width: f32,
    pub pad: f32,
    pub columns: usize,
    pub header_h: f32,
    pub tile_h: f32,
    pub gap: f32,
    pub slider_h: f32,
    pub media_h: f32,
    pub footer_h: f32,
    pub chevron_w: f32,
}

impl Default for QuickMetrics {
    fn default() -> Self {
        QuickMetrics {
            width: 360.0,
            pad: 16.0,
            columns: 2,
            header_h: 64.0,
            tile_h: 56.0,
            gap: 8.0,
            slider_h: 44.0,
            media_h: 150.0,
            footer_h: 48.0,
            chevron_w: 40.0,
        }
    }
}

pub fn quick_layout(
    tiles: &[TileKind],
    volume: bool,
    volume_chevron: bool,
    brightness: bool,
    media: bool,
    m: &QuickMetrics,
) -> QuickLayout {
    let cols = m.columns.max(1);
    let inner = m.width - 2.0 * m.pad;
    let b = 36.0;
    let settings = Rect::new(m.width - m.pad - b, m.pad + 2.0, b, b);
    let edit = Rect::new(settings.x - b - 8.0, settings.y, b, b);
    let title = Rect::new(m.pad + 4.0, m.pad - 2.0, edit.x - m.pad - 8.0, 28.0);
    let date = Rect::new(title.x, title.bottom(), title.w, 18.0);
    let mut y = m.pad + m.header_h - 6.0;
    let tw = (inner - m.gap * (cols - 1) as f32) / cols as f32;
    let mut rects = Vec::with_capacity(tiles.len());
    for (i, k) in tiles.iter().enumerate() {
        let (row, col) = (i / cols, i % cols);
        let x = m.pad + col as f32 * (tw + m.gap);
        let ty = y + row as f32 * (m.tile_h + m.gap);
        let button = Rect::new(x, ty, tw, m.tile_h);
        let (main, chevron) = if k.has_page() {
            let cw = m.chevron_w.min(tw / 3.0);
            (Rect::new(x, ty, tw - cw, m.tile_h), Some(Rect::new(x + tw - cw, ty, cw, m.tile_h)))
        } else {
            (button, None)
        };
        let icon = Rect::new(x + 10.0, ty + (m.tile_h - 36.0) / 2.0, 36.0, 36.0);
        let label = Rect::new(icon.right() + 6.0, ty + 8.0, main.right() - icon.right() - 12.0, m.tile_h - 16.0);
        rects.push(TileRects { button, main, chevron, icon, label });
    }
    let rows = tiles.len().div_ceil(cols);
    if rows > 0 {
        y += rows as f32 * (m.tile_h + m.gap) + 6.0;
    }
    let mut slider = |chev: bool| {
        let chevron = chev.then(|| Rect::new(m.width - m.pad - m.slider_h, y, m.slider_h, m.slider_h));
        let right = chevron.map_or(m.width - m.pad, |c| c.x - m.gap);
        let track = Rect::new(m.pad, y, (right - m.pad).max(20.0), m.slider_h);
        let icon = Rect::new(track.x, y, m.slider_h, m.slider_h);
        let span = Rect::new(track.x + 6.0, y, (track.w - 12.0).max(1.0), m.slider_h);
        y += m.slider_h + m.gap;
        SliderRow { icon, track, span, chevron }
    };
    let brightness = brightness.then(|| slider(false));
    let volume = volume.then(|| slider(volume_chevron));
    let media = media.then(|| {
        let r = Rect::new(m.pad, y + 4.0, inner, m.media_h);
        y += m.media_h + 4.0 + m.gap;
        r
    });
    y += 4.0;
    let footer = Rect::new(m.pad, y, inner, m.footer_h);
    let power = Rect::new(footer.right() - m.footer_h, y, m.footer_h, m.footer_h);
    let cast = Rect::new(power.x - m.footer_h - m.gap, y, m.footer_h, m.footer_h);
    let battery = Rect::new(footer.x, y + 4.0, (cast.x - m.gap - footer.x).clamp(0.0, 190.0), m.footer_h - 8.0);
    QuickLayout {
        title,
        date,
        edit,
        settings,
        tiles: rects,
        brightness,
        volume,
        media,
        footer,
        battery,
        cast,
        power,
        width: m.width,
        height: footer.bottom() + m.pad,
    }
}

/// The wavy line of a playing track: points of a sine wave across
/// `[x0, x1]` at height `cy`, `amp` high, `phase` (radians) along.
pub fn wave(x0: f32, x1: f32, cy: f32, amp: f32, wavelength: f32, phase: f32) -> Vec<(f32, f32)> {
    let n = (((x1 - x0) / 2.0).ceil() as usize).max(1);
    (0..=n)
        .map(|i| {
            let x = x0 + (x1 - x0) * i as f32 / n as f32;
            (x, cy + amp * ((x - x0) / wavelength * std::f32::consts::TAU + phase).sin())
        })
        .collect()
}

/// Slider position → level (0..=1).
pub fn level_at(x: f32, track: Rect) -> f32 {
    if track.w <= 0.0 {
        return 0.0;
    }
    ((x - track.x) / track.w).clamp(0.0, 1.0)
}

/// Rows of a list page under a header of `header_h`, scrolled by `scroll`,
/// clipped to `height`: (index, rect) for the visible ones.
pub fn list_rows(n: usize, width: f32, header_h: f32, row_h: f32, scroll: f32, height: f32) -> Vec<(usize, Rect)> {
    (0..n)
        .filter_map(|i| {
            let y = header_h + i as f32 * row_h - scroll;
            (y + row_h > header_h && y < height).then(|| (i, Rect::new(0.0, y, width, row_h)))
        })
        .collect()
}

/// Wi-Fi signal (0..=100 %) → one of the five bar glyphs.
pub fn wifi_glyph(quality: u32) -> u32 {
    match quality {
        0..=10 => 0xE871,
        11..=35 => 0xE872,
        36..=60 => 0xE873,
        61..=85 => 0xE874,
        _ => 0xE701,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn config_names() {
        let names: Vec<String> = ["wifi", "Night_Light", "bogus", "wifi", "project"].iter().map(|s| s.to_string()).collect();
        assert_eq!(tiles_from_config(&names), vec![TileKind::Wifi, TileKind::NightLight, TileKind::Project]);
        for k in TileKind::ALL {
            assert_eq!(TileKind::from_key(k.key()), Some(k));
        }
    }

    #[test]
    fn layout_rows_and_sliders() {
        let m = QuickMetrics::default();
        let tiles = [TileKind::Wifi, TileKind::Bluetooth, TileKind::Airplane, TileKind::NightLight, TileKind::Focus];
        let l = quick_layout(&tiles, true, true, true, true, &m);
        assert_eq!(l.tiles.len(), 5);
        // Two per row; the third starts the second row.
        assert_eq!(l.tiles[0].button.y, l.tiles[1].button.y);
        assert!(l.tiles[2].button.y > l.tiles[0].button.bottom());
        assert_eq!(l.tiles[2].button.x, l.tiles[0].button.x);
        assert!(l.tiles[0].button.y > l.date.bottom());
        // The header's buttons sit right of the title.
        assert!(l.title.right() < l.edit.x && l.edit.right() < l.settings.x && l.settings.right() <= m.width - m.pad + 0.01);
        // Wi-Fi and Bluetooth have chevrons, and their parts split the pill.
        let w = l.tiles[0];
        let c = w.chevron.unwrap();
        assert!((w.main.w + c.w - w.button.w).abs() < 0.01);
        assert!(w.label.right() <= c.x && w.icon.right() < w.label.x);
        assert!(l.tiles[1].chevron.is_some() && l.tiles[2].chevron.is_none());
        let b = l.brightness.unwrap();
        let v = l.volume.unwrap();
        assert!(b.track.y > l.tiles[4].button.bottom() && v.track.y > b.track.bottom());
        assert!(v.track.right() < v.chevron.unwrap().x);
        assert!(v.thumb_x(0.0) > v.track.x && v.thumb_x(1.0) < v.track.right());
        assert!((level_at(v.thumb_x(0.3), v.span) - 0.3).abs() < 1e-4);
        let media = l.media.unwrap();
        assert!(media.y > v.track.bottom() && l.footer.y > media.bottom());
        // Footer: battery, then cast and power.
        assert!(l.battery.right() < l.cast.x && l.cast.right() < l.power.x && l.power.right() <= m.width - m.pad + 0.01);
        assert_eq!(l.height, l.footer.bottom() + m.pad);
        // Tiles fit inside the padding.
        assert!(l.tiles[1].button.right() <= m.width - m.pad + 0.01);
        // No media, no card.
        assert!(quick_layout(&tiles, true, true, true, false, &m).media.is_none());
    }

    #[test]
    fn layout_without_tiles() {
        let l = quick_layout(&[], true, false, true, false, &QuickMetrics::default());
        assert!(l.tiles.is_empty());
        assert!(l.brightness.unwrap().track.y < l.volume.unwrap().track.y);
    }

    #[test]
    fn waves() {
        let w = wave(0.0, 100.0, 10.0, 3.0, 20.0, 0.0);
        assert_eq!(w.first().copied(), Some((0.0, 10.0)));
        assert!(w.iter().all(|&(_, y)| (7.0 - 1e-3..=13.0 + 1e-3).contains(&y)));
        assert!((w.last().unwrap().0 - 100.0).abs() < 1e-3);
    }

    #[test]
    fn list_paging() {
        let rows = list_rows(20, 300.0, 50.0, 40.0, 0.0, 250.0);
        assert_eq!(rows.first().map(|r| r.0), Some(0));
        assert_eq!(rows.len(), 5);
        let rows = list_rows(20, 300.0, 50.0, 40.0, 60.0, 250.0);
        assert_eq!(rows.first().map(|r| r.0), Some(1));
        assert_eq!(level_at(50.0, Rect::new(0.0, 0.0, 100.0, 10.0)), 0.5);
        assert_eq!(level_at(-5.0, Rect::new(0.0, 0.0, 100.0, 10.0)), 0.0);
        assert_eq!(wifi_glyph(100), 0xE701);
        assert_eq!(wifi_glyph(5), 0xE871);
    }

    #[test]
    fn old_default_tiles_get_surface_mode() {
        let old: Vec<String> = TILES_BEFORE_SURFACE.iter().map(|s| s.to_string()).collect();
        let tiles = tiles_from_config(&old);
        assert_eq!(tiles.len(), 11);
        assert_eq!(tiles[9], TileKind::Surface);
        assert_eq!(tiles.last(), Some(&TileKind::Awake));
        let before: Vec<String> = TILES_BEFORE_AWAKE.iter().map(|s| s.to_string()).collect();
        assert_eq!(tiles_from_config(&before).len(), 11);
        let mine = vec!["wifi".to_string(), "dark_mode".to_string()];
        assert_eq!(tiles_from_config(&mine), vec![TileKind::Wifi, TileKind::DarkMode]);
        let new = crate::config::QuickConfig::default().tiles;
        assert_eq!(tiles_from_config(&new).len(), 11);
    }
}
