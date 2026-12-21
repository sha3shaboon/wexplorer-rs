//! The desktop window: wallpaper across all monitors, always at the bottom
//! of the z-order. It is registered as the shell window (`Progman`), which
//! is what apps look for when they want "the desktop".

use std::rc::Rc;
use std::time::Instant;

use windows::core::Result;
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, MAX_PATH, WPARAM};
use windows::Win32::Graphics::Direct2D::ID2D1Bitmap1;
use windows::Win32::UI::WindowsAndMessaging::*;

use wex_core::config::{Config, WallpaperMode};
use wex_core::geom::PxRect;
use wex_core::menu::MenuItem;
use wex_core::Rect;
use wex_win::gfx::{decode_image, DecodeFit, DecodedImage, Gfx, Surface};
use wex_win::util::{from_wide, x_of, y_of};
use wex_win::window::{self, CreateSpec};

use super::log;
use super::popup::{ids, AnchorKind, Purpose};
use super::shell::{self, Shell, CLASS_DESKTOP};

pub const WM_WEX_WALLPAPER: u32 = WM_APP + 4;

pub struct Desktop {
    pub hwnd: HWND,
    surface: Surface,
    origin: PxRect,
    wallpaper: Option<ID2D1Bitmap1>,
    wallpaper_path: String,
    /// What the wallpaper shown (or being decoded) was made from: the same
    /// again is not decoded again.
    wallpaper_key: String,
    /// Bumped on every reload so a slow, outdated decode is ignored.
    generation: u64,
}

/// A wallpaper decoded on a worker thread.
pub struct Decoded {
    generation: u64,
    path: String,
    image: std::result::Result<DecodedImage, String>,
    ms: f64,
}

/// The wallpaper Windows is set to use (Settings > Personalization).
fn system_wallpaper() -> String {
    let mut buf = vec![0u16; MAX_PATH as usize * 2];
    unsafe {
        let _ = SystemParametersInfoW(
            SPI_GETDESKWALLPAPER,
            buf.len() as u32,
            Some(buf.as_mut_ptr() as *mut _),
            SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0),
        );
    }
    from_wide(&buf)
}

/// The picture the desktop shows: the configured one, else Windows' own.
pub fn wallpaper_file(cfg: &Config) -> String {
    if cfg.desktop.wallpaper.is_empty() {
        system_wallpaper()
    } else {
        wex_win::util::expand_env(&cfg.desktop.wallpaper)
    }
}

impl Desktop {
    pub fn create(gfx: &Rc<Gfx>, cfg: &Config) -> Result<Desktop> {
        let vs = window::virtual_screen();
        let hwnd = window::create_window(&CreateSpec {
            class: CLASS_DESKTOP,
            title: "Program Manager",
            style: WS_POPUP | WS_CLIPCHILDREN,
            ex_style: WS_EX_TOOLWINDOW | WS_EX_NOREDIRECTIONBITMAP,
            rect: vs,
            owner: None,
        })?;
        let mut surface = Surface::new(gfx, hwnd, vs.width() as u32, vs.height() as u32, window::dpi_of_window(hwnd))?;
        surface.set_label("desktop");
        let mut d = Desktop {
            hwnd,
            surface,
            origin: vs,
            wallpaper: None,
            wallpaper_path: String::new(),
            wallpaper_key: String::new(),
            generation: 0,
        };
        d.reload_wallpaper(cfg);
        Ok(d)
    }

    pub fn show(&mut self, _cfg: &Config) {
        let vs = self.origin;
        unsafe {
            let _ = SetWindowPos(self.hwnd, Some(HWND_BOTTOM), vs.left, vs.top, vs.width(), vs.height(), SWP_NOACTIVATE | SWP_SHOWWINDOW);
        }
        shell::invalidate(self.hwnd);
    }

    /// Follow monitor changes: cover the whole virtual screen again.
    pub fn fit_to_screens(&mut self) {
        let vs = window::virtual_screen();
        self.origin = vs;
        unsafe {
            let _ = SetWindowPos(self.hwnd, Some(HWND_BOTTOM), vs.left, vs.top, vs.width(), vs.height(), SWP_NOACTIVATE);
        }
        let dpi = window::dpi_of_window(self.hwnd);
        if let Err(e) = self.surface.resize(vs.width() as u32, vs.height() as u32, dpi) {
            log::error(&format!("desktop resize: {e}"));
        }
        shell::invalidate(self.hwnd);
    }

