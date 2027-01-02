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
use std::time::{Duration, Instant};

use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::Graphics::Direct2D::ID2D1Bitmap1;
use windows::Win32::Graphics::Gdi::{BeginPaint, EndPaint, InvalidateRect, PAINTSTRUCT};
use windows::Win32::System::Com::{CoInitializeEx, COINIT_APARTMENTTHREADED, COINIT_DISABLE_OLE1DDE};
use windows::Win32::System::Threading::GetCurrentProcessId;
use windows::Win32::UI::HiDpi::{SetProcessDpiAwarenessContext, DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2};
use windows::Win32::UI::Shell::{ABN_FULLSCREENAPP, ABN_POSCHANGED};
use windows::Win32::UI::WindowsAndMessaging::*;

use wex_core::appbar::AppBarHost;
use wex_core::config::{Config, DEFAULT_CONFIG_TOML};
use wex_core::history::History;
use wex_core::start::StartState;
use wex_core::taskbar::{TaskbarModel, WindowId, WindowInfo};
use wex_core::watchdog::{EXIT_CLEAN, EXIT_FALLBACK, EXIT_RESTART};
use wex_win::gfx::{error_is_device_lost, Gfx};
use wex_win::window::{self, register_class, ClassSpec, CreateSpec};

use super::apps::{self, AppInfo, AppNames};
use super::bubble::Bubble;
use super::catalog::{Catalog, CatalogMsg, WM_WEX_CATALOG};
use super::deskicons::DeskIcons;
use super::desktop::Desktop;
use super::exthost::{ExtHost, OpenExtMenu, PendingMenu, WM_WEX_EXTHOST};
use super::flyout::Flyout;
use super::indicators::{Indicators, WM_WEX_AUDIO, WM_WEX_NETWORK};
use super::launch::{self, Origin, Outcome, WM_WEX_LAUNCHED};
use super::popup::Popup;
use super::runbox::RunBox;
use super::selftest::SelfTest;
use super::shellreg::{self, Hotkey};
use super::startmenu::{self, StartMenu};
use super::taskbar::Taskbar;
use super::tracker::{self, Hooks, WM_WEX_WINEVENT};
use super::trayhost::{self, TrayHost, WM_WEX_TRAYDATA};
use super::watch::{self, Watcher, WM_WEX_CONFIG};
use super::winkey::{self, WinKey, WM_WEX_WINKEY};
use super::{envrefresh, log, paths, startup, supervisor, sysactions, Options};

pub const WM_WEX_APPBAR: u32 = WM_APP + 10;
/// Posted after the first frame: work that should not delay it.
pub const WM_WEX_LATE_INIT: u32 = WM_APP + 11;

pub const TIMER_CONFIG: usize = 1;
pub const TIMER_SELFTEST: usize = 2;
pub const TIMER_CLOCK: usize = 3;
pub const TIMER_CARET: usize = 4;
pub const TIMER_BALLOON: usize = 5;
pub const TIMER_SUBMENU: usize = 6;
pub const TIMER_DESKSCAN: usize = 7;
pub const TIMER_EXTMENU: usize = 8;
/// Opens a context menu with the built-in entries while the host is busy.
pub const TIMER_EXTMENU_SOON: usize = 91;
/// Replays system notices that came while the shell was busy.
pub const TIMER_REPLAY: usize = 90;

const TOGGLE_WINKEY: u8 = 1;
const TOGGLE_TASKLIST: u8 = 2;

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
    Bubble,
    Flyout,
    Start,
    Folder,
    Settings,
    Switch,
    TaskView,
    Snap,
    Center,
    Toast,
    Osd,
    Edge,
    Clip,
    Snip,
    Props,
    Conflict,
    Assist,
    Palette,
    WidgetPanel,
    Island,
    TbPop,
    Peek,
    FileTool,
    Shelf,
    Note,
    Tile,
}

#[derive(Debug, Default)]
pub struct Stats {
    pub first_paint_ms: Option<f64>,
    pub paints: u32,
    pub paint_total_ms: f64,
    pub paint_max_ms: f64,
    /// Frames that could not be drawn (other than a lost device), with the
    /// first few reasons.
    pub draw_failures: u32,
    pub draw_errors: Vec<String>,
    /// The sign-in's shell-ready events that were set (shell mode).
    pub shell_ready: Vec<&'static str>,
    /// Times the PC went to sleep and woke, as Windows told us.
    pub suspends: u32,
    pub resumes: u32,
    /// Returns to this session (unlock, switching back, reconnecting).
    pub session_returns: u32,
    pub memory_trims: u32,
    /// Compatibility notices shown (M26).
    pub compat_notices: u32,
    /// Times a restarted compositor made the shell start afresh.
    pub compositor_restarts: u32,
}

pub struct Shell {
    pub opts: Options,
    pub mode: Mode,
    pub cfg: Config,
    /// The config as loaded, before the accessibility settings were applied.
    pub cfg_raw: Config,
    /// The config file as last read: a reload changes settings only when the
    /// file itself changed (not when settings were set in memory).
    pub(super) cfg_file: Config,
    /// What the system's accessibility settings are.
    pub access: wex_core::access::SystemAccess,
    /// Play open animations (off: reduce motion).
    pub animations: bool,
    pub cfg_path: PathBuf,
    pub cfg_error: Option<String>,
    pub gfx: Rc<Gfx>,
    pub own_pid: u32,
    pub controller: HWND,
    pub shellhook_msg: u32,
    pub claimed: bool,
    /// Hosts Store apps in shell mode (`ShellAppRuntime.exe`).
    pub apphost: super::apphost::AppHost,
    pub model: TaskbarModel,
    /// Window icons by window and pixel size.
    pub icons: HashMap<(WindowId, u32), Option<ID2D1Bitmap1>>,
    /// Grouping keys of the pinned apps, in pinned order.
    pub pinned_keys: Vec<String>,
    /// What each pinned entry's button holds (apps, a group's apps, a stack).
    pub pins: Vec<wex_core::taskbar::Pin>,
    /// A taskbar group's or folder stack's pop-up.
    pub tbpop: Option<super::tbpop::TbPop>,
    /// The hover previews of a taskbar button's windows.
    pub peek: Option<super::peek::Peek>,
    /// The jump list of the button whose menu is open.
    pub jump: super::jumplist::Jump,
    /// Which app each tracked window belongs to (looked up once per window).
    pub window_apps: HashMap<WindowId, AppInfo>,
    pub app_names: AppNames,
    pub tray: TrayHost,
    pub appbars: AppBarHost,
    pub indicators: Option<Indicators>,
    pub tip: Option<Bubble>,
    /// The last tip's window, hidden, kept for the next tip.
    pub tip_spare: Option<Bubble>,
    pub balloon_spare: Option<Bubble>,
    pub balloon: Option<Bubble>,
    pub flyout: Option<Flyout>,
    /// Quick settings' and notifications' backends, the notification
    /// center, pop-ups and the volume OSD.
    pub quick: super::quickhost::QuickHost,
    late_init_done: bool,
    pub taskbar: Taskbar,
    /// Taskbars on the other monitors (see `bars.rs`).
    pub bars: Vec<Taskbar>,
    /// The window model the other taskbars last showed.
    pub bars_model: Option<wex_core::taskbar::TaskbarModel>,
    pub desktop: Option<Desktop>,
    /// Desktop icons (shell mode).
    pub desk: Option<DeskIcons>,
    /// Open folder windows (the file manager).
    pub folders: Vec<super::fm::FolderWindow>,
    /// The Settings app's window (one at most).
    pub settings: Vec<super::settings::SettingsWindow>,
    /// Fingers on the shell's windows.
    pub touch: super::touch::TouchMap,
    /// Edge swipe strips (surface mode).
    pub edges: super::edge::Edges,
    /// Windows by recent use, for Alt-Tab.
    pub mru: wex_core::switcher::Mru,
    /// Three- and four-finger gestures (shell mode).
    pub touchpad: super::touchpad::Touchpad,
    /// The title bar: layouts on the maximize button, the snap bar, shake.
    pub windrag: super::windrag::WinDrag,
    /// Drives that can be ejected (the notification area's icon).
    pub removable: Vec<wex_core::hardware::Device>,
    pub slides: super::slideshow::Slides,
    pub switch: Option<super::switcher::SwitchState>,
    /// This person's quick Alt+Tabs: how long to wait before drawing the switcher.
    pub quick_taps: wex_core::switcher::QuickTaps,
    pub task_view: Option<super::taskview::TaskView>,
    pub vdesk: Option<super::vdesk::VDesks>,
    pub vdesk_error: Option<String>,
    /// Failed connections to the desktop manager so far, and when the last
    /// was (it comes up a moment after the Store-app host does: it is
    /// tried again a few times before staying off).
    pub vdesk_tries: (u32, Option<std::time::Instant>),
    /// What each undocumented piece's check found (M26).
    pub guards: wex_core::guard::Guards,
    pub snap: super::snapping::SnapState,
    pub tiling: super::tiler::TileState,
    pub snap_flyout: Option<super::snapping::SnapFlyout>,
    /// Snap assist's panel over an empty zone.
    pub assist: Option<super::snapassist::Assist>,
    pub palette: Option<super::palette::Palette>,
    /// Windows kept on top with Win+Ctrl+T.
    pub on_top: std::collections::HashSet<isize>,
    /// Self-update: the offer, the last check, a download under way.
    pub update: super::update::UpdateState,
    /// The last text read from the screen (Win+Shift+T), and the last
    /// colour picked (Win+Shift+C).
    pub last_ocr: Option<Result<String, String>>,
    pub last_color: Option<String>,
    /// The colours picked before (read on first use).
    pub color_history: Option<wex_core::utilities::ColorHistory>,
    /// A workspace being put back (windows still to place).
    pub restoring: Option<super::workspaces::Restoring>,
    /// Keep awake's state.
    pub awake: wex_core::utilities::Awake,
    /// What the download manager last told us.
    pub downloads: super::downloads::State,
    /// Other apps' ITaskbarList calls: progress, badges, thumbnail buttons.
    pub taskband: super::taskband::Taskband,
    /// The context-menu extension host process.
    pub ext: ExtHost,
    /// A context menu waiting for the host's entries.
    pub ext_pending: Option<PendingMenu>,
    /// The host entries of the context menu on screen.
    pub ext_menu: Option<OpenExtMenu>,
    pub menu: Option<Popup>,
    /// Open submenus of `menu`, outermost first.
    pub submenus: Vec<Popup>,
    /// A submenu to open (or, with no index, to close) once the mouse rests: (level, item).
    pub pending_submenu: Option<(usize, Option<usize>)>,
    pub run: Option<RunBox>,
    /// The Win+V / Win+. panel, and what outlives it.
    pub clip: Option<super::clippanel::ClipPanel>,
    pub clip_store: super::clippanel::ClipStore,
    /// The screenshot overlay, a recording under way, and what they made
    /// last (for the self-test).
    pub snip: Option<super::snip::Snip>,
    pub recording: Option<super::snip::Recording>,
    pub last_capture: Option<PathBuf>,
    pub last_saved: Option<PathBuf>,
    pub last_recording: Option<(PathBuf, String, u64)>,
    /// The self-test drives the overlay while another window is in front.
    pub selftest_holds_snip: bool,
    /// Open Properties sheets.
    pub sheets: Vec<super::props::Sheet>,
    pub next_sheet: u64,
    /// The paste conflict dialog.
    pub conflict: Option<super::conflict::ConflictBox>,
    /// Files' tools dialog (rename, resize, what's using it, duplicates).
    pub file_tool: Option<super::filetool::FileTool>,
    /// The drop shelf's window, and what it holds (read on first use).
    pub shelf: Option<super::shelfwin::ShelfWin>,
    pub shelf_model: Option<wex_core::shelf::Shelf>,
    /// Notes that stick to things, and their windows.
    pub sticky: super::notewin::NotesState,
    /// The last batch rename (folder, old → new), for Ctrl+Z in Files.
    pub rename_undo: Option<(String, Vec<(String, String)>)>,
    pub history: History,
    /// Installed apps (Start Menu shortcuts and packaged apps).
    pub catalog: Catalog,
    pub start: Option<StartMenu>,
    /// Start's pins and launch counts.
    pub start_state: StartState,
    /// When Start was last toggled, and by which source (Win key, Ctrl+Esc).
    last_toggle: Option<(Instant, u8)>,
    /// The window that took the focus from the open menu, if any.
    pub menu_deactivated_to: Option<HWND>,
    pub winkey: Option<WinKey>,
    /// Windows minimized by "show desktop", restored by pressing it again.
    pub desktop_shown: Vec<WindowId>,
    pub selftest: Option<SelfTest>,
    pub started: Instant,
    /// Bumped whenever the glass picture is remade (see `glass.rs`).
    pub glass_generation: u64,
    /// What the glass picture was made from (see `reload_glass`).
    pub glass_key: String,
    /// The wallpaper's glass picture has been made at least once.
    pub glass_ready: bool,
    /// Windows kept on screen while their exit animation plays.
    pub retired: Vec<super::motion::Retired>,
    pub weather: super::weather::WeatherState,
    /// The focus timer started from Start or the desktop.
    pub focus_timer: super::focus::FocusTimer,
    /// The desktop's clock and widgets.
    pub widgets: super::widgets::Widgets,
    /// The desktop's widget board.
    pub wdesk: super::board::BoardHost,
    /// The Win+W panel and its board.
    pub wpanel: super::wpanel::PanelState,
    /// The island at the top (or bottom, or in the taskbar).
    pub island: super::island::IslandState,
    /// The next flyout opens out of the island, at this rect (screen pixels).
    pub from_island: Option<wex_core::geom::PxRect>,
    /// What the widgets show: meters, agenda, photos.
    pub wdata: super::wdata::WidgetData,
    pub stats: Stats,
    pub exit_code: Option<u32>,
    _hooks: Hooks,
    _watcher: Option<Watcher>,
}

