//! The window tools' and self-update's logic, independent of Windows: the
//! colour picker's formats and loupe, text from the screen, and what a
//! GitHub release offers.

use serde::Deserialize;

use crate::{Point, Rect};

// ---- Colour picker ----

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ColorFormat {
    Hex,
    Rgb,
    Hsl,
}

impl ColorFormat {
    /// From the config (`hex`, `rgb`, `hsl`); anything else is hex.
    pub fn parse(s: &str) -> ColorFormat {
        match s.trim().to_ascii_lowercase().as_str() {
            "rgb" => ColorFormat::Rgb,
            "hsl" => ColorFormat::Hsl,
            _ => ColorFormat::Hex,
        }
    }
}

/// Hue (degrees), saturation and lightness (percent).
pub fn hsl(r: u8, g: u8, b: u8) -> (u32, u32, u32) {
    let (r, g, b) = (r as f32 / 255.0, g as f32 / 255.0, b as f32 / 255.0);
    let max = r.max(g).max(b);
    let min = r.min(g).min(b);
    let l = (max + min) / 2.0;
    let d = max - min;
    if d <= f32::EPSILON {
        return (0, 0, (l * 100.0).round() as u32);
    }
    let s = d / (1.0 - (2.0 * l - 1.0).abs());
    let h = if max == r {
        60.0 * (((g - b) / d).rem_euclid(6.0))
    } else if max == g {
        60.0 * ((b - r) / d + 2.0)
    } else {
        60.0 * ((r - g) / d + 4.0)
    };
    ((h.round() as u32) % 360, (s * 100.0).round() as u32, (l * 100.0).round() as u32)
}

/// The colour as text to paste.
pub fn format_color(r: u8, g: u8, b: u8, f: ColorFormat) -> String {
    match f {
        ColorFormat::Hex => format!("#{r:02X}{g:02X}{b:02X}"),
        ColorFormat::Rgb => format!("rgb({r}, {g}, {b})"),
        ColorFormat::Hsl => {
            let (h, s, l) = hsl(r, g, b);
            format!("hsl({h}, {s}%, {l}%)")
        }
    }
}

/// Pixels across the loupe (odd: the middle one is picked).
pub const LOUPE_CELLS: i32 = 11;
/// One magnified pixel (DIPs).
pub const LOUPE_CELL: f32 = 12.0;
/// The label under the loupe (DIPs).
pub const LOUPE_LABEL_H: f32 = 34.0;

/// Where the loupe goes for the pointer at `at` (DIPs): below and right
/// of it, flipped to the other side at the screen's edges.
pub fn loupe_rect(at: Point, screen: Rect) -> Rect {
    let w = LOUPE_CELLS as f32 * LOUPE_CELL;
    let h = w + LOUPE_LABEL_H;
    let gap = 24.0;
    let mut x = at.x + gap;
    let mut y = at.y + gap;
    if x + w > screen.right() {
        x = at.x - gap - w;
    }
    if y + h > screen.bottom() {
        y = at.y - gap - h;
    }
    Rect::new(x.max(screen.x), y.max(screen.y), w, h)
}

/// The pixel (r, g, b) at `x`, `y` of BGRA rows `width` wide.
pub fn pixel_at(pixels: &[u8], width: u32, height: u32, x: i32, y: i32) -> Option<(u8, u8, u8)> {
    if x < 0 || y < 0 || x >= width as i32 || y >= height as i32 {
        return None;
    }
    let i = (y as usize * width as usize + x as usize) * 4;
    let p = pixels.get(i..i + 3)?;
    Some((p[2], p[1], p[0]))
}

// ---- Text from the screen ----

/// Recognized lines as text to paste: trimmed, empty ones gone.
pub fn ocr_text(lines: &[String]) -> String {
    lines.iter().map(|l| l.trim()).filter(|l| !l.is_empty()).collect::<Vec<_>>().join("\r\n")
}

/// How much to enlarge a `w` × `h` picture before recognizing it: small
/// text reads better bigger, within the engine's largest size.
pub fn ocr_scale(w: u32, h: u32, max_dim: u32) -> f32 {
    let big = w.max(h).max(1) as f32;
    let up: f32 = if h < 120 {
        3.0
    } else if h < 400 {
        2.0
    } else {
        1.0
    };
    up.min(max_dim as f32 / big).max(0.05)
}

// ---- Self-update ----

/// A version as numbers ("v0.22.0", "0.22" → [0, 22, 0]).
pub fn version(s: &str) -> Option<[u32; 3]> {
    let s = s.trim().trim_start_matches(['v', 'V']);
    let core = s.split(['-', '+', ' ']).next()?;
    let mut out = [0u32; 3];
    let mut n = 0;
    for (i, part) in core.split('.').enumerate() {
        if i >= 3 {
            break;
        }
        out[i] = part.parse().ok()?;
        n += 1;
    }
    (n > 0).then_some(out)
}

/// True if `tag` is a later version than `current`.
pub fn newer(current: &str, tag: &str) -> bool {
    matches!((version(current), version(tag)), (Some(a), Some(b)) if b > a)
}

