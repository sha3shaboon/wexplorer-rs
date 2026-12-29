//! Screenshots (Win+Shift+S, Print Screen) and screen recording
//! (Win+Shift+R).
//!
//! The screen is copied first and shown frozen and dimmed under a
//! toolbar: drag out a rectangle, click a window or click a screen. A
//! screenshot goes on the clipboard (so Windows' clipboard history has it
//! too) and a toast offers to save it; a recording copies that part of
//! the screen many times a second into FFmpeg until the little control
//! above it (which recordings leave out) or Win+Shift+R stops it.

use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, WPARAM};
use windows::Win32::Graphics::Direct2D::ID2D1Bitmap1;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetAsyncKeyState, ReleaseCapture, SetCapture, SetFocus, VIRTUAL_KEY, VK_ESCAPE, VK_LBUTTON, VK_RETURN, VK_TAB,
};
use windows::Win32::UI::WindowsAndMessaging::*;

use wex_core::geom::PxRect;
use wex_core::i18n::{tr, tr_fmt};
use wex_core::snip::{self, Mode, Purpose};
use wex_core::{symbols, tools, Color, Point, Rect};
use wex_win::capture::{Grabber, Shot};
use wex_win::gfx::{Align, Surface, TextStyle, Weight};
use wex_win::util::{loword, x_of, y_of, WM_MOUSELEAVE};
use wex_win::window::{self, CreateSpec};

use super::log;
use super::mat;
use super::shell::{self, Shell, CLASS_SNIP};

/// A recording finished (lParam: a `Box<Recorded>`).
pub const WM_WEX_RECORDED: u32 = WM_APP + 0x62;
/// The recording control's clock.
const TIMER_TICK: usize = 1;

/// Toolbar sizes (DIPs of the screen it is on).
pub(super) const BUTTON: f32 = 40.0;
pub(super) const GAP: f32 = 4.0;
const SEP: f32 = 10.0;
pub(super) const BAR_TOP: f32 = 16.0;
/// The recording control.
const PILL_W: f32 = 176.0;
const PILL_H: f32 = 44.0;

/// The app name local toasts are shown under.
pub const LOCAL_APP: &str = "wexplorer.capture";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Hit {
    Purpose(Purpose),
    Mode(Mode),
    Close,
}

/// The frozen screen and the choice being made on it.
pub struct Snip {
    pub hwnd: HWND,
    pub(super) surface: Surface,
    pub purpose: Purpose,
    pub mode: Mode,
    /// The virtual screen (physical pixels): the window covers it.
    pub(super) bounds: PxRect,
    pub(super) shot: Shot,
    pub(super) bitmap: Option<ID2D1Bitmap1>,
    /// Windows under the overlay, top first, and the screens.
    windows: Vec<PxRect>,
    pub(super) monitors: Vec<PxRect>,
    /// The screen the toolbar is on, and its scale.
    pub(super) bar_monitor: PxRect,
    pub(super) bar_scale: f32,
    /// Where a drag started and where the mouse is (screen pixels).
    pub(super) drag: Option<(i32, i32)>,
    pub(super) mouse: (i32, i32),
    hover: Option<Hit>,
    pressed: Option<Hit>,
    /// The colour picker's loupe as last drawn (DIPs): the next frame
    /// redraws only it and where it goes.
    loupe: Option<Rect>,
    /// The ruler's and the colour history's state.
    pub(super) meas: super::measure::Measure,
}

/// What a recording thread reports when it ends.
pub struct Recorded {
    pub path: PathBuf,
    pub result: Result<String, String>,
    pub secs: f64,
    pub frames: u64,
}

/// A recording under way.
pub struct Recording {
    /// The control (stop button and clock).
    pub hwnd: HWND,
    surface: Surface,
    pub rect: PxRect,
    pub path: PathBuf,
    started: Instant,
    stop: Arc<AtomicBool>,
    hover: bool,
    /// Asked to stop: waiting for FFmpeg to finish the file.
    pub stopping: bool,
}

impl Recording {
    /// How long it has been recording.
    pub fn elapsed(&self) -> std::time::Duration {
        self.started.elapsed()
    }
}

fn rgb8(r: u8, g: u8, b: u8) -> Color {
    Color::rgba(r as f32 / 255.0, g as f32 / 255.0, b as f32 / 255.0, 1.0)
}

/// `r` larger by `d` on every side.
fn grow(r: Rect, d: f32) -> Rect {
    Rect::new(r.x - d, r.y - d, r.w + 2.0 * d, r.h + 2.0 * d)
}

/// Where screenshots wait for their toast's Save button.
pub fn captures_dir() -> PathBuf {
    super::paths::state_dir().join("captures")
}

fn now_stamp() -> snip::Stamp {
    let t = unsafe { windows::Win32::System::SystemInformation::GetLocalTime() };
    snip::Stamp { year: t.wYear, month: t.wMonth, day: t.wDay, hour: t.wHour, minute: t.wMinute, second: t.wSecond }
}

/// The folder screenshots are saved to: the config's, else
/// Pictures\Screenshots, as Windows does.
pub fn screenshots_dir(cfg: &wex_core::config::CaptureConfig) -> PathBuf {
    if !cfg.folder.trim().is_empty() {
        return PathBuf::from(cfg.folder.trim());
    }
    let pics = super::deskitems::known_folder(&windows::Win32::UI::Shell::FOLDERID_Pictures)
        .map(PathBuf::from)
        .unwrap_or_else(|| super::paths::user_profile().join("Pictures"));
    pics.join("Screenshots")
}

/// The folder recordings go to: the config's, else Videos\Screen
/// Recordings, as Windows does.
pub fn recordings_dir(cfg: &wex_core::config::CaptureConfig) -> PathBuf {
    if !cfg.folder.trim().is_empty() {
        return PathBuf::from(cfg.folder.trim());
    }
    let vids = super::deskitems::known_folder(&windows::Win32::UI::Shell::FOLDERID_Videos)
        .map(PathBuf::from)
        .unwrap_or_else(|| super::paths::user_profile().join("Videos"));
    vids.join("Screen Recordings")
}

fn unique_in(dir: &Path, name: &str) -> PathBuf {
    dir.join(snip::unique_name(name, |n| dir.join(n).exists()))
}

/// ffmpeg.exe beside wexplorer.exe (or in its ffmpeg folder).
pub fn ffmpeg_exe() -> Option<PathBuf> {
    let dir = std::env::current_exe().ok()?.parent()?.to_path_buf();
    [dir.join("ffmpeg").join("ffmpeg.exe"), dir.join("ffmpeg.exe")].into_iter().find(|p| p.is_file())
}

