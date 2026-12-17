//! The shell process: owns every shell window and all state, routes window
//! messages, and reacts to system events.
//!
//! All state lives in one [`Shell`] value in a thread-local. Window
//! procedures borrow it for the length of one message. If a Win32 call made
//! while handling a message sends another message to one of our windows,
//! that nested message cannot borrow the state again and gets default
//! handling. Our handlers never rely on such nested messages: sizes,
//! positions and repaints are always driven explicitly.

use std::cell::RefCell;
use std::collections::HashMap;
use std::path::PathBuf;
use std::rc::Rc;
use std::time::Instant;

use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::Graphics::Direct2D::ID2D1Bitmap1;
use windows::Win32::Graphics::Gdi::{BeginPaint, EndPaint, InvalidateRect, PAINTSTRUCT};
use windows::Win32::System::Com::{CoInitializeEx, COINIT_APARTMENTTHREADED, COINIT_DISABLE_OLE1DDE};
use windows::Win32::System::Threading::GetCurrentProcessId;
use windows::Win32::UI::HiDpi::{SetProcessDpiAwarenessContext, DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2};
use windows::Win32::UI::Shell::{ABN_FULLSCREENAPP, ABN_POSCHANGED};
use windows::Win32::UI::WindowsAndMessaging::*;

use wex_core::config::{Config, DEFAULT_CONFIG_TOML};
use wex_core::history::History;
use wex_core::taskbar::{TaskbarModel, WindowId};
use wex_core::watchdog::{EXIT_CLEAN, EXIT_FALLBACK, EXIT_RESTART};
use wex_win::gfx::{error_is_device_lost, Gfx};
use wex_win::window::{self, register_class, ClassSpec, CreateSpec};

use super::desktop::Desktop;
use super::launch::{self, Origin, Outcome, WM_WEX_LAUNCHED};
use super::popup::Popup;
use super::runbox::RunBox;
use super::selftest::SelfTest;
use super::shellreg::{self, Hotkey};
use super::taskbar::Taskbar;
use super::tracker::{self, Hooks, WM_WEX_WINEVENT};
use super::watch::{self, Watcher, WM_WEX_CONFIG};
use super::{log, paths, supervisor, sysactions, Options};

pub const WM_WEX_APPBAR: u32 = WM_APP + 10;

pub const TIMER_CONFIG: usize = 1;
pub const TIMER_SELFTEST: usize = 2;
pub const TIMER_CLOCK: usize = 3;
pub const TIMER_CARET: usize = 4;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    /// We are the shell: no explorer.exe taskbar or desktop.
    Shell,
    /// Running next to explorer.exe for development.
    Dev,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Controller,
    Taskbar,
    Desktop,
    Menu,
    Run,
}

#[derive(Debug, Default)]
pub struct Stats {
    pub first_paint_ms: Option<f64>,
    pub paints: u32,
    pub paint_total_ms: f64,
    pub paint_max_ms: f64,
}

pub struct Shell {
    pub opts: Options,
    pub mode: Mode,
    pub cfg: Config,
    pub cfg_path: PathBuf,
    pub cfg_error: Option<String>,
    pub gfx: Rc<Gfx>,
    pub own_pid: u32,
    pub controller: HWND,
    pub shellhook_msg: u32,
    pub claimed: bool,
    pub model: TaskbarModel,
    pub icons: HashMap<WindowId, Option<ID2D1Bitmap1>>,
    pub taskbar: Taskbar,
    pub desktop: Option<Desktop>,
    pub menu: Option<Popup>,
    pub run: Option<RunBox>,
    pub history: History,
    /// Windows minimized by "show desktop", restored by pressing it again.
    pub desktop_shown: Vec<WindowId>,
    pub selftest: Option<SelfTest>,
    pub started: Instant,
    pub stats: Stats,
    pub exit_code: Option<u32>,
    _hooks: Hooks,
    _watcher: Option<Watcher>,
}

thread_local! {
    static SHELL: RefCell<Option<Shell>> = const { RefCell::new(None) };
}

/// Run `f` on the shell state, unless it is already borrowed further up the stack.
pub fn with_shell<R>(f: impl FnOnce(&mut Shell) -> R) -> Option<R> {
    SHELL.with(|cell| {
        let mut g = cell.try_borrow_mut().ok()?;
        g.as_mut().map(f)
    })
}

