//! Glass over the wallpaper (see `wex_core::glass`): the blurred copy of
//! the wallpaper every glass surface draws behind its tint. It is made on a
//! worker thread whenever the wallpaper, the monitors or the look change,
//! and lives in [`Gfx::glass`] so every surface's painter can reach it.

use std::time::Instant;

use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::System::Threading::GetCurrentThreadId;
use windows::Win32::UI::WindowsAndMessaging::*;

use wex_core::config::{Config, WallpaperMode};
use wex_core::geom::PxRect;
use wex_core::glass::{self as core_glass, Piece};
use wex_core::Color;
use wex_win::gfx::{decode_image, DecodeFit, DecodedImage, GlassPicture};
use wex_win::window;

use super::log;
use super::shell::Shell;

// (26 and 27 are `wex_win::uia`.)
pub const WM_WEX_GLASS: u32 = WM_APP + 28;

/// A glass picture made on a worker thread.
pub struct Made {
    generation: u64,
    /// The colour Material picks from the wallpaper (for the colour scheme).
    color: Option<Color>,
    /// The left of the picture is bright: text on the desktop goes dark.
    light: bool,
    image: DecodedImage,
    /// The same, lifted for light mode.
    bright: DecodedImage,
    background: Color,
    pieces: Vec<Piece>,
    note: String,
}

/// One pixel of `c`, for a desktop without a wallpaper (or until it loads).
fn flat(c: Color) -> DecodedImage {
    let a = c.a.clamp(0.0, 1.0);
    let ch = |v: f32| (v.clamp(0.0, 1.0) * a * 255.0).round() as u8;
    DecodedImage { width: 1, height: 1, stride: 4, pixels: vec![ch(c.b), ch(c.g), ch(c.r), (a * 255.0).round() as u8], source_size: (1, 1) }
}

/// The light-mode copy of a glass picture.
fn bright(img: &DecodedImage) -> DecodedImage {
    let mut b =
        DecodedImage { width: img.width, height: img.height, stride: img.stride, pixels: img.pixels.clone(), source_size: img.source_size };
    core_glass::brighten(&mut b.pixels, b.width as usize, b.height as usize, b.stride as usize);
    b
}

/// Decode, blur and brighten the wallpaper at `path` for glass.
fn make(
    path: &str,
    background: Color,
    monitors: &[PxRect],
    screen: PxRect,
    mode: WallpaperMode,
) -> (DecodedImage, Vec<Piece>, String, Option<Color>, bool) {
    let t0 = Instant::now();
    let plain_light = background.luminance() > core_glass::LIGHT_PICTURE;
    if path.is_empty() {
        return (
            flat(background),
            core_glass::pieces(monitors, screen, mode, (1, 1)),
            "no wallpaper".into(),
            Some(background),
            plain_light,
        );
    }
    let (w, h) = core_glass::decode_size(monitors, screen, mode);
    match decode_image(path, DecodeFit::Cover(w, h)) {
        Ok(mut img) => {
            let (iw, ih, stride) = (img.width as usize, img.height as usize, img.stride as usize);
            let color = wex_core::material::source_color(&img.pixels, iw, ih, stride);
            let luma = core_glass::left_luminance(&img.pixels, iw, ih, stride, 0.35);
            core_glass::blur(&mut img.pixels, iw, ih, stride, core_glass::RADIUS, core_glass::PASSES);
            core_glass::saturate(&mut img.pixels, iw, ih, stride, core_glass::SATURATION);
            let pieces = core_glass::pieces(monitors, screen, mode, img.source_size);
            let note = format!(
                "{}x{} in {:.1} ms, colour {:?}, left brightness {:.2}",
                img.width,
                img.height,
                t0.elapsed().as_secs_f64() * 1000.0,
                color.map(|c| c.to_hex()),
                luma
            );
            (img, pieces, note, color, luma > core_glass::LIGHT_PICTURE)
        }
        Err(e) => (
            flat(background),
            core_glass::pieces(monitors, screen, mode, (1, 1)),
            format!("wallpaper failed to load: {e}"),
            Some(background),
            plain_light,
        ),
    }
}