/// Top-level windows a click can choose, top first.
fn list_windows() -> Vec<PxRect> {
    unsafe extern "system" fn cb(hwnd: HWND, lp: LPARAM) -> windows::core::BOOL {
        let v = unsafe { &mut *(lp.0 as *mut Vec<HWND>) };
        v.push(hwnd);
        true.into()
    }
    let mut all: Vec<HWND> = Vec::new();
    unsafe {
        let _ = EnumWindows(Some(cb), LPARAM(&mut all as *mut _ as isize));
    }
    all.into_iter()
        .filter(|&h| unsafe { IsWindowVisible(h).as_bool() && !IsIconic(h).as_bool() })
        .filter(|&h| !wex_win::backdrop::is_cloaked(h))
        .filter(|&h| {
            let c = super::tracker::class_name(h);
            // The desktop is a screen, not a window.
            c != "Progman" && c != "WorkerW"
        })
        .filter(|&h| {
            let ex = unsafe { GetWindowLongW(h, GWL_EXSTYLE) } as u32;
            ex & WS_EX_TRANSPARENT.0 == 0
        })
        .filter_map(|h| wex_win::backdrop::visible_bounds(h).or_else(|| Some(window::window_rect(h))))
        .filter(|r| r.width() > 1 && r.height() > 1)
        .collect()
}

fn cursor() -> (i32, i32) {
    let mut p = POINT::default();
    unsafe {
        let _ = GetCursorPos(&mut p);
    }
    (p.x, p.y)
}

impl Snip {
    pub(super) fn scale(&self) -> f32 {
        self.surface.scale()
    }

    /// Screen pixels to the overlay's drawing units.
    pub(super) fn to_dip(&self, r: PxRect) -> Rect {
        let s = self.scale();
        Rect::new((r.left - self.bounds.left) as f32 / s, (r.top - self.bounds.top) as f32 / s, r.width() as f32 / s, r.height() as f32 / s)
    }

    /// The toolbar and its buttons (purpose ×2, modes ×3, close).
    fn bar(&self) -> (Rect, [Rect; 6]) {
        let k = self.bar_scale / self.scale();
        let mon = self.to_dip(self.bar_monitor);
        let (probe, _) = snip::toolbar(0.0, 0.0, BUTTON * k, GAP * k, SEP * k);
        snip::toolbar(mon.x + (mon.w - probe.w) / 2.0, mon.y + BAR_TOP * k, BUTTON * k, GAP * k, SEP * k)
    }

    fn hit(&self, pt: Point) -> Option<Hit> {
        let (bar, b) = self.bar();
        if !self.purpose.toolbar() || !bar.contains(pt) {
            return None;
        }
        let hits = [
            Hit::Purpose(Purpose::Screenshot),
            Hit::Purpose(Purpose::Record),
            Hit::Mode(Mode::Region),
            Hit::Mode(Mode::Window),
            Hit::Mode(Mode::Screen),
            Hit::Close,
        ];
        b.iter().position(|r| r.contains(pt)).map(|i| hits[i])
    }

    fn over_bar(&self, pt: Point) -> bool {
        self.purpose.toolbar() && self.bar().0.contains(pt)
    }

    /// The colour at `x`, `y` on screen (r, g, b), from the frozen screen.
    pub fn color_at_screen(&self, x: i32, y: i32) -> Option<(u8, u8, u8)> {
        self.color_at(x, y)
    }

    /// The colour under the pointer (r, g, b), from the frozen screen.
    fn color_at(&self, x: i32, y: i32) -> Option<(u8, u8, u8)> {
        tools::pixel_at(&self.shot.pixels, self.shot.width, self.shot.height, x - self.bounds.left, y - self.bounds.top)
    }

    /// What would be taken now (screen pixels).
    fn lit(&self) -> Option<PxRect> {
        let (x, y) = self.mouse;
        if self.purpose == Purpose::Color {
            return None;
        }
        match self.mode {
            Mode::Region => self.drag.map(|a| snip::drag_rect(a, (x, y), self.bounds)),
            Mode::Window => snip::window_at(&self.windows, x, y).map(|i| snip::clamp(self.windows[i], self.bounds)),
            Mode::Screen => snip::window_at(&self.monitors, x, y).map(|i| self.monitors[i]),
        }
    }
}

impl Shell {
    pub fn start_screenshot(&mut self) {
        self.open_snip(Purpose::Screenshot);
    }

    pub fn toggle_recording(&mut self) {
        if self.recording.is_some() {
            self.stop_recording();
        } else {
            self.open_snip(Purpose::Record);
        }
    }

    pub fn open_snip(&mut self, purpose: Purpose) {
        if let Some(s) = &mut self.snip {
            s.purpose = purpose;
            s.meas = Default::default();
            shell::invalidate(s.hwnd);
            return;
        }
        if purpose == Purpose::Record && self.recording.is_some() {
            return;
        }
        let t0 = Instant::now();
        let bounds = window::virtual_screen();
        // The screen as it is, before anything of ours covers it.
        let shot = match Shot::take(bounds) {
            Ok(s) => s,
            Err(e) => return log::error(&format!("screenshot: cannot copy the screen: {e}")),
        };
        let t_shot = t0.elapsed().as_secs_f64() * 1000.0;
        let windows = list_windows();
        let mons = window::all_monitors();
        let monitors: Vec<PxRect> = mons.iter().map(|m| m.bounds).collect();
        let (cx, cy) = cursor();
        let Some(mon) = mons.iter().find(|m| m.bounds.contains(cx, cy)).cloned().or_else(window::primary_monitor) else { return };
        self.close_menu();
        let hwnd = match window::create_window(&CreateSpec {
            class: CLASS_SNIP,
            title: tr("Screenshot"),
            style: WS_POPUP,
            ex_style: WS_EX_TOOLWINDOW | WS_EX_TOPMOST | WS_EX_NOREDIRECTIONBITMAP,
            rect: bounds,
            owner: None,
        }) {
            Ok(h) => h,
            Err(e) => return log::error(&format!("screenshot window: {e}")),
        };
        let surface = match Surface::new(&self.gfx, hwnd, bounds.width() as u32, bounds.height() as u32, mon.dpi) {
            Ok(mut s) => {
                s.set_label("snip");
                s
            }
            Err(e) => {
                log::error(&format!("screenshot surface: {e}"));
                unsafe {
                    let _ = DestroyWindow(hwnd);
                }
                return;
            }
        };
        let bitmap = match self.gfx.bitmap_from_pixels(&shot.image()) {
            Ok(b) => Some(b),
            Err(e) => {
                log::warn(&format!("screenshot: the frozen screen can't be shown ({e}); showing it live"));
                None
            }
        };
        self.snip = Some(Snip {
            hwnd,
            surface,
            purpose,
            mode: Mode::Region,
            bounds,
            shot,
            bitmap,
            windows,
            monitors,
            bar_monitor: mon.bounds,
            bar_scale: wex_win::gfx::ui_scale(mon.dpi),
            drag: None,
            mouse: (cx, cy),
            hover: None,
            pressed: None,
            loupe: None,
            meas: Default::default(),
        });
        self.paint_snip();
        unsafe {
            let _ = ShowWindow(hwnd, SW_SHOW);
        }
        super::startmenu::force_foreground(hwnd);
        unsafe {
            let _ = SetFocus(Some(hwnd));
        }
        let ms = t0.elapsed().as_secs_f64() * 1000.0;
        log::info(&format!(
            "screenshot overlay ({}) open in {ms:.1} ms (screen copied in {t_shot:.1} ms, {}x{})",
            match purpose {
                Purpose::Record => "record",
                Purpose::Screenshot => "picture",
                Purpose::Text => "text",
                Purpose::Color => "colour",
                Purpose::Ruler => "ruler",
            },
            bounds.width(),
            bounds.height()
        ));
        wex_win::gfx::record_latency(wex_core::perf::lat::SNIP_OPEN, ms);
    }

