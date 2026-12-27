//! Glass over the wallpaper, drawn by the shell itself (like Windows' Mica).
//!
//! The wallpaper is decoded small (1/[`FACTOR`] of the screen), blurred and
//! made a little more vivid here, on a worker thread, once per wallpaper.
//! Every glass surface then draws the piece of that picture that lies under
//! it, stretched back to screen size, before its tint. Windows' compositor
//! blur is not needed, so glass shows whatever Windows' settings are.

use crate::config::WallpaperMode;
use crate::geom::{PxRect, Rect};

/// How much smaller than the screen the blurred copy is.
pub const FACTOR: u32 = 8;
/// Box blur radius (in the small copy's pixels) and passes: three box passes
/// approximate a Gaussian, here with a sigma of about 28 screen pixels.
pub const RADIUS: usize = 3;
pub const PASSES: usize = 3;
/// Colour boost of the blurred copy (1 keeps the colours).
pub const SATURATION: f32 = 1.35;

/// Blur premultiplied BGRA pixels in place (all four channels alike, edges
/// clamped). `stride` is in bytes.
pub fn blur(px: &mut [u8], w: usize, h: usize, stride: usize, radius: usize, passes: usize) {
    if w == 0 || h == 0 || radius == 0 {
        return;
    }
    let mut line = vec![0u8; w.max(h) * 4];
    for _ in 0..passes {
        for y in 0..h {
            let row = &mut px[y * stride..y * stride + w * 4];
            line[..w * 4].copy_from_slice(row);
            box_line(&line[..w * 4], row, 4, w, radius);
        }
        for x in 0..w {
            for y in 0..h {
                let at = y * stride + x * 4;
                line[y * 4..y * 4 + 4].copy_from_slice(&px[at..at + 4]);
            }
            let mut out = vec![0u8; h * 4];
            box_line(&line[..h * 4], &mut out, 4, h, radius);
            for y in 0..h {
                let at = y * stride + x * 4;
                px[at..at + 4].copy_from_slice(&out[y * 4..y * 4 + 4]);
            }
        }
    }
}

/// One box-filter pass over `n` pixels of `bpp` bytes, `src` to `dst`.
fn box_line(src: &[u8], dst: &mut [u8], bpp: usize, n: usize, r: usize) {
    let width = (2 * r + 1) as u32;
    let at = |i: isize, c: usize| src[(i.clamp(0, n as isize - 1) as usize) * bpp + c] as u32;
    for c in 0..bpp {
        let mut sum: u32 = (-(r as isize)..=r as isize).map(|i| at(i, c)).sum();
        for i in 0..n {
            dst[i * bpp + c] = ((sum + width / 2) / width) as u8;
            sum += at(i as isize + r as isize + 1, c);
            sum -= at(i as isize - r as isize, c);
        }
    }
}

/// Push colours away from grey by `amount` (premultiplied BGRA, in place;
/// channels stay within alpha).
/// How bright the picture is behind text drawn on the desktop: the mean
/// relative luminance (0..1) of its left `share` (BGRA pixels), where the
/// clock and the icons sit.
pub fn left_luminance(px: &[u8], w: usize, h: usize, stride: usize, share: f32) -> f32 {
    let cols = ((w as f32 * share.clamp(0.0, 1.0)).ceil() as usize).clamp(1, w.max(1));
    if w == 0 || h == 0 {
        return 0.0;
    }
    let lin = |v: u8| {
        let c = v as f32 / 255.0;
        if c <= 0.04045 {
            c / 12.92
        } else {
            ((c + 0.055) / 1.055).powf(2.4)
        }
    };
    // Every fourth pixel each way is plenty for a mean.
    let (mut sum, mut n) = (0.0f64, 0u32);
    for y in (0..h).step_by(4) {
        let row = &px[y * stride..];
        for x in (0..cols).step_by(4) {
            let p = &row[x * 4..x * 4 + 3];
            sum += (0.0722 * lin(p[0]) + 0.7152 * lin(p[1]) + 0.2126 * lin(p[2])) as f64;
            n += 1;
        }
    }
    if n == 0 {
        0.0
    } else {
        (sum / n as f64) as f32
    }
}

/// Light mode's glass: how bright the lifted picture is at its darkest and
/// brightest (sRGB, 0..1), and how much colour it keeps.
pub const BRIGHT_FLOOR: f32 = 0.70;
pub const BRIGHT_CEIL: f32 = 0.93;
pub const BRIGHT_COLOUR: f32 = 1.2;

