//! The window: the list of downloads, the add bar, the settings, and what
//! the mouse and the keyboard do. Drawing is in `paint`; the downloading
//! itself in `engine`.

use std::cell::RefCell;
use std::collections::HashMap;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::Mutex;
use wex_core::i18n::tr;

use windows::core::PCWSTR;
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows::Win32::Graphics::Direct2D::ID2D1Bitmap1;
use windows::Win32::Graphics::Gdi::ScreenToClient;
use windows::Win32::System::DataExchange::COPYDATASTRUCT;
use windows::Win32::UI::HiDpi::GetSystemMetricsForDpi;
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::WindowsAndMessaging::*;

use wex_core::config::{Config, Theme};
use wex_core::downloads::{self as dl, Download, Origin, Policy, State};
use wex_core::geom::PxRect;
use wex_core::{Point, Rect};
use wex_win::gfx::{Gfx, Surface, TextStyle};
use wex_win::textbox::{TextBox, TextInput};
use wex_win::util::{loword, wide, x_of, y_of, WM_MOUSELEAVE};
use wex_win::window::{self, CreateSpec};

use crate::engine::{self, Add, Engine, Event, Settings};
use crate::layout::{self as lay, Filter, Frame};
use crate::native::AddMsg;
use crate::{shellmsg, theme};

