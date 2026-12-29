//! The window: its state, the latest numbers, and what the mouse and the
//! keyboard do. Drawing is in `paint`.

use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::rc::Rc;
use wex_core::i18n::{tr, tr_fmt, tx};

use windows::core::PCWSTR;
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows::Win32::Graphics::Direct2D::ID2D1Bitmap1;
use windows::Win32::Graphics::Gdi::ScreenToClient;
use windows::Win32::UI::HiDpi::GetSystemMetricsForDpi;
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::WindowsAndMessaging::*;

use wex_core::config::{Config, Theme};
use wex_core::geom::PxRect;
use wex_core::motion::{Easing, Tweens};
use wex_core::taskmgr::{self as tm, Device, Frame, Page, Series, Speed};
use wex_core::{Point, Rect};
use wex_win::gfx::{Gfx, Surface, TextStyle};
use wex_win::textbox::{TextBox, TextInput};
use wex_win::util::{loword, x_of, y_of, WM_MOUSELEAVE};
use wex_win::window::{self, CreateSpec};

use crate::sys::{self, startup::StartupApp, Sampler, Tick};
use crate::tables::{self, Item, Table};
use crate::theme;

pub const CLASS: &str = "WexTaskManager";
const TIMER_CARET: usize = 1;
const TIMER_ANIM: usize = 2;
/// The rail's pill (a tween key).
pub const RAIL_PILL: u32 = 1;

/// What the panel shows.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum View {
    Page(Page),
    Settings,
}

/// What is under the mouse.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Hit {
    #[default]
    None,
    Nav(usize),
    Settings,
    Search,
    SearchClear,
    /// Run new task, the page's action.
    Action(usize),
    Elevate,
    Caption(usize),
    Header(usize),
    Row(usize),
    Expander(usize),
    Device(usize),
    /// The CPU graph's overall / cores switch.
    CpuMode(usize),
    /// A settings choice: (setting, option).
    Choice(usize, usize),
    Menu(usize),
    Dialog(DialogHit),
    SnackAction,
    Body,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DialogHit {
    Field,
    Check(usize),
    Button(usize),
    Outside,
}

/// Where the keyboard is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Focus {
    #[default]
    Page,
    Search,
    Dialog,
}

/// A menu item's command.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Cmd {
    SwitchTo,
    EndTask,
    EndTree,
    Restart,
    Priority,
    SetPriority(u32),
    Affinity,
    OpenLocation,
    Properties,
    GoToDetails,
    GoToServices,
    Expand,
    ServiceStart,
    ServiceStop,
    ServiceRestart,
    OpenServices,
    Enable,
    Disable,
    Disconnect,
    SignOut,
    Copy,
}

pub struct MenuEntry {
    pub label: String,
    pub cmd: Option<Cmd>,
    pub enabled: bool,
    pub checked: bool,
}

pub struct Menu {
    pub items: Vec<MenuEntry>,
    pub rect: Rect,
    pub hover: Option<usize>,
    pub item: Item,
}

pub const MENU_ROW: f32 = 36.0;
pub const MENU_SEP: f32 = 9.0;

impl Menu {
    pub fn row_rect(&self, i: usize) -> Rect {
        let mut y = self.rect.y + 6.0;
        for (k, e) in self.items.iter().enumerate() {
            let h = if e.cmd.is_none() && e.label.is_empty() { MENU_SEP } else { MENU_ROW };
            if k == i {
                return Rect::new(self.rect.x + 6.0, y, self.rect.w - 12.0, h);
            }
            y += h;
        }
        Rect::default()
    }
}

/// A sheet over the window.
pub struct Dialog {
    pub kind: DialogKind,
    pub title: String,
    pub body: String,
    pub field: Option<TextBox>,
    /// (label, on).
    pub checks: Vec<(String, bool)>,
    pub buttons: Vec<String>,
    pub error: String,
}

#[derive(Debug, Clone, PartialEq)]
pub enum DialogKind {
    Run,
    /// Confirm a command on an item.
    Confirm(Cmd, Item),
    Affinity(u32),
}

/// A message at the foot of the window, with an action.
pub struct Snack {
    pub text: String,
    /// "Run as administrator" when that would help.
    pub elevate: bool,
    pub until: f64,
}

#[derive(Default)]
pub struct History {
    pub cpu: Series,
    pub cores: Vec<Series>,
    pub mem: Series,
    /// By counter instance: (active, read, write).
    pub disks: HashMap<String, (Series, Series, Series)>,
    /// By interface: (sent, received).
    pub nets: HashMap<u32, (Series, Series)>,
    /// By adapter LUID.
    pub gpus: HashMap<String, Series>,
}

impl History {
    fn push(&mut self, t: &Tick) {
        self.cpu.push(t.cpu as f64);
        self.cores.resize_with(t.cores.len(), Series::default);
        for (s, v) in self.cores.iter_mut().zip(&t.cores) {
            s.push(*v as f64);
        }
        self.mem.push(if t.mem.total > 0 { t.mem.used() as f64 / t.mem.total as f64 } else { 0.0 });
        for d in &t.disks {
            let e = self.disks.entry(d.instance.clone()).or_default();
            e.0.push(d.active as f64);
            e.1.push(d.read);
            e.2.push(d.write);
        }
        for n in &t.nets {
            let e = self.nets.entry(n.index).or_default();
            e.0.push(n.sent);
            e.1.push(n.received);
        }
        for g in &t.gpus {
            self.gpus.entry(g.luid.clone()).or_default().push(g.util as f64);
        }
    }
}

#[derive(Debug, Clone, Copy, Default)]
pub struct Stats {
    pub ticks: u32,
    pub paints: u32,
    pub last_paint_ms: f64,
}

pub struct App {
    pub hwnd: HWND,
    pub surface: Surface,
    pub gfx: Rc<Gfx>,
    pub cfg_path: Option<PathBuf>,
    pub raw: Config,
    pub cfg: Config,
    pub theme: Theme,
    pub frame: Frame,
    pub view: View,
    pub elevated: bool,
    pub sampler: Sampler,
    pub tick: Option<Tick>,
    pub history: History,
    pub groups: Vec<tm::Group>,
    pub table: Table,
    pub sort: HashMap<Page, (usize, bool)>,
    pub expanded: HashSet<(u32, u64)>,
    pub selected: HashMap<Page, Item>,
    pub scroll: HashMap<Page, f32>,
    pub device: Device,
    pub hover: Hit,
    pub press: Option<Hit>,
    pub search: TextBox,
    pub focus: Focus,
    pub focused: bool,
    pub caret_on: bool,
    pub menu: Option<Menu>,
    pub dialog: Option<Dialog>,
    pub snack: Option<Snack>,
    pub startup: Vec<StartupApp>,
    pub icons: HashMap<String, Option<ID2D1Bitmap1>>,
    pub cpu: sys::perf::CpuInfo,
    pub speed: Speed,
    pub on_top: bool,
    pub by_type: bool,
    pub cores_graph: bool,
    pub tweens: Tweens,
    pub animations: bool,
    pub stats: Stats,
}

thread_local! {
    pub static APP: RefCell<Option<App>> = const { RefCell::new(None) };
}