#[derive(Debug, Clone, PartialEq)]
pub struct Release {
    pub tag: String,
    pub page: String,
    /// The package to download, and its SHA-256 file.
    pub zip: Option<Asset>,
    pub sha256: Option<Asset>,
    pub notes: String,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Asset {
    pub name: String,
    pub url: String,
    pub size: u64,
}

/// GitHub's `releases/latest` answer.
pub fn parse_release(json: &str) -> Result<Release, String> {
    #[derive(Deserialize)]
    struct A {
        name: String,
        browser_download_url: String,
        #[serde(default)]
        size: u64,
    }
    #[derive(Deserialize)]
    struct R {
        tag_name: String,
        #[serde(default)]
        html_url: String,
        #[serde(default)]
        body: Option<String>,
        #[serde(default)]
        assets: Vec<A>,
    }
    let r: R = serde_json::from_str(json).map_err(|e| format!("unexpected release: {e}"))?;
    let asset = |a: &A| Asset { name: a.name.clone(), url: a.browser_download_url.clone(), size: a.size };
    let lower = |a: &A| a.name.to_ascii_lowercase();
    let zip = r.assets.iter().find(|a| lower(a).ends_with("windows-x64.zip")).map(asset);
    let sha256 = r.assets.iter().find(|a| lower(a).ends_with("windows-x64.zip.sha256")).map(asset);
    Ok(Release { tag: r.tag_name, page: r.html_url, zip, sha256, notes: r.body.unwrap_or_default() })
}

/// The hash in a `.sha256` file ("<hex>  <name>" or just the hex).
pub fn parse_sha256(text: &str) -> Option<String> {
    let h = text.split_whitespace().next()?.to_ascii_lowercase();
    (h.len() == 64 && h.bytes().all(|b| b.is_ascii_hexdigit())).then_some(h)
}

/// Host and path of an https URL.
pub fn split_url(url: &str) -> Option<(String, String)> {
    let rest = url.strip_prefix("https://")?;
    let (host, path) = match rest.find('/') {
        Some(i) => (&rest[..i], &rest[i..]),
        None => (rest, "/"),
    };
    (!host.is_empty()).then(|| (host.to_owned(), path.to_owned()))
}

/// Whether a daily check is due, `last` and `now` in seconds since 1970.
pub fn check_due(last: Option<u64>, now: u64) -> bool {
    last.is_none_or(|t| now.saturating_sub(t) >= 24 * 3600 || t > now)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn colors() {
        assert_eq!(format_color(26, 115, 232, ColorFormat::Hex), "#1A73E8");
        assert_eq!(format_color(26, 115, 232, ColorFormat::Rgb), "rgb(26, 115, 232)");
        assert_eq!(format_color(255, 0, 0, ColorFormat::Hsl), "hsl(0, 100%, 50%)");
        assert_eq!(format_color(128, 128, 128, ColorFormat::Hsl), "hsl(0, 0%, 50%)");
        assert_eq!(hsl(0, 0, 255), (240, 100, 50));
        assert_eq!(ColorFormat::parse("HSL"), ColorFormat::Hsl);
        assert_eq!(ColorFormat::parse("nonsense"), ColorFormat::Hex);
        let px = [10u8, 20, 30, 255, 1, 2, 3, 255];
        assert_eq!(pixel_at(&px, 2, 1, 1, 0), Some((3, 2, 1)));
        assert_eq!(pixel_at(&px, 2, 1, 2, 0), None);
    }

    #[test]
    fn loupe_flips_at_edges() {
        let screen = Rect::new(0.0, 0.0, 1000.0, 800.0);
        let r = loupe_rect(Point::new(100.0, 100.0), screen);
        assert!(r.x > 100.0 && r.y > 100.0);
        let r = loupe_rect(Point::new(990.0, 790.0), screen);
        assert!(r.right() < 990.0 && r.bottom() < 790.0);
    }

    #[test]
    fn ocr() {
        assert_eq!(ocr_text(&[" Hello ".into(), "".into(), "world".into()]), "Hello\r\nworld");
        assert_eq!(ocr_scale(300, 50, 2600), 3.0);
        assert_eq!(ocr_scale(2000, 1000, 2600), 1.0);
        assert!(ocr_scale(1000, 200, 2600) <= 2.0);
        assert!((ocr_scale(5000, 3000, 2600) - 0.52).abs() < 0.01);
    }

    #[test]
    fn versions() {
        assert_eq!(version("v0.22.0"), Some([0, 22, 0]));
        assert_eq!(version("0.22"), Some([0, 22, 0]));
        assert_eq!(version("1.2.3-beta"), Some([1, 2, 3]));
        assert_eq!(version("next"), None);
        assert!(newer("0.21.0", "v0.22.0"));
        assert!(newer("0.21.9", "0.22.0"));
        assert!(!newer("0.22.0", "v0.22.0"));
        assert!(!newer("0.22.1", "v0.22.0"));
        assert!(!newer("0.22.0", "latest"));
    }

    #[test]
    fn releases() {
        let json = r#"{"tag_name":"v0.22.0","html_url":"https://github.com/o/r/releases/tag/v0.22.0","body":"Notes",
            "assets":[{"name":"wexplorer-0.22.0-windows-x64.zip.sha256","browser_download_url":"https://github.com/o/r/releases/download/v0.22.0/a.sha256","size":90},
                      {"name":"wexplorer-0.22.0-windows-x64.zip","browser_download_url":"https://github.com/o/r/releases/download/v0.22.0/a.zip","size":1234}]}"#;
        let r = parse_release(json).unwrap();
        assert_eq!(r.tag, "v0.22.0");
        assert_eq!(r.zip.as_ref().unwrap().size, 1234);
        assert!(r.sha256.as_ref().unwrap().name.ends_with(".sha256"));
        assert!(parse_release("{}").is_err());
        let h = "a".repeat(64);
        assert_eq!(parse_sha256(&format!("{h}  wexplorer.zip\n")), Some(h.clone()));
        assert_eq!(parse_sha256("xyz"), None);
        assert_eq!(split_url("https://api.github.com/repos/o/r"), Some(("api.github.com".into(), "/repos/o/r".into())));
        assert_eq!(split_url("http://x"), None);
        assert!(check_due(None, 100));
        assert!(!check_due(Some(100), 200));
        assert!(check_due(Some(100), 100 + 86400));
    }
}