    pub fn close_snip(&mut self) {
        if let Some(s) = self.snip.take() {
            unsafe {
                let _ = DestroyWindow(s.hwnd);
            }
        }
    }

    /// Take `r` (screen pixels) as the overlay's purpose says.
    pub fn finish_snip(&mut self, r: PxRect) {
        let Some(s) = self.snip.take() else { return };
        unsafe {
            let _ = DestroyWindow(s.hwnd);
        }
        let r = snip::clamp(r, s.bounds);
        if r.is_empty() {
            return;
        }
        match s.purpose {
            Purpose::Screenshot => {
                let rel = PxRect::new(r.left - s.bounds.left, r.top - s.bounds.top, r.right - s.bounds.left, r.bottom - s.bounds.top);
                let pic = s.shot.crop(rel);
                drop(s);
                self.screenshot_taken(pic);
            }
            Purpose::Record => {
                drop(s);
                self.start_recording(snip::even(r));
            }
            Purpose::Text => {
                let rel = PxRect::new(r.left - s.bounds.left, r.top - s.bounds.top, r.right - s.bounds.left, r.bottom - s.bounds.top);
                let pic = s.shot.crop(rel);
                drop(s);
                self.recognize_text(pic);
            }
            Purpose::Color | Purpose::Ruler => {}
        }
    }

    /// Win+PrtScn: every screen, straight into Pictures\Screenshots (no
    /// picking); a short note says where.
    pub fn save_full_screenshot(&mut self) {
        let t0 = Instant::now();
        let pic = match Shot::take(window::virtual_screen()) {
            Ok(s) => s,
            Err(e) => return log::error(&format!("screenshot: cannot copy the screen: {e}")),
        };
        let dir = screenshots_dir(&self.cfg.capture);
        if let Err(e) = std::fs::create_dir_all(&dir) {
            log::warn(&format!("screenshot: cannot make {}: {e}", dir.display()));
        }
        let path = unique_in(&dir, &snip::file_name("Screenshot", now_stamp(), "png"));
        let path_s = path.to_string_lossy().into_owned();
        match pic.save_png(&self.gfx, &path_s) {
            Ok(()) => {
                log::info(&format!(
                    "screenshot {}x{} saved to {path_s} in {:.1} ms",
                    pic.width,
                    pic.height,
                    t0.elapsed().as_secs_f64() * 1000.0
                ));
                let folder = dir.to_string_lossy().into_owned();
                self.show_local_toast(
                    tr("Screenshot saved"),
                    &tr_fmt("Saved to {folder}", &[("folder", &folder)]),
                    Some(path_s.clone()),
                    &format!("open:{path_s}"),
                    &[(tr("Show in folder"), format!("folder:{path_s}"))],
                );
            }
            Err(e) => log::warn(&format!("screenshot: cannot write {path_s}: {e}")),
        }
    }

    /// Clipboard, a file for the toast, and the toast.
    pub fn screenshot_taken(&mut self, pic: Shot) {
        let t0 = Instant::now();
        let dir = captures_dir();
        let _ = std::fs::create_dir_all(&dir);
        // Old captures go; the newest stay for their toasts.
        if let Ok(rd) = std::fs::read_dir(&dir) {
            let names: Vec<String> =
                rd.flatten().filter_map(|e| e.file_name().into_string().ok()).filter(|n| n.ends_with(".png")).collect();
            for old in snip::old_captures(names, snip::KEEP_CAPTURES - 1) {
                let _ = std::fs::remove_file(dir.join(old));
            }
        }
        let path = unique_in(&dir, &snip::file_name("Screenshot", now_stamp(), "png"));
        let path_s = path.to_string_lossy().into_owned();
        let saved = pic.save_png(&self.gfx, &path_s);
        if let Err(e) = &saved {
            log::warn(&format!("screenshot: cannot write {path_s}: {e}"));
        }
        let png = saved.ok().and_then(|_| std::fs::read(&path).ok());
        let copied = pic.to_clipboard(self.controller, png.as_deref());
        match &copied {
            Ok(()) => log::info(&format!(
                "screenshot {}x{} on the clipboard and in {path_s} in {:.1} ms",
                pic.width,
                pic.height,
                t0.elapsed().as_secs_f64() * 1000.0
            )),
            Err(e) => log::warn(&format!("screenshot: cannot put it on the clipboard: {e}")),
        }
        self.last_capture = png.is_some().then(|| path.clone());
        let title = if copied.is_ok() { tr("Screenshot copied to the clipboard") } else { tr("Screenshot taken") };
        let mut actions = Vec::new();
        if png.is_some() {
            actions.push((tr("Save"), format!("save:{path_s}")));
        }
        let launch = if png.is_some() { format!("open:{path_s}") } else { String::new() };
        self.show_local_toast(
            title,
            &format!("{} \u{d7} {} \u{b7} Select to open, or save it.", pic.width, pic.height),
            png.is_some().then_some(path_s.clone()),
            &launch,
            &actions,
        );
    }

    /// A local toast's button or body was used: `args` is what it carries.
    pub fn local_toast_action(&mut self, args: &str) {
        if args == "compat:open" {
            self.open_settings(Some(wex_core::settings::PageId::Compatibility));
            return;
        }
        if let Some(verb) = args.strip_prefix("update:") {
            return self.update_action(verb);
        }
        let Some((verb, path)) = args.split_once(':') else { return };
        let path = PathBuf::from(path);
        match verb {
            "save" => self.save_capture(&path),
            // AutoPlay: open the drive (or its photos).
            "drive" => {
                self.open_folder_window(&path.to_string_lossy());
            }
            "none" => {}
            "open" => open_capture(&path),
            "folder" => {
                let dir = path.parent().map(|d| d.to_string_lossy().into_owned()).unwrap_or_default();
                self.open_folder_window_selecting(&dir, Some(path.to_string_lossy().into_owned()));
            }
            _ => {}
        }
    }

