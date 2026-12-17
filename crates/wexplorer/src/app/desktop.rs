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
use wex_win::gfx::{Gfx, Surface};
use wex_win::util::{from_wide, x_of, y_of};
use wex_win::window::{self, CreateSpec};

use super::log;
use super::popup::{ids, AnchorKind, Purpose};
use super::shell::{self, Shell, CLASS_DESKTOP};

pub struct Desktop {
    pub hwnd: HWND,
    surface: Surface,
    origin: PxRect,
    wallpaper: Option<ID2D1Bitmap1>,
    wallpaper_path: String,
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
        let surface = Surface::new(gfx, hwnd, vs.width() as u32, vs.height() as u32, window::dpi_of_window(hwnd))?;
        let mut d = Desktop { hwnd, surface, origin: vs, wallpaper: None, wallpaper_path: String::new() };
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

    pub fn reload_wallpaper(&mut self, cfg: &Config) {
        let path = if cfg.desktop.wallpaper.is_empty() { system_wallpaper() } else { wex_win::util::expand_env(&cfg.desktop.wallpaper) };
        self.wallpaper_path = path.clone();
        self.wallpaper = None;
        if !path.is_empty() {
            let t0 = Instant::now();
            match self.surface.gfx.load_image(&path) {
                Ok(b) => {
                    log::info(&format!("wallpaper {path} loaded in {:.1} ms", t0.elapsed().as_secs_f64() * 1000.0));
                    self.wallpaper = Some(b);
                }
                Err(e) => log::warn(&format!("wallpaper {path} failed to load: {e}")),
            }
        }
        shell::invalidate(self.hwnd);
    }
}

impl Shell {
    fn paint_desktop(&mut self) {
        let t0 = Instant::now();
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
        let result = d.surface.draw(|p| {
            p.clear(bg);
            let Some(bmp) = &wallpaper else { return };
            let size = unsafe { bmp.GetPixelSize() };
            let (iw, ih) = (size.width as f32 / scale, size.height as f32 / scale);
            for m in &monitors {
                p.push_clip(*m);
                if mode == WallpaperMode::Tile {
                    p.tile(bmp, *m);
                } else {
                    p.bitmap(bmp, m.place_image(iw, ih, mode), 1.0);
                }
                p.pop_clip();
            }
        });
        match result {
            Ok(()) => self.record_paint(t0),
            Err(e) => self.render_failed("desktop", &e),
        }
    }

    pub fn desktop_message(&mut self, hwnd: HWND, msg: u32, _wp: WPARAM, lp: LPARAM) -> Option<LRESULT> {
        if self.desktop.as_ref().map(|d| d.hwnd) != Some(hwnd) {
            return None;
        }
        match msg {
            WM_PAINT => {
                self.paint_desktop();
                Some(LRESULT(0))
            }
            WM_ERASEBKGND => Some(LRESULT(1)),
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