/// Run `f` on the app, unless it is already borrowed further up the stack.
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
    pub page: Option<Page>,
    pub config: Option<PathBuf>,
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
        let (w, h) = (((1120.0 * scale) as i32).min(mon.work.width() - 40), ((740.0 * scale) as i32).min(mon.work.height() - 40));
        let left = mon.work.left + (mon.work.width() - w) / 2;
        let top = mon.work.top + (mon.work.height() - h) / 2;
        let on_top = raw.taskmgr.always_on_top;
        let mut ex = WS_EX_APPWINDOW | WS_EX_NOREDIRECTIONBITMAP;
        if on_top {
            ex |= WS_EX_TOPMOST;
        }
        let hwnd = window::create_window(&CreateSpec {
            class: CLASS,
            title: tr("Task Manager"),
            style: WS_OVERLAPPEDWINDOW,
            ex_style: ex,
            rect: PxRect::new(left, top, left + w, top + h),
            owner: None,
        })
        .map_err(|e| e.to_string())?;
        unsafe {
            let _ = SetWindowPos(hwnd, None, 0, 0, 0, 0, SWP_FRAMECHANGED | SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE);
        }
        let (cw, ch) = window::client_size(hwnd);
        let mut surface = Surface::new(&gfx, hwnd, cw, ch, window::dpi_of_window(hwnd)).map_err(|e| e.to_string())?;
        surface.set_label("taskmgr");
        // Right to left (Arabic, or the setting): the whole window mirrored.
        surface.set_mirror(cfg.theme.rtl);
        wex_win::backdrop::apply_window(hwnd, backdrop(&cfg), th.tokens.dark);
        let speed = Speed::parse(&raw.taskmgr.update_speed);
        let page = opts.page.unwrap_or_else(|| Page::parse(&raw.taskmgr.start_page));
        let mut search = TextBox::new(text(&th, th.font_size + 0.5));
        search.placeholder = tr("Search by name, publisher or PID").into();
        search.a11y = Some((hwnd, crate::access::SEARCH));
        let elevated = sys::is_elevated();
        let animations = wex_core::access::animations(&raw, &wex_win::access::system());
        let app = App {
            hwnd,
            surface,
            gfx,
            cfg_path: opts.config.clone(),
            by_type: raw.taskmgr.group_by_type,
            cores_graph: raw.taskmgr.cpu_graph.eq_ignore_ascii_case("cores"),
            raw,
            cfg,
            theme: th,
            frame: Frame::default(),
            view: View::Page(page),
            elevated,
            sampler: Sampler::start(hwnd, speed.interval_ms()),
            tick: None,
            history: History::default(),
            groups: Vec::new(),
            table: Table::default(),
            sort: HashMap::new(),
            expanded: HashSet::new(),
            selected: HashMap::new(),
            scroll: HashMap::new(),
            device: Device::Cpu,
            hover: Hit::None,
            press: None,
            search,
            focus: Focus::Page,
            focused: true,
            caret_on: true,
            menu: None,
            dialog: None,
            snack: None,
            startup: Vec::new(),
            icons: HashMap::new(),
            cpu: sys::perf::cpu_info(),
            speed,
            on_top,
            tweens: Tweens::default(),
            animations,
            stats: Stats::default(),
        };
        APP.with(|a| *a.borrow_mut() = Some(app));
        with(|a| {
            a.relayout();
            if a.page() == Some(Page::Startup) {
                a.load_startup();
            }
        });
        wex_win::uia::set_source(crate::access::tree);
        // Drawn before it shows: DWM opens it with its content.
        with(crate::paint::paint);
        window::show_drawn(hwnd, SW_SHOWNORMAL);
        unsafe {
            let _ = SetForegroundWindow(hwnd);
        }
        Ok(hwnd)
    }

    pub fn page(&self) -> Option<Page> {
        match self.view {
            View::Page(p) => Some(p),
            View::Settings => None,
        }
    }

    pub fn scale(&self) -> f32 {
        self.surface.scale()
    }

    pub fn relayout(&mut self) {
        let (w, h) = self.surface.size_dip();
        self.frame = tm::frame(w, h, self.elevated);
        self.clamp_scroll();
    }

    pub fn row_h(&self) -> f32 {
        tm::ROW
    }

    pub fn scroll(&self) -> f32 {
        self.page().and_then(|p| self.scroll.get(&p).copied()).unwrap_or(0.0)
    }

    pub fn max_scroll(&self) -> f32 {
        (self.table.rows.len() as f32 * self.row_h() - self.frame.body.h).max(0.0)
    }

    pub fn clamp_scroll(&mut self) {
        let max = self.max_scroll();
        if let Some(p) = self.page() {
            let s = self.scroll.entry(p).or_insert(0.0);
            *s = s.clamp(0.0, max);
        }
    }

    pub fn set_scroll(&mut self, v: f32) {
        if let Some(p) = self.page() {
            self.scroll.insert(p, v);
            self.clamp_scroll();
        }
    }

    pub fn sort_of(&self, p: Page) -> (usize, bool) {
        self.sort.get(&p).copied().unwrap_or(match p {
            // CPU first, busiest at the top, as Windows does on Details? No: by name.
            Page::Processes | Page::Details | Page::Services | Page::Startup | Page::Users | Page::Performance => (0, false),
        })
    }

    /// Build the current page's table again (new numbers, a new sort...).
    pub fn rebuild(&mut self) {
        let Some(page) = self.page() else { return };
        let Some(t) = &self.tick else {
            if page == Page::Startup {
                let empty = HashSet::new();
                let i = tables::Inputs {
                    query: self.search.edit.text(),
                    sort: self.sort_of(page),
                    expanded: &empty,
                    by_type: self.by_type,
                    startup: &self.startup,
                };
                self.table = tables::startup(&i);
            }
            return;
        };
        let q = self.search.edit.text();
        let i =
            tables::Inputs { query: q, sort: self.sort_of(page), expanded: &self.expanded, by_type: self.by_type, startup: &self.startup };
        self.table = tables::build(page, t, &self.groups, &i).unwrap_or_default();
        self.clamp_scroll();
    }

    pub fn on_tick(&mut self) {
        let Some(t) = self.sampler.take() else { return };
        self.stats.ticks += 1;
        self.history.push(&t);
        self.groups = tables::groups(&t);
        // Forget what is gone.
        let live: HashSet<(u32, u64)> = t.sample.procs.iter().map(|p| (p.pid, p.created)).collect();
        self.expanded.retain(|k| live.contains(k));
        self.tick = Some(t);
        self.rebuild();
        self.invalidate();
    }

    pub fn invalidate(&self) {
        unsafe {
            let _ = windows::Win32::Graphics::Gdi::InvalidateRect(Some(self.hwnd), None, false);
        }
    }

    pub fn icon(&mut self, path: &str) -> Option<ID2D1Bitmap1> {
        if path.is_empty() {
            return None;
        }
        if let Some(b) = self.icons.get(path) {
            return b.clone();
        }
        let px = (16.0 * self.scale()).round() as u32;
        let b = wex_win::icons::file_icon(&self.gfx, path, px.max(16));
        self.icons.insert(path.to_string(), b.clone());
        b
    }

    pub fn load_startup(&mut self) {
        self.startup = sys::startup::list();
        self.rebuild();
    }

    // ---- Pages ----

    pub fn go(&mut self, view: View) {
        if self.view == view {
            return;
        }
        let from = self.nav_index(self.view) as f32;
        let to = self.nav_index(view) as f32;
        let secs = if self.animations { 0.3 } else { 0.0 };
        self.tweens.toward(RAIL_PILL, now(), from, to, secs, Easing::SPRING_FAST);
        self.view = view;
        self.menu = None;
        if view == View::Page(Page::Startup) {
            self.load_startup();
        }
        self.rebuild();
        wex_win::uia::structure_changed(self.hwnd);
        self.start_anim();
        self.invalidate();
    }

    pub fn nav_index(&self, v: View) -> usize {
        match v {
            View::Page(p) => Page::ALL.iter().position(|q| *q == p).unwrap_or(0),
            View::Settings => Page::ALL.len(),
        }
    }

    pub fn start_anim(&self) {
        unsafe {
            SetTimer(Some(self.hwnd), TIMER_ANIM, 15, None);
        }
    }

    // ---- Selection ----

    pub fn selected_item(&self) -> Option<Item> {
        self.page().and_then(|p| self.selected.get(&p).cloned())
    }

    pub fn selected_row(&self) -> Option<usize> {
        let s = self.selected_item()?;
        self.table.rows.iter().position(|r| r.item == s)
    }

    pub fn select_row(&mut self, i: usize) {
        let Some(p) = self.page() else { return };
        let Some(r) = self.table.rows.get(i) else { return };
        if matches!(r.item, Item::Section(_)) {
            return;
        }
        self.selected.insert(p, r.item.clone());
        // Keep it in view.
        let y = i as f32 * self.row_h();
        let s = self.scroll();
        if y < s {
            self.set_scroll(y);
        } else if y + self.row_h() > s + self.frame.body.h {
            self.set_scroll(y + self.row_h() - self.frame.body.h);
        }
        wex_win::uia::focus_changed(self.hwnd, crate::access::row_id(i));
        self.invalidate();
    }

    /// The processes a selected item stands for (a group's every member).
    pub fn pids_of(&self, item: &Item) -> Vec<u32> {
        let Some(t) = &self.tick else { return Vec::new() };
        match item {
            Item::Group { pid, created } => self
                .groups
                .iter()
                .find(|g| g.key(&t.stats) == (*pid, *created))
                .map(|g| g.members.iter().map(|&i| t.stats[i].p.pid).collect())
                .unwrap_or_default(),
            Item::Proc { pid, .. } => vec![*pid],
            _ => Vec::new(),
        }
    }

    pub fn root_pid(&self, item: &Item) -> Option<u32> {
        match item {
            Item::Group { pid, .. } | Item::Proc { pid, .. } => Some(*pid),
            Item::Service(name) => self.tick.as_ref()?.services.iter().find(|s| &s.name == name).map(|s| s.pid).filter(|p| *p != 0),
            _ => None,
        }
    }

    pub fn path_of(&self, item: &Item) -> String {
        match item {
            Item::Group { pid, created } | Item::Proc { pid, created } => {
                self.tick.as_ref().and_then(|t| t.info.get(&(*pid, *created))).map(|i| i.path.clone()).unwrap_or_default()
            }
            Item::Startup(..) => self.startup_app(item).map(|a| a.program.clone()).unwrap_or_default(),
            _ => String::new(),
        }
    }

    pub fn startup_app(&self, item: &Item) -> Option<&StartupApp> {
        let Item::Startup(src, name) = item else { return None };
        self.startup.iter().find(|a| &a.name == name && a.source.map(tm::source_label).unwrap_or("") == src)
    }

    fn name_of(&self, item: &Item) -> String {
        self.table.rows.iter().find(|r| &r.item == item).and_then(|r| r.cells.first()).map(|c| c.text.clone()).unwrap_or_default()
    }

    // ---- Commands ----

    pub fn main_action(&self) -> Option<(&'static str, Cmd)> {
        let page = self.page()?;
        let sel = self.selected_item();
        match page {
            Page::Processes | Page::Details => Some((tx("End task"), Cmd::EndTask)),
            Page::Services => {
                let running = sel.as_ref().and_then(|i| match i {
                    Item::Service(n) => self.tick.as_ref()?.services.iter().find(|s| &s.name == n).map(|s| s.running),
                    _ => None,
                });
                Some(if running == Some(true) { (tx("Stop"), Cmd::ServiceStop) } else { (tx("Start"), Cmd::ServiceStart) })
            }
            Page::Startup => {
                let on = sel.as_ref().and_then(|i| self.startup_app(i)).map(|a| a.enabled);
                Some(if on == Some(false) { (tx("Enable"), Cmd::Enable) } else { (tx("Disable"), Cmd::Disable) })
            }
            Page::Users => Some((tx("Sign out"), Cmd::SignOut)),
            Page::Performance => None,
        }
    }

    pub fn error(&mut self, text: impl Into<String>, elevate: bool) {
        let text = text.into();
        crate::log(&format!("error: {text}"));
        self.snack = Some(Snack { text, elevate: elevate && !self.elevated, until: now() + 8.0 });
        self.start_anim();
        self.invalidate();
    }

    fn done(&mut self) {
        self.sampler.now();
    }

    pub fn run_cmd(&mut self, cmd: Cmd, item: Item) {
        crate::log(&format!("command {cmd:?} on {item:?}"));
        match cmd {
            Cmd::SwitchTo => {
                if let Some(w) = self.root_pid(&item).and_then(|p| self.tick.as_ref()?.windows.get(&p).map(|w| w.hwnd)) {
                    sys::procs::switch_to(HWND(w as *mut _));
                }
            }
            Cmd::EndTask => {
                let pids = self.pids_of(&item);
                if pids.is_empty() {
                    return;
                }
                // Ending part of Windows asks first.
                let windows_part = matches!(&item, Item::Group { pid, created } if self.groups.iter().any(|g| g.root == *pid && g.section == tm::Section::Windows && self.tick.as_ref().is_some_and(|t| g.key(&t.stats) == (*pid, *created))));
                if windows_part && !matches!(self.dialog.as_ref().map(|d| &d.kind), Some(DialogKind::Confirm(..))) {
                    let name = self.name_of(&item);
                    self.confirm(
                        cmd,
                        item,
                        &tr_fmt("End {name}?", &[("name", &name)]),
                        tr("This is part of Windows. Ending it can make Windows unstable or shut it down, and unsaved work may be lost."),
                        tr("End process"),
                    );
                    return;
                }
                // An app's window is asked to close first? Task Manager ends it at once.
                let mut failed = None;
                for p in pids {
                    if let Err(e) = sys::end_process(p) {
                        failed.get_or_insert(e);
                    }
                }
                if let Some(e) = failed {
                    self.error(tr_fmt("Couldn't end it: {error}", &[("error", &sys::describe(&e))]), sys::access_denied(&e));
                }
                self.done();
            }
            Cmd::EndTree => {
                if !matches!(self.dialog.as_ref().map(|d| &d.kind), Some(DialogKind::Confirm(..))) {
                    let name = self.name_of(&item);
                    self.confirm(
                        cmd,
                        item,
                        &tr_fmt("End {name} and what it started?", &[("name", &name)]),
                        tr("Every process it started ends too. Unsaved work in them is lost."),
                        tr("End process tree"),
                    );
                    return;
                }
                let Some(pid) = self.root_pid(&item) else { return };
                let all = self.tick.as_ref().map(|t| t.sample.procs.clone()).unwrap_or_default();
                if let Err(e) = sys::end_tree(pid, &all) {
                    self.error(tr_fmt("Couldn't end it: {error}", &[("error", &sys::describe(&e))]), sys::access_denied(&e));
                }
                self.done();
            }
            Cmd::Restart => {
                let all = self.tick.as_ref().map(|t| t.sample.procs.clone()).unwrap_or_default();
                if let Err(e) = sys::restart_shell(&all) {
                    self.error(tr_fmt("Couldn't restart it: {error}", &[("error", &e)]), false);
                }
                self.done();
            }
            Cmd::Priority => self.priority_menu(item),
            Cmd::SetPriority(c) => {
                let Some(pid) = self.root_pid(&item) else { return };
                if let Err(e) = sys::set_priority(pid, windows::Win32::System::Threading::PROCESS_CREATION_FLAGS(c)) {
                    self.error(tr_fmt("Couldn't change its priority: {error}", &[("error", &sys::describe(&e))]), sys::access_denied(&e));
                }
            }
            Cmd::Affinity => {
                let Some(pid) = self.root_pid(&item) else { return };
                match sys::affinity(pid) {
                    Some((mask, system)) => self.affinity_dialog(pid, mask, system),
                    None => self.error(tr("Couldn't read which processors it may use (try as administrator)."), true),
                }
            }
            Cmd::OpenLocation => {
                let p = self.path_of(&item);
                if p.is_empty() {
                    self.error(tr("Its file's location isn't known."), true);
                } else {
                    sys::open_location(&p);
                }
            }
            Cmd::Properties => {
                let p = self.path_of(&item);
                if !p.is_empty() {
                    sys::properties(self.hwnd, &p);
                }
            }
            Cmd::GoToDetails => {
                if let Some(pid) = self.root_pid(&item) {
                    let created =
                        self.tick.as_ref().and_then(|t| t.sample.procs.iter().find(|p| p.pid == pid).map(|p| p.created)).unwrap_or(0);
                    self.go(View::Page(Page::Details));
                    self.selected.insert(Page::Details, Item::Proc { pid, created });
                    if let Some(i) = self.selected_row() {
                        self.select_row(i);
                    }
                }
            }
            Cmd::GoToServices => {
                if let Some(pid) = self.root_pid(&item) {
                    let name = self.tick.as_ref().and_then(|t| t.services.iter().find(|s| s.pid == pid).map(|s| s.name.clone()));
                    self.go(View::Page(Page::Services));
                    if let Some(n) = name {
                        self.selected.insert(Page::Services, Item::Service(n));
                        if let Some(i) = self.selected_row() {
                            self.select_row(i);
                        }
                    }
                }
            }
            Cmd::Expand => {
                if let Item::Group { pid, created } = item {
                    if !self.expanded.remove(&(pid, created)) {
                        self.expanded.insert((pid, created));
                    }
                    self.rebuild();
                }
            }
            Cmd::ServiceStart | Cmd::ServiceStop | Cmd::ServiceRestart => {
                let Item::Service(name) = item else { return };
                let r = match cmd {
                    Cmd::ServiceStart => sys::services::start(&name),
                    Cmd::ServiceStop => sys::services::stop(&name),
                    _ => sys::services::restart(&name),
                };
                match r {
                    Ok(()) => {}
                    Err(sys::services::Refused::NeedsAdmin) => {
                        self.error(tr_fmt("Only an administrator can change {name}.", &[("name", &name)]), true)
                    }
                    Err(sys::services::Refused::Other(e)) => {
                        self.error(tr_fmt("Couldn't change {name}: {error}", &[("name", &name), ("error", &e)]), false)
                    }
                }
                self.done();
            }
            Cmd::OpenServices => {
                let _ = sys::run(self.hwnd, "services.msc", false);
            }
            Cmd::Enable | Cmd::Disable => {
                let Some(app) = self.startup_app(&item).cloned() else { return };
                match sys::startup::set_enabled(&app, cmd == Cmd::Enable) {
                    Ok(()) => self.load_startup(),
                    Err(sys::services::Refused::NeedsAdmin) => {
                        self.error(format!("{} starts for everyone: only an administrator can change it.", app.title), true)
                    }
                    Err(sys::services::Refused::Other(e)) => self.error(tr_fmt("Couldn't change it: {error}", &[("error", &e)]), false),
                }
            }
            Cmd::Disconnect | Cmd::SignOut => {
                let Item::User(session) = item else { return };
                if !matches!(self.dialog.as_ref().map(|d| &d.kind), Some(DialogKind::Confirm(..))) {
                    let own = session == sys::users::own_session();
                    let (title, body, button) = if cmd == Cmd::SignOut && own {
                        (tr("Sign out?"), tr("This is you: your apps close, and unsaved work is lost."), tr("Sign out"))
                    } else if cmd == Cmd::SignOut {
                        (tr("Sign out this user?"), tr("Their apps close, and unsaved work is lost."), tr("Sign out"))
                    } else {
                        (tr("Disconnect this user?"), tr("Their apps keep running; they can sign in again to carry on."), tr("Disconnect"))
                    };
                    self.confirm(cmd, item, title, body, button);
                    return;
                }
                let r = if cmd == Cmd::SignOut { sys::users::sign_out(session) } else { sys::users::disconnect(session) };
                if let Err(e) = r {
                    self.error(tr_fmt("Couldn't do that: {error}", &[("error", &sys::describe(&e))]), sys::access_denied(&e));
                }
                self.done();
            }
            Cmd::Copy => {
                if let Some(r) = self.table.rows.iter().find(|r| r.item == item) {
                    let line = r.cells.iter().map(|c| c.text.as_str()).collect::<Vec<_>>().join("\t");
                    wex_win::clipboard::set_text(self.hwnd, &line);
                }
            }
        }
        self.invalidate();
    }

    fn confirm(&mut self, cmd: Cmd, item: Item, title: &str, body: &str, button: &str) {
        self.dialog = Some(Dialog {
            kind: DialogKind::Confirm(cmd, item),
            title: title.into(),
            body: body.into(),
            field: None,
            checks: Vec::new(),
            buttons: vec![tr("Cancel").into(), button.into()],
            error: String::new(),
        });
        self.focus = Focus::Dialog;
        self.menu = None;
    }

    pub fn run_dialog(&mut self) {
        let mut field = TextBox::new(text(&self.theme, self.theme.font_size + 1.0));
        field.placeholder = tr("Program, folder, document or website").into();
        self.dialog = Some(Dialog {
            kind: DialogKind::Run,
            title: tr("Run new task").into(),
            body: tr("Type the name of a program, folder, document or website, and Windows opens it.").into(),
            field: Some(field),
            checks: vec![(tr("Create this task as an administrator").into(), false)],
            buttons: vec![tr("Cancel").into(), tr("Run").into()],
            error: String::new(),
        });
        self.focus = Focus::Dialog;
        self.caret_on = true;
        self.menu = None;
        unsafe {
            SetTimer(Some(self.hwnd), TIMER_CARET, GetCaretBlinkTime().max(200), None);
        }
        self.invalidate();
    }

    fn affinity_dialog(&mut self, pid: u32, mask: usize, system: usize) {
        let n = (usize::BITS - system.leading_zeros()) as usize;
        let mut checks = vec![(tr("All processors").to_string(), mask & system == system)];
        checks.extend((0..n).map(|i| (format!("CPU {i}"), mask & (1 << i) != 0)));
        self.dialog = Some(Dialog {
            kind: DialogKind::Affinity(pid),
            title: tr("Processor affinity").into(),
            body: tr("Which processors may it run on?").into(),
            field: None,
            checks,
            buttons: vec!["Cancel".into(), "OK".into()],
            error: String::new(),
        });
        self.focus = Focus::Dialog;
        self.menu = None;
    }

    /// The dialog's buttons and checks.
    pub fn dialog_press(&mut self, h: DialogHit) {
        let Some(d) = self.dialog.as_mut() else { return };
        match h {
            DialogHit::Check(i) => {
                if let DialogKind::Affinity(_) = d.kind {
                    if i == 0 {
                        let on = !d.checks[0].1;
                        for c in &mut d.checks {
                            c.1 = on;
                        }
                    } else if let Some(c) = d.checks.get_mut(i) {
                        c.1 = !c.1;
                        let all = d.checks[1..].iter().all(|c| c.1);
                        d.checks[0].1 = all;
                    }
                } else if let Some(c) = d.checks.get_mut(i) {
                    c.1 = !c.1;
                }
            }
            DialogHit::Button(0) | DialogHit::Outside => self.close_dialog(),
            DialogHit::Button(_) => self.dialog_ok(),
            DialogHit::Field => self.focus = Focus::Dialog,
        }
        self.invalidate();
    }

    pub fn close_dialog(&mut self) {
        self.dialog = None;
        self.focus = Focus::Page;
        unsafe {
            let _ = KillTimer(Some(self.hwnd), TIMER_CARET);
        }
    }

    pub fn dialog_ok(&mut self) {
        let Some(d) = self.dialog.as_ref() else { return };
        match d.kind.clone() {
            DialogKind::Run => {
                let what = d.field.as_ref().map(|f| f.edit.text().to_string()).unwrap_or_default();
                let admin = d.checks.first().is_some_and(|c| c.1);
                match sys::run(self.hwnd, &what, admin) {
                    Ok(()) => {
                        crate::log(&format!("ran {what:?} (administrator: {admin})"));
                        self.close_dialog();
                        self.done();
                    }
                    Err(e) => {
                        if let Some(d) = self.dialog.as_mut() {
                            d.error = e;
                        }
                    }
                }
            }
            DialogKind::Confirm(cmd, item) => {
                // Run with the dialog still up, so the command knows it was confirmed.
                self.run_cmd(cmd, item);
                self.close_dialog();
            }
            DialogKind::Affinity(pid) => {
                let mask = d.checks.iter().skip(1).enumerate().filter(|(_, c)| c.1).fold(0usize, |m, (i, _)| m | (1 << i));
                if mask == 0 {
                    if let Some(d) = self.dialog.as_mut() {
                        d.error = tr("Choose at least one processor.").into();
                    }
                    return;
                }
                match sys::set_affinity(pid, mask) {
                    Ok(()) => self.close_dialog(),
                    Err(e) => {
                        let msg = sys::describe(&e);
                        if let Some(d) = self.dialog.as_mut() {
                            d.error = tr_fmt("Couldn't change it: {error}", &[("error", &msg)]);
                        }
                    }
                }
            }
        }
        self.invalidate();
    }

    // ---- Menus ----

    fn open_menu(&mut self, at: Point, items: Vec<MenuEntry>, item: Item) {
        let w = 260.0;
        let h: f32 = items.iter().map(|e| if e.cmd.is_none() && e.label.is_empty() { MENU_SEP } else { MENU_ROW }).sum::<f32>() + 12.0;
        let (fw, fh) = (self.frame.w, self.frame.h);
        let x = if at.x + w > fw - 8.0 { (at.x - w).max(8.0) } else { at.x };
        let y = if at.y + h > fh - 8.0 { (at.y - h).max(8.0) } else { at.y };
        self.menu = Some(Menu { items, rect: Rect::new(x, y, w, h), hover: None, item });
        self.invalidate();
    }

    pub fn context_menu(&mut self, row: usize, at: Point) {
        let Some(page) = self.page() else { return };
        let Some(r) = self.table.rows.get(row) else { return };
        let (item, expander) = (r.item.clone(), r.expander);
        self.select_row(row);
        let e = |label: &str, cmd: Cmd| MenuEntry { label: label.into(), cmd: Some(cmd), enabled: true, checked: false };
        let sep = || MenuEntry { label: String::new(), cmd: None, enabled: false, checked: false };
        let mut items = Vec::new();
        match &item {
            Item::Group { .. } | Item::Proc { .. } => {
                let pid = self.root_pid(&item).unwrap_or(0);
                let t = self.tick.as_ref();
                let window = t.and_then(|t| t.windows.get(&pid)).map(|w| w.title.clone());
                let name =
                    t.and_then(|t| t.sample.procs.iter().find(|p| p.pid == pid)).map(|p| p.name.to_ascii_lowercase()).unwrap_or_default();
                let has_services = t.is_some_and(|t| t.services.iter().any(|s| s.pid == pid));
                if page == Page::Processes && expander.is_some() {
                    items.push(e(if expander == Some(true) { tr("Collapse") } else { tr("Expand") }, Cmd::Expand));
                }
                if let Some(title) = window {
                    let label = if title.is_empty() {
                        tr("Switch to").to_string()
                    } else {
                        tr_fmt("Switch to “{title}”", &[("title", &title.chars().take(28).collect::<String>())])
                    };
                    items.push(MenuEntry { label, ..e("", Cmd::SwitchTo) });
                }
                if name == "wexplorer.exe" {
                    items.push(e(tr("Restart"), Cmd::Restart));
                }
                items.push(e(tr("End task"), Cmd::EndTask));
                items.push(e(tr("End process tree"), Cmd::EndTree));
                items.push(sep());
                items.push(e(tr("Set priority"), Cmd::Priority));
                items.push(e(tr("Set affinity…"), Cmd::Affinity));
                items.push(sep());
                items.push(e(tr("Open file location"), Cmd::OpenLocation));
                items.push(e(tr("Properties"), Cmd::Properties));
                items.push(sep());
                if page != Page::Details {
                    items.push(e(tr("Go to details"), Cmd::GoToDetails));
                }
                if has_services {
                    items.push(e(tr("Go to services"), Cmd::GoToServices));
                }
                items.push(e(tr("Copy"), Cmd::Copy));
            }
            Item::Service(name) => {
                let running =
                    self.tick.as_ref().and_then(|t| t.services.iter().find(|s| &s.name == name)).map(|s| s.running).unwrap_or(false);
                items.push(MenuEntry { enabled: !running, ..e(tr("Start"), Cmd::ServiceStart) });
                items.push(MenuEntry { enabled: running, ..e(tr("Stop"), Cmd::ServiceStop) });
                items.push(MenuEntry { enabled: running, ..e(tr("Restart"), Cmd::ServiceRestart) });
                items.push(sep());
                items.push(MenuEntry { enabled: self.root_pid(&item).is_some(), ..e(tr("Go to details"), Cmd::GoToDetails) });
                items.push(e(tr("Open Services"), Cmd::OpenServices));
                items.push(e(tr("Copy"), Cmd::Copy));
            }
            Item::Startup(..) => {
                let on = self.startup_app(&item).map(|a| a.enabled).unwrap_or(true);
                items.push(if on { e(tr("Disable"), Cmd::Disable) } else { e(tr("Enable"), Cmd::Enable) });
                items.push(sep());
                items.push(e(tr("Open file location"), Cmd::OpenLocation));
                items.push(e(tr("Properties"), Cmd::Properties));
                items.push(e(tr("Copy"), Cmd::Copy));
            }
            Item::User(_) => {
                items.push(e(tr("Disconnect"), Cmd::Disconnect));
                items.push(e(tr("Sign out"), Cmd::SignOut));
                items.push(e(tr("Copy"), Cmd::Copy));
            }
            Item::Section(_) => return,
        }
        self.open_menu(at, items, item);
    }

    fn priority_menu(&mut self, item: Item) {
        let Some(pid) = self.root_pid(&item) else { return };
        let current = sys::procs::priority_of(pid);
        let items = sys::procs::PRIORITIES
            .iter()
            .map(|(c, l)| MenuEntry { label: (*l).into(), cmd: Some(Cmd::SetPriority(c.0)), enabled: true, checked: current == Some(*c) })
            .collect();
        let at = self
            .menu
            .as_ref()
            .map(|m| Point::new(m.rect.x + 20.0, m.rect.y + 20.0))
            .unwrap_or(Point::new(self.frame.w / 2.0, self.frame.h / 2.0));
        self.open_menu(at, items, item);
    }

    pub fn menu_choose(&mut self, i: usize) {
        let Some(m) = self.menu.take() else { return };
        let Some(e) = m.items.get(i) else { return };
        if !e.enabled {
            self.menu = Some(m);
            return;
        }
        if let Some(cmd) = e.cmd {
            let item = m.item.clone();
            if cmd == Cmd::Priority {
                self.menu = Some(m);
                self.priority_menu(item);
            } else {
                self.run_cmd(cmd, item);
            }
        }
        self.invalidate();
    }

    // ---- Settings ----

    pub fn set_speed(&mut self, s: Speed) {
        self.speed = s;
        self.sampler.set_interval(s.interval_ms());
        theme::save(self.cfg_path.as_deref(), "update_speed", &format!("\"{}\"", s.key()));
        self.raw.taskmgr.update_speed = s.key().into();
    }

    pub fn set_on_top(&mut self, on: bool) {
        self.on_top = on;
        unsafe {
            let _ = SetWindowPos(
                self.hwnd,
                Some(if on { HWND_TOPMOST } else { HWND_NOTOPMOST }),
                0,
                0,
                0,
                0,
                SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE,
            );
        }
        theme::save(self.cfg_path.as_deref(), "always_on_top", if on { "true" } else { "false" });
    }

    pub fn set_by_type(&mut self, on: bool) {
        self.by_type = on;
        theme::save(self.cfg_path.as_deref(), "group_by_type", if on { "true" } else { "false" });
        self.rebuild();
    }

    pub fn set_cores(&mut self, on: bool) {
        self.cores_graph = on;
        theme::save(self.cfg_path.as_deref(), "cpu_graph", if on { "\"cores\"" } else { "\"overall\"" });
    }

    pub fn set_start_page(&mut self, p: Page) {
        self.raw.taskmgr.start_page = p.key().into();
        theme::save(self.cfg_path.as_deref(), "start_page", &format!("\"{}\"", p.key()));
    }

    /// (title, options, chosen) for each setting on the settings view.
    pub fn settings_rows(&self) -> Vec<(&'static str, Vec<&'static str>, usize)> {
        let speed = Speed::ALL.iter().position(|s| *s == self.speed).unwrap_or(1);
        let start = Page::ALL.iter().position(|p| *p == Page::parse(&self.raw.taskmgr.start_page)).unwrap_or(0);
        vec![
            (tr("Update speed"), vec![tr("High"), tr("Normal"), tr("Low"), tr("Paused")], speed),
            (tr("Start page"), Page::ALL.iter().map(|p| p.title()).collect(), start),
            (tr("Always on top"), vec![tr("Off"), "On"], self.on_top as usize),
            (tr("Group processes by type"), vec![tr("Off"), "On"], self.by_type as usize),
            (tr("Processor graph"), vec![tr("Overall"), tr("Each processor")], self.cores_graph as usize),
        ]
    }

    pub fn settings_choose(&mut self, row: usize, opt: usize) {
        match row {
            0 => self.set_speed(Speed::ALL[opt.min(3)]),
            1 => self.set_start_page(Page::ALL[opt.min(Page::ALL.len() - 1)]),
            2 => self.set_on_top(opt == 1),
            3 => self.set_by_type(opt == 1),
            4 => self.set_cores(opt == 1),
            _ => {}
        }
        self.invalidate();
    }

    pub fn elevate(&mut self) {
        let page = self.page().unwrap_or(Page::Processes).key();
        if sys::restart_elevated(self.hwnd, page) {
            unsafe {
                let _ = DestroyWindow(self.hwnd);
            }
        }
    }

    pub fn theme_changed(&mut self) {
        self.raw = theme::load(self.cfg_path.as_deref());
        let (cfg, th) = theme::resolve(&self.raw);
        wex_win::backdrop::apply_window(self.hwnd, backdrop(&cfg), th.tokens.dark);
        self.surface.set_mirror(cfg.theme.rtl);
        self.cfg = cfg;
        self.theme = th;
        self.search.style = text(&self.theme, self.theme.font_size + 0.5);
        // The language may have changed (Settings › Shell › Language).
        self.search.placeholder = tr("Search by name, publisher or PID").into();
        window::set_title(self.hwnd, tr("Task Manager"));
        wex_win::uia::invalidate(self.hwnd);
        self.invalidate();
    }

    // ---- Hit testing ----

    pub fn hit(&self, p: Point) -> Hit {
        let f = &self.frame;
        if let Some(d) = &self.dialog {
            let l = crate::paint::dialog_layout(f, d);
            if l.field.contains(p) && d.field.is_some() {
                return Hit::Dialog(DialogHit::Field);
            }
            for (i, r) in l.checks.iter().enumerate() {
                if r.contains(p) {
                    return Hit::Dialog(DialogHit::Check(i));
                }
            }
            for (i, r) in l.buttons.iter().enumerate() {
                if r.contains(p) {
                    return Hit::Dialog(DialogHit::Button(i));
                }
            }
            return if l.sheet.contains(p) { Hit::None } else { Hit::Dialog(DialogHit::Outside) };
        }
        if let Some(m) = &self.menu {
            if m.rect.contains(p) {
                return (0..m.items.len()).find(|&i| m.row_rect(i).contains(p)).map(Hit::Menu).unwrap_or(Hit::None);
            }
        }
        if self.snack.is_some() {
            let s = crate::paint::snack_rect(f);
            if s.contains(p) {
                return if crate::paint::snack_action(s).contains(p) && self.snack.as_ref().is_some_and(|s| s.elevate) {
                    Hit::SnackAction
                } else {
                    Hit::None
                };
            }
        }
        for (i, r) in f.caption.iter().enumerate() {
            if r.contains(p) {
                return Hit::Caption(i);
            }
        }
        for (i, r) in f.nav.iter().enumerate() {
            if r.contains(p) {
                return Hit::Nav(i);
            }
        }
        if f.settings.contains(p) {
            return Hit::Settings;
        }
        if f.search.contains(p) {
            let clear = Rect::new(f.search.right() - 38.0, f.search.y, 38.0, f.search.h);
            return if !self.search.edit.text().is_empty() && clear.contains(p) { Hit::SearchClear } else { Hit::Search };
        }
        if f.actions[0].contains(p) {
            return Hit::Action(0);
        }
        if f.actions[1].contains(p) && self.main_action().is_some() {
            return Hit::Action(1);
        }
        if f.elevate.w > 0.0 && f.elevate.contains(p) {
            return Hit::Elevate;
        }
        match self.view {
            View::Settings => {
                let l = crate::paint::settings_layout(f, &self.settings_rows());
                for (r, opts) in l.iter().enumerate() {
                    for (o, rect) in opts.iter().enumerate() {
                        if rect.contains(p) {
                            return Hit::Choice(r, o);
                        }
                    }
                }
            }
            View::Page(Page::Performance) => {
                let l = crate::paint::perf_layout(f, self.devices().len(), crate::paint::uses_second(self.device));
                for (i, r) in l.devices.iter().enumerate() {
                    if r.contains(p) {
                        return Hit::Device(i);
                    }
                }
                if self.device == Device::Cpu {
                    for (i, r) in l.mode.iter().enumerate() {
                        if r.contains(p) {
                            return Hit::CpuMode(i);
                        }
                    }
                }
            }
            View::Page(_) => {
                if f.header.contains(p) {
                    let cols = tm::columns(f.header, &self.table.cols.iter().map(|c| c.spec).collect::<Vec<_>>());
                    return cols.iter().position(|(x, w)| p.x >= *x && p.x < x + w).map(Hit::Header).unwrap_or(Hit::Body);
                }
                if f.body.contains(p) {
                    let i = ((p.y - f.body.y + self.scroll()) / self.row_h()).floor() as usize;
                    if let Some(r) = self.table.rows.get(i) {
                        if r.expander.is_some() && p.x < f.body.x + 36.0 {
                            return Hit::Expander(i);
                        }
                        return Hit::Row(i);
                    }
                    return Hit::Body;
                }
            }
        }
        Hit::None
    }

    /// The performance page's devices, in order.
    pub fn devices(&self) -> Vec<Device> {
        let mut v = vec![Device::Cpu, Device::Memory];
        if let Some(t) = &self.tick {
            v.extend((0..t.disks.len()).map(Device::Disk));
            v.extend((0..t.nets.len()).map(Device::Net));
            v.extend((0..t.gpus.len()).map(Device::Gpu));
        }
        v
    }

    // ---- Input ----

    fn press_hit(&mut self, h: Hit, pt: Point, double: bool) {
        if !matches!(h, Hit::Menu(_)) && self.menu.is_some() {
            self.menu = None;
            self.invalidate();
            if !matches!(h, Hit::Row(_)) {
                return;
            }
        }
        match h {
            Hit::Search => {
                self.focus = Focus::Search;
                self.caret_on = true;
                let shift = unsafe { GetKeyState(VK_SHIFT.0 as i32) } < 0;
                let gfx = self.gfx.clone();
                self.search.mouse_down(&gfx, pt, shift, double);
                unsafe {
                    SetTimer(Some(self.hwnd), TIMER_CARET, GetCaretBlinkTime().max(200), None);
                }
            }
            Hit::Row(i) => {
                if self.focus == Focus::Search {
                    self.focus = Focus::Page;
                }
                self.select_row(i);
                if double {
                    self.activate_row(i);
                }
            }
            Hit::Expander(i) => {
                self.select_row(i);
                if let Some(item) = self.table.rows.get(i).map(|r| r.item.clone()) {
                    self.run_cmd(Cmd::Expand, item);
                }
            }
            Hit::Dialog(DialogHit::Field) => {
                let shift = unsafe { GetKeyState(VK_SHIFT.0 as i32) } < 0;
                let gfx = self.gfx.clone();
                if let Some(f) = self.dialog.as_mut().and_then(|d| d.field.as_mut()) {
                    f.mouse_down(&gfx, pt, shift, double);
                }
            }
            _ => {}
        }
        self.press = Some(h);
        self.invalidate();
    }

    /// A click (press and release on the same thing).
    pub fn activate(&mut self, h: Hit) {
        match h {
            Hit::Nav(i) => self.go(View::Page(Page::ALL[i])),
            Hit::Settings => self.go(View::Settings),
            Hit::SearchClear => {
                self.search.edit.set_text("");
                self.rebuild();
            }
            Hit::Action(0) => self.run_dialog(),
            Hit::Action(_) => {
                if let (Some((_, cmd)), Some(item)) = (self.main_action(), self.selected_item()) {
                    self.run_cmd(cmd, item);
                }
            }
            Hit::Elevate | Hit::SnackAction => self.elevate(),
            Hit::Caption(0) => unsafe {
                let _ = ShowWindow(self.hwnd, SW_MINIMIZE);
            },
            Hit::Caption(1) => unsafe {
                let zoomed = IsZoomed(self.hwnd).as_bool();
                let _ = ShowWindow(self.hwnd, if zoomed { SW_RESTORE } else { SW_MAXIMIZE });
            },
            Hit::Caption(_) => unsafe {
                let _ = PostMessageW(Some(self.hwnd), WM_CLOSE, WPARAM(0), LPARAM(0));
            },
            Hit::Header(c) => {
                let Some(p) = self.page() else { return };
                let (cur, desc) = self.sort_of(p);
                let next = if cur == c { (c, !desc) } else { (c, tables::first_descending(&self.table, c)) };
                self.sort.insert(p, next);
                self.rebuild();
            }
            Hit::Device(i) => {
                if let Some(d) = self.devices().get(i) {
                    self.device = *d;
                }
            }
            Hit::CpuMode(i) => self.set_cores(i == 1),
            Hit::Choice(r, o) => self.settings_choose(r, o),
            Hit::Menu(i) => self.menu_choose(i),
            Hit::Dialog(d) => self.dialog_press(d),
            _ => {}
        }
        self.invalidate();
    }

    /// Double-click or Enter on a row: switch to an app, open a group.
    pub fn activate_row(&mut self, i: usize) {
        let Some(r) = self.table.rows.get(i) else { return };
        let item = r.item.clone();
        if r.expander.is_some() {
            self.run_cmd(Cmd::Expand, item);
        } else if self.root_pid(&item).is_some_and(|p| self.tick.as_ref().is_some_and(|t| t.windows.contains_key(&p))) {
            self.run_cmd(Cmd::SwitchTo, item);
        } else if matches!(item, Item::Startup(..)) {
            let on = self.startup_app(&item).map(|a| a.enabled).unwrap_or(true);
            self.run_cmd(if on { Cmd::Disable } else { Cmd::Enable }, item);
        }
    }

    pub fn key(&mut self, vk: VIRTUAL_KEY) -> bool {
        let ctrl = unsafe { GetKeyState(VK_CONTROL.0 as i32) } < 0;
        let shift = unsafe { GetKeyState(VK_SHIFT.0 as i32) } < 0;
        if self.focus == Focus::Dialog {
            match vk {
                VK_ESCAPE => self.close_dialog(),
                VK_RETURN => self.dialog_ok(),
                _ => {
                    let hwnd = self.hwnd;
                    if let Some(f) = self.dialog.as_mut().and_then(|d| d.field.as_mut()) {
                        if f.key(hwnd, vk) == TextInput::None {
                            return false;
                        }
                    } else {
                        return false;
                    }
                }
            }
            self.invalidate();
            return true;
        }
        if let Some(m) = self.menu.as_mut() {
            let n = m.items.len();
            let step = |from: Option<usize>, d: isize| -> Option<usize> {
                let mut i = from.map(|i| i as isize).unwrap_or(if d > 0 { -1 } else { n as isize });
                for _ in 0..n {
                    i = (i + d).rem_euclid(n as isize);
                    if m.items[i as usize].cmd.is_some() {
                        return Some(i as usize);
                    }
                }
                None
            };
            match vk {
                VK_ESCAPE => self.menu = None,
                VK_DOWN => m.hover = step(m.hover, 1),
                VK_UP => m.hover = step(m.hover, -1),
                VK_RETURN => {
                    if let Some(i) = m.hover {
                        self.menu_choose(i);
                    }
                }
                _ => {}
            }
            self.invalidate();
            return true;
        }
        if ctrl && vk == VK_F || vk == VK_F3 {
            self.focus = Focus::Search;
            self.search.edit.select_all();
            unsafe {
                SetTimer(Some(self.hwnd), TIMER_CARET, GetCaretBlinkTime().max(200), None);
            }
            self.invalidate();
            return true;
        }
        if ctrl && vk == VK_TAB {
            let n = Page::ALL.len() + 1;
            let i = self.nav_index(self.view);
            let j = if shift { (i + n - 1) % n } else { (i + 1) % n };
            self.go(if j == Page::ALL.len() { View::Settings } else { View::Page(Page::ALL[j]) });
            return true;
        }
        if vk == VK_F5 {
            self.sampler.now();
            if self.page() == Some(Page::Startup) {
                self.load_startup();
            }
            return true;
        }
        if self.focus == Focus::Search {
            match vk {
                VK_ESCAPE => {
                    if self.search.edit.text().is_empty() {
                        self.focus = Focus::Page;
                    } else {
                        self.search.edit.set_text("");
                        self.rebuild();
                    }
                }
                VK_DOWN | VK_RETURN => {
                    self.focus = Focus::Page;
                    if let Some(i) = self.table.rows.iter().position(|r| !matches!(r.item, Item::Section(_))) {
                        self.select_row(i);
                    }
                }
                _ => {
                    let hwnd = self.hwnd;
                    match self.search.key(hwnd, vk) {
                        TextInput::None => return false,
                        TextInput::Changed => self.rebuild(),
                        _ => {}
                    }
                }
            }
            self.invalidate();
            return true;
        }
        let n = self.table.rows.len();
        let cur = self.selected_row();
        let page_rows = (self.frame.body.h / self.row_h()).floor().max(1.0) as usize;
        let to = |i: isize| (i.max(0) as usize).min(n.saturating_sub(1));
        let target = match vk {
            VK_DOWN => Some(cur.map(|c| to(c as isize + 1)).unwrap_or(0)),
            VK_UP => Some(cur.map(|c| to(c as isize - 1)).unwrap_or(0)),
            VK_NEXT => Some(cur.map(|c| to((c + page_rows) as isize)).unwrap_or(0)),
            VK_PRIOR => Some(cur.map(|c| to(c as isize - page_rows as isize)).unwrap_or(0)),
            VK_HOME => Some(0),
            VK_END => Some(n.saturating_sub(1)),
            _ => None,
        };
        if let Some(mut t) = target {
            if n == 0 {
                return true;
            }
            // Skip section titles.
            while matches!(self.table.rows.get(t).map(|r| &r.item), Some(Item::Section(_))) {
                let up = matches!(vk, VK_UP | VK_PRIOR);
                if up && t == 0 || !up && t + 1 >= n {
                    break;
                }
                t = if up { t - 1 } else { t + 1 };
            }
            self.select_row(t);
            return true;
        }
        let sel = self.selected_item();
        match vk {
            VK_DELETE => {
                if let (Some((_, cmd)), Some(item)) = (self.main_action(), sel) {
                    if matches!(cmd, Cmd::EndTask) {
                        self.run_cmd(cmd, item);
                    }
                }
            }
            VK_RETURN => {
                if let Some(i) = cur {
                    self.activate_row(i);
                }
            }
            VK_RIGHT | VK_LEFT => {
                if let (Some(i), Some(Item::Group { pid, created })) = (cur, sel) {
                    let open = vk == VK_RIGHT;
                    if self.table.rows[i].expander.is_some() && self.expanded.contains(&(pid, created)) != open {
                        self.run_cmd(Cmd::Expand, Item::Group { pid, created });
                    }
                }
            }
            VK_APPS => {
                if let Some(i) = cur {
                    let y = self.frame.body.y + i as f32 * self.row_h() - self.scroll() + self.row_h();
                    self.context_menu(i, Point::new(self.frame.body.x + 80.0, y));
                }
            }
            VK_ESCAPE => {
                if self.snack.take().is_none() {
                    return false;
                }
            }
            _ => return false,
        }
        self.invalidate();
        true
    }

    fn char(&mut self, unit: u16) {
        match self.focus {
            Focus::Search => {
                if self.search.char(unit) == TextInput::Changed {
                    self.rebuild();
                    self.set_scroll(0.0);
                }
            }
            Focus::Dialog => {
                if let Some(f) = self.dialog.as_mut().and_then(|d| d.field.as_mut()) {
                    f.char(unit);
                }
            }
            Focus::Page => {
                // Typing on the page starts a search.
                if unit >= 0x20 && unit != 0x7F {
                    self.focus = Focus::Search;
                    self.search.edit.set_text("");
                    self.search.char(unit);
                    self.rebuild();
                    unsafe {
                        SetTimer(Some(self.hwnd), TIMER_CARET, GetCaretBlinkTime().max(200), None);
                    }
                }
            }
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
        let in_title = p.y < tm::TOP_H || (p.y < self.frame.nav.first().map(|r| r.y).unwrap_or(70.0) && p.x < self.frame.panel.x);
        if in_title && self.dialog.is_none() && self.menu.is_none() && self.hit(p) == Hit::None {
            LRESULT(HTCAPTION as isize)
        } else {
            def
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
            sys::WM_TICK => self.on_tick(),
            WM_SIZE => {
                let (w, h) = (loword(WPARAM(lp.0 as usize)), (lp.0 as u32 >> 16) & 0xFFFF);
                if w > 0 && h > 0 {
                    let dpi = window::dpi_of_window(self.hwnd);
                    let _ = self.surface.resize(w, h, dpi);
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
                mmi.ptMinTrackSize = POINT { x: (720.0 * scale) as i32, y: (480.0 * scale) as i32 };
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
                TIMER_CARET => {
                    self.caret_on = !self.caret_on;
                    self.invalidate();
                }
                TIMER_ANIM => {
                    let t = now();
                    let snack_done = self.snack.as_ref().is_none_or(|s| t > s.until);
                    if snack_done {
                        self.snack = None;
                    }
                    if !self.tweens.running(t) && snack_done {
                        unsafe {
                            let _ = KillTimer(Some(self.hwnd), TIMER_ANIM);
                        }
                    }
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
                if self.search.is_dragging() {
                    self.search.mouse_move(&gfx, pt);
                }
                if h != self.hover {
                    self.hover = h;
                    self.invalidate();
                    unsafe {
                        let mut tme = TRACKMOUSEEVENT {
                            cbSize: std::mem::size_of::<TRACKMOUSEEVENT>() as u32,
                            dwFlags: TME_LEAVE,
                            hwndTrack: self.hwnd,
                            dwHoverTime: 0,
                        };
                        let _ = TrackMouseEvent(&mut tme);
                    }
                } else if self.search.is_dragging() {
                    self.invalidate();
                }
            }
            WM_MOUSELEAVE => {
                self.hover = Hit::None;
                self.invalidate();
            }
            WM_SETCURSOR => {
                if loword(WPARAM(lp.0 as usize)) != HTCLIENT {
                    return None;
                }
                let ibeam = matches!(self.hover, Hit::Search | Hit::Dialog(DialogHit::Field));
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
                self.search.mouse_up();
                let h = self.hit(pt);
                if self.press.take() == Some(h) {
                    self.activate(h);
                }
                self.invalidate();
            }
            WM_RBUTTONUP => {
                let h = self.hit(pt);
                if let Hit::Row(i) | Hit::Expander(i) = h {
                    self.context_menu(i, pt);
                }
            }
            WM_MOUSEWHEEL => {
                let delta = (wp.0 >> 16) as u16 as i16 as f32 / 120.0;
                self.menu = None;
                self.set_scroll(self.scroll() - delta * 3.0 * self.row_h());
                self.invalidate();
            }
            WM_KEYDOWN | WM_SYSKEYDOWN => {
                if !self.key(VIRTUAL_KEY(wp.0 as u16)) {
                    return None;
                }
            }
            WM_CHAR => self.char(wp.0 as u16),
            WM_CLOSE => window::destroy_at_once(self.hwnd),
            WM_DESTROY => {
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

/// Another copy asked to come to the front (or a window of this class exists).
pub fn existing() -> Option<HWND> {
    let c = sys::wide(CLASS);
    unsafe { FindWindowW(PCWSTR(c.as_ptr()), PCWSTR::null()).ok().filter(|h| !h.is_invalid()) }
}