    /// The toast's Save: a copy in the screenshots folder.
    pub fn save_capture(&mut self, from: &Path) {
        let dir = screenshots_dir(&self.cfg.capture);
        if let Err(e) = std::fs::create_dir_all(&dir) {
            return log::warn(&format!("screenshot: cannot make {}: {e}", dir.display()));
        }
        let name = from.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| "Screenshot.png".into());
        let to = unique_in(&dir, &name);
        match std::fs::copy(from, &to) {
            Ok(_) => {
                log::info(&format!("screenshot saved to {}", to.display()));
                self.last_saved = Some(to.clone());
                let shown = to.to_string_lossy().into_owned();
                self.show_local_toast(
                    tr("Screenshot saved"),
                    &shown,
                    None,
                    &format!("folder:{shown}"),
                    &[(tr("Show in folder"), format!("folder:{shown}"))],
                );
            }
            Err(e) => log::warn(&format!("screenshot: cannot save to {}: {e}", to.display())),
        }
    }

    pub fn paint_snip(&mut self) {
        if self.snip.as_ref().is_some_and(|s| s.purpose == Purpose::Ruler) {
            return self.paint_ruler();
        }
        let panel = self.color_panel_view();
        let theme = &self.cfg.theme;
        let t = &theme.tokens;
        let Some(s) = &mut self.snip else { return };
        shell::validate_paint(s.hwnd);
        let scale = s.scale();
        let k = s.bar_scale / scale;
        let full = s.to_dip(s.bounds);
        let lit = s.lit().map(|r| (r, s.to_dip(r)));
        let (bar, buttons) = s.bar();
        let (hover, pressed, purpose, mode, dragging) = (s.hover, s.pressed, s.purpose, s.mode, s.drag.is_some());
        let label = TextStyle::new(&theme.font_family, theme.font_size * k).weight(Weight::SemiBold).align(Align::Center);
        let hint_st = TextStyle::new(&theme.font_family, theme.font_size * k).align(Align::Center);
        let hint = match purpose {
            Purpose::Text => tr("Drag around the text to copy \u{b7} Esc to cancel").to_owned(),
            Purpose::Color => tr("Click to copy a colour \u{b7} Esc to cancel").to_owned(),
            Purpose::Ruler => String::new(),
            _ => format!("{} \u{b7} Esc to cancel", mode.hint()),
        };
        let hint_w = self.gfx.measure(&hint, &hint_st).0 + 32.0 * k;
        let label_text = lit.map(|(r, _)| snip::size_label(r));
        let label_w = label_text.as_ref().map(|l| self.gfx.measure(l, &label).0 + 20.0 * k).unwrap_or(0.0);
        let bitmap = s.bitmap.clone();
        // The colour picker's loupe: the pixels around the pointer.
        let picking = purpose == Purpose::Color;
        let mouse_dip = Point::new((s.mouse.0 - s.bounds.left) as f32 / scale, (s.mouse.1 - s.bounds.top) as f32 / scale);
        let over_panel = panel.as_ref().is_some_and(|v| v.rect.contains(mouse_dip));
        let loupe = (picking && !over_panel).then(|| {
            let mon = s.monitors.iter().find(|m| m.contains(s.mouse.0, s.mouse.1)).map(|m| s.to_dip(*m)).unwrap_or(full);
            let r = tools::loupe_rect(mouse_dip, mon);
            let half = tools::LOUPE_CELLS / 2;
            let mut cells = Vec::with_capacity((tools::LOUPE_CELLS * tools::LOUPE_CELLS) as usize);
            for dy in -half..=half {
                for dx in -half..=half {
                    cells.push(s.color_at(s.mouse.0 + dx, s.mouse.1 + dy));
                }
            }
            let picked = s.color_at(s.mouse.0, s.mouse.1);
            (r, cells, picked)
        });
        let color_fmt = tools::ColorFormat::parse(&self.cfg.tools.color_format);
        let hint_y = panel.as_ref().map_or(bar.y, |v| v.rect.bottom() + 8.0 * k);
        let hint_rect = Rect::new(bar.x + (bar.w - hint_w) / 2.0, hint_y, hint_w, 30.0 * k);
        // Moving the loupe redraws only where it was and where it goes
        // (and the history panel, which shows the colour under it).
        let dirty = match (&loupe, s.loupe) {
            (Some((now, _, _)), Some(before)) => {
                let mut d = vec![grow(*now, 4.0), grow(before, 4.0), hint_rect];
                d.extend(panel.as_ref().map(|v| grow(v.rect, 24.0 * k)));
                Some(d)
            }
            _ => None,
        };
        s.loupe = loupe.as_ref().map(|l| l.0);
        let result = s.surface.draw_in(dirty.as_deref(), |p| {
            p.clear(Color::TRANSPARENT);
            if let Some(b) = &bitmap {
                p.bitmap(b, full, 1.0);
            }
            if let Some(v) = &panel {
                super::measure::paint_panel(p, v, t, &theme.font_family);
                if loupe.is_none() {
                    if !dragging {
                        wex_win::calm::hint(p, hint_rect, &hint, &hint_st);
                    }
                    return;
                }
            }
            if let Some((r, cells, picked)) = &loupe {
                let n = tools::LOUPE_CELLS as usize;
                let grid = Rect::new(r.x, r.y, r.w, r.w);
                wex_win::calm::floating(p, grow(*r, 3.0), 14.0, t);
                p.push_round_clip(grid, 11.0, 1.0);
                for (i, c) in cells.iter().enumerate() {
                    let cell = Rect::new(
                        grid.x + (i % n) as f32 * tools::LOUPE_CELL,
                        grid.y + (i / n) as f32 * tools::LOUPE_CELL,
                        tools::LOUPE_CELL,
                        tools::LOUPE_CELL,
                    );
                    let col = c.map(|(r, g, b)| rgb8(r, g, b)).unwrap_or(Color::rgba(0.0, 0.0, 0.0, 0.0));
                    p.fill_rect(cell, col);
                }
                p.pop_layer();
                let mid = Rect::new(
                    grid.x + (n / 2) as f32 * tools::LOUPE_CELL,
                    grid.y + (n / 2) as f32 * tools::LOUPE_CELL,
                    tools::LOUPE_CELL,
                    tools::LOUPE_CELL,
                );
                p.stroke_round(mid, 0.0, Color::WHITE, 2.0);
                p.stroke_round(grow(mid, 1.5), 0.0, Color::BLACK, 1.0);
                if let Some((cr, cg, cb)) = picked {
                    let lr = Rect::new(r.x, grid.bottom(), r.w, tools::LOUPE_LABEL_H);
                    let sw = Rect::new(lr.x + 8.0, lr.y + 9.0, 16.0, 16.0);
                    p.fill_round(sw, 8.0, rgb8(*cr, *cg, *cb));
                    p.stroke_round(sw, 8.0, t.control_stroke, 1.0);
                    let text = tools::format_color(*cr, *cg, *cb, color_fmt);
                    let st = TextStyle::new(&theme.font_family, theme.font_size).weight(Weight::SemiBold);
                    p.text(&text, Rect::new(sw.right() + 8.0, lr.y, lr.right() - sw.right() - 12.0, lr.h), &st, t.text);
                }
                if !dragging {
                    wex_win::calm::hint(p, hint_rect, &hint, &hint_st);
                }
                return;
            }
            // Dim all but what would be taken.
            let shade = Color::rgba(0.0, 0.0, 0.0, if bitmap.is_some() { 0.45 } else { 0.25 });
            match lit {
                Some((_, l)) => {
                    p.fill_rect(Rect::new(full.x, full.y, full.w, l.y - full.y), shade);
                    p.fill_rect(Rect::new(full.x, l.bottom(), full.w, full.bottom() - l.bottom()), shade);
                    p.fill_rect(Rect::new(full.x, l.y, l.x - full.x, l.h), shade);
                    p.fill_rect(Rect::new(l.right(), l.y, full.right() - l.right(), l.h), shade);
                    p.stroke_round(l, 0.0, t.accent, 2.0 * k);
                    if let Some(text) = &label_text {
                        if dragging || mode != Mode::Region {
                            let h = 28.0 * k;
                            let mut lr = Rect::new(l.right() - label_w, l.bottom() + 8.0 * k, label_w, h);
                            if lr.bottom() > full.bottom() {
                                lr.y = l.bottom() - h - 8.0 * k;
                            }
                            lr.x = lr.x.max(full.x);
                            wex_win::calm::hint(p, lr, text, &label);
                        }
                    }
                }
                None => p.fill_rect(full, shade),
            }
            if !purpose.toolbar() {
                if !dragging {
                    wex_win::calm::hint(p, hint_rect, &hint, &hint_st);
                }
                return;
            }
            // The toolbar, and under it what to do.
            wex_win::calm::floating(p, bar, wex_core::design::shape::CARD * k, t);
            let icons =
                [symbols::PHOTO_CAMERA, symbols::VIDEOCAM, symbols::CROP_FREE, symbols::WEB_ASSET, symbols::FULLSCREEN, symbols::CLOSE];
            let hits = [
                Hit::Purpose(Purpose::Screenshot),
                Hit::Purpose(Purpose::Record),
                Hit::Mode(Mode::Region),
                Hit::Mode(Mode::Window),
                Hit::Mode(Mode::Screen),
                Hit::Close,
            ];
            for (i, r) in buttons.iter().enumerate() {
                let on = match hits[i] {
                    Hit::Purpose(x) => x == purpose,
                    Hit::Mode(x) => x == mode,
                    Hit::Close => false,
                };
                let st = wex_win::calm::State::new(hover == Some(hits[i]), pressed == Some(hits[i]));
                let danger = matches!(hits[i], Hit::Purpose(Purpose::Record));
                wex_win::calm::tool(p, *r, icons[i], 20.0 * k, on, danger, st, t);
            }
            let sep_x = |a: &Rect, b: &Rect| (a.right() + b.x) / 2.0;
            for (a, b) in [(1, 2), (4, 5)] {
                let x = sep_x(&buttons[a], &buttons[b]);
                p.line(x, bar.y + 12.0 * k, x, bar.bottom() - 12.0 * k, t.divider, 1.0);
            }
            if !dragging {
                let hr = Rect::new(bar.x + (bar.w - hint_w) / 2.0, bar.bottom() + 8.0 * k, hint_w, 30.0 * k);
                wex_win::calm::hint(p, hr, &hint, &hint_st);
            }
        });
        if let Err(e) = result {
            self.render_failed("screenshot overlay", &e);
        }
    }

    fn snip_click(&mut self, hit: Hit) {
        let Some(s) = &mut self.snip else { return };
        match hit {
            Hit::Purpose(p) => s.purpose = p,
            Hit::Mode(m) => {
                s.mode = m;
                s.drag = None;
            }
            Hit::Close => return self.close_snip(),
        }
        shell::invalidate(s.hwnd);
    }

    pub fn snip_message(&mut self, hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> Option<LRESULT> {
        if self.recording.as_ref().is_some_and(|r| r.hwnd == hwnd) {
            return self.record_control_message(hwnd, msg, wp, lp);
        }
        if self.snip.as_ref().map(|s| s.hwnd) != Some(hwnd) {
            return None;
        }
        let s = self.snip.as_ref()?;
        let scale = s.scale();
        let (px, py) = (x_of(lp), y_of(lp));
        let pt = Point::new(px as f32 / scale, py as f32 / scale);
        let screen = (px + s.bounds.left, py + s.bounds.top);
        if s.purpose == Purpose::Ruler {
            if let Some(r) = self.ruler_message(hwnd, msg, wp, pt, screen) {
                return Some(r);
            }
        }
        match msg {
            WM_PAINT => self.paint_snip(),
            WM_ACTIVATE => {
                if loword(wp) == WA_INACTIVE && !self.selftest_holds_snip {
                    // Something else took over: gone, as Windows' is.
                    self.close_snip();
                }
            }
            WM_KEYDOWN | WM_SYSKEYDOWN => match VIRTUAL_KEY(wp.0 as u16) {
                VK_ESCAPE => self.close_snip(),
                VK_TAB if self.snip.as_ref().is_some_and(|s| s.purpose.toolbar()) => {
                    let s = self.snip.as_mut()?;
                    let i = Mode::ALL.iter().position(|m| *m == s.mode).unwrap_or(0);
                    s.mode = Mode::ALL[(i + 1) % Mode::ALL.len()];
                    s.drag = None;
                    shell::invalidate(hwnd);
                }
                VK_RETURN => {
                    // The window or screen under the mouse.
                    let s = self.snip.as_ref()?;
                    if s.purpose == Purpose::Color {
                        let at = s.mouse;
                        self.pick_color(at);
                        return Some(LRESULT(0));
                    }
                    let r = match s.mode {
                        Mode::Region => None,
                        _ => s.lit(),
                    };
                    if let Some(r) = r {
                        self.finish_snip(r);
                    }
                }
                _ => {}
            },
            WM_LBUTTONDOWN => {
                let s = self.snip.as_mut()?;
                s.mouse = screen;
                if s.purpose == Purpose::Color {
                    if !self.color_panel_click(pt) {
                        self.pick_color(screen);
                    }
                    return Some(LRESULT(0));
                }
                if s.over_bar(pt) {
                    s.pressed = s.hit(pt);
                } else if s.mode == Mode::Region {
                    s.drag = Some(screen);
                }
                unsafe { SetCapture(hwnd) };
                shell::invalidate(hwnd);
            }
            WM_MOUSEMOVE => {
                let s = self.snip.as_mut()?;
                let hover = s.hit(pt);
                let before = s.lit();
                s.mouse = screen;
                if s.purpose == Purpose::Color {
                    self.color_panel_hover(pt);
                }
                let s = self.snip.as_mut()?;
                if hover != s.hover || s.lit() != before || s.purpose == Purpose::Color {
                    s.hover = hover;
                    shell::invalidate(hwnd);
                }
            }
            WM_SETCURSOR => {
                let s = self.snip.as_ref()?;
                let (cx, cy) = cursor();
                let p = Point::new((cx - s.bounds.left) as f32 / scale, (cy - s.bounds.top) as f32 / scale);
                let c = if s.over_bar(p) {
                    IDC_ARROW
                } else if s.mode == Mode::Region || !s.purpose.toolbar() {
                    IDC_CROSS
                } else {
                    IDC_HAND
                };
                unsafe {
                    if let Ok(cur) = LoadCursorW(None, c) {
                        SetCursor(Some(cur));
                    }
                }
                return Some(LRESULT(1));
            }
            WM_LBUTTONUP => {
                unsafe {
                    let _ = ReleaseCapture();
                }
                let s = self.snip.as_mut()?;
                s.mouse = screen;
                if let Some(h) = s.pressed.take() {
                    shell::invalidate(hwnd);
                    if s.hit(pt) == Some(h) {
                        self.snip_click(h);
                    }
                    return Some(LRESULT(0));
                }
                let chosen = match s.mode {
                    Mode::Region => s.drag.take().map(|a| snip::drag_rect(a, screen, s.bounds)).filter(|r| snip::big_enough(*r)),
                    _ if s.over_bar(pt) => None,
                    _ => s.lit(),
                };
                shell::invalidate(hwnd);
                if let Some(r) = chosen {
                    self.finish_snip(r);
                }
            }
            WM_RBUTTONUP => self.close_snip(),
            WM_CLOSE => self.close_snip(),
            _ => return None,
        }
        Some(LRESULT(0))
    }

    pub fn snip_a11y(&mut self, hwnd: HWND) -> Option<wex_core::a11y::Tree> {
        use wex_core::a11y::{id, Node, Role, Tree};
        if let Some(r) = self.recording.as_ref().filter(|r| r.hwnd == hwnd) {
            let origin = window::window_rect(r.hwnd);
            let s = r.surface.scale();
            let mut t = Tree::new(Role::Window, tr("Screen recording"), origin);
            let px = |x: Rect| super::a11y::to_px(origin, s, x);
            let secs = r.started.elapsed().as_secs();
            t.add(
                0,
                Node::new(
                    id(1, 0),
                    Role::Text,
                    tr_fmt("Recording {time}", &[("time", &snip::elapsed(secs))]),
                    px(Rect::new(0.0, 0.0, PILL_W - PILL_H, PILL_H)),
                ),
            );
            t.add(0, Node::button(id(2, 0), tr("Stop recording"), px(Rect::new(PILL_W - PILL_H, 0.0, PILL_H, PILL_H))));
            return Some(t);
        }
        match self.snip.as_ref()?.purpose {
            Purpose::Ruler => return self.ruler_a11y(),
            Purpose::Color => return self.color_a11y(),
            _ => {}
        }
        let s = self.snip.as_ref()?;
        let origin = window::window_rect(s.hwnd);
        let scale = s.scale();
        let px = |x: Rect| super::a11y::to_px(origin, scale, x);
        let mut t = Tree::new(Role::Window, tr("Screenshot"), origin);
        let (bar, b) = s.bar();
        let tools = t.add(0, Node::new(id(1, 0), Role::Group, tr("Screenshot tools"), px(bar)));
        let names = [tr("Picture"), tr("Video"), Mode::Region.title(), Mode::Window.title(), Mode::Screen.title()];
        for (i, name) in names.iter().enumerate() {
            let on = match i {
                0 => s.purpose == Purpose::Screenshot,
                1 => s.purpose == Purpose::Record,
                _ => s.mode == Mode::ALL[i - 2],
            };
            t.add(tools, Node::new(id(2, i), Role::ToggleButton, *name, px(b[i])).with_toggle(on));
        }
        t.add(tools, Node::button(id(3, 0), tr("Close"), px(b[5])));
        Some(t)
    }

    pub fn snip_a11y_act(&mut self, hwnd: HWND, node: u32, action: wex_core::a11y::Action) {
        use wex_core::a11y::Action;
        if self.recording.as_ref().is_some_and(|r| r.hwnd == hwnd) {
            if wex_core::a11y::split_id(node) == (2, 0) && action == Action::Invoke {
                self.stop_recording();
            }
            return;
        }
        if self.snip.as_ref().is_some_and(|s| matches!(s.purpose, Purpose::Ruler | Purpose::Color)) {
            return self.measure_a11y_act(node, action);
        }
        match (wex_core::a11y::split_id(node), action) {
            ((2, 0), Action::Invoke | Action::Select) => self.snip_click(Hit::Purpose(Purpose::Screenshot)),
            ((2, 1), Action::Invoke | Action::Select) => self.snip_click(Hit::Purpose(Purpose::Record)),
            ((2, i), Action::Invoke | Action::Select) if (2..5).contains(&i) => self.snip_click(Hit::Mode(Mode::ALL[i - 2])),
            ((3, 0), Action::Invoke) => self.close_snip(),
            _ => {}
        }
    }

    // ---- Recording ----

    /// Record `r` (screen pixels, even size) until stopped.
    pub fn start_recording(&mut self, r: PxRect) {
        if self.recording.is_some() {
            return;
        }
        let Some(ffmpeg) = ffmpeg_exe() else {
            log::warn("screen recording: ffmpeg.exe isn't installed beside wexplorer.exe");
            self.show_local_toast(
                tr("Screen recording isn't available"),
                tr("FFmpeg isn't installed with wexplorer (it comes with Media)."),
                None,
                "",
                &[],
            );
            return;
        };
        let dir = recordings_dir(&self.cfg.capture);
        if let Err(e) = std::fs::create_dir_all(&dir) {
            return log::warn(&format!("screen recording: cannot make {}: {e}", dir.display()));
        }
        let path = unique_in(&dir, &snip::file_name("Screen Recording", now_stamp(), "mp4"));
        let stop = Arc::new(AtomicBool::new(false));
        let fps = snip::fps(self.cfg.capture.record_fps);
        let notify = self.controller.0 as isize;
        {
            let (stop, path) = (stop.clone(), path.clone());
            let spawned = std::thread::Builder::new().name("screen recording".into()).spawn(move || {
                let done = record(&ffmpeg, r, fps, &path, &stop, true, None);
                let raw = Box::into_raw(Box::new(done));
                unsafe {
                    if PostMessageW(Some(HWND(notify as *mut _)), WM_WEX_RECORDED, WPARAM(0), LPARAM(raw as isize)).is_err() {
                        drop(Box::from_raw(raw));
                    }
                }
            });
            if let Err(e) = spawned {
                return log::error(&format!("screen recording thread: {e}"));
            }
        }
        // The control: above the area, or below it, or inside at the top;
        // recordings leave it out either way.
        let mon = window::all_monitors().into_iter().find(|m| m.bounds.intersects(&r)).or_else(window::primary_monitor);
        let Some(mon) = mon else { return };
        let sc = wex_win::gfx::ui_scale(mon.dpi);
        let (w, h) = ((PILL_W * sc).round() as i32, (PILL_H * sc).round() as i32);
        let gap = (8.0 * sc).round() as i32;
        let x = ((r.left + r.right) / 2 - w / 2).clamp(mon.bounds.left, mon.bounds.right - w);
        let y = if r.top - gap - h >= mon.bounds.top {
            r.top - gap - h
        } else if r.bottom + gap + h <= mon.bounds.bottom {
            r.bottom + gap
        } else {
            r.top + gap
        };
        let hwnd = match window::create_window(&CreateSpec {
            class: CLASS_SNIP,
            title: tr("Screen recording"),
            style: WS_POPUP,
            ex_style: WS_EX_TOOLWINDOW | WS_EX_TOPMOST | WS_EX_NOACTIVATE | WS_EX_NOREDIRECTIONBITMAP,
            rect: PxRect::new(x, y, x + w, y + h),
            owner: None,
        }) {
            Ok(h) => h,
            Err(e) => {
                stop.store(true, Ordering::Relaxed);
                return log::error(&format!("recording control window: {e}"));
            }
        };
        unsafe {
            // WDA_EXCLUDEFROMCAPTURE: not in screen copies, ours included.
            let _ = SetWindowDisplayAffinity(hwnd, WINDOW_DISPLAY_AFFINITY(0x11));
        }
        let surface = match Surface::new(&self.gfx, hwnd, w as u32, h as u32, mon.dpi) {
            Ok(mut s) => {
                s.set_label("record_control");
                s
            }
            Err(e) => {
                stop.store(true, Ordering::Relaxed);
                unsafe {
                    let _ = DestroyWindow(hwnd);
                }
                return log::error(&format!("recording control surface: {e}"));
            }
        };
        wex_win::backdrop::round_corners(hwnd, false);
        log::info(&format!("screen recording {}x{} at {},{} ({fps} fps) to {}", r.width(), r.height(), r.left, r.top, path.display()));
        self.recording = Some(Recording { hwnd, surface, rect: r, path, started: Instant::now(), stop, hover: false, stopping: false });
        self.paint_record_control();
        unsafe {
            let _ = ShowWindow(hwnd, SW_SHOWNOACTIVATE);
            SetTimer(Some(hwnd), TIMER_TICK, 500, None);
        }
    }

    /// Stop: the thread finishes the file and reports back.
    pub fn stop_recording(&mut self) {
        let Some(r) = &mut self.recording else { return };
        if r.stopping {
            return;
        }
        r.stopping = true;
        r.stop.store(true, Ordering::Relaxed);
        log::info(&format!("screen recording: stopping after {:.1} s", r.started.elapsed().as_secs_f64()));
        let hwnd = r.hwnd;
        shell::invalidate(hwnd);
    }

    /// The recording thread is done.
    pub fn recorded(&mut self, done: Recorded) {
        if let Some(r) = self.recording.take() {
            unsafe {
                let _ = KillTimer(Some(r.hwnd), TIMER_TICK);
                let _ = DestroyWindow(r.hwnd);
            }
        }
        let shown = done.path.to_string_lossy().into_owned();
        match &done.result {
            Ok(encoder) => {
                let size = std::fs::metadata(&done.path).map(|m| m.len()).unwrap_or(0);
                log::info(&format!(
                    "screen recording saved: {shown} ({:.1} s, {} frames, {encoder}, {} KB)",
                    done.secs,
                    done.frames,
                    size / 1024
                ));
                self.last_recording = Some((done.path.clone(), encoder.clone(), done.frames));
                let name = done.path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
                self.show_local_toast(
                    tr("Screen recording saved"),
                    &format!("{name} \u{b7} {}", snip::elapsed(done.secs.round() as u64)),
                    None,
                    &format!("open:{shown}"),
                    &[(tr("Open"), format!("open:{shown}")), (tr("Show in folder"), format!("folder:{shown}"))],
                );
            }
            Err(e) => {
                log::warn(&format!("screen recording failed: {e}"));
                self.last_recording = None;
                self.show_local_toast(tr("Screen recording failed"), e, None, "", &[]);
            }
        }
    }

    pub fn paint_record_control(&mut self) {
        let theme = &self.cfg.theme;
        let t = &theme.tokens;
        let Some(r) = &mut self.recording else { return };
        shell::validate_paint(r.hwnd);
        let secs = r.started.elapsed().as_secs();
        let blink = r.started.elapsed().as_millis() / 500 % 2 == 0 || r.stopping;
        let (hover, stopping) = (r.hover, r.stopping);
        let text = if stopping { tr("Saving\u{2026}").to_owned() } else { snip::elapsed(secs) };
        let st = TextStyle::new(&theme.font_family, wex_core::design::ty::snap(theme.font_size + 1.0)).weight(Weight::SemiBold);
        let result = r.surface.draw(|p| {
            let b = Rect::new(0.0, 0.0, PILL_W, PILL_H);
            p.clear(Color::TRANSPARENT);
            let radius = wex_core::design::shape::CARD;
            p.glass(b, radius, t.flyout, t.rim, t.stroke, t.sheen);
            if blink {
                p.fill_circle(22.0, PILL_H / 2.0, 5.0, t.critical);
            }
            p.text(&text, Rect::new(36.0, 0.0, PILL_W - 36.0 - PILL_H, PILL_H), &st, t.text);
            let stop = Rect::new(PILL_W - PILL_H + 5.0, 5.0, PILL_H - 10.0, PILL_H - 10.0);
            let look = wex_win::calm::State::new(hover, false);
            let fg = wex_win::calm::button_back(p, stop, wex_win::calm::Kind::Danger, look, t);
            p.text(&symbols::STOP.to_string(), stop, &mat::sym_filled(18.0), fg);
        });
        if let Err(e) = result {
            self.render_failed("recording control", &e);
        }
    }

    fn record_control_message(&mut self, hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> Option<LRESULT> {
        let r = self.recording.as_mut()?;
        let s = r.surface.scale();
        let pt = Point::new(x_of(lp) as f32 / s, y_of(lp) as f32 / s);
        let on_stop = pt.x >= PILL_W - PILL_H;
        match msg {
            WM_PAINT => self.paint_record_control(),
            WM_TIMER if wp.0 == TIMER_TICK => shell::invalidate(hwnd),
            WM_MOUSEACTIVATE => return Some(LRESULT(MA_NOACTIVATE as isize)),
            WM_MOUSEMOVE => {
                if r.hover != on_stop {
                    r.hover = on_stop;
                    shell::invalidate(hwnd);
                }
                let mut tme = windows::Win32::UI::Input::KeyboardAndMouse::TRACKMOUSEEVENT {
                    cbSize: std::mem::size_of::<windows::Win32::UI::Input::KeyboardAndMouse::TRACKMOUSEEVENT>() as u32,
                    dwFlags: windows::Win32::UI::Input::KeyboardAndMouse::TME_LEAVE,
                    hwndTrack: hwnd,
                    dwHoverTime: 0,
                };
                unsafe {
                    let _ = windows::Win32::UI::Input::KeyboardAndMouse::TrackMouseEvent(&mut tme);
                }
            }
            WM_MOUSELEAVE => {
                r.hover = false;
                shell::invalidate(hwnd);
            }
            WM_LBUTTONUP if on_stop => self.stop_recording(),
            WM_CLOSE => self.stop_recording(),
            _ => return None,
        }
        Some(LRESULT(0))
    }
}

/// Open a capture: wex-media for pictures and videos, else what Windows
/// opens it with.
/// On a worker thread: starting a process is slow.
fn open_capture(path: &Path) {
    let path = path.to_path_buf();
    log::spawn("snip", move || {
        if let Some(exe) = super::quicklook::media_exe() {
            if std::process::Command::new(exe).arg(&path).spawn().is_ok() {
                return;
            }
        }
        super::launch::shell_open(&path.to_string_lossy());
    });
}

const CREATE_NO_WINDOW: u32 = 0x0800_0000;

fn ffmpeg_cmd(exe: &Path) -> std::process::Command {
    use std::os::windows::process::CommandExt;
    let mut c = std::process::Command::new(exe);
    c.creation_flags(CREATE_NO_WINDOW);
    c
}

/// The best encoder that works here (worked out once).
fn encoder(exe: &Path) -> Result<&'static str, String> {
    static PICKED: std::sync::Mutex<Option<&'static str>> = std::sync::Mutex::new(None);
    if let Some(e) = *PICKED.lock().unwrap_or_else(|p| p.into_inner()) {
        return Ok(e);
    }
    let out = ffmpeg_cmd(exe).args(["-hide_banner", "-encoders"]).output().map_err(|e| format!("cannot run FFmpeg: {e}"))?;
    let listing = String::from_utf8_lossy(&out.stdout);
    let listed = snip::encoders_listed(&listing);
    for e in &listed {
        let ok = ffmpeg_cmd(exe)
            .args(snip::probe_args(e))
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .status()
            .is_ok_and(|s| s.success());
        log::info(&format!("screen recording: encoder {e} {}", if ok { "works" } else { "doesn't work here" }));
        if ok {
            *PICKED.lock().unwrap_or_else(|p| p.into_inner()) = Some(e);
            return Ok(e);
        }
    }
    Err(format!(
        "FFmpeg has no video encoder that works here (it lists {})",
        if listed.is_empty() { "none of ours".into() } else { listed.join(", ") }
    ))
}