    /// Start loading the wallpaper. Decoding runs on a worker thread, so the
    /// shell is on screen immediately (with the background color) and the
    /// picture appears when ready. The image is decoded at screen size, not
    /// at its full resolution.
    /// Decode the wallpaper again even if nothing seems to have changed.
    pub fn reload_wallpaper_forced(&mut self, cfg: &Config) {
        self.wallpaper_key.clear();
        self.reload_wallpaper(cfg);
    }

    pub fn reload_wallpaper(&mut self, cfg: &Config) {
        let path = wallpaper_file(cfg);
        let target = match cfg.desktop.mode {
            WallpaperMode::Span => (self.origin.width() as u32, self.origin.height() as u32),
            _ => window::all_monitors().iter().fold((1, 1), |(w, h), m| (w.max(m.bounds.width() as u32), h.max(m.bounds.height() as u32))),
        };
        let key = format!("{path}|{}|{:?}|{target:?}", file_stamp(&path), cfg.desktop.mode);
        if key == self.wallpaper_key {
            return;
        }
        self.wallpaper_key = key;
        self.generation += 1;
        self.wallpaper_path = path.clone();
        if path.is_empty() {
            self.wallpaper = None;
            shell::invalidate(self.hwnd);
            return;
        }
        let fit = match cfg.desktop.mode {
            WallpaperMode::Fill | WallpaperMode::Span | WallpaperMode::Stretch => DecodeFit::Cover(target.0, target.1),
            WallpaperMode::Fit => DecodeFit::Contain(target.0, target.1),
            WallpaperMode::Center | WallpaperMode::Tile => DecodeFit::Original,
        };
        let generation = self.generation;
        let hwnd = self.hwnd.0 as isize;
        std::thread::spawn(move || {
            let t0 = Instant::now();
            let image = decode_image(&path, fit).map_err(|e| e.to_string());
            let ms = t0.elapsed().as_secs_f64() * 1000.0;
            let msg = Box::into_raw(Box::new(Decoded { generation, path, image, ms }));
            unsafe {
                if PostMessageW(Some(HWND(hwnd as *mut _)), WM_WEX_WALLPAPER, WPARAM(0), LPARAM(msg as isize)).is_err() {
                    drop(Box::from_raw(msg));
                }
            }
        });
    }

    fn wallpaper_decoded(&mut self, d: Decoded) {
        if d.generation != self.generation {
            return;
        }
        match d.image {
            Ok(img) => match self.surface.gfx.bitmap_from_pixels(&img) {
                Ok(b) => {
                    log::info(&format!(
                        "wallpaper {} decoded in {:.1} ms ({}x{} -> {}x{})",
                        d.path, d.ms, img.source_size.0, img.source_size.1, img.width, img.height
                    ));
                    self.wallpaper = Some(b);
                }
                Err(e) => log::warn(&format!("wallpaper upload failed: {e}")),
            },
            Err(e) => {
                log::warn(&format!("wallpaper {} failed to load: {e}", d.path));
                self.wallpaper = None;
            }
        }
        shell::invalidate(self.hwnd);
    }

    pub fn scale(&self) -> f32 {
        self.surface.scale()
    }

    /// The virtual screen the window covers (screen pixels).
    pub fn origin(&self) -> PxRect {
        self.origin
    }

    /// True once the configured wallpaper (if any) is on screen.
    pub fn wallpaper_ready(&self) -> bool {
        self.wallpaper_path.is_empty() || self.wallpaper.is_some()
    }
}