thread_local! {
    static SHELL: RefCell<Option<Shell>> = const { RefCell::new(None) };
    /// System notices that came while the shell was busy, oldest first.
    static REPLAY: RefCell<Vec<(u32, WPARAM, LPARAM)>> = const { RefCell::new(Vec::new()) };
}

/// Run `f` on the shell state, unless it is already borrowed further up the stack.
pub fn with_shell<R>(f: impl FnOnce(&mut Shell) -> R) -> Option<R> {
    let r = SHELL.with(|cell| {
        let mut g = cell.try_borrow_mut().ok()?;
        g.as_mut().map(f)
    });
    if r.is_some() {
        super::tiler::apply_pending();
    }
    r
}

fn route(kind: Kind, hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    // For the hang watch: in a message, and handling messages.
    let _busy = wex_win::hang::Busy::enter();
    // UI Automation asks for a window's provider; it may ask while the state
    // is borrowed, so this is answered before borrowing it.
    if msg == wex_win::uia::WM_WEX_UIA_CALL {
        return wex_win::uia::on_call(lp);
    }
    if msg == WM_GETOBJECT {
        super::a11y::note_kind(hwnd, kind);
        if let Some(r) = wex_win::uia::on_getobject(hwnd, wp, lp) {
            return r;
        }
    } else if msg == WM_NCDESTROY {
        super::a11y::forget(hwnd);
    } else if msg == WM_NCCALCSIZE && matches!(kind, Kind::Folder | Kind::Settings) {
        // Needs no state, and comes while the window is being created.
        if let Some(r) = super::fm::nc_calc_size(hwnd, wp, lp) {
            return r;
        }
    }
    let mut outermost = false;
    let r = SHELL.with(|cell| match cell.try_borrow_mut() {
        Ok(mut g) => {
            outermost = true;
            g.as_mut().map(|sh| sh.handle(kind, hwnd, msg, wp, lp))
        }
        Err(_) => busy(kind, hwnd, msg, wp, lp).map(Some),
    });
    if outermost {
        // Our own windows tiling moved: placed now the state is free, so
        // the sizes they are told of reach them.
        super::tiler::apply_pending();
    }
    match r.flatten() {
        Some(v) => v,
        None => unsafe { DefWindowProcW(hwnd, msg, wp, lp) },
    }
}

