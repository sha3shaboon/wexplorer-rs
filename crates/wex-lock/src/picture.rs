//! The picture behind the lock screen: the desktop's wallpaper, sharp on
//! the curtain and blurred into glass behind the sign-in, decoded on a
//! worker thread so the curtain shows at once.

use std::time::Instant;

use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::UI::WindowsAndMessaging::{PostMessageW, WM_APP};

use wex_core::config::WallpaperMode;
use wex_core::geom::PxRect;
use wex_core::glass as core_glass;
use wex_win::gfx::{decode_image, DecodeFit, DecodedImage};

/// A picture is ready: `lParam` is a `Box<Decoded>`.
pub const WM_WEX_PICTURE: u32 = WM_APP + 40;

pub struct Decoded {
    pub path: String,
    /// The picture at the screen's size, and blurred for glass.
    pub result: Result<(DecodedImage, DecodedImage), String>,
    pub ms: f64,
}

/// Decode `path` for a screen at `bounds`, and post it to `hwnd`. Light mode
/// glass is lifted, as the shell's is.
pub fn load(hwnd: HWND, path: String, bounds: PxRect, light: bool) {
    let to = hwnd.0 as isize;
    std::thread::spawn(move || {
        let t0 = Instant::now();
        let result = decode(&path, bounds, light);
        let msg = Box::into_raw(Box::new(Decoded { path, result, ms: t0.elapsed().as_secs_f64() * 1000.0 }));
        unsafe {
            if PostMessageW(Some(HWND(to as *mut _)), WM_WEX_PICTURE, WPARAM(0), LPARAM(msg as isize)).is_err() {
                drop(Box::from_raw(msg));
            }
        }
    });
}

fn decode(path: &str, b: PxRect, light: bool) -> Result<(DecodedImage, DecodedImage), String> {
    let (w, h) = (b.width().max(1) as u32, b.height().max(1) as u32);
    let sharp = decode_image(path, DecodeFit::Cover(w, h)).map_err(|e| e.to_string())?;
    let (gw, gh) = core_glass::decode_size(&[b], b, WallpaperMode::Fill);
    let mut soft = decode_image(path, DecodeFit::Cover(gw, gh)).map_err(|e| e.to_string())?;
    let (sw, sh, stride) = (soft.width as usize, soft.height as usize, soft.stride as usize);
    core_glass::blur(&mut soft.pixels, sw, sh, stride, core_glass::RADIUS, core_glass::PASSES);
    core_glass::saturate(&mut soft.pixels, sw, sh, stride, core_glass::SATURATION);
    if light {
        core_glass::brighten(&mut soft.pixels, sw, sh, stride);
    }
    Ok((sharp, soft))
}