impl Shell {
    /// Make the glass picture again (wallpaper, monitors or look changed),
    /// or drop it when glass is left to Windows or surfaces are solid.
    pub fn reload_glass(&mut self) {
        let glass = self.cfg.theme.wallpaper_glass;
        let path = super::desktop::wallpaper_file(&self.cfg);
        let monitors: Vec<PxRect> = window::all_monitors().iter().map(|m| m.bounds).collect();
        let key = format!(
            "{glass}|{:?}|{path}|{}|{:?}|{monitors:?}|{:?}|{:?}",
            self.cfg_raw.theme.color_source,
            super::desktop::file_stamp(&path),
            self.cfg.desktop.background,
            window::virtual_screen(),
            self.cfg.desktop.mode
        );
        if key == self.glass_key {
            return;
        }
        self.glass_key = key;
        self.glass_generation += 1;
        if !glass && self.gfx.glass.borrow_mut().take().is_some() {
            repaint_all();
        }
        // The picture is still made without glass: the colour scheme
        // follows the wallpaper's colour.
        if !glass && self.cfg_raw.theme.color_source != wex_core::config::ColorSource::Wallpaper {
            return;
        }
        let cfg: &Config = &self.cfg;
        let background = cfg.desktop.background;
        let screen = window::virtual_screen();
        let mode = cfg.desktop.mode;
        // Until the wallpaper is ready, glass shows the desktop colour.
        if glass && self.gfx.glass.borrow().is_none() {
            let f = flat(background);
            let b = bright(&f);
            self.set_glass(f, b, background, core_glass::pieces(&monitors, screen, mode, (1, 1)));
        }
        let generation = self.glass_generation;
        let to = self.controller.0 as isize;
        log::spawn("glass", move || {
            let (image, pieces, note, color, light) = make(&path, background, &monitors, screen, mode);
            let bright = bright(&image);
            log::info(&format!("glass picture {generation} made: {note}"));
            let msg = Box::into_raw(Box::new(Made { generation, color, light, image, bright, background, pieces, note }));
            unsafe {
                if PostMessageW(Some(HWND(to as *mut _)), WM_WEX_GLASS, WPARAM(0), LPARAM(msg as isize)).is_err() {
                    drop(Box::from_raw(msg));
                }
            }
        });
    }

    /// A glass picture is ready: every surface draws over it from now on.
    pub fn glass_made(&mut self, made: Made) {
        if made.generation != self.glass_generation {
            log::info(&format!("glass picture {} is outdated (now {})", made.generation, self.glass_generation));
            return;
        }
        if !self.cfg.theme.wallpaper_glass {
            self.wallpaper_color_found(made.color, made.light);
            return;
        }
        log::info(&format!("glass picture {} in use ({})", made.generation, made.note));
        self.set_glass(made.image, made.bright, made.background, made.pieces);
        self.glass_ready = true;
        self.wallpaper_color_found(made.color, made.light);
    }

    /// The wallpaper's colour is known: with Material You on, the whole
    /// colour scheme follows it.
    pub fn wallpaper_color_found(&mut self, color: Option<Color>, light: bool) {
        let color = color.or(self.access.look.wallpaper_color);
        if color == self.access.look.wallpaper_color && light == self.access.look.wallpaper_light {
            return;
        }
        log::info(&format!("wallpaper colour {:?}, light behind the desktop's text: {light}", color.map(|c| c.to_hex())));
        self.access.look.wallpaper_color = color;
        self.access.look.wallpaper_light = light;
        // Task Manager (its own process) takes its colours from the same source.
        if let (Some(c), Some((k, _))) =
            (color, super::reg::create(windows::Win32::System::Registry::HKEY_CURRENT_USER, r"Software\wexplorer", false))
        {
            let b = |v: f32| (v.clamp(0.0, 1.0) * 255.0).round() as u8;
            k.set_binary("WallpaperColor", &[b(c.r), b(c.g), b(c.b)]);
        }
        let raw = self.cfg_raw.clone();
        self.apply_config(raw, true);
    }

    /// Save what the desktop shows beside the config file, for the lock
    /// screen (see `wex_core::lock::Look`); written only when it changes.
    pub fn save_look(&self) {
        thread_local! {
            static SAVED: std::cell::RefCell<String> = const { std::cell::RefCell::new(String::new()) };
        }
        let look = wex_core::lock::Look {
            wallpaper: super::desktop::wallpaper_file(&self.cfg),
            color: self.access.look.wallpaper_color,
            dark: self.cfg.theme.tokens.dark,
        };
        let Some(dir) = self.cfg_path.parent() else { return };
        let text = look.to_text();
        if SAVED.with(|s| *s.borrow() == text) {
            return;
        }
        let path = dir.join(wex_core::lock::Look::FILE);
        if std::fs::read_to_string(&path).is_ok_and(|t| t == text)
            || std::fs::create_dir_all(dir).and_then(|_| std::fs::write(&path, &text)).is_ok()
        {
            SAVED.with(|s| *s.borrow_mut() = text);
        } else {
            log::warn(&format!("could not save {}", path.display()));
        }
    }

    fn set_glass(&mut self, image: DecodedImage, bright: DecodedImage, background: Color, pieces: Vec<Piece>) {
        match (self.gfx.bitmap_from_pixels(&image), self.gfx.bitmap_from_pixels(&bright)) {
            (Ok(dark), Ok(light_bitmap)) => {
                let light = !self.cfg.theme.tokens.dark;
                let (bitmap, other) = if light { (light_bitmap, dark) } else { (dark, light_bitmap) };
                *self.gfx.glass.borrow_mut() = Some(GlassPicture { bitmap, other: Some(other), light, background, pieces });
                repaint_all();
            }
            (Err(e), _) | (_, Err(e)) => log::warn(&format!("glass picture upload failed: {e}")),
        }
    }
}

/// Redraw every window of the shell (they all draw on this thread).
pub fn repaint_all() {
    unsafe extern "system" fn each(hwnd: HWND, _: LPARAM) -> windows::core::BOOL {
        super::shell::invalidate(hwnd);
        true.into()
    }
    unsafe {
        let _ = EnumThreadWindows(GetCurrentThreadId(), Some(each), LPARAM(0));
    }
}