/// A message that arrived while the state is borrowed further up the stack
/// (a Win32 call we made pumped messages). Tray icon updates are copied and
/// replayed from the message loop instead of being lost.
fn busy(kind: Kind, hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> Option<LRESULT> {
    // Worker results carry owned data: try again later rather than drop them.
    let owned = match kind {
        Kind::Folder => {
            [super::folder::WM_WEX_FOLDER, super::fm::WM_WEX_PREVIEW, super::fileops::WM_WEX_FILEOP, super::fileops::WM_WEX_FILEOP_PROGRESS]
                .contains(&msg)
        }
        // A decoded wallpaper and a glass picture: lost, they would never come again.
        Kind::Desktop => msg == super::desktop::WM_WEX_WALLPAPER,
        Kind::Start => msg == super::filesearch::WM_WEX_FILEHITS,
        Kind::Controller => {
            msg == super::glass::WM_WEX_GLASS
                || msg == super::weather::WM_WEX_WEATHER
                || msg == super::cliphistory::WM_WEX_CLIPS
                || msg == super::snip::WM_WEX_RECORDED
                || msg == super::ocr::WM_WEX_OCR
                || msg == super::update::WM_WEX_UPDATE
                || msg == super::props::WM_WEX_PROPS
                || msg == super::conflict::WM_WEX_CONFLICT
                || msg == super::filework::WM_WEX_FILETOOL
                || msg == super::notewin::WM_WEX_NOTEURL
        }
        _ => false,
    };
    if owned {
        unsafe {
            let _ = PostMessageW(Some(hwnd), msg, wp, lp);
        }
        return Some(LRESULT(0));
    }
    if kind == Kind::Controller {
        if let Some((wp, lp)) = replayable(msg, wp, lp) {
            // The PC woke, was unlocked, or a screen, the time or the theme
            // changed while we were busy: handle it once we are free, or the
            // clock, layout and colours stay stale. A timer replays it: a
            // posted message would come straight back while we are still
            // busy, again and again, and hold off every paint.
            REPLAY.with(|q| {
                let mut q = q.borrow_mut();
                if !q.contains(&(msg, wp, lp)) {
                    q.push((msg, wp, lp));
                }
            });
            unsafe {
                windows::Win32::UI::WindowsAndMessaging::SetTimer(Some(hwnd), TIMER_REPLAY, 50, None);
            }
            return Some(LRESULT(1));
        }
    }
    if kind != Kind::Taskbar || msg != WM_COPYDATA || lp.0 == 0 {
        return None;
    }
    let cds = unsafe { &*(lp.0 as *const windows::Win32::System::DataExchange::COPYDATASTRUCT) };
    if cds.dwData != wex_core::tray::COPYDATA_NOTIFY {
        return Some(LRESULT(0));
    }
    let bytes = Box::new(trayhost::copydata_bytes(cds).to_vec());
    let raw = Box::into_raw(bytes);
    unsafe {
        if PostMessageW(Some(hwnd), WM_WEX_TRAYDATA, WPARAM(0), LPARAM(raw as isize)).is_err() {
            drop(Box::from_raw(raw));
            return Some(LRESULT(0));
        }
    }
    Some(LRESULT(1))
}

/// A system notice that can be posted back to be handled later, with what
/// to post: its values, or for a setting named by a string (which belongs
/// to the sender and is gone by then), our own copy of the name.
fn replayable(msg: u32, wp: WPARAM, lp: LPARAM) -> Option<(WPARAM, LPARAM)> {
    const PBT_APMSUSPEND: usize = 0x0004;
    const PBT_APMRESUMESUSPEND: usize = 0x0007;
    const PBT_APMRESUMEAUTOMATIC: usize = 0x0012;
    match msg {
        // Suspend and resume carry nothing more; other power notices point
        // at data of the sender's.
        WM_POWERBROADCAST if matches!(wp.0, PBT_APMSUSPEND | PBT_APMRESUMESUSPEND | PBT_APMRESUMEAUTOMATIC) => Some((wp, LPARAM(0))),
        WM_WTSSESSION_CHANGE | WM_DISPLAYCHANGE | WM_TIMECHANGE => Some((wp, lp)),
        WM_SETTINGCHANGE if wp.0 != 0 => Some((wp, LPARAM(0))),
        WM_SETTINGCHANGE if lp.0 != 0 => {
            let name = unsafe { windows::core::PCWSTR(lp.0 as *const u16).to_string() }.unwrap_or_default();
            let ours =
                [windows::core::w!("ImmersiveColorSet"), windows::core::w!("ConvertibleSlateMode"), windows::core::w!("Environment")]
                    .into_iter()
                    .find(|n| unsafe { n.to_string() }.is_ok_and(|n| n.eq_ignore_ascii_case(&name)))?;
            Some((WPARAM(0), LPARAM(ours.0 as isize)))
        }
        _ => None,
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
wndproc!(bubble_proc, Kind::Bubble);
wndproc!(flyout_proc, Kind::Flyout);
wndproc!(switch_proc, Kind::Switch);
wndproc!(taskview_proc, Kind::TaskView);
wndproc!(snap_proc, Kind::Snap);
wndproc!(start_proc, Kind::Start);
wndproc!(folder_proc, Kind::Folder);
wndproc!(settings_proc, Kind::Settings);
wndproc!(center_proc, Kind::Center);
wndproc!(toast_proc, Kind::Toast);
wndproc!(osd_proc, Kind::Osd);
wndproc!(edge_proc, Kind::Edge);
wndproc!(clip_proc, Kind::Clip);
wndproc!(snip_proc, Kind::Snip);
wndproc!(props_proc, Kind::Props);
wndproc!(conflict_proc, Kind::Conflict);
wndproc!(assist_proc, Kind::Assist);
wndproc!(palette_proc, Kind::Palette);
wndproc!(wpanel_proc, Kind::WidgetPanel);
wndproc!(tbpop_proc, Kind::TbPop);
wndproc!(peek_proc, Kind::Peek);
wndproc!(filetool_proc, Kind::FileTool);
wndproc!(shelf_proc, Kind::Shelf);
wndproc!(note_proc, Kind::Note);
wndproc!(tile_proc, Kind::Tile);
wndproc!(island_proc, Kind::Island);

/// `TrayNotifyWnd`: only there so apps that look up the tray find it; clicks go through to the taskbar.
unsafe extern "system" fn tray_notify_proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    match msg {
        WM_NCHITTEST => LRESULT(HTTRANSPARENT as isize),
        _ => unsafe { DefWindowProcW(hwnd, msg, wp, lp) },
    }
}

/// The size Start's app icons are decoded at (32 DIPs on the primary monitor).
/// The pixel size Start's app icons are made at: the size they are drawn
/// at in the pinned grid (see `mat::app`), so they are copied pixel for pixel there.
fn start_icon_px() -> u32 {
    let dpi = window::primary_monitor().map(|m| m.dpi).unwrap_or(96);
    (super::mat::PICTURE_IN_48 * wex_win::gfx::ui_scale(dpi)).round() as u32
}

pub const CLASS_CONTROLLER: &str = "WexShellController";
pub const CLASS_TASKBAR_SHELL: &str = "Shell_TrayWnd";
pub const CLASS_TASKBAR_DEV: &str = "WexTaskbar";
pub const CLASS_TASKBAR_SECONDARY: &str = "Shell_SecondaryTrayWnd";
pub const CLASS_TASKBAR_DEV_SECONDARY: &str = "WexTaskbar2";
pub const CLASS_DESKTOP: &str = "Progman";
pub const CLASS_MENU: &str = "WexMenu";
pub const CLASS_RUN: &str = "WexRun";
pub const CLASS_BUBBLE: &str = "WexBubble";
pub const CLASS_FLYOUT: &str = "WexFlyout";
pub const CLASS_SWITCHER: &str = "WexSwitcher";
pub const CLASS_TASKVIEW: &str = "WexTaskView";
pub const CLASS_SNAP: &str = "WexSnapLayouts";
pub const CLASS_TRAY_NOTIFY: &str = "TrayNotifyWnd";
pub const CLASS_START: &str = "WexStart";
pub const CLASS_FOLDER: &str = "WexFolder";
pub const CLASS_SETTINGS: &str = "WexSettings";
pub const CLASS_CENTER: &str = "WexNotificationCenter";
pub const CLASS_TOAST: &str = "WexToast";
pub const CLASS_OSD: &str = "WexOsd";
pub const CLASS_EDGE: &str = "WexEdgeSwipe";
pub const CLASS_CLIP: &str = "WexClipPanel";
pub const CLASS_SNIP: &str = "WexSnip";
pub const CLASS_PROPS: &str = "WexProperties";
pub const CLASS_CONFLICT: &str = "WexConflict";
pub const CLASS_ASSIST: &str = "WexSnapAssist";
pub const CLASS_PALETTE: &str = "WexPalette";
pub const CLASS_WPANEL: &str = "WexWidgets";
pub const CLASS_ISLAND: &str = "WexIsland";
pub const CLASS_TBPOP: &str = "WexTaskbarPop";
pub const CLASS_PEEK: &str = "WexPeek";
pub const CLASS_FILETOOL: &str = "WexFileTool";
pub const CLASS_SHELF: &str = "WexShelf";
pub const CLASS_NOTE: &str = "WexNote";
pub const CLASS_TILE: &str = "WexTile";

fn register_classes() -> windows::core::Result<()> {
    let classes: [(&str, WNDPROC, WNDCLASS_STYLES); 35] = [
        (CLASS_CONTROLLER, Some(controller_proc), WNDCLASS_STYLES(0)),
        (CLASS_TASKBAR_SHELL, Some(taskbar_proc), CS_DBLCLKS),
        (CLASS_TASKBAR_DEV, Some(taskbar_proc), CS_DBLCLKS),
        (CLASS_TASKBAR_SECONDARY, Some(taskbar_proc), CS_DBLCLKS),
        (CLASS_TASKBAR_DEV_SECONDARY, Some(taskbar_proc), CS_DBLCLKS),
        (CLASS_DESKTOP, Some(desktop_proc), WNDCLASS_STYLES(0)),
        (CLASS_MENU, Some(menu_proc), CS_DROPSHADOW),
        (CLASS_RUN, Some(run_proc), CS_DROPSHADOW),
        (CLASS_BUBBLE, Some(bubble_proc), WNDCLASS_STYLES(0)),
        (CLASS_FLYOUT, Some(flyout_proc), CS_DROPSHADOW),
        (CLASS_TRAY_NOTIFY, Some(tray_notify_proc), WNDCLASS_STYLES(0)),
        (CLASS_START, Some(start_proc), CS_DBLCLKS),
        (CLASS_FOLDER, Some(folder_proc), CS_DBLCLKS),
        (CLASS_SETTINGS, Some(settings_proc), CS_DBLCLKS),
        (CLASS_SWITCHER, Some(switch_proc), WNDCLASS_STYLES(0)),
        (CLASS_TASKVIEW, Some(taskview_proc), WNDCLASS_STYLES(0)),
        (CLASS_SNAP, Some(snap_proc), CS_DROPSHADOW),
        (CLASS_CENTER, Some(center_proc), CS_DROPSHADOW),
        (CLASS_TOAST, Some(toast_proc), CS_DROPSHADOW),
        (CLASS_OSD, Some(osd_proc), WNDCLASS_STYLES(0)),
        (CLASS_EDGE, Some(edge_proc), WNDCLASS_STYLES(0)),
        (CLASS_CLIP, Some(clip_proc), CS_DROPSHADOW),
        (CLASS_SNIP, Some(snip_proc), WNDCLASS_STYLES(0)),
        (CLASS_PROPS, Some(props_proc), CS_DROPSHADOW),
        (CLASS_CONFLICT, Some(conflict_proc), CS_DROPSHADOW),
        (CLASS_ASSIST, Some(assist_proc), WNDCLASS_STYLES(0)),
        (CLASS_PALETTE, Some(palette_proc), CS_DROPSHADOW),
        (CLASS_WPANEL, Some(wpanel_proc), CS_DBLCLKS),
        (CLASS_ISLAND, Some(island_proc), WNDCLASS_STYLES(0)),
        (CLASS_TBPOP, Some(tbpop_proc), CS_DBLCLKS | CS_DROPSHADOW),
        (CLASS_PEEK, Some(peek_proc), CS_DROPSHADOW),
        (CLASS_FILETOOL, Some(filetool_proc), CS_DROPSHADOW),
        (CLASS_SHELF, Some(shelf_proc), CS_DBLCLKS),
        (CLASS_NOTE, Some(note_proc), CS_DBLCLKS | CS_DROPSHADOW),
        (CLASS_TILE, Some(tile_proc), WNDCLASS_STYLES(0)),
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
    // A user without a config of their own starts from the machine's.
    let read = std::fs::read_to_string(&path).or_else(|e| {
        if opts.config.is_none() && opts.selftest.is_none() {
            std::fs::read_to_string(paths::machine_config_file())
        } else {
            Err(e)
        }
    });
    match read {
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

/// Make sure the config file exists: a copy of the machine's config if
/// there is one, else the documented defaults.
pub fn ensure_config_file(path: &std::path::Path) {
    if !path.exists() {
        if let Some(dir) = path.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        let text = std::fs::read_to_string(paths::machine_config_file()).unwrap_or_else(|_| DEFAULT_CONFIG_TOML.to_owned());
        let _ = std::fs::write(path, text);
    }
}

pub fn run(opts: Options) -> u32 {
    let started = Instant::now();
    unsafe {
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE);
        // Drag and drop and the clipboard need OLE on this thread.
        let _ = windows::Win32::System::Ole::OleInitialize(None);
    }
    if let Some(dir) = &opts.selftest {
        let _ = std::fs::create_dir_all(dir);
        let cfg = dir.join("config.toml");
        if opts.config.is_none() {
            let _ = std::fs::write(&cfg, super::selftest::test_config());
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
    // The language to show (M27): before anything reads a string, and
    // before right-to-left is decided from it.
    let (lang, lang_problem) = wex_win::lang::apply(&cfg.shell.language);
    log::info(&format!("language: {} ({})", lang.code(), lang.native_name()));
    // In the pseudo-language, keep what is drawn: the self-test lists the
    // English in it that did not go through tr.
    if lang == wex_core::i18n::Lang::Pseudo {
        wex_win::gfx::record_drawn_text(true);
    }
    if let Some(p) = lang_problem {
        log::warn(&format!("translations.toml: {p}"));
    }
    // High contrast, reduced motion and right-to-left come from the system
    // unless the config forces them.
    let access = wex_win::access::system();
    let cfg_raw = cfg;
    let cfg = wex_core::access::effective(&cfg_raw, &access);
    // Surface mode draws everything larger: set before any surface is made.
    wex_win::gfx::set_ui_zoom(cfg.surface.zoom());
    wex_win::gfx::set_roundness(cfg.theme.roundness);
    super::packicons::set(&cfg.theme.icon_pack);
    wex_win::gfx::set_text_scale(cfg.theme.text_scale);
    let animations = wex_core::access::animations(&cfg_raw, &access);
    gfx.set_rtl(cfg.theme.rtl);
    log::info(&format!(
        "accessibility: high contrast {}, animations {animations}, right-to-left {}",
        cfg.theme.high_contrast, cfg.theme.rtl
    ));
    if let Err(e) = register_classes() {
        log::error(&format!("RegisterClass failed: {e}"));
        return fail_to_fallback(&opts, &cfg);
    }

    let mode = if opts.dev || shellreg::another_shell_running() { Mode::Dev } else { Mode::Shell };
    log::info(&format!("mode: {mode:?}; folder handler registered: {}", super::openfolder::registered()));
    // Before any of our windows claim the shell: Store apps need the host to own the shell window.
    let apphost = if mode == Mode::Shell {
        if super::guards::forced_early(wex_core::guard::Guard::StoreApps) {
            super::apphost::AppHost::off("turned off for a test (WEX_BREAK)")
        } else {
            super::apphost::AppHost::begin(cfg.shell.app_host)
        }
    } else {
        super::apphost::AppHost::off("dev mode: explorer.exe hosts Store apps")
    };

    // Instant file search: the service, or else this account's own indexer.
    super::filesearch::ensure_indexer(cfg.files.search_index || cfg.start.search_files);
    // How long each step of starting takes, logged with "ready".
    let mut phase_at = Instant::now();
    let mut phases: Vec<(&'static str, f64)> = Vec::new();
    let mut phase = |name: &'static str| {
        phases.push((name, phase_at.elapsed().as_secs_f64() * 1000.0));
        phase_at = Instant::now();
    };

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

    phase("controller");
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
    phase("desktop");
    let taskbar = match Taskbar::create(&gfx, &cfg, mode, None) {
        Ok(t) => t,
        Err(e) => {
            log::error(&format!("taskbar window: {e}"));
            return fail_to_fallback(&opts, &cfg);
        }
    };

    phase("taskbar");
    let watcher = watch::start(&cfg_path, controller);
    let hooks = tracker::install_hooks(controller);
    phase("hooks");
    let history = History::from_lines(&std::fs::read_to_string(paths::history_file()).unwrap_or_default(), 50);
    let phases = phases.iter().map(|(n, ms)| format!("{n} {ms:.0}")).collect::<Vec<_>>().join(", ");
    let selftest = opts.selftest.clone().map(SelfTest::new);
    let pinned_keys = cfg.taskbar.pinned.iter().map(apps::pinned_key).collect();
    let pins = cfg.taskbar.pinned.iter().map(apps::pin_of).collect();

    let shell = Shell {
        opts,
        mode,
        cfg,
        cfg_file: cfg_raw.clone(),
        cfg_raw,
        access,
        animations,
        cfg_path,
        cfg_error,
        gfx,
        own_pid: unsafe { GetCurrentProcessId() },
        controller,
        shellhook_msg: 0,
        claimed: false,
        apphost,
        model: TaskbarModel::default(),
        icons: HashMap::new(),
        pinned_keys,
        pins,
        tbpop: None,
        peek: None,
        jump: Default::default(),
        window_apps: HashMap::new(),
        app_names: AppNames::default(),
        tray: TrayHost::new(),
        appbars: AppBarHost::default(),
        indicators: None,
        tip: None,
        tip_spare: None,
        balloon_spare: None,
        balloon: None,
        flyout: None,
        quick: super::quickhost::QuickHost { focus: super::flyout::load_focus(), ..Default::default() },
        late_init_done: false,
        taskbar,
        bars: Vec::new(),
        bars_model: None,
        desktop,
        desk: None,
        folders: Vec::new(),
        settings: Vec::new(),
        touch: Default::default(),
        edges: Default::default(),
        mru: Default::default(),
        touchpad: Default::default(),
        windrag: Default::default(),
        removable: Vec::new(),
        slides: Default::default(),
        switch: None,
        quick_taps: Default::default(),
        task_view: None,
        vdesk: None,
        vdesk_error: None,
        vdesk_tries: (0, None),
        guards: wex_core::guard::Guards::new(super::guards::break_spec().as_deref()),
        snap: Default::default(),
        tiling: Default::default(),
        snap_flyout: None,
        assist: None,
        palette: None,
        on_top: Default::default(),
        update: Default::default(),
        last_ocr: None,
        last_color: None,
        color_history: None,
        restoring: None,
        awake: Default::default(),
        downloads: Default::default(),
        taskband: Default::default(),
        ext: ExtHost::default(),
        ext_pending: None,
        ext_menu: None,
        menu: None,
        submenus: Vec::new(),
        pending_submenu: None,
        run: None,
        clip: None,
        clip_store: Default::default(),
        snip: None,
        recording: None,
        last_capture: None,
        last_saved: None,
        last_recording: None,
        selftest_holds_snip: false,
        sheets: Vec::new(),
        next_sheet: 1,
        conflict: None,
        file_tool: None,
        shelf: None,
        shelf_model: None,
        sticky: Default::default(),
        rename_undo: None,
        history,
        catalog: Catalog::default(),
        start: None,
        start_state: startmenu::load_state(),
        last_toggle: None,
        menu_deactivated_to: None,
        winkey: None,
        desktop_shown: Vec::new(),
        selftest,
        started,
        glass_generation: 0,
        glass_key: String::new(),
        glass_ready: false,
        retired: Vec::new(),
        weather: Default::default(),
        focus_timer: Default::default(),
        widgets: Default::default(),
        wdesk: super::board::BoardHost::new(wex_core::board::Where::Desktop, super::boardshell::has_battery()),
        wpanel: Default::default(),
        island: Default::default(),
        from_island: None,
        wdata: Default::default(),
        stats: Stats::default(),
        exit_code: None,
        _hooks: hooks,
        _watcher: watcher,
    };
    log::info(&format!("startup steps (ms): {phases}"));
    SHELL.with(|s| *s.borrow_mut() = Some(shell));
    wex_win::uia::set_source(super::a11y::source);
    with_shell(|sh| sh.start());

    // A UI thread stuck in one message logs where it is.
    wex_win::hang::watch(std::time::Duration::from_secs(20), log::warn);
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
            let input = matches!(msg.message, WM_KEYDOWN | WM_SYSKEYDOWN | WM_LBUTTONDOWN | WM_LBUTTONUP | WM_RBUTTONUP);
            let showing = if input {
                wex_win::gfx::note_input();
                wex_win::gfx::visible_windows()
            } else {
                0
            };
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
            window::run_deferred();
            // An input that only closed something draws no frame: the
            // window going is its answer.
            if input && wex_win::gfx::visible_windows() < showing {
                wex_win::gfx::input_hid_windows();
            }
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
    /// Whether the low-level keyboard hook is in (shell mode with hotkeys).
    pub fn hook_installed(&self) -> bool {
        self.winkey.is_some()
    }

    fn start(&mut self) {
        if self.mode == Mode::Shell {
            if let Some(d) = &self.desktop {
                self.claimed = shellreg::claim_shell(d.hwnd, self.controller, self.apphost.we_own_shell());
            }
            self.apphost.attach(self.controller);
            shellreg::hide_minimized_windows();
        }
        let mut at = Instant::now();
        let mut steps = Vec::new();
        let mut step = |name: &str| {
            steps.push(format!("{name} {:.0}", at.elapsed().as_secs_f64() * 1000.0));
            at = Instant::now();
        };
        step("claim");
        if self.cfg.shell.hotkeys {
            shellreg::register_hotkeys(self.controller);
        }
        self.shellhook_msg = shellreg::register_shell_hook(self.controller);
        if self.mode == Mode::Shell {
            self.refresh_removable();
            // Explorer answered the touchpad's gestures.
            super::touchpad::register(self.controller);
            // Apps' ITaskbarList calls come to the controller.
            super::taskband::install(self.taskbar.hwnd, self.controller);
        }
        step("hotkeys");
        if self.mode == Mode::Dev {
            self.taskbar.register_appbar(WM_WEX_APPBAR);
        }
        step("appbar");
        if let Some(d) = &mut self.desktop {
            d.show(&self.cfg);
        }
        self.reload_glass();
        self.weather_config_changed();
        self.widgets_config_changed();
        step("desktop");
        self.position_taskbar();
        self.sync_bars();
        step("taskbars");
        self.resync_windows();
        step("windows");
        log::info(&format!("start steps (ms): {}", steps.join(", ")));
        let fg = unsafe { GetForegroundWindow() };
        self.on_foreground(fg);
        self.schedule_clock();
        if self.selftest.is_some() {
            // The clips time their scenes (and type) more finely.
            let every = if self.opts.clips { 40 } else { 250 };
            unsafe { SetTimer(Some(self.controller), TIMER_SELFTEST, every, None) };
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
        if self.mode == Mode::Shell {
            super::taskband::uninstall(self.taskbar.hwnd);
        }
        self.exit_code = Some(code);
        unsafe { PostQuitMessage(code as i32) };
    }

    pub(super) fn handle(&mut self, kind: Kind, hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> Option<LRESULT> {
        if msg == wex_win::uia::WM_WEX_UIA {
            self.a11y_actions();
            return Some(LRESULT(0));
        }
        if super::touch::is_touch_message(msg, wp) {
            if let Some(r) = self.touch_message(kind, hwnd, msg, wp, lp) {
                return Some(r);
            }
        }
        // Glass shows the wallpaper under the window: moved, it shows another piece.
        if msg == WM_MOVE && kind != Kind::Desktop && self.cfg.theme.wallpaper_glass {
            invalidate(hwnd);
        }
        // Our own app windows give no WinEvents: tiling hears of them here.
        if matches!(kind, Kind::Folder | Kind::Settings) && self.tiling_on() {
            match msg {
                WM_ACTIVATE if (wp.0 & 0xFFFF) as u32 != WA_INACTIVE => self.tile_foreground(hwnd),
                WM_ENTERSIZEMOVE => self.tile_drag_start(hwnd),
                WM_EXITSIZEMOVE => self.tile_moved(hwnd),
                WM_DESTROY => self.tile_destroyed(hwnd),
                _ => {}
            }
        }
        let r = match kind {
            Kind::Controller => self.controller_message(hwnd, msg, wp, lp),
            Kind::Taskbar => match self.bar_index_of(hwnd) {
                Some(k) if hwnd != self.taskbar.hwnd => self.secondary_bar_message(k, hwnd, msg, wp, lp),
                _ => self.taskbar_message(hwnd, msg, wp, lp),
            },
            Kind::Desktop => self.desktop_message(hwnd, msg, wp, lp),
            Kind::Menu => self.menu_message(hwnd, msg, wp, lp),
            Kind::Run => self.run_message(hwnd, msg, wp, lp),
            Kind::Bubble => self.bubble_message(hwnd, msg, wp, lp),
            Kind::Flyout => self.flyout_message(hwnd, msg, wp, lp),
            Kind::Start => self.start_message(hwnd, msg, wp, lp),
            Kind::Folder => self.folder_message(hwnd, msg, wp, lp),
            Kind::Settings => self.settings_message(hwnd, msg, wp, lp),
            Kind::Switch => self.switch_message(hwnd, msg, wp, lp),
            Kind::TaskView => self.task_view_message(hwnd, msg, wp, lp),
            Kind::Snap => self.snap_message(hwnd, msg, wp, lp),
            Kind::Center => self.center_message(hwnd, msg, wp, lp),
            Kind::Toast => self.toast_message(hwnd, msg, wp, lp),
            Kind::Osd => self.osd_message(hwnd, msg, wp, lp),
            Kind::Edge => self.edge_message(hwnd, msg, wp, lp),
            Kind::Clip => self.clip_message(hwnd, msg, wp, lp),
            Kind::Snip => self.snip_message(hwnd, msg, wp, lp),
            Kind::Props => self.props_message(hwnd, msg, wp, lp),
            Kind::Conflict => self.conflict_message(hwnd, msg, wp, lp),
            Kind::Assist => self.assist_message(hwnd, msg, wp, lp),
            Kind::Palette => self.palette_message(hwnd, msg, wp, lp),
            Kind::WidgetPanel => self.widget_panel_message(hwnd, msg, wp, lp),
            Kind::Island => self.island_message(hwnd, msg, wp, lp),
            Kind::TbPop => self.tbpop_message(hwnd, msg, wp, lp),
            Kind::Peek => self.peek_message(hwnd, msg, wp, lp),
            Kind::FileTool => self.file_tool_message(hwnd, msg, wp, lp),
            Kind::Shelf => self.shelf_message(hwnd, msg, wp, lp),
            Kind::Note => self.note_message(hwnd, msg, wp, lp),
            Kind::Tile => self.tile_view_message(hwnd, msg, wp, lp),
        };
        // What opened from a hidden taskbar brings it up.
        self.autohide_after_message();
        r
    }

    /// Handle a failed draw: a lost GPU means restart (rebuilding every
    /// device object in a fresh process is the most reliable recovery).
    pub fn render_failed(&mut self, what: &str, e: &windows::core::Error) {
        if error_is_device_lost(e) {
            log::warn(&format!("graphics device lost while drawing {what}; restarting"));
            self.quit(EXIT_RESTART);
        } else {
            log::error(&format!("drawing {what} failed: {e}"));
            self.stats.draw_failures += 1;
            if self.stats.draw_errors.len() < 5 {
                self.stats.draw_errors.push(format!("{what}: {e}"));
            }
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
            wex_win::gfx::record_latency(wex_core::perf::lat::FIRST_FRAME, since_start);
            if self.mode == Mode::Shell {
                self.stats.shell_ready = super::shellreg::signal_shell_ready();
            }
            unsafe {
                let _ = PostMessageW(Some(self.controller), WM_WEX_LATE_INIT, WPARAM(0), LPARAM(0));
            }
        }
    }

    /// Work that waits until the first frame is on screen.
    fn late_init(&mut self) {
        if std::mem::replace(&mut self.late_init_done, true) {
            return;
        }
        let t0 = Instant::now();
        self.indicators = Some(Indicators::new(&self.gfx, self.controller));
        // Locks, switches to other users and remote connections.
        unsafe {
            use windows::Win32::System::RemoteDesktop::{WTSRegisterSessionNotification, NOTIFY_FOR_THIS_SESSION};
            if let Err(e) = WTSRegisterSessionNotification(self.controller, NOTIFY_FOR_THIS_SESSION) {
                log::warn(&format!("session changes will not be heard: {e}"));
            }
        }
        // A live wallpaper starts once the shell is up (not in its way).
        self.live_config_changed();
        self.taskbar.invalidate();
        if self.tray_enabled() {
            self.broadcast_taskbar_created();
        }
        // Start: find the apps in the background and have the window ready.
        self.catalog.icon_px = start_icon_px();
        self.catalog.refresh(self.controller, 0);
        self.create_start();
        // Surface mode from the start (a tablet, or turned on): its edge swipes.
        self.sync_edges();
        // Desktop icons, drops on the desktop, and the context-menu host ready for the first right-click.
        self.desk_init();
        if let Some(d) = &self.desktop {
            if self.desk.is_some() {
                super::dragdrop::register(d.hwnd);
            }
        }
        if self.desk.is_some() && self.cfg.shell.shell_extensions {
            let notify = self.controller;
            self.ext.ensure(notify);
        }
        if self.mode == Mode::Shell && self.cfg.shell.hotkeys {
            let sw = &self.cfg.switcher;
            let flags = wex_core::keys::KeyFlags {
                win_alone: self.cfg.start.win_key,
                alt_tab: sw.alt_tab,
                task_view: sw.task_view,
                desktops: sw.virtual_desktops,
                snap: sw.snap,
                flyouts: self.cfg.quick.hotkeys,
                clipboard: self.cfg.capture.clipboard,
                screenshot: self.cfg.capture.screenshot,
                print_screen: self.cfg.capture.screenshot && self.cfg.capture.print_screen,
                palette: self.cfg.tools.palette,
                tools: self.cfg.tools.hotkeys,
                tiling: true,
                windows: true,
            };
            self.winkey = winkey::install(self.controller, flags);
        }
        winkey::set_tiling(self.cfg.tiling.enabled);
        if self.cfg.tiling.enabled {
            self.tile_start(false);
        }
        winkey::set_shelf_triggers(self.cfg.tools.shelf_shake, self.cfg.tools.shelf_edge);
        self.windrag_config();
        self.slideshow_config();
        self.prerender_emoji();
        self.shelf_count();
        let state_dir = if self.selftest.is_some() { self.opts.selftest.clone() } else { Some(paths::state_dir()) };
        self.quick.start_notifications(self.controller, state_dir.as_deref());
        self.apply_leftovers();
        self.island_init();
        self.awake_restore();
        self.run_guards();
        let (setup, apps) = (self.cfg.shell.active_setup, self.cfg.shell.run_startup_apps);
        if self.mode == Mode::Shell && (setup || apps) && self.selftest.is_none() && startup::first_run_this_session() {
            startup::spawn(None, setup, apps);
        }
        // The first time this account runs the shell: Settings opens on
        // the welcome card (the keys, the look, the way back).
        if self.mode == Mode::Shell && self.opts.selftest.is_none() && self.opts.soak.is_none() && super::settings::welcome_due() {
            self.open_settings(Some(wex_core::settings::PageId::Home));
        }
        log::info(&format!("late init took {:.1} ms", t0.elapsed().as_secs_f64() * 1000.0));
    }

    fn controller_message(&mut self, hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> Option<LRESULT> {
        if let Some(r) = self.taskband_message(msg, wp, lp) {
            return Some(r);
        }
        match msg {
            WM_COPYDATA if lp.0 != 0 => {
                let cds = unsafe { &*(lp.0 as *const windows::Win32::System::DataExchange::COPYDATASTRUCT) };
                if let Some(ok) = self.downloads_copydata(cds) {
                    return Some(LRESULT(ok as isize));
                }
                Some(LRESULT(self.open_copydata(cds) as isize))
            }
            WM_WEX_LATE_INIT => {
                self.late_init();
                hang_test();
                Some(LRESULT(0))
            }
            super::glass::WM_WEX_GLASS => {
                let made = unsafe { Box::from_raw(lp.0 as *mut super::glass::Made) };
                self.glass_made(*made);
                Some(LRESULT(0))
            }
            super::filework::WM_WEX_FILETOOL => {
                let m = unsafe { Box::from_raw(lp.0 as *mut super::filework::Msg) };
                self.file_tool_news(*m);
                Some(LRESULT(0))
            }
            super::conflict::WM_WEX_CONFLICT => {
                let p = unsafe { Box::from_raw(lp.0 as *mut super::conflict::Preview) };
                self.conflict_preview(*p);
                Some(LRESULT(0))
            }
            super::props::WM_WEX_PROPS => {
                let m = unsafe { Box::from_raw(lp.0 as *mut super::props::Msg) };
                self.props_news(*m);
                Some(LRESULT(0))
            }
            super::snip::WM_WEX_RECORDED => {
                let done = unsafe { Box::from_raw(lp.0 as *mut super::snip::Recorded) };
                self.recorded(*done);
                Some(LRESULT(0))
            }
            super::ocr::WM_WEX_OCR => {
                let read = unsafe { Box::from_raw(lp.0 as *mut super::ocr::Read) };
                self.text_read(*read);
                Some(LRESULT(0))
            }
            super::update::WM_WEX_UPDATE => {
                let news = unsafe { Box::from_raw(lp.0 as *mut super::update::News) };
                self.update_news(*news);
                Some(LRESULT(0))
            }
            super::cliphistory::WM_WEX_CLIPS => {
                let reply = unsafe { Box::from_raw(lp.0 as *mut super::cliphistory::Reply) };
                self.clips_reply(*reply);
                Some(LRESULT(0))
            }
            super::hubdrop::WM_WEX_HUBDROP => {
                let m = unsafe { Box::from_raw(lp.0 as *mut super::hubdrop::DropMsg) };
                self.hub_drop_message(*m);
                Some(LRESULT(0))
            }
            super::hubwin::WM_WEX_HUB => {
                let m = unsafe { Box::from_raw(lp.0 as *mut super::hubwin::HubMsg) };
                self.hub_message(*m);
                Some(LRESULT(0))
            }
            super::wdata::WM_WEX_WIDGETS => {
                self.widgets_data(wp.0);
                Some(LRESULT(0))
            }
            super::weather::WM_WEX_WEATHER => {
                let got = unsafe { Box::from_raw(lp.0 as *mut super::weather::Fetched) };
                self.weather_fetched(*got);
                Some(LRESULT(0))
            }
            WM_WEX_AUDIO => {
                if self.indicators.as_mut().is_some_and(|i| i.on_audio(wp.0)) {
                    self.taskbar.invalidate();
                    self.refresh_flyout();
                    self.settings_device_changed();
                }
                Some(LRESULT(0))
            }
            super::quickhost::WM_WEX_QUICK => {
                if wp.0 == super::quickhost::CHANGED_NOTIFY {
                    self.on_notifications_changed();
                } else {
                    if wp.0 == super::quickhost::CHANGED_MEDIA {
                        self.island_sync();
                        if let Some(w) = &self.island.win {
                            invalidate(w.hwnd);
                        }
                    } else if wp.0 == super::quickhost::CHANGED_BLUETOOTH {
                        self.island_bluetooth();
                    } else if wp.0 == super::quickhost::CHANGED_RADIOS {
                        self.guard_airplane();
                    }
                    self.refresh_flyout();
                    self.settings_invalidate();
                }
                Some(LRESULT(0))
            }
            super::notify::WM_WEX_WPN => {
                if let Some(n) = &self.quick.notifications {
                    n.store_changed();
                }
                Some(LRESULT(0))
            }
            WM_WEX_NETWORK => {
                if self.indicators.as_mut().is_some_and(|i| i.on_network()) {
                    self.taskbar.invalidate();
                }
                self.settings_invalidate();
                Some(LRESULT(0))
            }
            // Sent to top-level windows when the window compositor (DWM)
            // restarts, after a crash or a graphics driver update.
            WM_DWMCOMPOSITIONCHANGED => {
                self.check_composition("composition changed");
                None
            }
            WM_WTSSESSION_CHANGE => {
                const WTS_CONSOLE_CONNECT: usize = 0x1;
                const WTS_REMOTE_CONNECT: usize = 0x3;
                const WTS_SESSION_LOCK: usize = 0x7;
                const WTS_SESSION_UNLOCK: usize = 0x8;
                match wp.0 {
                    WTS_SESSION_LOCK => {
                        log::info("session locked");
                        super::livepaper::set_locked(true);
                    }
                    WTS_SESSION_UNLOCK => {
                        super::livepaper::set_locked(false);
                        self.session_back("unlocked");
                    }
                    WTS_CONSOLE_CONNECT => self.session_back("switched back to"),
                    WTS_REMOTE_CONNECT => self.session_back("connected remotely"),
                    _ => {}
                }
                None
            }
            WM_TIMECHANGE => {
                log::info("system time changed");
                self.refresh_clock();
                None
            }
            WM_POWERBROADCAST => {
                const PBT_APMPOWERSTATUSCHANGE: usize = 0x000A;
                const PBT_POWERSETTINGCHANGE: usize = 0x8013;
                const PBT_APMSUSPEND: usize = 0x0004;
                const PBT_APMRESUMESUSPEND: usize = 0x0007;
                const PBT_APMRESUMEAUTOMATIC: usize = 0x0012;
                match wp.0 {
                    PBT_APMSUSPEND => {
                        self.stats.suspends += 1;
                        log::info("going to sleep");
                        self.trim_memory("going to sleep");
                    }
                    // Windows sends the automatic one on every wake, and the
                    // other too when a person woke it: refresh once each.
                    PBT_APMRESUMEAUTOMATIC | PBT_APMRESUMESUSPEND => self.resumed(),
                    _ => {}
                }
                if matches!(wp.0, PBT_APMPOWERSTATUSCHANGE | PBT_POWERSETTINGCHANGE)
                    && self.indicators.as_mut().is_some_and(|i| i.on_power())
                {
                    self.taskbar.invalidate();
                    self.settings_device_changed();
                    self.island_power();
                }
                Some(LRESULT(1))
            }
            super::privacy::WM_WEX_PRIVACY => {
                self.island_privacy();
                Some(LRESULT(0))
            }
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
                    Some(Hotkey::Search) => self.show_start(true),
                    Some(Hotkey::PowerMenu) => self.open_launcher_menu(),
                    None => {}
                }
                Some(LRESULT(0))
            }
            // Ctrl+Esc (and on some systems the Win key) goes to the task manager window, which is us.
            WM_SYSCOMMAND if (wp.0 as u32 & 0xFFF0) == SC_TASKLIST => {
                self.toggle_start_from(TOGGLE_TASKLIST);
                Some(LRESULT(0))
            }
            WM_WEX_WINKEY => {
                self.toggle_start_from(TOGGLE_WINKEY);
                Some(LRESULT(0))
            }
            super::notewin::WM_WEX_NOTEMOVE => {
                self.notes_moved();
                Some(LRESULT(0))
            }
            super::notewin::WM_WEX_NOTEURL => {
                let r = unsafe { Box::from_raw(lp.0 as *mut super::notewin::UrlRead) };
                self.note_url_read(*r);
                Some(LRESULT(0))
            }
            super::tileview::WM_WEX_TILE_WHEEL => {
                let p = windows::Win32::Foundation::POINT { x: wex_win::util::x_of(lp), y: wex_win::util::y_of(lp) };
                self.tile_wheel(wp.0 as u16 as i16, wp.0 & 0x1_0000 != 0, p);
                Some(LRESULT(0))
            }
            winkey::WM_WEX_SHELF => {
                let (x, y) = (wex_win::util::x_of(lp), wex_win::util::y_of(lp));
                match wp.0 {
                    3 => self.hub_drag_near(true),
                    4 => self.hub_drag_near(false),
                    how => self.shelf_triggered(how, (x, y)),
                }
                Some(LRESULT(0))
            }
            WM_DEVICECHANGE => {
                if self.mode == Mode::Shell {
                    self.device_change(wp, lp);
                }
                None
            }
            super::hardware::WM_WEX_EJECTED => {
                self.ejected(wp, lp);
                Some(LRESULT(0))
            }
            winkey::WM_WEX_HOVER => {
                self.hover_moved();
                Some(LRESULT(0))
            }
            WM_INPUT => {
                self.touchpad_input(lp);
                // DefWindowProc frees the input.
                None
            }
            winkey::WM_WEX_KEYCMD => {
                if let Some(cmd) = wex_core::keys::Command::from_code(wp.0) {
                    self.key_command(cmd);
                }
                Some(LRESULT(0))
            }
            WM_WEX_CATALOG => {
                let msg = unsafe { Box::from_raw(lp.0 as *mut CatalogMsg) };
                let (apps, icons) = (matches!(*msg, CatalogMsg::Apps { .. }), matches!(*msg, CatalogMsg::Icons(_)));
                let rev = self.catalog.revision;
                self.catalog.apply(*msg);
                // Redraw for new apps, and for icons only while Start is on screen
                // (a hidden Start is redrawn once all icons are in).
                if (apps && rev != self.catalog.revision) || (icons && self.start_visible()) || (!apps && !icons) {
                    self.start_catalog_changed();
                }
                Some(LRESULT(0))
            }
            WM_WEX_EXTHOST => {
                self.ext_message(wp, lp);
                Some(LRESULT(0))
            }
            WM_WEX_LAUNCHED => {
                let outcome = unsafe { Box::from_raw(lp.0 as *mut Outcome) };
                self.on_launched(*outcome);
                Some(LRESULT(0))
            }
            super::themes::WM_WEX_THEMES => {
                let done = unsafe { Box::from_raw(lp.0 as *mut super::themes::Done) };
                self.themes_done(*done);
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
                    TIMER_EXTMENU => self.ext_timer(),
                    TIMER_EXTMENU_SOON => self.ext_soon(),
                    super::workspaces::TIMER_WORKSPACE => self.workspace_timer(),
                    super::awake::TIMER_AWAKE => self.awake_timer(),
                    super::motion::TIMER_RETIRE => self.retire_timer(),
                    super::tileview::TIMER_TILE_ANIM => self.tile_anim_timer(),
                    super::tileview::TIMER_TILE_SETTLE => self.tile_settle_timer(),
                    super::weather::TIMER_WEATHER => self.refresh_weather(),
                    super::switcher::TIMER_SWITCHER => self.switcher_timer(),
                    super::windrag::TIMER_HOVER => self.hover_timer(),
                    super::windrag::TIMER_DRAG => self.drag_timer(),
                    super::slideshow::TIMER_SLIDESHOW => self.next_slide(),
                    TIMER_REPLAY => {
                        unsafe {
                            let _ = windows::Win32::UI::WindowsAndMessaging::KillTimer(Some(hwnd), TIMER_REPLAY);
                        }
                        for (m, w, l) in REPLAY.with(|q| std::mem::take(&mut *q.borrow_mut())) {
                            self.handle(Kind::Controller, hwnd, m, w, l);
                        }
                    }
                    super::taskview::TIMER_VDESK_RETRY => {
                        unsafe {
                            let _ = windows::Win32::UI::WindowsAndMessaging::KillTimer(Some(hwnd), super::taskview::TIMER_VDESK_RETRY);
                        }
                        let _ = self.vdesks();
                    }
                    super::apphost::TIMER_APPHOST => {
                        // The host never took the shell window: take it ourselves.
                        if self.apphost.tick(hwnd) {
                            self.claim_shell_window();
                        }
                        // Ready or given up: either way the check has its answer
                        // (it waits while the host is still starting).
                        self.guard_store_apps();
                    }
                    _ => {}
                }
                Some(LRESULT(0))
            }
            WM_SYSCOLORCHANGE => {
                self.access_changed();
                None
            }
            WM_SETTINGCHANGE => {
                match wp.0 as u32 {
                    x if x == SPI_SETHIGHCONTRAST.0 || x == SPI_SETCLIENTAREAANIMATION.0 => self.access_changed(),
                    x if x == SPI_SETDESKWALLPAPER.0 => {
                        // Windows' background may now be a slideshow or Spotlight.
                        self.slideshow_config();
                        if let Some(d) = &mut self.desktop {
                            d.reload_wallpaper(&self.cfg);
                        }
                        self.reload_glass();
                    }
                    x if x == SPI_SETWORKAREA.0 && self.mode == Mode::Shell => {
                        self.position_taskbar();
                        self.desk_layout();
                    }
                    0 if lp.0 != 0 => {
                        let what = unsafe { windows::core::PCWSTR(lp.0 as *const u16).to_string() }.unwrap_or_default();
                        if what.eq_ignore_ascii_case("ImmersiveColorSet") || what.eq_ignore_ascii_case("ConvertibleSlateMode") {
                            // Light/dark mode, the accent or transparency changed,
                            // or a 2-in-1 went into or out of tablet posture.
                            self.access_changed();
                        } else if what.eq_ignore_ascii_case("Environment") {
                            // Apps we start from now on get the new variables.
                            let (set, removed) = envrefresh::refresh();
                            log::info(&format!("environment refreshed: {set} set, {removed} removed"));
                        }
                    }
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
                self.sync_bars();
                self.desk_layout();
                self.reload_glass();
                self.sync_edges();
                self.tile_displays_changed();
                None
            }
            super::apphost::WM_WEX_APPHOST_EXIT => {
                if self.apphost.exited(wp.0 as u32, hwnd) {
                    self.claim_shell_window();
                }
                Some(LRESULT(0))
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
        if event != EVENT_SYSTEM_FOREGROUND && self.sticky.shown_for == hwnd.0 as isize {
            self.notes_window_event(hwnd);
        }
        match event {
            EVENT_SYSTEM_FOREGROUND => {
                self.on_foreground(hwnd);
                self.tile_foreground(hwnd);
            }
            EVENT_OBJECT_DESTROY => {
                self.tile_destroyed(hwnd);
                let id = tracker::id_of(hwnd);
                self.window_apps.remove(&id);
                self.mru.remove(id);
                self.taskband_forget(id);
                if self.model.remove(id) {
                    self.icons.retain(|k, _| k.0 != id);
                    self.taskbar.invalidate();
                }
                // Tray icons and appbars of a window that is gone.
                self.tray_owner_gone(hwnd);
                if self.appbars.remove(trayhost::hwnd_to_u32(hwnd)) {
                    self.apply_work_areas();
                }
            }
            // A window dragged to another monitor moves to that monitor's taskbar.
            EVENT_SYSTEM_MOVESIZESTART => {
                self.tile_drag_start(hwnd);
                self.windrag_start(hwnd);
            }
            EVENT_SYSTEM_MOVESIZEEND => {
                self.windrag_end(hwnd);
                self.tile_moved(hwnd);
                if self.has_secondary_bars() && self.cfg.taskbar.buttons_on != wex_core::taskbar::ButtonsOn::All {
                    self.taskbar.invalidate();
                    self.invalidate_bars();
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
                if event == EVENT_OBJECT_SHOW {
                    // Apps often set their AppUserModelID only once the window exists.
                    self.window_apps.remove(&tracker::id_of(hwnd));
                }
                self.refresh_window(hwnd);
            }
            _ => {}
        }
    }

    /// Re-evaluate one window: add, update or remove its button.
    fn window_info(&mut self, hwnd: HWND) -> WindowInfo {
        let id = tracker::id_of(hwnd);
        let app = self.window_apps.entry(id).or_insert_with(|| apps::window_identity(hwnd)).key.clone();
        WindowInfo { id, title: tracker::title(hwnd), minimized: tracker::is_minimized(hwnd), app }
    }

    pub fn refresh_window(&mut self, hwnd: HWND) {
        let id = tracker::id_of(hwnd);
        let eligible = tracker::eligible(hwnd, self.own_pid);
        self.tile_refresh(hwnd, eligible);
        let changed = if eligible {
            let info = self.window_info(hwnd);
            if self.model.get(id).is_none() {
                self.surface_window_opened(hwnd);
                self.announce_button(hwnd);
            }
            self.model.upsert(&info)
        } else {
            self.icons.retain(|k, _| k.0 != id);
            self.window_apps.remove(&id);
            self.model.remove(id)
        };
        if changed {
            self.taskbar.invalidate();
        }
    }

    pub fn resync_windows(&mut self) {
        let mut hwnds = tracker::enumerate(self.own_pid);
        // EnumWindows is front-to-back; buttons read better oldest-first.
        hwnds.reverse();
        let current: Vec<WindowInfo> = hwnds.into_iter().map(|h| self.window_info(h)).collect();
        if self.model.sync(&current) {
            self.icons.retain(|k, _| current.iter().any(|c| c.id == k.0));
            self.taskbar.invalidate();
        }
        self.window_apps.retain(|id, _| current.iter().any(|c| c.id == *id));
        for c in &current {
            self.announce_button(tracker::hwnd_of(c.id));
        }
    }

    pub fn on_foreground(&mut self, hwnd: HWND) {
        super::leftover::foreground(hwnd);
        // Start closes when another app comes to the front. It normally sees
        // its own deactivation; this covers a Start that never got the focus.
        if let Some(st) = &self.start {
            let ours = hwnd == st.hwnd || self.menu.as_ref().is_some_and(|m| m.hwnd == hwnd);
            if st.visible && !ours && !hwnd.is_invalid() && unsafe { GetForegroundWindow() } != st.hwnd {
                self.hide_start();
            }
        }
        self.surface_foreground(hwnd);
        self.notes_sync();
        let id = tracker::id_of(hwnd);
        let target = if self.model.get(id).is_some() { id } else { tracker::id_of(tracker::button_owner(hwnd)) };
        if !hwnd.is_invalid() && tracker::eligible(tracker::hwnd_of(target), self.own_pid) {
            self.mru.touch(target);
        }
        if self.model.set_active(Some(target).filter(|t| self.model.get(*t).is_some())) {
            self.taskbar.invalidate();
        }
        // A window may become eligible only once shown in front (e.g. splash -> main).
        if !hwnd.is_invalid() && self.model.get(id).is_none() && tracker::eligible(hwnd, self.own_pid) {
            self.refresh_window(hwnd);
            self.model.set_active(Some(id));
        }
        // Asked only when the taskbar or the island will act on it.
        let island_hides = self.cfg.island.enabled && self.cfg.island.hide_full_screen;
        let island_full = (self.mode == Mode::Shell || island_hides) && !hwnd.is_invalid() && self.is_fullscreen_app(hwnd);
        if island_hides {
            self.island_full_screen(island_full);
        }
        if self.mode == Mode::Shell {
            let fullscreen = island_full;
            let fs_mon = if fullscreen { Shell::monitor_bounds_of(hwnd) } else { None };
            let on_main = fs_mon.is_none_or(|b| window::primary_monitor().is_none_or(|p| p.bounds == b));
            let was_topmost = self.taskbar.is_topmost();
            if self.cfg.taskbar.yield_to_fullscreen {
                self.taskbar.set_topmost(!(fullscreen && on_main));
                self.yield_bars_to_fullscreen(fs_mon);
                // No coming up at the pointer over a fullscreen app.
                if was_topmost != self.taskbar.is_topmost() || self.has_secondary_bars() {
                    self.autohide_sync_strips();
                }
            }
            if was_topmost == fullscreen && !self.appbars.bars().is_empty() {
                self.notify_appbars(wex_core::appbar::ABN_FULLSCREENAPP, fullscreen as isize, None);
            }
        }
        // Keyboard layouts are per thread: show the one of the window in front.
        self.refresh_keyboard_layout();
    }

    fn refresh_keyboard_layout(&mut self) {
        if self.indicators.as_mut().is_some_and(|i| i.refresh_layouts(None)) {
            self.taskbar.invalidate();
        }
    }

    pub(super) fn is_fullscreen_app(&self, hwnd: HWND) -> bool {
        if tracker::traits(hwnd, self.own_pid).own {
            return false;
        }
        let class = tracker::class_name(hwnd);
        if class == "Progman" || class == "WorkerW" {
            return false;
        }
        let Some(mon) = window::monitor_of_window(hwnd) else { return false };
        // An app may say so itself (ITaskbarList2::MarkFullscreenWindow).
        mon.primary && (self.marked_full_screen(hwnd) || window::window_rect(hwnd).covers(&mon.bounds))
    }

    fn on_shell_hook(&mut self, code: u32, lp: LPARAM) -> Option<LRESULT> {
        const HSHELL_WINDOWACTIVATED: u32 = 4;
        const HSHELL_GETMINRECT: u32 = 5;
        const HSHELL_REDRAW: u32 = 6;
        const HSHELL_LANGUAGE: u32 = 8;
        const HSHELL_APPCOMMAND: u32 = 12;
        const HSHELL_HIGHBIT: u32 = 0x8000;
        const HSHELL_FLASH: u32 = HSHELL_REDRAW | HSHELL_HIGHBIT;
        const HSHELL_RUDEAPPACTIVATED: u32 = HSHELL_WINDOWACTIVATED | HSHELL_HIGHBIT;
        match code {
            HSHELL_GETMINRECT => {
                // Where the minimize animation should fly to: the window's button.
                let info = unsafe { &mut *(lp.0 as *mut SHELLHOOKINFO) };
                return match self.button_screen_rect(tracker::id_of(info.hwnd)) {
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
                    self.autohide_attention(tracker::id_of(hwnd));
                }
            }
            HSHELL_REDRAW => {
                let hwnd = HWND(lp.0 as *mut _);
                {
                    let id = tracker::id_of(hwnd);
                    self.icons.retain(|k, _| k.0 != id);
                }
                self.window_apps.remove(&tracker::id_of(hwnd));
                self.refresh_window(hwnd);
                self.taskbar.invalidate();
            }
            HSHELL_WINDOWACTIVATED | HSHELL_RUDEAPPACTIVATED => self.on_foreground(HWND(lp.0 as *mut _)),
            HSHELL_LANGUAGE => self.refresh_keyboard_layout(),
            HSHELL_APPCOMMAND => return Some(LRESULT(self.on_app_command(lp) as isize)),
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
        if cfg == self.cfg_file {
            return;
        }
        log::info("config reloaded");
        self.cfg_file = cfg.clone();
        self.set_config(cfg);
    }

    /// The language changed (M27): what is open closes, and every window
    /// lays itself out again with the new strings.
    pub fn language_changed(&mut self) {
        self.close_menu();
        self.close_flyout();
        self.close_center();
        self.hide_start();
        for sw in &mut self.settings {
            sw.relayout();
        }
        self.sync_bars();
        self.desk_layout();
        self.taskbar.invalidate();
        super::glass::repaint_all();
        for sw in &self.settings {
            wex_win::uia::invalidate(sw.hwnd);
        }
        // Task Manager, Media and Downloads switch too.
        for class in ["WexTaskManager", "WexMedia", wex_core::downloads::WINDOW_CLASS] {
            wex_win::window::nudge_windows(class);
        }
    }

    /// The system's high contrast, animation or color settings changed.
    /// Whether our DirectComposition device survived: a restarted DWM takes
    /// every composition device with it, and nothing we draw shows until
    /// they are made again. The shell starts afresh (the supervisor, or we
    /// ourselves, start it again) rather than rebuild each surface. True
    /// when it is still good.
    pub fn check_composition(&mut self, why: &str) -> bool {
        let ok = unsafe { self.gfx.dcomp.CheckDeviceState() }.map(|b| b.as_bool()).unwrap_or(false);
        if ok {
            log::info(&format!("{why}: the composition device is still good"));
            self.taskbar.invalidate();
            if let Some(h) = self.desktop.as_ref().map(|d| d.hwnd) {
                invalidate(h);
            }
        } else {
            log::warn(&format!("{why}: the window compositor restarted and our composition device went with it; restarting the shell"));
            self.stats.compositor_restarts += 1;
            self.quit(EXIT_RESTART);
        }
        ok
    }

    /// [`Self::check_composition`] without a log line when all is well.
    pub fn check_composition_quietly(&mut self) -> bool {
        let ok = unsafe { self.gfx.dcomp.CheckDeviceState() }.map(|b| b.as_bool()).unwrap_or(true);
        ok || self.check_composition("minute check")
    }

    /// The clock shows the time now, and wakes at the next minute.
    pub fn refresh_clock(&mut self) {
        let _ = self.taskbar.update_clock(&self.gfx, &self.cfg);
        self.taskbar.invalidate();
        self.schedule_clock();
        self.island_minute();
    }

    /// Back from sleep: the time, the look (a schedule may have switched
    /// light and dark), the screens, power and network may all have changed
    /// meanwhile, and nothing was drawn.
    pub fn resumed(&mut self) {
        self.stats.resumes += 1;
        log::info("resumed from sleep");
        self.refresh_after_absence();
    }

    /// Back at this session after a lock, a switch to another user or a
    /// remote connection: like a wake, the time, the screens (a remote
    /// connection brings its own resolution) and the look may have changed.
    pub fn session_back(&mut self, why: &str) {
        self.stats.session_returns += 1;
        log::info(&format!("session back: {why}"));
        self.refresh_after_absence();
    }

    /// Windows says memory is low: give back what is only kept to draw
    /// faster, and the pages we are not using. Returns the pictures dropped.
    pub fn trim_memory(&mut self, why: &str) -> usize {
        use windows::Win32::System::ProcessStatus::K32EmptyWorkingSet;
        use windows::Win32::System::Threading::GetCurrentProcess;
        let n = self.gfx.trim();
        free_unused_com_dlls();
        let _ = unsafe { K32EmptyWorkingSet(GetCurrentProcess()) };
        self.stats.memory_trims += 1;
        log::info(&format!("memory trimmed ({why}): {n} kept pictures dropped"));
        n
    }

    /// Once a minute: whether Windows says memory is low, and if so trim,
    /// at most once in ten minutes.
    pub fn check_low_memory(&mut self) {
        use windows::Win32::System::Memory::{
            CreateMemoryResourceNotification, LowMemoryResourceNotification, QueryMemoryResourceNotification,
        };
        thread_local! {
            static NOTE: Option<windows::Win32::Foundation::HANDLE> =
                unsafe { CreateMemoryResourceNotification(LowMemoryResourceNotification) }.ok();
            static LAST: std::cell::Cell<Option<Instant>> = const { std::cell::Cell::new(None) };
        }
        let Some(h) = NOTE.with(|n| *n) else { return };
        let mut low = windows::core::BOOL(0);
        if unsafe { QueryMemoryResourceNotification(h, &mut low) }.is_err() || !low.as_bool() {
            return;
        }
        if LAST.with(|l| l.get()).is_some_and(|t| t.elapsed() < Duration::from_secs(600)) {
            return;
        }
        LAST.with(|l| l.set(Some(Instant::now())));
        self.trim_memory("Windows says memory is low");
    }

    fn refresh_after_absence(&mut self) {
        self.refresh_clock();
        self.access_changed();
        if let Some(i) = self.indicators.as_mut() {
            i.on_power();
            i.on_network();
        }
        if let Some(d) = &mut self.desktop {
            d.fit_to_screens();
        }
        self.position_taskbar();
        self.sync_bars();
        self.desk_layout();
        self.taskbar.invalidate();
        if let Some(h) = self.desktop.as_ref().map(|d| d.hwnd) {
            invalidate(h);
        }
    }

    pub fn access_changed(&mut self) {
        let mut now = wex_win::access::system();
        now.look.wallpaper_color = self.access.look.wallpaper_color;
        now.look.wallpaper_light = self.access.look.wallpaper_light;
        if now == self.access {
            return;
        }
        log::info(&format!(
            "system look changed: high contrast {}, animations {}, light windows/apps {}/{}, transparency {}, tablet {}",
            now.high_contrast.is_some(),
            now.animations,
            now.look.light_system,
            now.look.light_apps,
            !now.look.no_transparency,
            now.tablet
        ));
        self.access = now;
        let raw = self.cfg_raw.clone();
        // Light/dark can be switched from quick settings: keep it open, restyled.
        self.apply_config(raw, true);
    }

    /// Use config `raw` (with the accessibility settings applied) everywhere.
    /// What of Windows' own leftover pop-ups to hide (see [`super::leftover`]).
    pub(super) fn apply_leftovers(&self) {
        use super::leftover::{set, Hide};
        // The self-test runs on a throwaway machine where Windows' banners
        // would only take the foreground from the windows under test. (The
        // option, not `self.selftest`: a step runs with that taken out, and a
        // setting it changes must not turn the hiding off.)
        set(if (self.mode == Mode::Shell && self.cfg.quick.hide_windows_popups) || self.opts.selftest.is_some() {
            Hide::All
        } else {
            Hide::Nothing
        });
    }

    pub fn set_config(&mut self, raw: Config) {
        self.apply_config(raw, false);
    }

    /// `keep_open`: restyle the open flyout and notification center rather
    /// than closing them.
    pub(super) fn apply_config(&mut self, raw: Config, keep_open: bool) {
        let lang_was = wex_core::i18n::lang();
        let (lang, problem) = wex_win::lang::apply(&raw.shell.language);
        if let Some(p) = problem {
            log::warn(&format!("translations.toml: {p}"));
        }
        let lang_changed = lang != lang_was;
        if lang_changed {
            log::info(&format!("language: {} ({})", lang.code(), lang.native_name()));
            self.access.rtl = lang.rtl();
        }
        let cfg = wex_core::access::effective(&raw, &self.access);
        self.animations = wex_core::access::animations(&raw, &self.access);
        self.cfg_raw = raw;
        // Settings shows the file's values, which may change what Windows' look decides.
        self.settings_invalidate();
        if lang_changed {
            self.language_changed();
        }
        if cfg == self.cfg {
            return;
        }
        self.gfx.set_rtl(cfg.theme.rtl);
        winkey::set_shelf_triggers(cfg.tools.shelf_shake, cfg.tools.shelf_edge);
        self.close_menu();
        let rtl_changed = cfg.theme.rtl != self.cfg.theme.rtl;
        if keep_open && !rtl_changed {
            let (kind, tint, dark) = (cfg.taskbar.backdrop, cfg.theme.menu_background, cfg.theme.tokens.dark);
            let open = self.flyout.as_ref().map(|f| f.hwnd).into_iter().chain(self.quick.center.as_ref().map(|c| c.hwnd));
            for h in open {
                wex_win::backdrop::apply(h, kind, tint, dark);
                invalidate(h);
            }
        } else {
            self.close_flyout();
            self.close_center();
        }
        let tray_was = self.tray_enabled();
        let surface_was = self.cfg.surface.active;
        let awake_screen_was = self.cfg.tools.awake_screen;
        let tiling_was = self.cfg.tiling.clone();
        self.cfg = cfg;
        self.windrag_config();
        self.slideshow_config();
        if tiling_was != self.cfg.tiling {
            self.tiling_config_changed(&tiling_was);
        }
        if awake_screen_was != self.cfg.tools.awake_screen {
            self.awake_config_changed();
        }
        self.gfx.set_glass_light(!self.cfg.theme.tokens.dark);
        self.apply_leftovers();
        let shaped = self.cfg.theme.roundness != wex_win::gfx::roundness() || self.cfg.theme.text_scale != wex_win::gfx::text_scale();
        if shaped {
            // Pictures kept of rounded or written things were drawn for the old shape.
            wex_win::gfx::set_roundness(self.cfg.theme.roundness);
            wex_win::gfx::set_text_scale(self.cfg.theme.text_scale);
            wex_win::gfx::forget_prerendered();
            self.gfx.trim();
            log::info(&format!("look: roundness {:.2}, text {:.2}x", self.cfg.theme.roundness, self.cfg.theme.text_scale));
        }
        if super::packicons::set(&self.cfg.theme.icon_pack) {
            self.icon_pack_changed();
        }
        let zoom = self.cfg.surface.zoom();
        let zoomed = zoom != wex_win::gfx::ui_zoom();
        if zoomed {
            log::info(&format!("surface mode {}, drawing at {zoom:.2}x", if self.cfg.surface.active { "on" } else { "off" }));
            wex_win::gfx::set_ui_zoom(zoom);
        }
        self.pinned_keys = self.cfg.taskbar.pinned.iter().map(apps::pinned_key).collect();
        self.pins = self.cfg.taskbar.pinned.iter().map(apps::pin_of).collect();
        self.close_tbpop();
        if self.tray_enabled() && !tray_was {
            self.broadcast_taskbar_created();
        }
        self.taskbar.apply_config(&self.gfx, &self.cfg);
        for b in &mut self.bars {
            b.apply_config(&self.gfx, &self.cfg);
        }
        if self.start.is_some() {
            self.recreate_start();
        }
        self.position_taskbar();
        self.sync_bars();
        if let Some(d) = &mut self.desktop {
            d.reload_wallpaper(&self.cfg);
        }
        self.reload_glass();
        self.live_config_changed();
        self.weather_config_changed();
        self.widgets_config_changed();
        self.island_config_changed();
        let (kind, dark) = (super::fm::folder_backdrop(&self.cfg), self.cfg.theme.files.dark);
        let rtl = self.cfg.theme.rtl;
        for f in &mut self.folders {
            // The material and its light/dark variant can change, and the
            // window is drawn mirrored for a right-to-left layout.
            f.surface.set_mirror(rtl);
            wex_win::backdrop::apply_window(f.hwnd, kind, dark);
            invalidate(f.hwnd);
        }
        for s in &self.settings {
            wex_win::backdrop::apply_window(s.hwnd, kind, dark);
        }
        if zoomed {
            self.zoom_changed();
        }
        if surface_was != self.cfg.surface.active {
            self.surface_mode_changed();
        }
        self.desk_invalidate_all();
        self.schedule_clock();
        self.save_look();
        self.emoji_colour_changed();
    }

    /// The UI zoom changed (surface mode came or went, or its size): every
    /// open surface lays itself out again at the new size.
    fn zoom_changed(&mut self) {
        // Taskbars and Start were placed again above; the rest here.
        if let Some(d) = &mut self.desktop {
            d.fit_to_screens();
        }
        self.desk_layout();
        self.sync_edges();
        // Folder and Settings windows take it as a resize, once we are out of here.
        for h in self.folders.iter().map(|f| f.hwnd).chain(self.settings.iter().map(|s| s.hwnd)) {
            let (w, ht) = window::client_size(h);
            unsafe {
                let _ = PostMessageW(Some(h), WM_SIZE, WPARAM(0), LPARAM(((ht as isize & 0xFFFF) << 16) | (w as isize & 0xFFFF)));
            }
        }
        if self.flyout.is_some() {
            self.refresh_flyout();
        }
        self.close_center();
        // Start's app icons at the new size.
        let px = start_icon_px();
        if px != self.catalog.icon_px {
            self.catalog.icon_px = px;
            self.catalog.refresh(self.controller, 0);
        }
    }

    pub fn launch_simple(&mut self, file: &str, params: &str, origin: Origin) {
        self.launch(launch::request(file, params, origin));
    }

    pub(super) fn on_launched(&mut self, outcome: Outcome) {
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
        if self.restore_shown() {
            return;
        }
        self.desktop_shown = self.model.items().iter().filter(|i| !i.minimized).map(|i| i.id).collect();
        for &id in &self.desktop_shown {
            unsafe {
                let _ = ShowWindowAsync(tracker::hwnd_of(id), SW_MINIMIZE);
            }
        }
    }

    /// The windows show desktop (or Win+Home) put down and that are still
    /// down come back; false when there are none.
    pub fn restore_shown(&mut self) -> bool {
        let still_minimized: Vec<WindowId> =
            self.desktop_shown.iter().copied().filter(|id| self.model.get(*id).is_some_and(|i| i.minimized)).collect();
        self.desktop_shown.clear();
        if still_minimized.is_empty() {
            return false;
        }
        for id in still_minimized {
            unsafe {
                let _ = ShowWindowAsync(tracker::hwnd_of(id), SW_RESTORE);
            }
        }
        true
    }

    pub fn request_exit(&mut self, to_fallback: bool) {
        let code = if to_fallback && self.mode == Mode::Shell { EXIT_FALLBACK } else { EXIT_CLEAN };
        self.quit(code);
    }

    /// The Store-app host is gone for good: own the shell window ourselves.
    fn claim_shell_window(&mut self) {
        if let Some(d) = &self.desktop {
            self.claimed = shellreg::claim_shell(d.hwnd, self.controller, true);
        }
    }

    pub fn request_restart(&mut self) {
        self.quit(EXIT_RESTART);
    }

    /// Toggle Start for the Win key or Ctrl+Esc. Both can arrive for one
    /// key press (the hook and the system's SC_TASKLIST): the second is ignored.
    fn toggle_start_from(&mut self, source: u8) {
        if let Some((t, s)) = self.last_toggle {
            if s != source && t.elapsed().as_millis() < 400 {
                return;
            }
        }
        self.last_toggle = Some((Instant::now(), source));
        self.close_menu();
        self.toggle_start();
    }

    pub fn power(&mut self, p: sysactions::Power) {
        sysactions::power(p);
    }
}

/// `WEX_HANG_TEST=<file>`, under the supervisor: the first shell to start
/// (the file doesn't exist yet) makes it and stops answering for a minute,
/// so CI can check that the supervisor dumps, ends and restarts it.
fn hang_test() {
    let Some(marker) = std::env::var_os("WEX_HANG_TEST").filter(|v| !v.is_empty()) else { return };
    let marker = std::path::PathBuf::from(marker);
    if !super::supervisor::is_supervised() || marker.exists() {
        return;
    }
    let _ = std::fs::write(&marker, "hung");
    log::warn("hang test: the UI thread stops answering for 60 s");
    std::thread::sleep(std::time::Duration::from_secs(60));
}

/// Let go of the shell extensions and other COM DLLs this thread loaded
/// that say they can go (folders, menus and icons done with): with them
/// goes what they kept on the heap.
pub fn free_unused_com_dlls() {
    unsafe { windows::Win32::System::Com::CoFreeUnusedLibrariesEx(0, None) };
}