fn route(kind: Kind, hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    let r = with_shell(|sh| sh.handle(kind, hwnd, msg, wp, lp)).flatten();
    match r {
        Some(v) => v,
        None => unsafe { DefWindowProcW(hwnd, msg, wp, lp) },
    }
}

macro_rules! wndproc {
    ($name:ident, $kind:expr) => {
        unsafe extern "system" fn $name(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
            route($kind, hwnd, msg, wp, lp)
        }
    };
}
wndproc!(controller_proc, Kind::Controller);
wndproc!(taskbar_proc, Kind::Taskbar);
wndproc!(desktop_proc, Kind::Desktop);
wndproc!(menu_proc, Kind::Menu);
wndproc!(run_proc, Kind::Run);

pub const CLASS_CONTROLLER: &str = "WexShellController";
pub const CLASS_TASKBAR_SHELL: &str = "Shell_TrayWnd";
pub const CLASS_TASKBAR_DEV: &str = "WexTaskbar";
pub const CLASS_DESKTOP: &str = "Progman";
pub const CLASS_MENU: &str = "WexMenu";
pub const CLASS_RUN: &str = "WexRun";

fn register_classes() -> windows::core::Result<()> {
    let classes: [(&str, WNDPROC, WNDCLASS_STYLES); 6] = [
        (CLASS_CONTROLLER, Some(controller_proc), WNDCLASS_STYLES(0)),
        (CLASS_TASKBAR_SHELL, Some(taskbar_proc), WNDCLASS_STYLES(0)),
        (CLASS_TASKBAR_DEV, Some(taskbar_proc), WNDCLASS_STYLES(0)),
        (CLASS_DESKTOP, Some(desktop_proc), WNDCLASS_STYLES(0)),
        (CLASS_MENU, Some(menu_proc), CS_DROPSHADOW),
        (CLASS_RUN, Some(run_proc), CS_DROPSHADOW),
    ];
    for (name, wndproc, style) in classes {
        register_class(&ClassSpec { name, wndproc, style })?;
    }
    Ok(())
}

/// Load the config file. Returns the config, its path and any parse error
/// (the defaults are used then, so a typo never breaks the shell).
pub fn load_config(opts: &Options) -> (Config, PathBuf, Option<String>) {
    let path =
        opts.config.clone().or_else(|| opts.selftest.as_ref().map(|d| d.join("config.toml"))).unwrap_or_else(paths::default_config_file);
    match std::fs::read_to_string(&path) {
        Ok(text) => match Config::from_toml(&text) {
            Ok(c) => (c, path, None),
            Err(e) => {
                log::error(&format!("config {} is invalid, using defaults: {e}", path.display()));
                (Config::default().sanitized(), path, Some(e))
            }
        },
        Err(_) => (Config::default().sanitized(), path, None),
    }
}

/// Make sure the config file exists (with the documented defaults) and return its path.
pub fn ensure_config_file(path: &std::path::Path) {
    if !path.exists() {
        if let Some(dir) = path.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        let _ = std::fs::write(path, DEFAULT_CONFIG_TOML);
    }
}

