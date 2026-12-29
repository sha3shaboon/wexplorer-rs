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
use wex_core::i18n::tr;
use wex_core::menu::MenuItem;
use wex_core::{Point, Rect};
use wex_win::gfx::{decode_image, DecodeFit, DecodedImage, Gfx, Painter, Surface};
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
    /// Win+, is held: the desktop is over the windows for now.
    peeking: bool,
    /// What the wallpaper shown (or being decoded) was made from: the same
    /// again is not decoded again.
    wallpaper_key: String,
    /// Bumped on every reload so a slow, outdated decode is ignored.
    generation: u64,
    /// The live wallpaper (a video or a shader), drawn in place of the picture.
    pub live: Option<super::livepaper::Live>,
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

/// `desktop.wallpaper = "wexplorer"`: our own picture, Liquid, in the
/// shell's light or dark mode.
pub const OWN_WALLPAPER: &str = "wexplorer";
static LIQUID_DARK: &[u8] = include_bytes!("../../../../assets/wallpapers/liquid-dark.jpg");
static LIQUID_LIGHT: &[u8] = include_bytes!("../../../../assets/wallpapers/liquid-light.jpg");

/// Liquid, written out next to the log the first time (and again when this
/// build carries a different picture), so it decodes like any other file.
fn own_wallpaper(dark: bool) -> String {
    let (name, bytes) = if dark { ("liquid-dark.jpg", LIQUID_DARK) } else { ("liquid-light.jpg", LIQUID_LIGHT) };
    let dir = super::paths::state_dir().join("wallpapers");
    let path = dir.join(name);
    let current = std::fs::metadata(&path).is_ok_and(|m| m.len() == bytes.len() as u64);
    if !current {
        let tmp = dir.join(format!("{name}.part"));
        let written = std::fs::create_dir_all(&dir).and_then(|_| std::fs::write(&tmp, bytes)).and_then(|_| std::fs::rename(&tmp, &path));
        if let Err(e) = written {
            log::warn(&format!("could not write the wallpaper {}: {e}", path.display()));
            return system_wallpaper();
        }
    }
    path.display().to_string()
}

/// Minutes since local midnight.
pub fn local_minutes() -> u32 {
    let st = unsafe { windows::Win32::System::SystemInformation::GetLocalTime() };
    st.wHour as u32 * 60 + st.wMinute as u32
}

/// `desktop.timed`: the picture in that folder whose time (its name, such
/// as 07-00.jpg) has come.
fn timed_picture(cfg: &Config) -> Option<String> {
    let dir = cfg.desktop.timed.trim();
    if dir.is_empty() {
        return None;
    }
    let dir = std::path::PathBuf::from(wex_win::util::expand_env(dir));
    let names = std::fs::read_dir(&dir).ok()?.flatten().map(|e| e.file_name().to_string_lossy().into_owned());
    let list = wex_core::livewall::timed_list(names);
    let i = wex_core::livewall::timed_pick(&list, local_minutes())?;
    Some(dir.join(&list[i].1).display().to_string())
}