/// The recording thread: copies of `r` into FFmpeg until `stop`.
/// A recording for the README clips (`--clips`): `r` at `fps` into `out`
/// on a thread, with no control and nothing shown in the island. Set the
/// flag to stop it; the thread returns once FFmpeg has written the file.
/// With `pointer`, the pointer is left out of the picture as always, but
/// where it was for each frame (and whether its button was down) goes in
/// `out` with `.pointer.jsonl` for its extension: one line a frame, `t`
/// ms after the first.
pub(super) fn record_clip(
    r: PxRect,
    fps: u32,
    out: PathBuf,
    pointer: bool,
) -> Result<(Arc<AtomicBool>, std::thread::JoinHandle<Recorded>), String> {
    let exe = ffmpeg_exe().ok_or("ffmpeg.exe isn't beside wexplorer.exe")?;
    // The encoder wants even sizes.
    let r = PxRect::new(r.left, r.top, r.left + (r.width() & !1), r.top + (r.height() & !1));
    let stop = Arc::new(AtomicBool::new(false));
    let flag = stop.clone();
    let handle = std::thread::Builder::new()
        .name("clip recording".into())
        .spawn(move || {
            let mut log = pointer.then(Vec::new);
            let done = record(&exe, r, fps, &out, &flag, false, log.as_mut());
            if let Some(lines) = log {
                let _ = std::fs::write(out.with_extension("pointer.jsonl"), lines.join("\n") + "\n");
            }
            done
        })
        .map_err(|e| format!("recording thread: {e}"))?;
    Ok((stop, handle))
}