pub const CLASS: &str = dl::WINDOW_CLASS;
/// `WM_COPYDATA` kind: an [`AddMsg`] as JSON (UTF-8).
pub const COPY_ADD: usize = dl::COPYDATA_ADD;
/// `WM_COPYDATA` kind: show the window.
pub const COPY_SHOW: usize = dl::COPYDATA_SHOW;
const WM_ENGINE: u32 = WM_APP + 1;
const TIMER_TICK: usize = 1;
const TIMER_CARET: usize = 2;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum View {
    List,
    Settings,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Focus {
    None,
    Field,
    Schedule,
    Exclude,
    Folder,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Hit {
    None,
    Caption(usize),
    Settings,
    PauseAll,
    Field,
    Add,
    Filter(usize),
    Clear,
    Row(usize),
    /// A row's button: (row, 0 main / 1 folder / 2 remove).
    RowButton(usize, usize),
    /// A settings row's control (switch, field or button).
    Control(usize),
    Chip(usize, usize),
    Menu(usize),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Cmd {
    Open,
    ShowInFolder,
    CopyLink,
    Pause,
    Resume,
    Restart,
    Remove,
    Cancel,
}

pub struct Menu {
    pub id: u64,
    pub items: Vec<(&'static str, Cmd)>,
    pub rect: Rect,
    pub hover: Option<usize>,
}

pub const MENU_ROW: f32 = 36.0;

pub struct App {
    pub hwnd: HWND,
    pub surface: Surface,
    pub gfx: Rc<Gfx>,
    pub cfg_path: Option<PathBuf>,
    pub raw: Config,
    pub cfg: Config,
    pub theme: Theme,
    pub engine: Engine,
    pub items: Vec<Download>,
    pub frame: Frame,
    pub view: View,
    pub filter: Filter,
    pub scroll: f32,
    pub settings_scroll: f32,
    pub hover: Hit,
    pub press: Option<Hit>,
    pub field: TextBox,
    pub schedule: TextBox,
    pub exclude: TextBox,
    pub folder: TextBox,
    pub focus: Focus,
    pub focused: bool,
    pub caret_on: bool,
    pub selected: Option<u64>,
    pub menu: Option<Menu>,
    pub snack: Option<(String, f64)>,
    pub icons: HashMap<String, Option<ID2D1Bitmap1>>,
    pub drag_over: bool,
    pub taskbar: Option<windows::Win32::UI::Shell::ITaskbarList3>,
    pub reported: Option<dl::Progress>,
    pub last_save: f64,
    /// Finished downloads, for the self-test: (id, path, size).
    pub finished: Vec<(u64, String, u64)>,
    pub paints: u32,
}

thread_local! {
    pub static APP: RefCell<Option<App>> = const { RefCell::new(None) };
}

static EVENTS: Mutex<Vec<Event>> = Mutex::new(Vec::new());

pub fn with<R>(f: impl FnOnce(&mut App) -> R) -> Option<R> {
    APP.with(|a| a.try_borrow_mut().ok().and_then(|mut g| g.as_mut().map(f)))
}

pub fn now() -> f64 {
    use std::sync::OnceLock;
    static START: OnceLock<std::time::Instant> = OnceLock::new();
    START.get_or_init(std::time::Instant::now).elapsed().as_secs_f64()
}

fn text(theme: &Theme, size: f32) -> TextStyle {
    TextStyle::new(&theme.font_family, wex_core::design::ty::snap(size))
}

pub struct Options {
    pub config: Option<PathBuf>,
    /// The saved list (else %LOCALAPPDATA%\wexplorer\downloads.toml).
    pub store: Option<PathBuf>,
    pub hidden: bool,
}

/// The user's Downloads folder.
pub fn downloads_folder() -> String {
    use windows::Win32::System::Com::CoTaskMemFree;
    use windows::Win32::UI::Shell::{FOLDERID_Downloads, SHGetKnownFolderPath, KF_FLAG_DEFAULT};
    unsafe {
        if let Ok(p) = SHGetKnownFolderPath(&FOLDERID_Downloads, KF_FLAG_DEFAULT, None) {
            let s = p.to_string().unwrap_or_default();
            CoTaskMemFree(Some(p.0 as *const _));
            if !s.is_empty() {
                return s;
            }
        }
    }
    std::env::var("USERPROFILE").map(|h| format!("{h}\\Downloads")).unwrap_or_else(|_| ".".into())
}

pub fn store_file() -> PathBuf {
    std::env::var_os("LOCALAPPDATA").map(PathBuf::from).unwrap_or_else(std::env::temp_dir).join("wexplorer").join("downloads.toml")
}

pub fn engine_settings(cfg: &Config) -> Settings {
    let d = &cfg.downloads;
    let dir = if d.folder.trim().is_empty() { downloads_folder() } else { wex_win::util::expand_env(d.folder.trim()) };
    Settings { dir, connections: d.connections.clamp(1, dl::MAX_CONNECTIONS), policy: d.policy(), limit: d.limit_bytes() }
}

fn local_minute() -> u32 {
    let t = unsafe { windows::Win32::System::SystemInformation::GetLocalTime() };
    t.wHour as u32 * 60 + t.wMinute as u32
}

impl App {
    pub fn create(opts: &Options) -> Result<HWND, String> {
        let raw = theme::load(opts.config.as_deref());
        let (cfg, th) = theme::resolve(&raw);
        let gfx = Gfx::new().map_err(|e| format!("graphics: {e}"))?;
        window::register_class(&window::ClassSpec { name: CLASS, wndproc: Some(wndproc), style: WNDCLASS_STYLES(0) })
            .map_err(|e| e.to_string())?;
        let mon = window::monitor_of_window(unsafe { GetForegroundWindow() }).or_else(window::primary_monitor).ok_or("no monitor")?;
        let scale = wex_win::gfx::ui_scale(mon.dpi);
        let (w, h) = (((900.0 * scale) as i32).min(mon.work.width() - 40), ((640.0 * scale) as i32).min(mon.work.height() - 40));
        let left = mon.work.left + (mon.work.width() - w) / 2;
        let top = mon.work.top + (mon.work.height() - h) / 2;
        let hwnd = window::create_window(&CreateSpec {
            class: CLASS,
            title: tr("Downloads"),
            style: WS_OVERLAPPEDWINDOW,
            ex_style: WS_EX_APPWINDOW | WS_EX_NOREDIRECTIONBITMAP,
            rect: PxRect::new(left, top, left + w, top + h),
            owner: None,
        })
        .map_err(|e| e.to_string())?;
        unsafe {
            let _ = SetWindowPos(hwnd, None, 0, 0, 0, 0, SWP_FRAMECHANGED | SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE);
        }
        let (cw, ch) = window::client_size(hwnd);
        let mut surface = Surface::new(&gfx, hwnd, cw, ch, window::dpi_of_window(hwnd)).map_err(|e| e.to_string())?;
        surface.set_label("downloads");
        // Right to left (Arabic, or the setting): the whole window mirrored.
        surface.set_mirror(cfg.theme.rtl);
        wex_win::backdrop::apply_window(hwnd, backdrop(&cfg), th.tokens.dark);
        let post_to = hwnd.0 as isize;
        let notify = Box::new(move |e: Event| {
            if let Ok(mut q) = EVENTS.lock() {
                q.push(e);
            }
            unsafe {
                let _ = PostMessageW(Some(HWND(post_to as *mut _)), WM_ENGINE, WPARAM(0), LPARAM(0));
            }
        });
        let transport = crate::winhttp::WinHttp::new()?;
        let store = opts.store.clone().unwrap_or_else(store_file);
        let engine = Engine::new(std::sync::Arc::new(transport), engine_settings(&cfg), Some(store), notify);
        let mut field = TextBox::new(text(&th, th.font_size + 1.0));
        field.placeholder = tr("Paste a link to download, or drop one here").into();
        field.a11y = Some((hwnd, crate::access::FIELD));
        let mut schedule = TextBox::new(text(&th, th.font_size));
        schedule.placeholder = tr("Any time (e.g. 1:00-7:00)").into();
        schedule.edit.set_text(&raw.downloads.schedule);
        let mut exclude = TextBox::new(text(&th, th.font_size));
        exclude.placeholder = "e.g. bank.example.com; drive.google.com".into();
        exclude.edit.set_text(&raw.downloads.exclude);
        let mut folder = TextBox::new(text(&th, th.font_size));
        folder.placeholder = downloads_folder();
        folder.edit.set_text(&raw.downloads.folder);
        let taskbar = unsafe {
            windows::Win32::System::Com::CoCreateInstance::<_, windows::Win32::UI::Shell::ITaskbarList3>(
                &windows::Win32::UI::Shell::TaskbarList,
                None,
                windows::Win32::System::Com::CLSCTX_INPROC_SERVER,
            )
            .ok()
            .filter(|t| t.HrInit().is_ok())
        };
        let app = App {
            hwnd,
            surface,
            gfx,
            cfg_path: opts.config.clone(),
            raw,
            cfg,
            theme: th,
            items: engine.snapshot(),
            engine,
            frame: Frame::default(),
            view: View::List,
            filter: Filter::All,
            scroll: 0.0,
            settings_scroll: 0.0,
            hover: Hit::None,
            press: None,
            field,
            schedule,
            exclude,
            folder,
            focus: Focus::Field,
            focused: true,
            caret_on: true,
            selected: None,
            menu: None,
            snack: None,
            icons: HashMap::new(),
            drag_over: false,
            taskbar,
            reported: None,
            last_save: 0.0,
            finished: Vec::new(),
            paints: 0,
        };
        APP.with(|a| *a.borrow_mut() = Some(app));
        with(|a| a.relayout());
        wex_win::uia::set_source(crate::access::tree);
        crate::drop::register(hwnd);
        unsafe {
            SetTimer(Some(hwnd), TIMER_TICK, 500, None);
            SetTimer(Some(hwnd), TIMER_CARET, GetCaretBlinkTime().max(300), None);
        }
        with(|a| a.tick());
        if !opts.hidden {
            // Drawn before it shows: DWM opens it with its content.
            with(crate::paint::paint);
            window::show_drawn(hwnd, SW_SHOWNORMAL);
            unsafe {
                let _ = SetForegroundWindow(hwnd);
            }
        }
        Ok(hwnd)
    }

    pub fn scale(&self) -> f32 {
        self.surface.scale()
    }

    pub fn relayout(&mut self) {
        let (w, h) = self.surface.size_dip();
        self.frame = lay::frame(w, h);
        self.clamp_scroll();
    }

    pub fn invalidate(&self) {
        unsafe {
            let _ = windows::Win32::Graphics::Gdi::InvalidateRect(Some(self.hwnd), None, false);
        }
    }

    /// The downloads the filter shows, newest first (indices into items).
    pub fn rows(&self) -> Vec<usize> {
        (0..self.items.len()).rev().filter(|&i| self.filter.keeps(self.items[i].state)).collect()
    }

    pub fn row_item(&self, row: usize) -> Option<&Download> {
        self.rows().get(row).and_then(|&i| self.items.get(i))
    }

    pub fn clamp_scroll(&mut self) {
        let max = lay::max_scroll(self.rows().len(), self.frame.body.h);
        self.scroll = self.scroll.clamp(0.0, max);
        let srows = self.setting_rows();
        let total = srows.last().map_or(0.0, |r| r.rect.bottom() + self.settings_scroll - self.frame.body.y);
        self.settings_scroll = self.settings_scroll.clamp(0.0, (total - self.frame.body.h).max(0.0));
    }

    pub fn icon(&mut self, d: &Download) -> Option<ID2D1Bitmap1> {
        let name = d.shown_name();
        let path = if d.state == State::Done { engine::final_path(d).to_string_lossy().into_owned() } else { format!("{}\\{name}", d.dir) };
        let key = if d.state == State::Done { path.clone() } else { dl::split_ext(&name).1.to_ascii_lowercase() };
        if let Some(b) = self.icons.get(&key) {
            return b.clone();
        }
        let px = (32.0 * self.scale()).round() as u32;
        let b = wex_win::icons::file_icon(&self.gfx, &path, px.max(32));
        self.icons.insert(key, b.clone());
        b
    }

    pub fn theme_changed(&mut self) {
        self.raw = theme::load(self.cfg_path.as_deref());
        let (cfg, th) = theme::resolve(&self.raw);
        wex_win::backdrop::apply_window(self.hwnd, backdrop(&cfg), th.tokens.dark);
        self.engine.set_settings(engine_settings(&cfg));
        self.surface.set_mirror(cfg.theme.rtl);
        self.cfg = cfg;
        self.theme = th;
        self.field.style = text(&self.theme, self.theme.font_size + 1.0);
        for b in [&mut self.schedule, &mut self.exclude, &mut self.folder] {
            b.style = text(&self.theme, self.theme.font_size);
        }
        self.icons.clear();
        // The language may have changed (Settings › Shell › Language).
        self.field.placeholder = tr("Paste a link to download, or drop one here").into();
        self.schedule.placeholder = tr("Any time (e.g. 1:00-7:00)").into();
        window::set_title(self.hwnd, tr("Downloads"));
        wex_win::uia::invalidate(self.hwnd);
        self.invalidate();
    }

    // ---- Downloads ----

    /// Add every link in `text`; how many.
    pub fn add_text(&mut self, text: &str, origin: Origin) -> usize {
        let links = dl::links_in(text);
        if links.is_empty() {
            self.snack(if text.trim().is_empty() { tr("Paste a link first") } else { tr("That isn't a web address") });
            return 0;
        }
        let n = links.len();
        for l in links {
            self.add(&AddMsg { url: l, origin, ..Default::default() });
        }
        n
    }

    pub fn add(&mut self, m: &AddMsg) -> Option<u64> {
        let a = Add {
            dir: m.dir.clone(),
            name: (!m.filename.trim().is_empty()).then(|| m.filename.clone()),
            referrer: m.referrer.clone(),
            user_agent: m.user_agent.clone(),
            cookies: m.cookies.clone(),
            origin: m.origin,
            paused: false,
        };
        let id = self.engine.add(&m.url, a);
        match id {
            Some(id) => {
                crate::log(&format!("added {} ({:?}) as {id}", dl::without_credentials(&m.url), m.origin));
                self.filter = if self.filter == Filter::Done { Filter::All } else { self.filter };
                self.scroll = 0.0;
                self.selected = Some(id);
                self.tick();
            }
            None => self.snack(tr("Only http and https links can be downloaded")),
        }
        id
    }

    /// Every half second: the queue, the numbers, the island and taskbar.
    pub fn tick(&mut self) {
        self.engine.tick(local_minute());
        self.items = self.engine.snapshot();
        self.clamp_scroll();
        self.report();
        let t = now();
        let running = self.items.iter().any(|d| d.state == State::Running);
        if running && t - self.last_save > 2.0 {
            self.engine.save();
            self.last_save = t;
        }
        if self.snack.as_ref().is_some_and(|s| t > s.1) {
            self.snack = None;
        }
        self.invalidate();
    }

    pub fn speed_total(&self) -> f64 {
        self.items.iter().filter(|d| d.state == State::Running).map(|d| self.engine.speed(d.id)).sum()
    }

    /// Tell the shell (island) and the taskbar button how it's going.
    fn report(&mut self) {
        let (done, total, active) = {
            let l = dl::List { items: self.items.clone(), next_id: 0 };
            l.totals()
        };
        let waiting = self.items.iter().filter(|d| d.state == State::Queued).count();
        let paused = active == 0 && waiting == 0 && self.items.iter().any(|d| d.state == State::Paused && d.done_bytes() > 0);
        let name = self.items.iter().find(|d| d.state == State::Running).map(|d| d.shown_name()).unwrap_or_default();
        let p = dl::Progress {
            hwnd: self.hwnd.0 as u64,
            active: active as u32,
            done,
            total: total.unwrap_or(0),
            speed: self.speed_total() as u64,
            name,
            paused,
        };
        let changed = self.reported.as_ref() != Some(&p);
        if changed {
            if active > 0 || paused || self.reported.as_ref().is_some_and(|r| r.active > 0 || r.paused) {
                shellmsg::progress(&p);
            }
            if let Some(tb) = &self.taskbar {
                use windows::Win32::UI::Shell::{TBPF_INDETERMINATE, TBPF_NOPROGRESS, TBPF_NORMAL, TBPF_PAUSED};
                unsafe {
                    if active > 0 {
                        match p.fraction() {
                            Some(f) => {
                                let _ = tb.SetProgressState(self.hwnd, TBPF_NORMAL);
                                let _ = tb.SetProgressValue(self.hwnd, (f * 1000.0) as u64, 1000);
                            }
                            None => {
                                let _ = tb.SetProgressState(self.hwnd, TBPF_INDETERMINATE);
                            }
                        }
                    } else if paused {
                        let _ = tb.SetProgressState(self.hwnd, TBPF_PAUSED);
                    } else {
                        let _ = tb.SetProgressState(self.hwnd, TBPF_NOPROGRESS);
                    }
                }
            }
            self.reported = Some(p);
        }
    }

    fn engine_events(&mut self) {
        let events: Vec<Event> = EVENTS.lock().map(|mut q| std::mem::take(&mut *q)).unwrap_or_default();
        for e in events {
            match e {
                Event::Finished { id, path, size } => {
                    crate::log(&format!("finished {id}: {path} ({size} bytes)"));
                    self.finished.push((id, path.clone(), size));
                    if self.cfg.downloads.notify {
                        shellmsg::finished(&dl::Finished { path, size });
                    }
                }
                Event::Failed { id, error } => {
                    crate::log(&format!("failed {id}: {error}"));
                    let name = self.engine.get(id).map(|d| d.shown_name()).unwrap_or_default();
                    self.snack(&format!("{name}: {error}"));
                }
                Event::Changed(_) => {}
            }
        }
        self.items = self.engine.snapshot();
        self.report();
        self.invalidate();
    }

    pub fn snack(&mut self, s: &str) {
        self.snack = Some((s.to_owned(), now() + 5.0));
        wex_win::uia::structure_changed(self.hwnd);
        self.invalidate();
    }

    pub fn run(&mut self, cmd: Cmd, id: u64) {
        let Some(d) = self.engine.get(id) else { return };
        match cmd {
            Cmd::Open => {
                if d.state == State::Done {
                    shell_open(&engine::final_path(&d).to_string_lossy());
                }
            }
            Cmd::ShowInFolder => {
                let path = if d.state == State::Done { engine::final_path(&d) } else { std::path::Path::new(&d.dir).to_path_buf() };
                shellmsg::show_in_folder(&path.to_string_lossy(), d.state == State::Done);
            }
            Cmd::CopyLink => {
                wex_win::clipboard::set_text(self.hwnd, &d.url);
                self.snack(tr("Link copied"));
            }
            Cmd::Pause => self.engine.pause(id),
            Cmd::Resume => self.engine.resume(id),
            Cmd::Restart => self.engine.restart(id),
            Cmd::Remove => {
                if d.state == State::Done {
                    self.engine.cancel(id);
                } else {
                    self.engine.cancel(id);
                    self.snack(tr("Download cancelled"));
                }
            }
            Cmd::Cancel => self.engine.cancel(id),
        }
        self.tick();
    }

    /// A row's three buttons: (symbol, name, command, usable).
    pub fn row_buttons(d: &Download) -> [(char, &'static str, Cmd, bool); 3] {
        use wex_core::symbols as sy;
        let main = match d.state {
            State::Running | State::Queued => (sy::PAUSE, tr("Pause"), Cmd::Pause, true),
            State::Paused => (sy::PLAY_ARROW, tr("Resume"), Cmd::Resume, true),
            State::Failed => (sy::REPLAY, tr("Try again"), Cmd::Resume, true),
            State::Done => (sy::OPEN_IN_NEW, tr("Open"), Cmd::Open, true),
        };
        let remove = if d.state == State::Done {
            (sy::CLOSE, tr("Remove from list"), Cmd::Remove, true)
        } else {
            (sy::CLOSE, tr("Cancel"), Cmd::Cancel, true)
        };
        [main, (sy::FOLDER_OPEN, tr("Show in folder"), Cmd::ShowInFolder, true), remove]
    }

    pub fn open_menu(&mut self, row: usize, at: Point) {
        let Some(d) = self.row_item(row).cloned() else { return };
        let mut items: Vec<(&'static str, Cmd)> = Vec::new();
        if d.state == State::Done {
            items.push((tr("Open"), Cmd::Open));
        }
        items.push((tr("Show in folder"), Cmd::ShowInFolder));
        items.push((tr("Copy link"), Cmd::CopyLink));
        match d.state {
            State::Running | State::Queued => items.push((tr("Pause"), Cmd::Pause)),
            State::Paused => items.push((tr("Resume"), Cmd::Resume)),
            State::Failed => items.push((tr("Try again"), Cmd::Resume)),
            State::Done => {}
        }
        if d.state != State::Done {
            items.push((tr("Start over"), Cmd::Restart));
            items.push((tr("Cancel and delete"), Cmd::Cancel));
        } else {
            items.push((tr("Download again"), Cmd::Restart));
            items.push((tr("Remove from list"), Cmd::Remove));
        }
        let w = 220.0;
        let h = items.len() as f32 * MENU_ROW + 12.0;
        let x = at.x.min(self.frame.w - w - 8.0).max(8.0);
        let y = if at.y + h > self.frame.h - 8.0 { (at.y - h).max(8.0) } else { at.y };
        self.selected = Some(d.id);
        self.menu = Some(Menu { id: d.id, items, rect: Rect::new(x, y, w, h), hover: None });
        wex_win::uia::structure_changed(self.hwnd);
        self.invalidate();
    }

    pub fn menu_item_rect(m: &Menu, i: usize) -> Rect {
        Rect::new(m.rect.x + 6.0, m.rect.y + 6.0 + i as f32 * MENU_ROW, m.rect.w - 12.0, MENU_ROW)
    }

    // ---- Settings ----

    pub fn chip_labels(&self) -> Vec<Vec<&'static str>> {
        vec![
            vec![],
            vec!["1", "2", "4", "8", "16"],
            vec!["1", "2", "3", "4", "6"],
            dl::LIMITS.iter().map(|l| l.1).collect(),
            vec![],
            vec![],
            vec![],
            vec![],
        ]
    }

    pub fn setting_rows(&self) -> Vec<lay::SettingRow> {
        lay::settings_rows(self.frame.body, self.settings_scroll, &self.chip_labels())
    }

    /// Which chip of row `i` is chosen.
    pub fn chosen_chip(&self, i: usize) -> Option<usize> {
        let d = &self.raw.downloads;
        match i {
            1 => lay::CONNECTIONS.iter().position(|&c| c == d.connections).or(Some(3)),
            2 => lay::AT_ONCE.iter().position(|&c| c == d.max_active).or(Some(2)),
            3 => dl::LIMITS.iter().position(|l| l.0 == d.speed_limit).or(Some(0)),
            _ => None,
        }
    }

    pub fn switch_on(&self, i: usize) -> bool {
        match i {
            5 => self.raw.downloads.browser,
            7 => self.raw.downloads.notify,
            _ => false,
        }
    }

    /// Save one `[downloads]` setting and take it up at once.
    pub fn save_setting(&mut self, key: &str, literal: &str) {
        theme::save(self.cfg_path.as_deref(), "downloads", key, literal);
        self.raw = theme::load(self.cfg_path.as_deref());
        let (cfg, _) = theme::resolve(&self.raw);
        self.engine.set_settings(engine_settings(&cfg));
        self.cfg = cfg;
        self.invalidate();
    }

    fn save_field(&mut self, f: Focus) {
        let (key, value) = match f {
            Focus::Schedule => {
                let v = self.schedule.edit.text().trim().to_owned();
                if !v.is_empty() && dl::parse_window(&v).is_none() {
                    self.snack(tr("Times look like 1:00-7:00"));
                    return;
                }
                ("schedule", v)
            }
            Focus::Exclude => ("exclude", self.exclude.edit.text().trim().to_owned()),
            Focus::Folder => ("folder", self.folder.edit.text().trim().to_owned()),
            _ => return,
        };
        let literal = toml::Value::String(value).to_string();
        self.save_setting(key, &literal);
    }

    fn pick_chip(&mut self, i: usize, j: usize) {
        match i {
            1 => self.save_setting("connections", &lay::CONNECTIONS[j.min(4)].to_string()),
            2 => self.save_setting("max_active", &lay::AT_ONCE[j.min(4)].to_string()),
            3 => {
                let v = dl::LIMITS[j.min(dl::LIMITS.len() - 1)].0;
                self.save_setting("speed_limit", &format!("\"{v}\""));
            }
            _ => {}
        }
    }

    fn activate_control(&mut self, i: usize) {
        match i {
            0 => self.set_focus(Focus::Folder),
            4 => self.set_focus(Focus::Schedule),
            6 => self.set_focus(Focus::Exclude),
            5 => {
                let on = !self.raw.downloads.browser;
                self.save_setting("browser", if on { "true" } else { "false" });
            }
            7 => {
                let on = !self.raw.downloads.notify;
                self.save_setting("notify", if on { "true" } else { "false" });
            }
            _ => {}
        }
    }

    pub fn set_focus(&mut self, f: Focus) {
        if self.focus == f {
            return;
        }
        let old = self.focus;
        self.focus = f;
        if matches!(old, Focus::Schedule | Focus::Exclude | Focus::Folder) {
            self.save_field(old);
        }
        self.caret_on = true;
        self.invalidate();
    }

    pub fn textbox(&mut self, f: Focus) -> Option<&mut TextBox> {
        match f {
            Focus::Field => Some(&mut self.field),
            Focus::Schedule => Some(&mut self.schedule),
            Focus::Exclude => Some(&mut self.exclude),
            Focus::Folder => Some(&mut self.folder),
            Focus::None => None,
        }
    }

    pub fn go(&mut self, v: View) {
        if self.view == v {
            return;
        }
        if self.view == View::Settings {
            let f = self.focus;
            self.set_focus(Focus::None);
            let _ = f;
        }
        self.view = v;
        self.menu = None;
        self.focus = if v == View::List { Focus::Field } else { Focus::None };
        wex_win::uia::structure_changed(self.hwnd);
        self.invalidate();
    }

    // ---- Hit testing ----

    pub fn hit(&self, p: Point) -> Hit {
        let f = &self.frame;
        if let Some(m) = &self.menu {
            for i in 0..m.items.len() {
                if Self::menu_item_rect(m, i).contains(p) {
                    return Hit::Menu(i);
                }
            }
            if m.rect.contains(p) {
                return Hit::None;
            }
        }
        for (i, r) in f.caption.iter().enumerate() {
            if r.contains(p) {
                return Hit::Caption(i);
            }
        }
        if f.settings.contains(p) {
            return Hit::Settings;
        }
        if f.pause_all.contains(p) && self.view == View::List {
            return Hit::PauseAll;
        }
        match self.view {
            View::List => {
                if f.add.contains(p) {
                    return Hit::Add;
                }
                if f.field.contains(p) {
                    return Hit::Field;
                }
                for (i, r) in f.filters.iter().enumerate() {
                    if r.contains(p) {
                        return Hit::Filter(i);
                    }
                }
                if f.clear.contains(p) && self.items.iter().any(|d| d.state == State::Done) {
                    return Hit::Clear;
                }
                if f.body.contains(p) {
                    let n = self.rows().len();
                    let (first, count) = lay::visible(n, self.scroll, f.body.h);
                    for row in first..first + count {
                        let r = lay::row_rect(f.body, row, self.scroll);
                        if !r.contains(p) {
                            continue;
                        }
                        let parts = lay::row_parts(r);
                        for (b, br) in parts.buttons.iter().enumerate() {
                            if br.contains(p) {
                                return Hit::RowButton(row, b);
                            }
                        }
                        return Hit::Row(row);
                    }
                }
            }
            View::Settings => {
                if f.body.contains(p) {
                    for (i, r) in self.setting_rows().iter().enumerate() {
                        for (j, c) in r.chips.iter().enumerate() {
                            if c.contains(p) {
                                return Hit::Chip(i, j);
                            }
                        }
                        if r.chips.is_empty() && r.control.contains(p) {
                            return Hit::Control(i);
                        }
                    }
                }
            }
        }
        Hit::None
    }

    fn press_hit(&mut self, h: Hit, pt: Point, double: bool) {
        self.press = Some(h);
        if !matches!(h, Hit::Menu(_)) && self.menu.is_some() {
            self.menu = None;
            self.press = None;
            self.invalidate();
            return;
        }
        let shift = unsafe { GetKeyState(VK_SHIFT.0 as i32) } < 0;
        let gfx = self.gfx.clone();
        let field_focus = match h {
            Hit::Field => Some(Focus::Field),
            Hit::Control(0) => Some(Focus::Folder),
            Hit::Control(4) => Some(Focus::Schedule),
            Hit::Control(6) => Some(Focus::Exclude),
            _ => None,
        };
        match field_focus {
            Some(f) => {
                self.set_focus(f);
                if let Some(b) = self.textbox(f) {
                    b.mouse_down(&gfx, pt, shift, double);
                }
            }
            None => {
                if !matches!(h, Hit::None | Hit::Caption(_)) && self.view == View::Settings {
                    self.set_focus(Focus::None);
                }
            }
        }
        if let Hit::Row(i) | Hit::RowButton(i, _) = h {
            self.selected = self.row_item(i).map(|d| d.id);
            if double && matches!(h, Hit::Row(_)) {
                if let Some(d) = self.row_item(i).cloned() {
                    let cmd = if d.state == State::Done { Cmd::Open } else { Self::row_buttons(&d)[0].2 };
                    self.run(cmd, d.id);
                }
            }
        }
        self.invalidate();
    }

    pub fn activate(&mut self, h: Hit) {
        match h {
            Hit::Caption(0) => unsafe {
                let _ = ShowWindow(self.hwnd, SW_MINIMIZE);
            },
            Hit::Caption(1) => unsafe {
                let zoomed = IsZoomed(self.hwnd).as_bool();
                let _ = ShowWindow(self.hwnd, if zoomed { SW_RESTORE } else { SW_MAXIMIZE });
            },
            Hit::Caption(2) => unsafe {
                let _ = PostMessageW(Some(self.hwnd), WM_CLOSE, WPARAM(0), LPARAM(0));
            },
            Hit::Settings => self.go(if self.view == View::Settings { View::List } else { View::Settings }),
            Hit::PauseAll => {
                if self.items.iter().any(|d| d.state.pending()) {
                    self.engine.pause_all();
                } else {
                    self.engine.resume_all();
                }
                self.tick();
            }
            Hit::Add => {
                let t = self.field.edit.text().to_owned();
                if self.add_text(&t, Origin::Pasted) > 0 {
                    self.field.edit.set_text("");
                }
            }
            Hit::Filter(i) => {
                self.filter = Filter::ALL[i];
                self.scroll = 0.0;
                wex_win::uia::structure_changed(self.hwnd);
            }
            Hit::Clear => {
                let n = self.engine.clear_done();
                self.tick();
                self.snack(&format!("{n} finished download{} cleared from the list", if n == 1 { "" } else { "s" }));
            }
            Hit::RowButton(row, b) => {
                if let Some(d) = self.row_item(row).cloned() {
                    let (_, _, cmd, ok) = Self::row_buttons(&d)[b];
                    if ok {
                        self.run(cmd, d.id);
                    }
                }
            }
            Hit::Chip(i, j) => self.pick_chip(i, j),
            Hit::Control(i) => self.activate_control(i),
            Hit::Menu(i) => {
                if let Some(m) = self.menu.take() {
                    if let Some((_, cmd)) = m.items.get(i) {
                        self.run(*cmd, m.id);
                    }
                }
            }
            _ => {}
        }
        self.invalidate();
    }

    fn nc_hit(&self, lp: LPARAM) -> LRESULT {
        let def = unsafe { DefWindowProcW(self.hwnd, WM_NCHITTEST, WPARAM(0), lp) };
        if def.0 != HTCLIENT as isize {
            return def;
        }
        let mut pt = POINT { x: x_of(lp), y: y_of(lp) };
        unsafe {
            let _ = ScreenToClient(self.hwnd, &mut pt);
        }
        let border = resize_border(self.hwnd);
        if !unsafe { IsZoomed(self.hwnd).as_bool() } && pt.y < border {
            let (w, _) = window::client_size(self.hwnd);
            let corner = 2 * border;
            let ht = if pt.x < corner {
                HTTOPLEFT
            } else if pt.x >= w as i32 - corner {
                HTTOPRIGHT
            } else {
                HTTOP
            };
            return LRESULT(ht as isize);
        }
        let s = self.scale();
        let p = Point::new(self.surface.mirror_x(pt.x as f32 / s), pt.y as f32 / s);
        if p.y < lay::TITLE_H && self.menu.is_none() && self.hit(p) == Hit::None {
            LRESULT(HTCAPTION as isize)
        } else {
            def
        }
    }

    // ---- Keys ----

    fn key(&mut self, vk: VIRTUAL_KEY) -> bool {
        let ctrl = unsafe { GetKeyState(VK_CONTROL.0 as i32) } < 0;
        if vk == VK_ESCAPE {
            if self.menu.take().is_some() {
                self.invalidate();
            } else if self.view == View::Settings {
                self.go(View::List);
            } else if !self.field.edit.text().is_empty() {
                self.field.edit.set_text("");
                self.invalidate();
            }
            return true;
        }
        if let Some(f) = Some(self.focus).filter(|f| *f != Focus::None) {
            let hwnd = self.hwnd;
            let r = self.textbox(f).map(|b| b.key(hwnd, vk)).unwrap_or(TextInput::None);
            match r {
                TextInput::Submit => {
                    if f == Focus::Field {
                        self.activate(Hit::Add);
                    } else {
                        self.save_field(f);
                    }
                    return true;
                }
                TextInput::None => {}
                _ => {
                    self.caret_on = true;
                    self.invalidate();
                    return true;
                }
            }
            if f == Focus::Field && vk == VK_TAB && self.view == View::List {
                return true;
            }
        }
        if self.view != View::List {
            return false;
        }
        // The list.
        let rows = self.rows();
        let cur = self.selected.and_then(|id| rows.iter().position(|&i| self.items[i].id == id));
        match vk {
            VK_DOWN | VK_UP if !rows.is_empty() => {
                let n = rows.len();
                let next = match (cur, vk) {
                    (None, _) => 0,
                    (Some(c), VK_DOWN) => (c + 1).min(n - 1),
                    (Some(c), _) => c.saturating_sub(1),
                };
                self.selected = Some(self.items[rows[next]].id);
                self.focus = Focus::None;
                let r = lay::row_rect(self.frame.body, next, self.scroll);
                if r.y < self.frame.body.y {
                    self.scroll -= self.frame.body.y - r.y;
                } else if r.bottom() > self.frame.body.bottom() {
                    self.scroll += r.bottom() - self.frame.body.bottom();
                }
                self.clamp_scroll();
                wex_win::uia::focus_changed(self.hwnd, crate::access::row_id(next));
                self.invalidate();
                true
            }
            VK_SPACE | VK_RETURN if self.focus == Focus::None => {
                if let Some(d) = self.selected.and_then(|id| self.engine.get(id)) {
                    let cmd = if vk == VK_RETURN && d.state == State::Done { Cmd::Open } else { Self::row_buttons(&d)[0].2 };
                    self.run(cmd, d.id);
                }
                true
            }
            VK_DELETE if self.focus == Focus::None => {
                if let Some(id) = self.selected {
                    self.run(Cmd::Remove, id);
                }
                true
            }
            _ if ctrl && vk.0 == b'V' as u16 && self.focus == Focus::None => {
                let t = wex_win::clipboard::get_text(self.hwnd).unwrap_or_default();
                self.add_text(&t, Origin::Pasted);
                true
            }
            _ if ctrl && vk.0 == b'L' as u16 => {
                self.set_focus(Focus::Field);
                true
            }
            _ => false,
        }
    }

    fn char(&mut self, unit: u16) {
        let f = self.focus;
        if let Some(b) = self.textbox(f) {
            if b.char(unit) != TextInput::None {
                self.caret_on = true;
                self.invalidate();
            }
        }
    }

    fn copydata(&mut self, cds: &COPYDATASTRUCT) -> LRESULT {
        let bytes = if cds.lpData.is_null() || cds.cbData == 0 {
            Vec::new()
        } else {
            unsafe { std::slice::from_raw_parts(cds.lpData as *const u8, cds.cbData as usize) }.to_vec()
        };
        match cds.dwData {
            COPY_ADD => {
                let Ok(m) = serde_json::from_slice::<AddMsg>(&bytes) else { return LRESULT(0) };
                let ok = self.add(&m).is_some();
                if m.origin != Origin::Browser {
                    self.show();
                }
                LRESULT(ok as isize)
            }
            COPY_SHOW => {
                self.show();
                LRESULT(1)
            }
            // From the island's buttons.
            dl::COPYDATA_PAUSE_ALL => {
                self.engine.pause_all();
                self.tick();
                LRESULT(1)
            }
            dl::COPYDATA_RESUME_ALL => {
                self.engine.resume_all();
                self.tick();
                LRESULT(1)
            }
            _ => LRESULT(0),
        }
    }

    pub fn show(&self) {
        unsafe {
            if IsIconic(self.hwnd).as_bool() {
                let _ = ShowWindow(self.hwnd, SW_RESTORE);
            } else {
                let _ = ShowWindow(self.hwnd, SW_SHOW);
            }
            let _ = SetForegroundWindow(self.hwnd);
        }
    }

    pub fn message(&mut self, msg: u32, wp: WPARAM, lp: LPARAM) -> Option<LRESULT> {
        if msg == WM_NCHITTEST {
            return Some(self.nc_hit(lp));
        }
        let scale = self.scale();
        let pt = Point::new(self.surface.mirror_x(x_of(lp) as f32 / scale), y_of(lp) as f32 / scale);
        match msg {
            WM_PAINT => crate::paint::paint(self),
            WM_ENGINE => self.engine_events(),
            WM_COPYDATA => {
                let cds = unsafe { &*(lp.0 as *const COPYDATASTRUCT) };
                return Some(self.copydata(cds));
            }
            WM_SIZE => {
                let (w, h) = (loword(WPARAM(lp.0 as usize)), (lp.0 as u32 >> 16) & 0xFFFF);
                if w > 0 && h > 0 {
                    let _ = self.surface.resize(w, h, window::dpi_of_window(self.hwnd));
                    self.relayout();
                    crate::paint::paint(self);
                }
            }
            WM_DPICHANGED => {
                let r = unsafe { &*(lp.0 as *const RECT) };
                unsafe {
                    let _ = SetWindowPos(self.hwnd, None, r.left, r.top, r.right - r.left, r.bottom - r.top, SWP_NOZORDER | SWP_NOACTIVATE);
                }
                let (w, h) = window::client_size(self.hwnd);
                let _ = self.surface.resize(w, h, window::dpi_of_window(self.hwnd));
                self.icons.clear();
                self.relayout();
                self.invalidate();
            }
            WM_GETMINMAXINFO => {
                let mmi = unsafe { &mut *(lp.0 as *mut MINMAXINFO) };
                mmi.ptMinTrackSize = POINT { x: (560.0 * scale) as i32, y: (420.0 * scale) as i32 };
            }
            WM_ACTIVATE => {
                self.focused = loword(wp) != WA_INACTIVE;
                self.invalidate();
                return None;
            }
            WM_SETTINGCHANGE | WM_THEMECHANGED | WM_SYSCOLORCHANGE | WM_DWMCOLORIZATIONCOLORCHANGED => {
                self.theme_changed();
                return None;
            }
            WM_TIMER => match wp.0 {
                TIMER_TICK => self.tick(),
                TIMER_CARET if self.focus != Focus::None => {
                    self.caret_on = !self.caret_on;
                    self.invalidate();
                }
                _ => {}
            },
            WM_MOUSEMOVE => {
                let h = self.hit(pt);
                if let Some(m) = self.menu.as_mut() {
                    m.hover = if let Hit::Menu(i) = h { Some(i) } else { None };
                }
                let gfx = self.gfx.clone();
                let f = self.focus;
                if let Some(b) = self.textbox(f) {
                    if b.is_dragging() {
                        b.mouse_move(&gfx, pt);
                    }
                }
                if h != self.hover {
                    self.hover = h;
                    unsafe {
                        let mut tme = TRACKMOUSEEVENT {
                            cbSize: std::mem::size_of::<TRACKMOUSEEVENT>() as u32,
                            dwFlags: TME_LEAVE,
                            hwndTrack: self.hwnd,
                            dwHoverTime: 0,
                        };
                        let _ = TrackMouseEvent(&mut tme);
                    }
                }
                self.invalidate();
            }
            WM_MOUSELEAVE => {
                self.hover = Hit::None;
                self.invalidate();
            }
            WM_SETCURSOR => {
                if loword(WPARAM(lp.0 as usize)) != HTCLIENT {
                    return None;
                }
                let ibeam = matches!(self.hover, Hit::Field | Hit::Control(0) | Hit::Control(4) | Hit::Control(6));
                unsafe {
                    if let Ok(c) = LoadCursorW(None, if ibeam { IDC_IBEAM } else { IDC_ARROW }) {
                        SetCursor(Some(c));
                    }
                }
                return Some(LRESULT(1));
            }
            WM_LBUTTONDOWN | WM_LBUTTONDBLCLK => {
                unsafe {
                    SetCapture(self.hwnd);
                }
                let h = self.hit(pt);
                self.press_hit(h, pt, msg == WM_LBUTTONDBLCLK);
            }
            WM_LBUTTONUP => {
                unsafe {
                    let _ = ReleaseCapture();
                }
                let f = self.focus;
                if let Some(b) = self.textbox(f) {
                    b.mouse_up();
                }
                let h = self.hit(pt);
                if self.press.take() == Some(h) {
                    self.activate(h);
                }
                self.invalidate();
            }
            WM_RBUTTONUP => {
                if let Hit::Row(i) | Hit::RowButton(i, _) = self.hit(pt) {
                    self.open_menu(i, pt);
                }
            }
            WM_MOUSEWHEEL => {
                let delta = (wp.0 >> 16) as u16 as i16 as f32 / 120.0;
                self.menu = None;
                match self.view {
                    View::List => self.scroll -= delta * 3.0 * (lay::ROW_H + lay::ROW_GAP) / 2.0,
                    View::Settings => self.settings_scroll -= delta * 60.0,
                }
                self.clamp_scroll();
                self.invalidate();
            }
            WM_KEYDOWN | WM_SYSKEYDOWN => {
                if !self.key(VIRTUAL_KEY(wp.0 as u16)) {
                    return None;
                }
            }
            WM_CHAR => self.char(wp.0 as u16),
            WM_CLOSE => {
                self.engine.save();
                window::destroy_at_once(self.hwnd);
            }
            WM_DESTROY => {
                // Downloads stop with the window; their parts are kept.
                self.engine.stop_all();
                self.engine.save();
                shellmsg::progress(&dl::Progress { hwnd: self.hwnd.0 as u64, ..Default::default() });
                wex_win::uia::forget(self.hwnd);
                unsafe { PostQuitMessage(0) };
            }
            wex_win::uia::WM_WEX_UIA => {
                for (_, id, action) in wex_win::uia::take_actions() {
                    crate::access::act(self, id, action);
                }
            }
            _ => return None,
        }
        Some(LRESULT(0))
    }
}

fn shell_open(path: &str) {
    use windows::Win32::UI::Shell::ShellExecuteW;
    let p = wide(path);
    let verb = wide("open");
    unsafe {
        ShellExecuteW(None, PCWSTR(verb.as_ptr()), PCWSTR(p.as_ptr()), PCWSTR::null(), PCWSTR::null(), SW_SHOWNORMAL);
    }
}

fn backdrop(cfg: &Config) -> wex_core::config::Backdrop {
    if cfg.theme.high_contrast || cfg.theme.solid || cfg.theme.wallpaper_glass {
        wex_core::config::Backdrop::None
    } else {
        cfg.files.backdrop
    }
}

fn resize_border(hwnd: HWND) -> i32 {
    let dpi = window::dpi_of_window(hwnd);
    unsafe { GetSystemMetricsForDpi(SM_CYSIZEFRAME, dpi) + GetSystemMetricsForDpi(SM_CXPADDEDBORDER, dpi) }
}

/// No frame: the client fills the window (the resize border stays).
fn nc_calc_size(hwnd: HWND, wp: WPARAM, lp: LPARAM) -> Option<LRESULT> {
    if lp.0 == 0 {
        return None;
    }
    unsafe {
        let rect = if wp.0 == 0 { &mut *(lp.0 as *mut RECT) } else { &mut (*(lp.0 as *mut NCCALCSIZE_PARAMS)).rgrc[0] };
        let top = rect.top;
        let r = DefWindowProcW(hwnd, WM_NCCALCSIZE, wp, lp);
        let rect = if wp.0 == 0 { &mut *(lp.0 as *mut RECT) } else { &mut (*(lp.0 as *mut NCCALCSIZE_PARAMS)).rgrc[0] };
        rect.top = top;
        if IsZoomed(hwnd).as_bool() {
            rect.top += resize_border(hwnd);
        }
        Some(if wp.0 == 0 { LRESULT(0) } else { r })
    }
}

unsafe extern "system" fn wndproc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    if msg == WM_NCCALCSIZE {
        if let Some(r) = nc_calc_size(hwnd, wp, lp) {
            return r;
        }
    }
    if msg == WM_GETOBJECT {
        if let Some(r) = wex_win::uia::on_getobject(hwnd, wp, lp) {
            return r;
        }
    }
    if msg == wex_win::uia::WM_WEX_UIA_CALL {
        return wex_win::uia::on_call(lp);
    }
    let r = with(|a| if a.hwnd == hwnd { a.message(msg, wp, lp) } else { None }).flatten();
    window::run_deferred();
    match r {
        Some(v) => v,
        None => unsafe { DefWindowProcW(hwnd, msg, wp, lp) },
    }
}

/// The running copy's window.
pub fn existing() -> Option<HWND> {
    let c = wide(CLASS);
    unsafe { FindWindowW(PCWSTR(c.as_ptr()), PCWSTR::null()).ok().filter(|h| !h.is_invalid()) }
}

/// Hand `data` to a window as `WM_COPYDATA` `kind`; whether it said yes.
pub fn send(to: HWND, kind: usize, data: &[u8]) -> bool {
    let cds = COPYDATASTRUCT { dwData: kind, cbData: data.len() as u32, lpData: data.as_ptr() as *mut _ };
    unsafe {
        let mut res = 0usize;
        SendMessageTimeoutW(to, WM_COPYDATA, WPARAM(0), LPARAM(&cds as *const _ as isize), SMTO_ABORTIFHUNG, 5000, Some(&mut res)).0 != 0
            && res == 1
    }
}

/// Hand a download to the running app, starting it (hidden, for the
/// browser) when it isn't running. Whether it took it.
pub fn deliver(m: &AddMsg) -> bool {
    let json = serde_json::to_vec(m).unwrap_or_default();
    if let Some(h) = existing() {
        return send(h, COPY_ADD, &json);
    }
    let Ok(me) = std::env::current_exe() else { return false };
    let mut cmd = std::process::Command::new(me);
    if m.origin == Origin::Browser {
        cmd.arg("--background");
    }
    if cmd.spawn().is_err() {
        return false;
    }
    let t = std::time::Instant::now();
    while t.elapsed() < std::time::Duration::from_secs(10) {
        if let Some(h) = existing() {
            // Give it a moment to finish starting.
            std::thread::sleep(std::time::Duration::from_millis(200));
            return send(h, COPY_ADD, &json);
        }
        std::thread::sleep(std::time::Duration::from_millis(100));
    }
    false
}

/// The policy from the config file as saved now (for the native host,
/// which has no window).
pub fn host_settings(cfg: &Config) -> (bool, String, Policy) {
    (cfg.downloads.browser, cfg.downloads.exclude.clone(), cfg.downloads.policy())
}