/// The picture the desktop shows: the configured one, ours, else Windows' own.
pub fn wallpaper_file(cfg: &Config) -> String {
    // The slideshow's (or Spotlight's) picture of the moment.
    if let Some(slide) = super::slideshow::current_slide() {
        return slide;
    }
    // Pictures by time of day: the one whose time has come.
    if let Some(p) = timed_picture(cfg) {
        return p;
    }
    // Dark mode's own picture, if there is one.
    match wex_core::livewall::picture_for_mode(&cfg.desktop, cfg.theme.tokens.dark) {
        "" => system_wallpaper(),
        w if w.eq_ignore_ascii_case(OWN_WALLPAPER) => own_wallpaper(cfg.theme.tokens.dark),
        // Spotlight with no pictures on this PC yet: Windows' own.
        w if w.eq_ignore_ascii_case(wex_core::slideshow::SPOTLIGHT) => system_wallpaper(),
        w => wex_win::util::expand_env(w),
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
            peeking: false,
            wallpaper_key: String::new(),
            generation: 0,
            live: None,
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

    /// Win+, down: over every window (none of them moves); up: back to
    /// the bottom.
    pub fn peek(&mut self, on: bool) {
        if self.peeking == on {
            return;
        }
        self.peeking = on;
        let after = if on { HWND_TOP } else { HWND_BOTTOM };
        unsafe {
            let _ = SetWindowPos(self.hwnd, Some(after), 0, 0, 0, 0, SWP_NOACTIVATE | SWP_NOMOVE | SWP_NOSIZE);
        }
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
        log::spawn("desktop", move || {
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

    /// Win+, has the desktop over the windows.
    pub fn peeking(&self) -> bool {
        self.peeking
    }

    /// The picture asked for (shown once [`Self::wallpaper_ready`]).
    pub fn wallpaper_path(&self) -> &str {
        &self.wallpaper_path
    }

    /// True once the configured wallpaper (if any) is on screen.
    pub fn wallpaper_ready(&self) -> bool {
        self.wallpaper_path.is_empty() || self.wallpaper.is_some()
    }
}

/// The parts of the desktop the widgets cover (DIPs, with room for their
/// shadows and hover lift): the clock column, and the board.
/// How far past its box a moving part of the desktop may draw (DIPs).
const SPILL: f32 = 48.0;

fn widget_parts(l: &wex_core::widgets::WidgetLayout) -> Vec<Rect> {
    let union = |rs: &[Rect]| {
        let mut it = rs.iter();
        let first = *it.next()?;
        Some(it.fold(first, |a, b| {
            let (x, y) = (a.x.min(b.x), a.y.min(b.y));
            Rect::new(x, y, a.right().max(b.right()) - x, a.bottom().max(b.bottom()) - y)
        }))
    };
    // Room for what is drawn past a part's edge: glass shadows (about 32
    // DIPs below, 20 to the sides), the entrance rise and hover growth.
    // A part drawn past its box would leave its old pixels behind.
    let pad = |r: Rect| Rect::new(r.x - SPILL, r.y - SPILL, r.w + 2.0 * SPILL, r.h + 2.0 * SPILL);
    // Room to the right for a long date, or chips wider than their row.
    let wide = |r: Rect| Rect::new(r.x, r.y, r.w.max(720.0), r.h);
    let mut out: Vec<Rect> = union(&[l.clock, l.date, l.chips]).into_iter().map(wide).map(pad).collect();
    if let Some(b) = l.board {
        // Room above for the edit pills, and to drag a widget a little past the edge.
        let r = b.rect();
        out.push(Rect::new(r.x - 52.0, r.y - 56.0, r.w + 104.0, r.h + 56.0 + SPILL));
    }
    out
}

/// The parts of the window waiting to be drawn (DIPs), when they are a
/// small part of it: at most four rectangles, or the box around them. None
/// when most of the window is to be drawn anyway.
fn update_rects(hwnd: HWND, scale: f32) -> Option<Vec<Rect>> {
    use windows::Win32::Graphics::Gdi::*;
    let mut client = windows::Win32::Foundation::RECT::default();
    unsafe { windows::Win32::UI::WindowsAndMessaging::GetClientRect(hwnd, &mut client).ok()? };
    let whole = ((client.right - client.left) as f64 * (client.bottom - client.top) as f64).max(1.0);
    let rgn = unsafe { CreateRectRgn(0, 0, 0, 0) };
    let rects = (|| {
        let kind = unsafe { GetUpdateRgn(hwnd, rgn, false) };
        if kind != SIMPLEREGION && kind != COMPLEXREGION {
            return None;
        }
        let size = unsafe { GetRegionData(rgn, 0, None) } as usize;
        let header = std::mem::size_of::<RGNDATAHEADER>();
        if size < header {
            return None;
        }
        // RGNDATA is a header and then its rectangles, 4-byte aligned.
        let mut buf = vec![0u32; size.div_ceil(4)];
        if unsafe { GetRegionData(rgn, size as u32, Some(buf.as_mut_ptr() as *mut RGNDATA)) } == 0 {
            return None;
        }
        let head = unsafe { &*(buf.as_ptr() as *const RGNDATAHEADER) };
        let count = head.nCount as usize;
        if header + count * std::mem::size_of::<windows::Win32::Foundation::RECT>() > buf.len() * 4 {
            return None;
        }
        let list = unsafe {
            std::slice::from_raw_parts((buf.as_ptr() as *const u8).add(header) as *const windows::Win32::Foundation::RECT, count)
        };
        let mut out: Vec<windows::Win32::Foundation::RECT> = list.to_vec();
        if out.len() > 4 {
            out = vec![head.rcBound];
        }
        Some(out)
    })();
    unsafe {
        let _ = DeleteObject(rgn.into());
    }
    let rects = rects?;
    let area: f64 = rects.iter().map(|r| (r.right - r.left) as f64 * (r.bottom - r.top) as f64).sum();
    if rects.is_empty() || area > whole * 0.6 {
        return None;
    }
    Some(
        rects
            .iter()
            .map(|r| {
                Rect::new(r.left as f32 / scale, r.top as f32 / scale, (r.right - r.left) as f32 / scale, (r.bottom - r.top) as f32 / scale)
            })
            .collect(),
    )
}

impl Shell {
    /// Right to left, the desktop's icons and widgets are drawn mirrored
    /// about the middle of the main monitor's work area: twice that x
    /// (DIPs in the desktop window). None left to right.
    pub fn desk_axis(&self) -> Option<f32> {
        if !self.cfg.theme.rtl {
            return None;
        }
        let d = self.desktop.as_ref()?;
        let (scale, origin) = (d.scale(), d.origin());
        let work = window::primary_monitor().map(|m| m.work).unwrap_or(origin);
        Some(((work.left - origin.left) as f32 * 2.0 + work.width() as f32) / scale)
    }

    /// An x of the desktop's icons and widgets where it is on screen, or
    /// one on screen where they have it (the mirror is its own inverse).
    pub fn desk_flip_x(&self, x: f32) -> f32 {
        match self.desk_axis() {
            Some(a) => a - x,
            None => x,
        }
    }

    pub fn desk_flip_point(&self, p: Point) -> Point {
        Point::new(self.desk_flip_x(p.x), p.y)
    }

    pub fn desk_flip_rect(&self, r: Rect) -> Rect {
        match self.desk_axis() {
            Some(a) => Rect::new(a - r.x - r.w, r.y, r.w, r.h),
            None => r,
        }
    }

    /// Redraw the widgets alone on the desktop window `hwnd` (any other
    /// window is redrawn whole).
    pub fn widgets_invalidate(&self, hwnd: HWND) {
        let ours = self.desktop.as_ref().filter(|d| d.hwnd == hwnd);
        let (Some(d), Some(l)) = (ours, self.widget_layout()) else {
            shell::invalidate(hwnd);
            return;
        };
        let scale = d.surface.scale();
        let parts: Vec<Rect> = widget_parts(&l).into_iter().map(|r| self.desk_flip_rect(r)).collect();
        if parts.is_empty() {
            shell::invalidate(hwnd);
        }
        for r in &parts {
            let px = windows::Win32::Foundation::RECT {
                left: (r.x * scale).floor() as i32,
                top: (r.y * scale).floor() as i32,
                right: ((r.x + r.w) * scale).ceil() as i32,
                bottom: ((r.y + r.h) * scale).ceil() as i32,
            };
            unsafe {
                let _ = windows::Win32::Graphics::Gdi::InvalidateRect(Some(hwnd), Some(&px), false);
            }
        }
    }

    fn paint_desktop(&mut self) {
        let t0 = Instant::now();
        let widget_view = self.widget_view();
        let board = widget_view.as_ref().and_then(|v| v.layout.board);
        let board_view = if board.is_some() {
            self.board_prepare(wex_core::board::Where::Desktop);
            Some(self.board_view())
        } else {
            None
        };
        let axis = self.desk_axis();
        let live_size = self.desktop.as_ref().map(|d| (d.origin.width() as u32, d.origin.height() as u32)).unwrap_or((1, 1));
        let live = self.live_frame(live_size);
        let live_video = self.desktop.as_ref().and_then(|d| d.live.as_ref()).is_some_and(|l| l.is_video());
        let Some(d) = &mut self.desktop else { return };
        let scale = d.surface.scale();
        // Only part of the screen changed (the widgets' springs, an icon's
        // hover): draw just that.
        let partial = update_rects(d.hwnd, scale);
        shell::validate_paint(d.hwnd);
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
        let wdesk = &mut self.wdesk;
        let theme = &self.cfg.theme;
        let desk = &mut self.desk;
        let focused = unsafe { windows::Win32::UI::Input::KeyboardAndMouse::GetFocus() } == d.hwnd;
        let whole = to_dip(origin);
        let result = d.surface.draw_in(partial.as_deref(), |p| {
            p.clear(bg);
            if let Some(bmp) = &live {
                let size = unsafe { bmp.GetPixelSize() };
                let (iw, ih) = (size.width as f32, size.height as f32);
                if live_video {
                    // A video fills each monitor, as a picture would.
                    for m in &monitors {
                        p.push_clip(*m);
                        p.picture(bmp, m.place_image(iw, ih, WallpaperMode::Fill), 1.0);
                        p.pop_clip();
                    }
                } else {
                    // A shader is drawn for the whole desktop at once.
                    p.picture(bmp, whole, 1.0);
                }
            } else if let Some(bmp) = &wallpaper {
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
            let mut layer = |p: &mut Painter| {
                if let Some(v) = &widget_view {
                    widgets.paint(p, v, theme);
                }
                if let (Some(b), Some(bv)) = (board, &board_view) {
                    wdesk.paint(p, b.grid, Some(b.rows), bv, theme);
                }
                if let Some(desk) = desk {
                    Shell::desk_paint(desk, p, theme, true, focused);
                }
            };
            match axis {
                Some(a) => p.mirrored_about(a, layer),
                None => layer(p),
            }
        });
        let moving = widget_view.is_some() && (self.widgets.moving() || (board.is_some() && self.wdesk.moving()));
        let hwnd = d.hwnd;
        match result {
            Ok(()) if moving => {
                self.record_paint(t0);
                // The entrance and hover springs: frames paced by vsync,
                // of the widgets' parts of the screen alone.
                let flip = |r: Rect| match axis {
                    Some(a) => Rect::new(a - r.x - r.w, r.y, r.w, r.h),
                    None => r,
                };
                let parts: Vec<Rect> =
                    widget_view.as_ref().map(|v| widget_parts(&v.layout)).unwrap_or_default().into_iter().map(flip).collect();
                for r in &parts {
                    let px = windows::Win32::Foundation::RECT {
                        left: (r.x * scale).floor() as i32,
                        top: (r.y * scale).floor() as i32,
                        right: ((r.x + r.w) * scale).ceil() as i32,
                        bottom: ((r.y + r.h) * scale).ceil() as i32,
                    };
                    unsafe {
                        let _ = windows::Win32::Graphics::Gdi::InvalidateRect(Some(hwnd), Some(&px), false);
                    }
                }
                if parts.is_empty() {
                    shell::invalidate(hwnd);
                }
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
            WM_TIMER if wp.0 == super::livepaper::TIMER_LIVE => {
                self.live_tick();
                Some(LRESULT(0))
            }
            WM_WEX_WALLPAPER => {
                let decoded = unsafe { Box::from_raw(lp.0 as *mut Decoded) };
                if let Some(d) = &mut self.desktop {
                    d.wallpaper_decoded(*decoded);
                }
                Some(LRESULT(0))
            }
            // Stay at the bottom of the z-order whatever anyone asks
            // (but while Win+, peeks).
            WM_WINDOWPOSCHANGING => {
                if self.desktop.as_ref().is_some_and(|d| d.peeking) {
                    return Some(LRESULT(0));
                }
                let wp = unsafe { &mut *(lp.0 as *mut WINDOWPOS) };
                wp.hwndInsertAfter = HWND_BOTTOM;
                wp.flags &= !SWP_NOZORDER;
                Some(LRESULT(0))
            }
            WM_RBUTTONUP => {
                let d = self.desktop.as_ref()?;
                let screen = (d.origin.left + x_of(lp), d.origin.top + y_of(lp));
                let items = vec![
                    MenuItem::action(ids::RUN, tr("&Run…")).hint("Win+R"),
                    MenuItem::action(ids::TERMINAL, tr("Open &Command Prompt")),
                    MenuItem::action(ids::FILE_EXPLORER, tr("File &Explorer")),
                    MenuItem::Separator,
                    MenuItem::action(ids::NEXT_BACKGROUND, tr("Next desktop &background")).enabled(self.slideshow_on()),
                    MenuItem::action(ids::PERSONALIZE, tr("&Personalize")),
                    MenuItem::action(ids::SETTINGS, tr("&Settings")),
                    MenuItem::Separator,
                    self.desk_widget_menu(),
                    MenuItem::Separator,
                    MenuItem::action(ids::EDIT_CONFIG, tr("Edit wexplorer &configuration")),
                    MenuItem::action(ids::REFRESH, tr("Re&fresh")),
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