fn record(exe: &Path, r: PxRect, fps: u32, out: &Path, stop: &AtomicBool, cursor: bool, mut pointer: Option<&mut Vec<String>>) -> Recorded {
    let t0 = Instant::now();
    let mut frames = 0u64;
    let result = (|| -> Result<String, String> {
        let enc = encoder(exe)?;
        let (w, h) = (r.width() as u32, r.height() as u32);
        let log_path = captures_dir().join("ffmpeg-record.log");
        let _ = std::fs::create_dir_all(captures_dir());
        let err_file = std::fs::File::create(&log_path).map_err(|e| format!("cannot write {}: {e}", log_path.display()))?;
        let mut child = ffmpeg_cmd(exe)
            .args(snip::record_args(enc, w, h, fps, &out.to_string_lossy()))
            .stdin(std::process::Stdio::piped())
            .stdout(std::process::Stdio::null())
            .stderr(err_file)
            .spawn()
            .map_err(|e| format!("cannot start FFmpeg: {e}"))?;
        let mut stdin = child.stdin.take().ok_or("FFmpeg has no input")?;
        let mut grab = Grabber::new(r.width(), r.height()).map_err(|e| format!("cannot copy the screen: {e}"))?;
        let period = Duration::from_secs_f64(1.0 / fps as f64);
        let mut next = Instant::now();
        let mut write_err = None;
        let mut first: Option<Instant> = None;
        while !stop.load(Ordering::Relaxed) {
            if grab.grab(r.left, r.top, cursor).is_ok() {
                if let Err(e) = stdin.write_all(grab.pixels()) {
                    write_err = Some(e);
                    break;
                }
                frames += 1;
                if let Some(log) = pointer.as_deref_mut() {
                    let t = first.get_or_insert_with(Instant::now).elapsed().as_secs_f64() * 1000.0;
                    let mut p = POINT::default();
                    let down = unsafe {
                        let _ = GetCursorPos(&mut p);
                        GetAsyncKeyState(VK_LBUTTON.0 as i32) as u16 & 0x8000 != 0
                    };
                    log.push(format!("{{\"t\":{t:.1},\"x\":{},\"y\":{},\"down\":{down}}}", p.x - r.left, p.y - r.top));
                }
            }
            next += period;
            let now = Instant::now();
            if next > now {
                std::thread::sleep(next - now);
            } else {
                // Behind: FFmpeg fills the gap from the arrival times.
                next = now;
            }
        }
        drop(stdin);
        // FFmpeg writes the file's index once its input ends.
        let deadline = Instant::now() + Duration::from_secs(20);
        let status = loop {
            match child.try_wait() {
                Ok(Some(s)) => break Some(s),
                Ok(None) if Instant::now() < deadline => std::thread::sleep(Duration::from_millis(50)),
                _ => {
                    let _ = child.kill();
                    break None;
                }
            }
        };
        let why = || std::fs::read_to_string(&log_path).unwrap_or_default().lines().last().unwrap_or("").to_owned();
        match status {
            Some(s) if s.success() && out.metadata().is_ok_and(|m| m.len() > 0) => Ok(enc.to_owned()),
            Some(s) => Err(format!("FFmpeg stopped ({s}){}: {}", write_err.map(|e| format!(", input {e}")).unwrap_or_default(), why())),
            None => Err("FFmpeg didn't finish the file in time".into()),
        }
    })();
    Recorded { path: out.to_path_buf(), result, secs: t0.elapsed().as_secs_f64(), frames }
}