/// The picture light glass shows: every colour lifted into a bright band
/// ([`BRIGHT_FLOOR`] to [`BRIGHT_CEIL`]) while its colourfulness is kept
/// (and a little boosted), so light glass glows with the wallpaper's colours
/// instead of washing them out under a white veil, and dark text stays
/// readable over any wallpaper (premultiplied BGRA, in place).
pub fn brighten(px: &mut [u8], w: usize, h: usize, stride: usize) {
    for y in 0..h {
        for p in px[y * stride..y * stride + w * 4].chunks_exact_mut(4) {
            let a = p[3] as f32 / 255.0;
            if a <= 0.0 {
                continue;
            }
            let (b, g, r) = (p[0] as f32 / 255.0 / a, p[1] as f32 / 255.0 / a, p[2] as f32 / 255.0 / a);
            let luma = 0.0722 * b + 0.7152 * g + 0.2126 * r;
            let target = BRIGHT_FLOOR + (BRIGHT_CEIL - BRIGHT_FLOOR) * luma.clamp(0.0, 1.0);
            for (i, v) in [b, g, r].into_iter().enumerate() {
                let c = (target + (v - luma) * BRIGHT_COLOUR).clamp(0.0, 1.0);
                p[i] = (c * a * 255.0).round() as u8;
            }
        }
    }
}

/// Text straight on a picture this bright reads better dark than white.
pub const LIGHT_PICTURE: f32 = 0.42;

pub fn saturate(px: &mut [u8], w: usize, h: usize, stride: usize, amount: f32) {
    for y in 0..h {
        for p in px[y * stride..y * stride + w * 4].chunks_exact_mut(4) {
            let (b, g, r, a) = (p[0] as f32, p[1] as f32, p[2] as f32, p[3] as f32);
            let luma = 0.0722 * b + 0.7152 * g + 0.2126 * r;
            for (i, v) in [b, g, r].into_iter().enumerate() {
                p[i] = (luma + (v - luma) * amount).round().clamp(0.0, a) as u8;
            }
        }
    }
}

/// A piece of the glass picture: the monitor it covers and where the whole
/// picture sits for that monitor (screen pixels).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Piece {
    pub monitor: PxRect,
    pub image: Rect,
}

/// Where the wallpaper (`source` is its size in pixels) sits on each monitor
/// for `mode`, as the desktop draws it. Tiled wallpapers fill instead: a blur
/// of a pattern is an even colour either way.
pub fn pieces(monitors: &[PxRect], screen: PxRect, mode: WallpaperMode, source: (u32, u32)) -> Vec<Piece> {
    let (sw, sh) = (source.0 as f32, source.1 as f32);
    let place = |m: PxRect| {
        let r = Rect::new(m.left as f32, m.top as f32, m.width() as f32, m.height() as f32);
        let mode = if mode == WallpaperMode::Tile { WallpaperMode::Fill } else { mode };
        r.place_image(sw, sh, mode)
    };
    match mode {
        WallpaperMode::Span => vec![Piece { monitor: screen, image: place(screen) }],
        _ => monitors.iter().map(|&m| Piece { monitor: m, image: place(m) }).collect(),
    }
}

/// The size to decode the wallpaper at for the glass copy: the largest area
/// it is shown on, divided by [`FACTOR`].
pub fn decode_size(monitors: &[PxRect], screen: PxRect, mode: WallpaperMode) -> (u32, u32) {
    let (w, h) = match mode {
        WallpaperMode::Span => (screen.width(), screen.height()),
        _ => monitors.iter().fold((1, 1), |(w, h), m| (w.max(m.width()), h.max(m.height()))),
    };
    ((w.max(1) as u32).div_ceil(FACTOR), (h.max(1) as u32).div_ceil(FACTOR))
}

#[cfg(test)]
mod tests {

    #[test]
    fn brighten_lifts_dark_pictures_and_keeps_colour() {
        // Near black, a saturated red and white.
        let mut px = vec![10, 10, 10, 255, 20, 20, 200, 255, 255, 255, 255, 255];
        brighten(&mut px, 3, 1, 12);
        let lum = |p: &[u8]| (0.0722 * p[0] as f32 + 0.7152 * p[1] as f32 + 0.2126 * p[2] as f32) / 255.0;
        assert!(lum(&px[0..4]) >= BRIGHT_FLOOR - 0.02, "black lifts: {:?}", &px[0..4]);
        assert!(lum(&px[8..12]) <= BRIGHT_CEIL + 0.02 && lum(&px[8..12]) > 0.9, "white stays bright: {:?}", &px[8..12]);
        let red = &px[4..8];
        assert!(red[2] as i32 - red[1] as i32 > 90, "red stays red: {red:?}");
        assert!(lum(red) > 0.5, "and gets bright: {red:?}");
        // Dark text reads on the darkest result.
        let black_text = (lum(&px[0..4]) + 0.05) / 0.05;
        assert!(black_text > 7.0, "{black_text}");
    }