impl Shell {
    fn paint_desktop(&mut self) {
        let t0 = Instant::now();
        let widget_view = self.widget_view();
        let Some(d) = &mut self.desktop else { return };
        shell::validate_paint(d.hwnd);
        let scale = d.surface.scale();
        let origin = d.origin;
        let to_dip = |r: PxRect| {
            Rect::new(
                (r.left - origin.left) as f32 / scale,
                (r.top - origin.top) as f32 / scale,
                r.width() as f32 / scale,
                r.height() as f32 / scale,
            )
        };
        let monitors: Vec<Rect> = match self.cfg.desktop.mode {
            WallpaperMode::Span => vec![to_dip(origin)],
            _ => window::all_monitors().iter().map(|m| to_dip(m.bounds)).collect(),
        };
        let bg = self.cfg.desktop.background;
        let mode = self.cfg.desktop.mode;
        let wallpaper = d.wallpaper.clone();
        let widgets = &mut self.widgets;
        let theme = &self.cfg.theme;
        let desk = &mut self.desk;
        let focused = unsafe { windows::Win32::UI::Input::KeyboardAndMouse::GetFocus() } == d.hwnd;
        let result = d.surface.draw(|p| {
            p.clear(bg);
            if let Some(bmp) = &wallpaper {
                let size = unsafe { bmp.GetPixelSize() };
                let (iw, ih) = (size.width as f32 / scale, size.height as f32 / scale);
                for m in &monitors {
                    p.push_clip(*m);
                    if mode == WallpaperMode::Tile {
                        p.tile(bmp, *m);
                    } else {
                        p.picture(bmp, m.place_image(iw, ih, mode), 1.0);
                    }
                    p.pop_clip();
                }
            }
            if let Some(v) = &widget_view {
                widgets.paint(p, v, theme);
            }
            if let Some(desk) = desk {
                Shell::desk_paint(desk, p, theme, true, focused);
            }
        });
        let moving = widget_view.is_some() && self.widgets.moving();
        let hwnd = d.hwnd;
        match result {
            Ok(()) if moving => {
                self.record_paint(t0);
                // The entrance and hover springs: frames paced by vsync.
                shell::invalidate(hwnd);
            }
            Ok(()) => self.record_paint(t0),
            Err(e) => self.render_failed("desktop", &e),
        }
    }

    pub fn desktop_message(&mut self, hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> Option<LRESULT> {
        if self.desktop.as_ref().map(|d| d.hwnd) != Some(hwnd) {
            return None;
        }
        if let Some(r) = self.widget_message(hwnd, msg, wp, lp) {
            return Some(r);
        }
        if let Some(r) = self.desk_message(hwnd, msg, wp, lp) {
            return Some(r);
        }
        match msg {
            WM_PAINT => {
                self.paint_desktop();
                Some(LRESULT(0))
            }
            WM_ERASEBKGND => Some(LRESULT(1)),
            WM_WEX_WALLPAPER => {
                let decoded = unsafe { Box::from_raw(lp.0 as *mut Decoded) };
                if let Some(d) = &mut self.desktop {
                    d.wallpaper_decoded(*decoded);
                }
                Some(LRESULT(0))
            }
            // Stay at the bottom of the z-order whatever anyone asks.
            WM_WINDOWPOSCHANGING => {
                let wp = unsafe { &mut *(lp.0 as *mut WINDOWPOS) };
                wp.hwndInsertAfter = HWND_BOTTOM;
                wp.flags &= !SWP_NOZORDER;
                Some(LRESULT(0))
            }
            WM_RBUTTONUP => {
                let d = self.desktop.as_ref()?;
                let screen = (d.origin.left + x_of(lp), d.origin.top + y_of(lp));
                let items = vec![
                    MenuItem::action(ids::RUN, "&Run…").hint("Win+R"),
                    MenuItem::action(ids::TERMINAL, "Open &Command Prompt"),
                    MenuItem::action(ids::FILE_EXPLORER, "File &Explorer"),
                    MenuItem::Separator,
                    MenuItem::action(ids::PERSONALIZE, "&Personalize"),
                    MenuItem::action(ids::SETTINGS, "&Settings"),
                    MenuItem::Separator,
                    MenuItem::action(ids::EDIT_CONFIG, "Edit wexplorer &configuration"),
                    MenuItem::action(ids::REFRESH, "Re&fresh"),
                ];
                self.show_menu(Purpose::Desktop, items, screen, AnchorKind::AtPoint);
                Some(LRESULT(0))
            }
            WM_LBUTTONDOWN => {
                self.close_menu();
                None
            }
            // Never let Alt+F4 on the desktop close the shell.
            WM_CLOSE => Some(LRESULT(0)),
            _ => None,
        }
    }
}

/// A file's size and last write time, to tell when it changed under the
/// same name (Windows keeps the current wallpaper at one path).
pub fn file_stamp(path: &str) -> String {
    match std::fs::metadata(path) {
        Ok(m) => format!("{}@{:?}", m.len(), m.modified().ok()),
        Err(_) => "missing".into(),
    }
}
