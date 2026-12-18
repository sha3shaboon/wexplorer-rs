//! The quick settings flyout's model: which tiles there are, how they and
//! the sliders are laid out, and the list pages (Wi-Fi networks, sound
//! outputs) behind a tile's chevron.

use crate::geom::Rect;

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
}

impl TileKind {
    pub const ALL: [TileKind; 9] = [
        TileKind::Wifi,
        TileKind::Bluetooth,
        TileKind::Airplane,
        TileKind::NightLight,
        TileKind::DarkMode,
        TileKind::Focus,
        TileKind::EnergySaver,
        TileKind::Project,
        TileKind::Accessibility,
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
        }
    }

    pub fn from_key(s: &str) -> Option<TileKind> {
        TileKind::ALL.into_iter().find(|k| k.key().eq_ignore_ascii_case(s.trim()))
    }

    pub fn label(self) -> &'static str {
        match self {
            TileKind::Wifi => "Wi-Fi",
            TileKind::Bluetooth => "Bluetooth",
            TileKind::Airplane => "Airplane mode",
            TileKind::NightLight => "Night light",
            TileKind::DarkMode => "Dark mode",
            TileKind::Focus => "Do not disturb",
            TileKind::EnergySaver => "Energy saver",
            TileKind::Project => "Project",
            TileKind::Accessibility => "Accessibility",
        }
    }

    /// Tiles that are switches (the rest open something).
    pub fn is_toggle(self) -> bool {
        !matches!(self, TileKind::Project | TileKind::Accessibility | TileKind::EnergySaver)
    }

    /// Tiles with a page behind a chevron.
    pub fn has_page(self) -> bool {
        matches!(self, TileKind::Wifi)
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
        }
    }
}

/// Tiles from the config's names, unknown and repeated ones dropped.
pub fn tiles_from_config(names: &[String]) -> Vec<TileKind> {
    let mut out = Vec::new();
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
    /// The whole button.
    pub button: Rect,
    /// The part that toggles (all of it without a chevron).
    pub main: Rect,
    /// The chevron part, for tiles with a page.
    pub chevron: Option<Rect>,
    pub label: Rect,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SliderRow {
    /// The icon button (mute, brightness icon).
    pub icon: Rect,
    pub track: Rect,
    /// The chevron at the end (sound outputs), when there is one.
    pub chevron: Option<Rect>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct QuickLayout {
    pub tiles: Vec<TileRects>,
    pub brightness: Option<SliderRow>,
    pub volume: Option<SliderRow>,
    /// Battery text on the left, Settings button on the right.
    pub footer: Rect,
    pub settings: Rect,
    pub width: f32,
    pub height: f32,
}

#[derive(Debug, Clone, Copy)]
pub struct QuickMetrics {
    pub width: f32,
    pub pad: f32,
    pub columns: usize,
    pub tile_h: f32,
    pub label_h: f32,
    pub row_gap: f32,
    pub col_gap: f32,
    pub slider_h: f32,
    pub footer_h: f32,
    pub chevron_w: f32,
}

impl Default for QuickMetrics {
    fn default() -> Self {
        QuickMetrics {
            width: 360.0,
            pad: 20.0,
            columns: 3,
            tile_h: 48.0,
            label_h: 34.0,
            row_gap: 10.0,
            col_gap: 12.0,
            slider_h: 40.0,
            footer_h: 48.0,
            chevron_w: 32.0,
        }
    }
}

pub fn quick_layout(tiles: &[TileKind], volume: bool, volume_chevron: bool, brightness: bool, m: &QuickMetrics) -> QuickLayout {
    let cols = m.columns.max(1);
    let inner = m.width - 2.0 * m.pad;
    let tw = (inner - m.col_gap * (cols - 1) as f32) / cols as f32;
    let mut y = m.pad;
    let mut rects = Vec::with_capacity(tiles.len());
    for (i, k) in tiles.iter().enumerate() {
        let (row, col) = (i / cols, i % cols);
        let x = m.pad + col as f32 * (tw + m.col_gap);
        let ty = y + row as f32 * (m.tile_h + m.label_h + m.row_gap);
        let button = Rect::new(x, ty, tw, m.tile_h);
        let (main, chevron) = if k.has_page() {
            let cw = m.chevron_w.min(tw / 2.0);
            (Rect::new(x, ty, tw - cw, m.tile_h), Some(Rect::new(x + tw - cw, ty, cw, m.tile_h)))
        } else {
            (button, None)
        };
        rects.push(TileRects { button, main, chevron, label: Rect::new(x, ty + m.tile_h + 2.0, tw, m.label_h - 2.0) });
    }
    let rows = tiles.len().div_ceil(cols);
    if rows > 0 {
        y += rows as f32 * (m.tile_h + m.label_h) + (rows - 1) as f32 * m.row_gap + 8.0;
    }
    let mut slider = |chev: bool| {
        let icon = Rect::new(m.pad - 6.0, y, 40.0, m.slider_h);
        let end = m.width - m.pad + if chev { 6.0 } else { 0.0 };
        let chevron = chev.then(|| Rect::new(end - 36.0, y, 36.0, m.slider_h));
        let right = if chev { end - 44.0 } else { end - 4.0 };
        let track = Rect::new(icon.right() + 12.0, y, (right - icon.right() - 12.0).max(10.0), m.slider_h);
        y += m.slider_h + 6.0;
        SliderRow { icon, track, chevron }
    };
    let brightness = brightness.then(|| slider(false));
    let volume = volume.then(|| slider(volume_chevron));
    y += m.pad - 6.0;
    let footer = Rect::new(0.0, y, m.width, m.footer_h);
    let settings = Rect::new(m.width - m.pad - 32.0, y + (m.footer_h - 32.0) / 2.0, 32.0, 32.0);
    QuickLayout { tiles: rects, brightness, volume, footer, settings, width: m.width, height: y + m.footer_h }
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
        let tiles = [TileKind::Wifi, TileKind::Bluetooth, TileKind::Airplane, TileKind::NightLight];
        let l = quick_layout(&tiles, true, true, false, &m);
        assert_eq!(l.tiles.len(), 4);
        // Three per row; the fourth starts the second row.
        assert_eq!(l.tiles[0].button.y, l.tiles[2].button.y);
        assert!(l.tiles[3].button.y > l.tiles[0].label.bottom());
        assert_eq!(l.tiles[3].button.x, l.tiles[0].button.x);
        // Only Wi-Fi has a chevron, and its parts split the button.
        let w = l.tiles[0];
        let c = w.chevron.unwrap();
        assert!((w.main.w + c.w - w.button.w).abs() < 0.01);
        assert!(l.tiles[1].chevron.is_none());
        assert!(l.brightness.is_none());
        let v = l.volume.unwrap();
        assert!(v.chevron.is_some());
        assert!(v.track.y > l.tiles[3].label.y);
        assert!(v.track.right() < v.chevron.unwrap().x);
        assert!(l.footer.y >= v.track.bottom());
        assert_eq!(l.height, l.footer.bottom());
        // Tiles fit inside the padding.
        assert!(l.tiles[2].button.right() <= m.width - m.pad + 0.01);
    }

    #[test]
    fn layout_without_tiles() {
        let l = quick_layout(&[], true, false, true, &QuickMetrics::default());
        assert!(l.tiles.is_empty());
        assert!(l.brightness.unwrap().track.y < l.volume.unwrap().track.y);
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
}