pub fn run(opts: Options) -> u32 {
    let started = Instant::now();
    unsafe {
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE);
    }
    if let Some(dir) = &opts.selftest {
        let _ = std::fs::create_dir_all(dir);
        let cfg = dir.join("config.toml");
        if opts.config.is_none() {
            let _ = std::fs::write(&cfg, DEFAULT_CONFIG_TOML);
        }
    }
    let (cfg, cfg_path, cfg_error) = load_config(&opts);

    let gfx = match Gfx::new() {
        Ok(g) => g,
        Err(e) => {
            log::error(&format!("graphics initialization failed: {e}"));
            return fail_to_fallback(&opts, &cfg);
        }
    };
    log::info(&format!("graphics ready ({})", if gfx.software { "WARP software renderer" } else { "GPU" }));
    if let Err(e) = register_classes() {
        log::error(&format!("RegisterClass failed: {e}"));
        return fail_to_fallback(&opts, &cfg);
    }

    let mode = if opts.dev || shellreg::another_shell_running() { Mode::Dev } else { Mode::Shell };
    log::info(&format!("mode: {mode:?}"));

    let controller = match window::create_window(&CreateSpec {
        class: CLASS_CONTROLLER,
        title: "wexplorer",
        style: WS_POPUP,
        ex_style: WS_EX_TOOLWINDOW,
        rect: Default::default(),
        owner: None,
    }) {
        Ok(h) => h,
        Err(e) => {
            log::error(&format!("controller window: {e}"));
            return fail_to_fallback(&opts, &cfg);
        }
    };

    let desktop = if mode == Mode::Shell {
        match Desktop::create(&gfx, &cfg) {
            Ok(d) => Some(d),
            Err(e) => {
                log::error(&format!("desktop window: {e}"));
                None
            }
        }
    } else {
        None
    };
    let taskbar = match Taskbar::create(&gfx, &cfg, mode) {
        Ok(t) => t,
        Err(e) => {
            log::error(&format!("taskbar window: {e}"));
            return fail_to_fallback(&opts, &cfg);
        }
    };

    let watcher = watch::start(&cfg_path, controller);
    let hooks = tracker::install_hooks(controller);
    let history = History::from_lines(&std::fs::read_to_string(paths::history_file()).unwrap_or_default(), 50);
    let selftest = opts.selftest.clone().map(SelfTest::new);

    let shell = Shell {
        opts,
        mode,
        cfg,
        cfg_path,
        cfg_error,
        gfx,
        own_pid: unsafe { GetCurrentProcessId() },
        controller,
        shellhook_msg: 0,
        claimed: false,
        model: TaskbarModel::default(),
        icons: HashMap::new(),
        taskbar,
        desktop,
        menu: None,
        run: None,
        history,
        desktop_shown: Vec::new(),
        selftest,
        started,
        stats: Stats::default(),
        exit_code: None,
        _hooks: hooks,
        _watcher: watcher,
    };
    SHELL.with(|s| *s.borrow_mut() = Some(shell));
    with_shell(|sh| sh.start());

    let code = message_loop();
    let code = with_shell(|sh| sh.exit_code).flatten().unwrap_or(code);
    // Drop windows and device objects before COM goes away.
    SHELL.with(|s| s.borrow_mut().take());
    finish(code)
}

fn message_loop() -> u32 {
    let mut msg = MSG::default();
    unsafe {
        loop {
            let r = GetMessageW(&mut msg, None, 0, 0);
            if r.0 == 0 {
                return msg.wParam.0 as u32;
            }
            if r.0 == -1 {
                return 1;
            }
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
            window::run_deferred();
        }
    }
}

/// What happens after the message loop ends, depending on who runs us.
fn finish(code: u32) -> u32 {
    log::info(&format!("shell exiting with 0x{code:08X}"));
    if supervisor::is_supervised() {
        return code; // the supervisor acts on the code
    }
    match code {
        EXIT_FALLBACK => {
            let (cfg, ..) = load_config(&Options::default());
            supervisor::start_fallback(&cfg.shell.fallback_shell, false);
            0
        }
        EXIT_RESTART => {
            if let Ok(exe) = std::env::current_exe() {
                let args: Vec<String> = std::env::args().skip(1).collect();
                let _ = std::process::Command::new(exe).args(args).spawn();
            }
            0
        }
        c => c,
    }
}

fn fail_to_fallback(opts: &Options, cfg: &Config) -> u32 {
    if opts.selftest.is_some() || supervisor::is_supervised() {
        return 3; // a crash as far as the supervisor is concerned
    }
    if !shellreg::another_shell_running() {
        supervisor::start_fallback(&cfg.shell.fallback_shell, false);
    }
    3
}

pub fn invalidate(hwnd: HWND) {
    unsafe {
        let _ = InvalidateRect(Some(hwnd), None, false);
    }
}

/// Validate the window's update region (we draw through DirectComposition, not GDI).
pub fn validate_paint(hwnd: HWND) {
    unsafe {
        let mut ps = PAINTSTRUCT::default();
        BeginPaint(hwnd, &mut ps);
        let _ = EndPaint(hwnd, &ps);
    }
}

impl Shell {
    fn start(&mut self) {
        if self.mode == Mode::Shell {
            if let Some(d) = &self.desktop {
                self.claimed = shellreg::claim_shell(d.hwnd, self.controller);
            }
            shellreg::hide_minimized_windows();
        }
        if self.cfg.shell.hotkeys {
            shellreg::register_hotkeys(self.controller);
        }
        self.shellhook_msg = shellreg::register_shell_hook(self.controller);
        if self.mode == Mode::Dev {
            self.taskbar.register_appbar(WM_WEX_APPBAR);
        }
        if let Some(d) = &mut self.desktop {
            d.show(&self.cfg);
        }
        self.position_taskbar();
        self.resync_windows();
        let fg = unsafe { GetForegroundWindow() };
        self.on_foreground(fg);
        self.schedule_clock();
        if self.selftest.is_some() {
            unsafe { SetTimer(Some(self.controller), TIMER_SELFTEST, 250, None) };
        }
        log::info(&format!(
            "ready in {:.1} ms; {} windows tracked; shell claimed: {}",
            self.started.elapsed().as_secs_f64() * 1000.0,
            self.model.items().len(),
            self.claimed
        ));
    }