    #[test]
    fn left_luminance_tells_light_from_dark() {
        let (w, h) = (16usize, 8usize);
        // Left half white, right half black.
        let mut px = vec![0u8; w * h * 4];
        for y in 0..h {
            for x in 0..w / 2 {
                px[(y * w + x) * 4..(y * w + x) * 4 + 4].copy_from_slice(&[255, 255, 255, 255]);
            }
        }
        assert!(left_luminance(&px, w, h, w * 4, 0.5) > 0.99);
        assert!(left_luminance(&px, w, h, w * 4, 1.0) < 0.6);
        assert!(left_luminance(&px, w, h, w * 4, 0.5) > LIGHT_PICTURE);
        assert_eq!(left_luminance(&[], 0, 0, 0, 0.5), 0.0);
    }

    use super::*;

    fn img(w: usize, h: usize, f: impl Fn(usize, usize) -> [u8; 4]) -> Vec<u8> {
        let f = &f;
        (0..h).flat_map(|y| (0..w).flat_map(move |x| f(x, y))).collect::<Vec<_>>()
    }

    #[test]
    fn blur_spreads_and_keeps_flat_colour() {
        // A flat picture stays flat.
        let mut flat = img(9, 5, |_, _| [10, 20, 30, 255]);
        blur(&mut flat, 9, 5, 36, RADIUS, PASSES);
        assert!(flat.chunks(4).all(|p| p == [10, 20, 30, 255]));
        // A hard edge becomes a ramp, and stays monotonic.
        let mut edge = img(20, 3, |x, _| if x < 10 { [0, 0, 0, 255] } else { [200, 200, 200, 255] });
        blur(&mut edge, 20, 3, 80, 2, 2);
        let row: Vec<u8> = (0..20).map(|x| edge[80 + x * 4]).collect();
        assert!(row.windows(2).all(|w| w[0] <= w[1]), "{row:?}");
        assert!(row[9] > 0 && row[10] < 200, "{row:?}");
        assert_eq!(row[0], 0);
        assert_eq!(row[19], 200);
        // Stride wider than the row: the padding is left alone.
        let mut padded = vec![7u8; 3 * 12];
        for y in 0..3 {
            padded[y * 12..y * 12 + 8].copy_from_slice(&[1, 2, 3, 255, 1, 2, 3, 255]);
        }
        blur(&mut padded, 2, 3, 12, 1, 1);
        assert!((0..3).all(|y| padded[y * 12 + 8..y * 12 + 12] == [7, 7, 7, 7]));
    }

    #[test]
    fn saturation_moves_away_from_grey() {
        let mut px = vec![100, 100, 100, 255, 50, 100, 150, 255, 40, 40, 80, 100];
        saturate(&mut px, 3, 1, 12, 1.5);
        assert_eq!(&px[0..4], &[100, 100, 100, 255], "grey stays grey");
        assert!(px[4] < 50 && px[6] > 150, "{px:?}");
        assert!(px[8..11].iter().all(|&c| c <= 100), "premultiplied channels stay within alpha: {px:?}");
    }

    #[test]
    fn pieces_follow_the_desktop() {
        let a = PxRect { left: 0, top: 0, right: 1920, bottom: 1080 };
        let b = PxRect { left: 1920, top: 0, right: 3200, bottom: 1024 };
        let screen = PxRect { left: 0, top: 0, right: 3200, bottom: 1080 };
        let p = pieces(&[a, b], screen, WallpaperMode::Fill, (4000, 2000));
        assert_eq!(p.len(), 2);
        assert_eq!(p[1].monitor, b);
        // Fill: covers the monitor, centred.
        assert!(p[0].image.w >= 1920.0 && p[0].image.h >= 1080.0);
        assert!((p[0].image.x + p[0].image.w / 2.0 - 960.0).abs() < 0.5);
        assert!((p[1].image.x + p[1].image.w / 2.0 - 2560.0).abs() < 0.5);
        // Span: one picture across the whole screen.
        let s = pieces(&[a, b], screen, WallpaperMode::Span, (4000, 2000));
        assert_eq!(s.len(), 1);
        assert_eq!(s[0].monitor, screen);
        // Tile fills.
        assert_eq!(pieces(&[a], screen, WallpaperMode::Tile, (64, 64))[0].image.w, 1920.0);
        // Decode at an eighth of the largest monitor.
        assert_eq!(decode_size(&[a, b], screen, WallpaperMode::Fill), (240, 135));
        assert_eq!(decode_size(&[a, b], screen, WallpaperMode::Span), (400, 135));
    }
}