    pub fn quit(&mut self, code: u32) {
        log::info(&format!("quit requested: 0x{code:08X}"));
        self.exit_code = Some(code);
        unsafe { PostQuitMessage(code as i32) };
    }

    fn handle(&mut self, kind: Kind, hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> Option<LRESULT> {
        match kind {
            Kind::Controller => self.controller_message(hwnd, msg, wp, lp),
            Kind::Taskbar => self.taskbar_message(hwnd, msg, wp, lp),
            Kind::Desktop => self.desktop_message(hwnd, msg, wp, lp),
            Kind::Menu => self.menu_message(hwnd, msg, wp, lp),
            Kind::Run => self.run_message(hwnd, msg, wp, lp),
        }
    }

    /// Handle a failed draw: a lost GPU means restart (rebuilding every
    /// device object in a fresh process is the most reliable recovery).
    pub fn render_failed(&mut self, what: &str, e: &windows::core::Error) {
        if error_is_device_lost(e) {
            log::warn(&format!("graphics device lost while drawing {what}; restarting"));
            self.quit(EXIT_RESTART);
        } else {
            log::error(&format!("drawing {what} failed: {e}"));
        }
    }

    pub fn record_paint(&mut self, t0: Instant) {
        let ms = t0.elapsed().as_secs_f64() * 1000.0;
        self.stats.paints += 1;
        self.stats.paint_total_ms += ms;
        self.stats.paint_max_ms = self.stats.paint_max_ms.max(ms);
        if self.stats.first_paint_ms.is_none() {
            let since_start = self.started.elapsed().as_secs_f64() * 1000.0;
            self.stats.first_paint_ms = Some(since_start);
            log::info(&format!("first frame on screen {since_start:.1} ms after start"));
        }
    }

    fn controller_message(&mut self, hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> Option<LRESULT> {
        match msg {
            WM_WEX_WINEVENT => {
                self.on_win_event(wp.0 as u32, HWND(lp.0 as *mut _));
                Some(LRESULT(0))
            }
            m if m == self.shellhook_msg && m != 0 => self.on_shell_hook(wp.0 as u32, lp),
            WM_HOTKEY => {
                match Hotkey::from_id(wp.0) {
                    Some(Hotkey::Run) => self.open_run(None, None),
                    Some(Hotkey::Explorer) => self.launch_simple("explorer.exe", "", Origin::Menu),
                    Some(Hotkey::ShowDesktop) => self.toggle_show_desktop(),
                    Some(Hotkey::Launcher) => self.open_launcher_menu(),
                    None => {}
                }
                Some(LRESULT(0))
            }
            // Ctrl+Esc goes to the task manager window, which is us.
            WM_SYSCOMMAND if (wp.0 as u32 & 0xFFF0) == SC_TASKLIST => {
                self.open_launcher_menu();
                Some(LRESULT(0))
            }
            WM_WEX_LAUNCHED => {
                let outcome = unsafe { Box::from_raw(lp.0 as *mut Outcome) };
                self.on_launched(*outcome);
                Some(LRESULT(0))
            }
            WM_WEX_CONFIG => {
                // Editors save in bursts; settle before reloading.
                unsafe { SetTimer(Some(hwnd), TIMER_CONFIG, 200, None) };
                Some(LRESULT(0))
            }
            WM_WEX_APPBAR => {
                match wp.0 as u32 {
                    ABN_POSCHANGED => self.position_taskbar(),
                    ABN_FULLSCREENAPP => self.taskbar.set_topmost(lp.0 == 0),
                    _ => {}
                }
                Some(LRESULT(0))
            }
            WM_TIMER => {
                match wp.0 {
                    TIMER_CONFIG => {
                        unsafe {
                            let _ = KillTimer(Some(hwnd), TIMER_CONFIG);
                        }
                        self.reload_config();
                    }
                    TIMER_SELFTEST => super::selftest::tick(self),
                    _ => {}
                }
                Some(LRESULT(0))
            }
            WM_SETTINGCHANGE => {
                match wp.0 as u32 {
                    x if x == SPI_SETDESKWALLPAPER.0 => {
                        if let Some(d) = &mut self.desktop {
                            d.reload_wallpaper(&self.cfg);
                        }
                    }
                    x if x == SPI_SETWORKAREA.0 && self.mode == Mode::Shell => self.position_taskbar(),
                    _ => {}
                }
                None
            }
            WM_DISPLAYCHANGE => {
                log::info("display configuration changed");
                if let Some(d) = &mut self.desktop {
                    d.fit_to_screens();
                }
                self.position_taskbar();
                None
            }
            WM_QUERYENDSESSION => Some(LRESULT(1)),
            WM_ENDSESSION => {
                if wp.0 != 0 {
                    log::info("session ending");
                    std::process::exit(EXIT_CLEAN as i32);
                }
                Some(LRESULT(0))
            }
            _ => None,
        }
    }

    fn on_win_event(&mut self, event: u32, hwnd: HWND) {
        match event {
            EVENT_SYSTEM_FOREGROUND => self.on_foreground(hwnd),
            EVENT_OBJECT_DESTROY => {
                if self.model.remove(tracker::id_of(hwnd)) {
                    self.icons.remove(&tracker::id_of(hwnd));
                    self.taskbar.invalidate();
                }
            }
            EVENT_OBJECT_CREATE
            | EVENT_OBJECT_SHOW
            | EVENT_OBJECT_HIDE
            | EVENT_OBJECT_NAMECHANGE
            | EVENT_OBJECT_CLOAKED
            | EVENT_OBJECT_UNCLOAKED
            | EVENT_SYSTEM_MINIMIZESTART
            | EVENT_SYSTEM_MINIMIZEEND => {
                // Name changes fire for every control; only top-level windows matter.
                if event == EVENT_OBJECT_NAMECHANGE && self.model.get(tracker::id_of(hwnd)).is_none() && !tracker::is_top_level(hwnd) {
                    return;
                }
                self.refresh_window(hwnd);
            }
            _ => {}
        }
    }

    /// Re-evaluate one window: add, update or remove its button.
    pub fn refresh_window(&mut self, hwnd: HWND) {
        let id = tracker::id_of(hwnd);
        let changed = if tracker::eligible(hwnd, self.own_pid) {
            self.model.upsert(id, &tracker::title(hwnd), tracker::is_minimized(hwnd))
        } else {
            self.icons.remove(&id);
            self.model.remove(id)
        };
        if changed {
            self.taskbar.invalidate();
        }
    }

    pub fn resync_windows(&mut self) {
        let mut current = tracker::enumerate(self.own_pid);
        // EnumWindows is front-to-back; buttons read better oldest-first.
        current.reverse();
        if self.model.sync(&current) {
            self.icons.retain(|id, _| current.iter().any(|(c, ..)| c == id));
            self.taskbar.invalidate();
        }
    }

    pub fn on_foreground(&mut self, hwnd: HWND) {
        let id = tracker::id_of(hwnd);
        let target = if self.model.get(id).is_some() { id } else { tracker::id_of(tracker::button_owner(hwnd)) };
        if self.model.set_active(Some(target).filter(|t| self.model.get(*t).is_some())) {
            self.taskbar.invalidate();
        }
        // A window may become eligible only once shown in front (e.g. splash -> main).
        if !hwnd.is_invalid() && self.model.get(id).is_none() && tracker::eligible(hwnd, self.own_pid) {
            self.refresh_window(hwnd);
            self.model.set_active(Some(id));
        }
        if self.mode == Mode::Shell && self.cfg.taskbar.yield_to_fullscreen {
            let fullscreen = !hwnd.is_invalid() && self.is_fullscreen_app(hwnd);
            self.taskbar.set_topmost(!fullscreen);
        }
    }

    fn is_fullscreen_app(&self, hwnd: HWND) -> bool {
        if tracker::traits(hwnd, self.own_pid).own {
            return false;
        }
        let class = tracker::class_name(hwnd);
        if class == "Progman" || class == "WorkerW" {
            return false;
        }
        let Some(mon) = window::monitor_of_window(hwnd) else { return false };
        mon.primary && window::window_rect(hwnd).covers(&mon.bounds)
    }

    fn on_shell_hook(&mut self, code: u32, lp: LPARAM) -> Option<LRESULT> {
        const HSHELL_WINDOWACTIVATED: u32 = 4;
        const HSHELL_GETMINRECT: u32 = 5;
        const HSHELL_REDRAW: u32 = 6;
        const HSHELL_HIGHBIT: u32 = 0x8000;
        const HSHELL_FLASH: u32 = HSHELL_REDRAW | HSHELL_HIGHBIT;
        const HSHELL_RUDEAPPACTIVATED: u32 = HSHELL_WINDOWACTIVATED | HSHELL_HIGHBIT;
        match code {
            HSHELL_GETMINRECT => {
                // Where the minimize animation should fly to: the window's button.
                let info = unsafe { &mut *(lp.0 as *mut SHELLHOOKINFO) };
                return match self.taskbar.button_screen_rect(&self.model, tracker::id_of(info.hwnd)) {
                    Some(r) => {
                        info.rc = window::win_rect(r);
                        Some(LRESULT(1))
                    }
                    None => Some(LRESULT(0)),
                };
            }
            HSHELL_FLASH => {
                let hwnd = HWND(lp.0 as *mut _);
                if self.model.get(tracker::id_of(hwnd)).is_none() {
                    self.refresh_window(hwnd);
                }
                if self.model.set_flashing(tracker::id_of(hwnd), true) {
                    self.taskbar.invalidate();
                }
            }
            HSHELL_REDRAW => {
                let hwnd = HWND(lp.0 as *mut _);
                self.icons.remove(&tracker::id_of(hwnd));
                self.refresh_window(hwnd);
                self.taskbar.invalidate();
            }
            HSHELL_WINDOWACTIVATED | HSHELL_RUDEAPPACTIVATED => self.on_foreground(HWND(lp.0 as *mut _)),
            _ => {}
        }
        Some(LRESULT(0))
    }

    pub fn reload_config(&mut self) {
        let (cfg, _, err) = load_config(&self.opts);
        self.cfg_error = err;
        if self.cfg_error.is_some() {
            return; // keep running with the last good config
        }
        if cfg == self.cfg {
            return;
        }
        log::info("config reloaded");
        self.cfg = cfg;
        self.taskbar.apply_config(&self.gfx, &self.cfg);
        self.position_taskbar();
        if let Some(d) = &mut self.desktop {
            d.reload_wallpaper(&self.cfg);
        }
        self.schedule_clock();
    }

    pub fn launch_simple(&mut self, file: &str, params: &str, origin: Origin) {
        launch::spawn(launch::request(file, params, origin), self.controller);
    }

    fn on_launched(&mut self, outcome: Outcome) {
        if let Some(st) = &mut self.selftest {
            if outcome.request.origin == Origin::SelfTest {
                st.launched(&outcome);
                return;
            }
        }
        match (&outcome.error, outcome.request.origin) {
            (None, Origin::RunBox) => {
                self.history.push(&outcome.request.display);
                let _ = std::fs::create_dir_all(paths::state_dir());
                let _ = std::fs::write(paths::history_file(), self.history.to_lines());
                self.close_run();
            }
            (None, _) => {}
            (Some(err), _) => {
                // Show the failure where the user can fix the command.
                let text = outcome.request.display.clone();
                self.open_run(Some(&text), Some(err.clone()));
            }
        }
    }

    pub fn edit_config(&mut self) {
        ensure_config_file(&self.cfg_path);
        let path = self.cfg_path.display().to_string();
        self.launch_simple("notepad.exe", &format!("\"{path}\""), Origin::Menu);
    }

    pub fn toggle_show_desktop(&mut self) {
        let still_minimized: Vec<WindowId> =
            self.desktop_shown.iter().copied().filter(|id| self.model.get(*id).is_some_and(|i| i.minimized)).collect();
        if !still_minimized.is_empty() {
            for id in still_minimized {
                unsafe {
                    let _ = ShowWindowAsync(tracker::hwnd_of(id), SW_RESTORE);
                }
            }
            self.desktop_shown.clear();
            return;
        }
        self.desktop_shown = self.model.items().iter().filter(|i| !i.minimized).map(|i| i.id).collect();
        for &id in &self.desktop_shown {
            unsafe {
                let _ = ShowWindowAsync(tracker::hwnd_of(id), SW_MINIMIZE);
            }
        }
    }

    pub fn request_exit(&mut self, to_fallback: bool) {
        let code = if to_fallback && self.mode == Mode::Shell { EXIT_FALLBACK } else { EXIT_CLEAN };
        self.quit(code);
    }

    pub fn request_restart(&mut self) {
        self.quit(EXIT_RESTART);
    }

    pub fn power(&mut self, p: sysactions::Power) {
        sysactions::power(p);
    }
}
