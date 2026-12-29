//! The file manager: folder windows with tabs, a breadcrumb address bar,
//! search, a navigation pane, details and icon views, a preview pane and a
//! status bar with our own progress. They run on the shell's UI thread and
//! draw with the same renderer as the rest of the shell.
//!
//! Listing, icons and previews happen on worker threads (see `folder`);
//! the window only ever lays out and draws what is visible, so folders with
//! 100,000 items scroll as smoothly as small ones.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::time::Instant;

use wex_win::util::PathKind;

use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows::Win32::Graphics::Direct2D::ID2D1Bitmap1;
use windows::Win32::Storage::FileSystem::{GetDriveTypeW, GetLogicalDrives};
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::Shell::{SIGDN_DESKTOPABSOLUTEPARSING, SIGDN_NORMALDISPLAY};
use windows::Win32::UI::WindowsAndMessaging::*;

use wex_core::desktop::keep_hidden_extension;
use wex_core::exthost::Target;
use wex_core::files::entry::{check_name, unique_name, Visibility};
use wex_core::files::nav::{self, parse_address, Address, THIS_PC};
use wex_core::files::select::find_prefix;
use wex_core::files::view::HeaderHit;
use wex_core::files::{Column, Columns, Entry, Filter, Kind, Layout, NavHistory, NavKey, Remembered, Selection, Sort, Tabs, ViewMode};
use wex_core::filetools;
use wex_core::geom::PxRect;
use wex_core::i18n::{tr, tr_fmt};
use wex_core::menu::MenuItem;
use wex_core::{Point, Rect};
use wex_win::gfx::{DecodeFit, DecodedImage, Surface, TextStyle};
use wex_win::textbox::{TextBox, TextInput};
use wex_win::util::{loword, wide, x_of, y_of, WM_MOUSELEAVE};
use wex_win::window::{self, CreateSpec};

use super::archives;
use super::deskicons::cmd as dcmd;
use super::dragdrop::{self, Spot};
use super::fileops::{self, FileOp, FileOpDone, Then, Ui, WM_WEX_FILEOP, WM_WEX_FILEOP_PROGRESS};
use super::folder::{self, FolderMsg, IconJob, IconWorker, Prefs, WM_WEX_FOLDER};
use super::launch::{self, Origin};
use super::log;
use super::popup::Purpose;
use super::shell::{self, Shell, CLASS_FOLDER, TIMER_CARET};
use super::shellitem::{display_name, item_from_parsing_name};
use super::watch::{self, Watcher};

/// A folder changed on disk (the active tab's).
pub const WM_WEX_FMCHANGED: u32 = WM_APP + 19;
/// A `Box<PreviewMsg>` in lParam.
pub const WM_WEX_PREVIEW: u32 = WM_APP + 21;
/// Relist after changes settle.
pub const TIMER_FM_RELIST: usize = 9;
/// Typing paused in the search box: search every folder below.
pub const TIMER_FM_SEARCH: usize = 14;
/// How long typing pauses before the index is asked.
const SEARCH_PAUSE_MS: u32 = 220;

/// Commands of folder windows (menus, the command bar and keys). Item
/// commands shared with the desktop use the desktop's ids.
pub mod cmd {
    pub const VIEW_BASE: u32 = 100; // + index in ViewMode::ALL
    pub const SORT_BASE: u32 = 110; // + index in Column::ALL
    pub const SORT_ASC: u32 = 116;
    pub const SORT_DESC: u32 = 117;
    pub const PREVIEW: u32 = 118;
    pub const SHOW_HIDDEN: u32 = 119;
    pub const SHOW_EXTENSIONS: u32 = 120;
    pub const OPEN_NEW_TAB: u32 = 121;
    pub const OPEN_NEW_WINDOW: u32 = 122;
    pub const COPY_PATH: u32 = 123;
    pub const NEW_TAB: u32 = 124;
    pub const SELECT_ALL: u32 = 125;
    pub const SELECT_NONE: u32 = 126;
    pub const INVERT: u32 = 127;
    pub const TERMINAL_HERE: u32 = 128;
    pub const REFRESH: u32 = 129;
    pub const CLOSE_TAB: u32 = 130;
    pub const NEW_TEXT: u32 = 131;
    pub const EXTRACT: u32 = 132;
    pub const EXTRACT_ALL: u32 = 133;
    pub const COMPRESS_ZIP: u32 = 134;
    pub const COMPRESS_7Z: u32 = 135;
    pub const PIN_STACK: u32 = 136;
    pub const BATCH_RENAME: u32 = 160;
    pub const RESIZE: u32 = 161;
    pub const HOLDERS: u32 = 162;
    pub const DUPLICATES: u32 = 163;
    pub const UNDO_RENAME: u32 = 164;
    pub const ADD_NOTE: u32 = 165;
    pub const COLUMN_BASE: u32 = 140; // + index in Column::ALL: show/hide
}

// ---------------------------------------------------------------- metrics (DIPs)

pub const TAB_H: f32 = 40.0;
pub const STATUS_H: f32 = 28.0;
pub const HEADER_H: f32 = 32.0;
pub const SCROLL_W: f32 = 12.0;
pub const PREVIEW_W: f32 = 320.0;
pub const NAV_ROW: f32 = 40.0;
pub const TAB_MIN: f32 = 90.0;
pub const TAB_MAX: f32 = 240.0;
const SEARCH_W: f32 = 260.0;

/// The command bar's buttons.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CmdButton {
    New,
    Cut,
    Copy,
    Paste,
    Rename,
    Delete,
    Select,
    View,
    Sort,
    More,
}

impl CmdButton {
    pub const ALL: [CmdButton; 10] = [
        CmdButton::New,
        CmdButton::Cut,
        CmdButton::Copy,
        CmdButton::Paste,
        CmdButton::Rename,
        CmdButton::Delete,
        CmdButton::Select,
        CmdButton::View,
        CmdButton::Sort,
        CmdButton::More,
    ];

    /// Opens a menu (drawn with a chevron).
    pub fn dropdown(self) -> bool {
        matches!(self, CmdButton::New | CmdButton::Select | CmdButton::View | CmdButton::Sort)
    }

    pub fn tip(self) -> &'static str {
        match self {
            CmdButton::New => tr("Create a new item"),
            CmdButton::Cut => tr("Cut (Ctrl+X)"),
            CmdButton::Copy => tr("Copy (Ctrl+C)"),
            CmdButton::Paste => tr("Paste (Ctrl+V)"),
            CmdButton::Rename => tr("Rename (F2)"),
            CmdButton::Delete => tr("Delete (Delete)"),
            CmdButton::Select => tr("Select"),
            CmdButton::View => tr("View"),
            CmdButton::Sort => tr("Sort"),
            CmdButton::More => tr("See more"),
        }
    }
}

/// Folder windows draw their own title bar: the client area takes the
/// caption's place (the side and bottom resize borders stay, invisible).
pub fn nc_calc_size(hwnd: HWND, wp: WPARAM, lp: LPARAM) -> Option<LRESULT> {
    if lp.0 == 0 {
        return None;
    }
    unsafe {
        // With wParam FALSE (as during creation) lParam is a plain RECT;
        // otherwise the first rectangle of NCCALCSIZE_PARAMS.
        let rect = if wp.0 == 0 { &mut *(lp.0 as *mut RECT) } else { &mut (*(lp.0 as *mut NCCALCSIZE_PARAMS)).rgrc[0] };
        let top = rect.top;
        let r = DefWindowProcW(hwnd, WM_NCCALCSIZE, wp, lp);
        let rect = if wp.0 == 0 { &mut *(lp.0 as *mut RECT) } else { &mut (*(lp.0 as *mut NCCALCSIZE_PARAMS)).rgrc[0] };
        rect.top = top;
        if IsZoomed(hwnd).as_bool() {
            // A maximized window hangs over the screen edge by its frame.
            rect.top += resize_border(hwnd);
        }
        Some(if wp.0 == 0 { LRESULT(0) } else { r })
    }
}

/// The resize frame's thickness in pixels.
pub(super) fn resize_border(hwnd: HWND) -> i32 {
    use windows::Win32::UI::HiDpi::GetSystemMetricsForDpi;
    let dpi = window::dpi_of_window(hwnd);
    unsafe { GetSystemMetricsForDpi(SM_CYSIZEFRAME, dpi) + GetSystemMetricsForDpi(SM_CXPADDEDBORDER, dpi) }
}

/// Free and total bytes of the local drive `root` ("C:\\"). Network and
/// optical drives are not asked (they can take long to answer).
pub fn drive_space(root: &str) -> Option<(u64, u64)> {
    let root = root.to_owned();
    // A removable drive can take a while to spin up: no bar rather than a stall.
    wex_win::util::within(PATH_LOOK, move || drive_space_now(&root)).flatten()
}

fn drive_space_now(root: &str) -> Option<(u64, u64)> {
    use windows::Win32::Storage::FileSystem::GetDiskFreeSpaceExW;
    use windows::Win32::System::Diagnostics::Debug::{SetThreadErrorMode, SEM_FAILCRITICALERRORS, THREAD_ERROR_MODE};
    let w = wide(root);
    let kind = unsafe { GetDriveTypeW(windows::core::PCWSTR(w.as_ptr())) };
    if !matches!(kind, 2 | 3 | 6) {
        return None;
    }
    let (mut free, mut total) = (0u64, 0u64);
    unsafe {
        // No "insert a disk" box for an empty card reader.
        let mut old = THREAD_ERROR_MODE(0);
        let _ = SetThreadErrorMode(SEM_FAILCRITICALERRORS, Some(&mut old));
        let r = GetDiskFreeSpaceExW(windows::core::PCWSTR(w.as_ptr()), Some(&mut free), Some(&mut total), None);
        let _ = SetThreadErrorMode(old, None);
        r.ok()?;
    }
    (total > 0).then_some((free, total))
}

/// The material behind a folder window's navigation pane.
pub fn folder_backdrop(cfg: &wex_core::config::Config) -> wex_core::config::Backdrop {
    if cfg.theme.high_contrast || cfg.theme.solid || cfg.theme.wallpaper_glass {
        wex_core::config::Backdrop::None
    } else {
        cfg.files.backdrop
    }
}

/// Where everything is, for the current window size.
///
/// The Material layout: a rail on the left (the app's name, a New button,
/// places, and how full the system drive is), a top bar to its right
/// (back, forward, up, the path and search, the window buttons), and a
/// rounded panel under it holding the folder: its name, sort and view,
/// filter chips with the item actions, then the items.
#[derive(Debug, Clone, Default)]
pub struct Frame {
    pub w: f32,
    /// The app's name over the rail (part of the title bar).
    pub nav_header: Rect,
    /// Its "⋮" options button.
    pub nav_more: Rect,
    /// Minimize, maximize/restore, close.
    pub caption: [Rect; 3],
    /// The gear in the rail's header.
    pub settings: Rect,
    /// The tab strip (no height with one tab).
    pub tabs: Rect,
    pub back: Rect,
    pub forward: Rect,
    pub up: Rect,
    /// Not shown (F5 refreshes); kept for the hit test.
    pub refresh: Rect,
    pub address: Rect,
    pub search: Rect,
    pub cmds: Vec<(CmdButton, Rect)>,
    pub nav: Rect,
    /// The rounded panel the folder sits in.
    pub panel: Rect,
    /// The folder's name and what it holds.
    pub title: Rect,
    /// Cards and details, side by side.
    pub view_seg: [Rect; 2],
    /// The filter chips (one row; those that do not fit are left out).
    pub chips: Vec<(Kind, Rect)>,
    /// The chips drop their icons to fit.
    pub compact_chips: bool,
    /// The chips' row; with a selection it holds the count and the actions.
    pub row: Rect,
    /// Clears the selection (left end of the row, with a selection).
    pub clear_sel: Rect,
    /// How full the system drive is, at the foot of the rail.
    pub storage: Rect,
    pub header: Rect,
    pub items: Rect,
    pub scrollbar: Rect,
    pub preview: Rect,
    pub status: Rect,
}

/// The size of the preview pane's icon for a file it cannot show.
pub const PREVIEW_ICON: f32 = 96.0;

/// The top bar's height (and the rail's header).
pub const TOP_H: f32 = 60.0;
/// The folder's name and subtitle at the top of the panel.
pub const TITLE_H: f32 = 86.0;
/// The chips row.
pub const CHIPS_H: f32 = 36.0;
pub const STORAGE_H: f32 = 84.0;
/// The gap around the panel.
pub const PANEL_GAP: f32 = 10.0;
/// The panel's inner margin.
pub const PANEL_PAD: f32 = 24.0;
/// The panel's corners.
pub const PANEL_R: f32 = 28.0;

/// A filter chip's width for its label (`compact`: without its icon).
pub fn chip_w(k: Kind, compact: bool) -> f32 {
    let icon = if k == Kind::All || compact { 0.0 } else { 22.0 };
    (32.0 + icon + 7.4 * k.label().chars().count() as f32).round()
}

/// An item action's circle.
pub const ACTION_W: f32 = 36.0;
/// The actions shown without a selection: select all and paste.
const IDLE_ACTIONS: usize = 2;

pub fn frame(w: f32, h: f32, nav_w: f32, preview: bool, details: bool, tabs: usize) -> Frame {
    let mut f = Frame { w, ..Default::default() };
    let nav_w = nav_w.min(w * 0.4).round();
    f.nav_header = Rect::new(0.0, 0.0, nav_w, TOP_H);
    f.nav_more = Rect::new(nav_w - 46.0, 12.0, 36.0, 36.0);
    f.settings = Rect::new(nav_w - 86.0, 12.0, 36.0, 36.0);
    let new = Rect::new(14.0, TOP_H + 4.0, 116.0, 52.0);
    f.cmds.push((CmdButton::New, new));
    let storage_h = if h > 420.0 { STORAGE_H } else { 0.0 };
    f.storage = Rect::new(12.0, h - PANEL_GAP - storage_h, (nav_w - 24.0).max(0.0), storage_h);
    let nav_y = new.bottom() + 14.0;
    f.nav = Rect::new(0.0, nav_y, nav_w, (f.storage.y - 8.0 - nav_y).max(0.0));
    let x0 = nav_w;
    for (k, r) in f.caption.iter_mut().enumerate() {
        *r = Rect::new(w - PANEL_GAP - (3 - k) as f32 * 42.0 + 4.0, 13.0, 34.0, 34.0);
    }
    let b = 36.0;
    let by = (TOP_H - b) / 2.0;
    f.back = Rect::new(x0 + 4.0, by, b, b);
    f.forward = Rect::new(f.back.right() + 6.0, by, b, b);
    f.up = Rect::new(f.forward.right() + 6.0, by, b, b);
    f.refresh = Rect::default();
    let ax = f.up.right() + 10.0;
    let end = f.caption[0].x - 12.0;
    let sw = SEARCH_W.min((end - ax) * 0.4).max(120.0);
    f.search = Rect::new(end - sw, by - 2.0, sw, b + 4.0);
    f.address = Rect::new(ax, by - 2.0, (f.search.x - 10.0 - ax).max(40.0), b + 4.0);
    let tabs_h = if tabs > 1 { TAB_H } else { 0.0 };
    f.tabs = Rect::new(x0, TOP_H, (w - x0 - PANEL_GAP).max(0.0), tabs_h);
    let top = TOP_H + tabs_h;
    f.panel = Rect::new(x0, top, (w - x0 - PANEL_GAP).max(0.0), (h - top - PANEL_GAP).max(0.0));
    let p = f.panel;
    let (ix, iw) = (p.x + PANEL_PAD, (p.w - 2.0 * PANEL_PAD).max(0.0));
    // Right of the title: sort, cards or details, the view menu, more.
    let cy = p.y + 24.0;
    let more = Rect::new(ix + iw - 40.0, cy, 40.0, 40.0);
    let view = Rect::new(more.x - 8.0 - 40.0, cy, 40.0, 40.0);
    f.view_seg = [Rect::new(view.x - 8.0 - 96.0, cy, 48.0, 40.0), Rect::new(view.x - 8.0 - 48.0, cy, 48.0, 40.0)];
    let sort = Rect::new(f.view_seg[0].x - 8.0 - 116.0, cy, 116.0, 40.0);
    f.title = Rect::new(ix, p.y + 18.0, (sort.x - 12.0 - ix).max(0.0), TITLE_H - 22.0);
    // The chips, leaving room at the right end of their row for select all
    // and paste (`FolderWindow::actions`).
    let ry = p.y + TITLE_H;
    f.row = Rect::new(ix, ry, iw, CHIPS_H);
    f.clear_sel = Rect::new(ix, ry, 36.0, CHIPS_H);
    let room = iw - IDLE_ACTIONS as f32 * (ACTION_W + 4.0) - 12.0;
    let total = |compact| Kind::ALL.iter().map(|k| chip_w(*k, compact) + 8.0).sum::<f32>() - 8.0;
    f.compact_chips = total(false) > room;
    let mut x = ix;
    for k in Kind::ALL {
        let cw = chip_w(k, f.compact_chips);
        if x + cw > ix + room {
            break;
        }
        f.chips.push((k, Rect::new(x, ry, cw, CHIPS_H)));
        x += cw + 8.0;
    }
    f.cmds.extend([(CmdButton::Sort, sort), (CmdButton::View, view), (CmdButton::More, more)]);
    let body_y = ry + CHIPS_H + 12.0;
    f.status = Rect::new(p.x + 12.0, (p.bottom() - STATUS_H - 6.0).max(body_y), (p.w - 24.0).max(0.0), STATUS_H);
    let body_h = (f.status.y - body_y).max(0.0);
    let main_x = p.x + 12.0;
    let pw = if preview { PREVIEW_W.min(p.w * 0.45) } else { 0.0 };
    f.preview = Rect::new(p.right() - 12.0 - pw, body_y, pw, body_h);
    let main_w = (if pw > 0.0 { f.preview.x - 10.0 } else { p.right() - 12.0 } - main_x).max(0.0);
    let header_h = if details { HEADER_H } else { 0.0 };
    f.header = Rect::new(main_x, body_y, (main_w - SCROLL_W).max(0.0), header_h);
    f.items = Rect::new(main_x, body_y + header_h, (main_w - SCROLL_W).max(0.0), (body_h - header_h).max(0.0));
    f.scrollbar = Rect::new(main_x + main_w - SCROLL_W, body_y + header_h, SCROLL_W, f.items.h);
    f
}

impl Frame {
    /// Width of each tab when there are `n`.
    pub fn tab_w(&self, n: usize) -> f32 {
        wex_core::files::tabs::tab_width(n, self.tabs.w - 60.0, TAB_MIN, TAB_MAX)
    }

    fn tab_x(&self, i: usize, tw: f32) -> f32 {
        self.tabs.x + 8.0 + i as f32 * tw
    }

    pub fn tab_rect(&self, i: usize, tw: f32) -> Rect {
        Rect::new(self.tab_x(i, tw), self.tabs.y + 4.0, tw - 4.0, TAB_H - 8.0)
    }

    pub fn tab_close(&self, i: usize, tw: f32) -> Rect {
        Rect::new(self.tab_x(i + 1, tw) - 34.0, self.tabs.y + 8.0, 24.0, 24.0)
    }

    pub fn new_tab(&self, n: usize, tw: f32) -> Rect {
        Rect::new(self.tab_x(n, tw) + 4.0, self.tabs.y + 6.0, 28.0, 28.0)
    }

    /// The tab under `x`, if any.
    pub fn tab_at(&self, x: f32, n: usize, tw: f32) -> Option<usize> {
        wex_core::files::tabs::tab_at(x - self.tabs.x - 8.0, n, tw, 0.0)
    }
}

// ---------------------------------------------------------------- state

/// Where a tab was, for Back and Forward.
#[derive(Debug, Clone, PartialEq)]
pub struct Visit {
    pub loc: String,
    pub scroll: f32,
    pub focus: Option<String>,
}

pub struct Tab {
    pub loc: String,
    pub title: String,
    pub history: NavHistory<Visit>,
    /// Everything listed, in listing order.
    pub all: Vec<Entry>,
    /// What is shown, in display order (indices into `all`).
    pub shown: Vec<usize>,
    /// Bumped whenever `all` changes, for `order`.
    pub all_gen: u64,
    /// `all` filtered by visibility and kind, then sorted, before the typed
    /// filter: typing or clearing the filter only filters this again,
    /// rather than sorting a big folder on every key.
    pub order: Option<(OrderKey, Vec<usize>)>,
    pub sel: Selection,
    pub layout: Layout,
    pub generation: u64,
    pub loading: bool,
    /// A refresh collects here and replaces `all` when complete (no flicker).
    pub incoming: Option<Vec<Entry>>,
    pub error: Option<String>,
    /// Restore this selection when the listing comes in.
    pub restore: Option<Remembered>,
    pub scroll_to: Option<f32>,
    pub filter: String,
    /// The filter chip that is on.
    pub kind: Kind,
    pub started: Instant,
    pub first_batch_ms: Option<f64>,
    pub list_ms: Option<f64>,
    /// The listing is out of date (changed on disk while another tab was active).
    pub stale: bool,
    /// In an archive: the archive file and the folder inside it (read-only).
    pub archive: Option<(String, String)>,
}

/// What `Tab::order` was made from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct OrderKey {
    sort: Sort,
    vis: Visibility,
    kind: Kind,
    len: usize,
    gen: u64,
}

impl Tab {
    fn new(loc: &str) -> Tab {
        Tab {
            loc: loc.to_owned(),
            title: String::new(),
            history: NavHistory::new(100),
            all: Vec::new(),
            shown: Vec::new(),
            all_gen: 0,
            order: None,
            sel: Selection::new(0),
            layout: Layout::new(ViewMode::Details, 0, 1.0, 1.0, 1.0),
            generation: 0,
            loading: false,
            incoming: None,
            error: None,
            restore: None,
            scroll_to: None,
            filter: String::new(),
            kind: Kind::All,
            started: Instant::now(),
            first_batch_ms: None,
            list_ms: None,
            stale: false,
            archive: None,
        }
    }

    pub fn entry(&self, i: usize) -> Option<&Entry> {
        self.shown.get(i).and_then(|&k| self.all.get(k))
    }

    pub fn selected_entries(&self) -> Vec<&Entry> {
        self.sel.iter().filter_map(|i| self.entry(i)).collect()
    }

    pub fn selected_keys(&self) -> Vec<String> {
        self.selected_entries().iter().map(|e| e.key.clone()).collect()
    }

    fn visit(&self) -> Visit {
        Visit {
            loc: self.loc.clone(),
            scroll: self.layout.scroll_y,
            focus: self.sel.focus.and_then(|i| self.entry(i)).map(|e| e.key.clone()),
        }
    }

    /// A shell location rather than a file system folder.
    pub fn is_shell(&self) -> bool {
        nav::is_shell(&self.loc)
    }

    /// Inside an archive: read-only, and nothing in it is on disk.
    pub fn in_archive(&self) -> bool {
        self.archive.is_some()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Focus {
    Items,
    Address,
    Search,
    Rename,
}

/// What the mouse is over.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Hit {
    None,
    Tab(usize),
    TabClose(usize),
    NewTab,
    Back,
    Forward,
    Up,
    Refresh,
    Address,
    Crumb(usize),
    Search,
    Cmd(CmdButton),
    Nav(usize),
    Header(HeaderHit),
    Item(usize),
    Items,
    Scrollbar,
    Preview,
    Status,
    /// Minimize (0), maximize/restore (1), close (2).
    Caption(usize),
    /// The "⋮" in the navigation pane's header.
    NavMore,
    /// Collapse or expand a group of the navigation pane.
    NavToggle(usize),
    Settings,
    /// The progress card, and its Cancel button.
    OpCard,
    OpCancel,
    /// A filter chip.
    Chip(Kind),
    /// Cards (0) or details (1).
    ViewSeg(usize),
    /// The drive card at the foot of the rail.
    Storage,
    /// The "×" before the selection count.
    ClearSel,
}

#[derive(Debug, Clone)]
pub enum Press {
    Item { pt: Point, item: usize, select_on_release: bool, ctrl: bool, shift: bool },
    Band { start: Point, base: Option<Selection> },
    Scroll { grab: f32 },
    Column { i: usize, start_x: f32, start_w: f32 },
    Sort(usize),
    Button(Hit),
    Tab { i: usize, start_x: f32 },
}

pub struct NavEntry {
    pub label: String,
    pub loc: String,
    /// A gap above it (a new group).
    pub gap: bool,
    pub glyph: char,
    /// Part of a collapsible group (Quick access, This PC).
    pub group: Option<NavGroup>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct NavGroup {
    pub id: u8,
    /// The group's own row (with the chevron); the others are its children.
    pub header: bool,
}

impl NavEntry {
    fn new(label: impl Into<String>, loc: impl Into<String>, glyph: char) -> NavEntry {
        NavEntry { label: label.into(), loc: loc.into(), gap: false, glyph, group: None }
    }

    fn gap(mut self) -> NavEntry {
        self.gap = true;
        self
    }

    fn in_group(mut self, id: u8, header: bool) -> NavEntry {
        self.group = Some(NavGroup { id, header });
        self
    }

    pub fn is_child(&self) -> bool {
        self.group.is_some_and(|g| !g.header)
    }
}

const GROUP_QUICK: u8 = 1;
const GROUP_PC: u8 = 2;

/// The navigation pane's rows that show (children of collapsed groups do
/// not), with where they are.
pub fn nav_rows(fw: &FolderWindow) -> Vec<(usize, Rect)> {
    let f = &fw.frame;
    let mut y = f.nav.y + 4.0 - fw.nav_scroll;
    let mut out = Vec::with_capacity(fw.nav.len());
    for (i, n) in fw.nav.iter().enumerate() {
        if n.group.is_some_and(|g| !g.header && fw.nav_collapsed.contains(&g.id)) {
            continue;
        }
        if n.gap {
            y += 12.0;
        }
        out.push((i, Rect::new(f.nav.x, y, f.nav.w, NAV_ROW)));
        y += NAV_ROW;
    }
    out
}

pub struct Rename {
    pub key: String,
    pub original: String,
    pub text: TextBox,
    pub rect: Rect,
}

pub enum PreviewContent {
    Loading,
    Image(ID2D1Bitmap1, f32, f32),
    Text(String),
    Nothing,
}

pub struct PreviewState {
    pub key: String,
    pub content: PreviewContent,
}

pub struct PreviewMsg {
    pub key: String,
    pub image: Option<DecodedImage>,
    pub text: Option<String>,
}

#[derive(Debug, Default, Clone)]
pub struct FmStats {
    pub lists: u32,
    pub last_first_batch_ms: f64,
    pub last_list_ms: f64,
    /// The longest time one batch of a listing took (sorting
    /// included): how long a big folder held up the window.
    pub max_batch_ms: f64,
    pub batches: u32,
    pub last_count: usize,
    pub paints: u32,
    pub last_paint_ms: f64,
    pub max_paint_ms: f64,
    pub icons_received: usize,
    pub fileops: u32,
    pub last_fileop: Option<(String, bool, f64)>,
    /// Searches of every folder below (through the file search index).
    pub searches: u32,
}

/// A running file operation, shown as a card over the items.
pub struct OpCard {
    /// "Copying to Downloads".
    pub title: String,
    pub started: Instant,
    pub progress: wex_core::files::progress::Progress,
    pub cancel: std::sync::Arc<std::sync::atomic::AtomicBool>,
}

impl OpCard {
    /// Shown once the operation has run for a moment.
    pub fn shown(&self) -> bool {
        self.started.elapsed().as_millis() >= 700
    }
}

/// Where the progress card goes: the bottom right of the items.
pub fn op_card_rect(f: &Frame) -> Rect {
    let (w, h) = (380.0f32.min(f.items.w - 24.0), 172.0);
    Rect::new(f.items.right() - 12.0 - w, f.items.bottom() - 12.0 - h, w.max(0.0), h)
}

pub fn op_cancel_rect(f: &Frame) -> Rect {
    let c = op_card_rect(f);
    Rect::new(c.right() - 16.0 - 96.0, c.bottom() - 16.0 - 32.0, 96.0, 32.0)
}

pub struct FolderWindow {
    pub hwnd: HWND,
    pub surface: Surface,
    pub tabs: Tabs<Tab>,
    pub mode: ViewMode,
    pub sort: Sort,
    pub columns: Columns,
    pub prefs: Prefs,
    pub frame: Frame,
    pub nav_w: f32,
    pub nav: Vec<NavEntry>,
    pub nav_scroll: f32,
    /// Navigation pane groups folded away.
    pub nav_collapsed: HashSet<u8>,
    pub preview_on: bool,
    pub preview: Option<PreviewState>,
    /// Icons by `folder::icon_key`; None: there is none (do not ask again).
    pub icons: HashMap<String, Option<ID2D1Bitmap1>>,
    worker: IconWorker,
    pub last_wanted: Vec<String>,
    pub focus: Focus,
    pub focused: bool,
    pub caret_on: bool,
    pub address: Option<TextBox>,
    pub search: TextBox,
    pub rename: Option<Rename>,
    /// Rename the folder "New folder" makes once it shows up.
    rename_new: Option<String>,
    /// Typed in the search box since the index was last asked.
    pub search_pending: bool,
    pub hover: Hit,
    pub press: Option<Press>,
    pub band: Option<Rect>,
    pub typed: (String, Instant),
    /// Keys cut to the clipboard (drawn faded).
    pub cut: HashSet<String>,
    /// Paths (lower case) that have notes on them.
    pub noted: HashSet<String>,
    pub status: Option<(String, Instant)>,
    pub progress: Option<(String, f32)>,
    /// A long copy, move or delete: the progress card.
    pub op: Option<OpCard>,
    pub drive_labels: HashMap<String, String>,
    /// Free and total bytes of drives shown in This PC (None: unknown).
    pub drive_space: HashMap<String, Option<(u64, u64)>>,
    /// The view to go back to on leaving This PC, which opens as tiles.
    pub mode_outside_pc: Option<ViewMode>,
    pub utc_offset_min: i64,
    watcher: Option<Watcher>,
    pub stats: FmStats,
    next_generation: u64,
    pub drop_hover: Option<usize>,
    /// Hover, press and entrance animations.
    pub tweens: wex_core::motion::Tweens,
    /// What the hover animations last drew.
    pub shown_hover: Hit,
    /// When the items last started rising in (a folder opened, a chip was picked).
    pub chip_moved: Option<f64>,
    /// The listing the rise-in was played for.
    pub entered_gen: u64,
    /// Whether the selection bar is showing, and the count it last showed
    /// (kept while it fades out).
    pub sel_bar: bool,
    pub sel_last: usize,
}

impl FolderWindow {
    /// The focused item's path, when it is a file on disk (Quick Look).
    pub fn focused_file(&self) -> Option<std::path::PathBuf> {
        let t = self.tab();
        let e = t.entry(t.sel.focus?)?;
        (!e.folder && !e.key.starts_with("::") && !e.key.is_empty()).then(|| std::path::PathBuf::from(&e.key))
    }

    pub fn tab(&self) -> &Tab {
        self.tabs.current()
    }

    pub fn tab_mut(&mut self) -> &mut Tab {
        self.tabs.current_mut()
    }

    pub fn scale(&self) -> f32 {
        self.surface.scale()
    }

    /// A point in client pixels as the layout sees it (mirrored back in a
    /// right-to-left window).
    pub fn layout_point(&self, x: i32, y: i32) -> Point {
        let s = self.scale();
        Point::new(self.surface.mirror_x(x as f32 / s), y as f32 / s)
    }

    /// A layout point in client pixels.
    pub fn client_px(&self, p: Point) -> POINT {
        let s = self.scale();
        POINT { x: (self.surface.mirror_x(p.x) * s) as i32, y: (p.y * s) as i32 }
    }

    /// A layout point on screen.
    pub fn screen_px(&self, p: Point) -> (i32, i32) {
        let mut pt = self.client_px(p);
        unsafe {
            let _ = windows::Win32::Graphics::Gdi::ClientToScreen(self.hwnd, &mut pt);
        }
        (pt.x, pt.y)
    }

    /// Whether a command can be used now (the painter hides those that cannot).
    pub fn cmd_enabled(&self, c: CmdButton, can_paste: bool) -> bool {
        let t = self.tab();
        let n = t.sel.count();
        let shell_loc = t.is_shell();
        let virt = n > 0 && t.selected_entries().iter().any(|e| e.key.starts_with("::"));
        if t.in_archive() {
            return match c {
                CmdButton::New | CmdButton::Cut | CmdButton::Paste | CmdButton::Rename | CmdButton::Delete => false,
                CmdButton::Copy => n > 0,
                _ => true,
            };
        }
        match c {
            CmdButton::New => !shell_loc,
            CmdButton::Cut | CmdButton::Copy | CmdButton::Delete => n > 0 && !virt,
            CmdButton::Rename => n == 1 && !virt,
            CmdButton::Paste => can_paste && !shell_loc,
            _ => true,
        }
    }

    /// The item actions shown now, packed at the right end of the chips'
    /// row: with a selection, each one that works; without, select all and
    /// paste.
    pub fn actions(&self, can_paste: bool) -> Vec<(CmdButton, Rect)> {
        use CmdButton::*;
        let list: &[CmdButton] = if self.tab().sel.count() > 0 { &[Select, Cut, Copy, Paste, Rename, Delete] } else { &[Select, Paste] };
        let row = self.frame.row;
        let mut x = row.right();
        let mut out = Vec::new();
        for c in list.iter().rev().filter(|c| self.cmd_enabled(**c, can_paste)) {
            let r = Rect::new(x - ACTION_W, row.y, ACTION_W, row.h);
            x = r.x - 4.0;
            out.push((*c, r));
        }
        out.reverse();
        out
    }

    /// The panel's buttons and the item actions, in reading order.
    pub fn toolbar(&self, can_paste: bool) -> Vec<(CmdButton, Rect)> {
        self.frame.cmds.iter().copied().chain(self.actions(can_paste)).collect()
    }

    /// The preview pane's icon (96 DIPs), in pixels.
    pub fn preview_icon_px(&self) -> u32 {
        (PREVIEW_ICON * self.scale()).round() as u32
    }

    pub fn icon_px(&self) -> u32 {
        (self.mode.icon() * self.scale()).round() as u32
    }

    fn visibility(&self) -> Visibility {
        Visibility { hidden: self.prefs.show_hidden, protected: self.prefs.show_protected }
    }

    fn row_w(&self) -> f32 {
        self.columns.total()
    }

    /// Lay the items out again for the current size, mode and count.
    pub fn relayout(&mut self) {
        let (w, h) = self.surface.size_dip();
        self.frame = frame(w, h, self.nav_w, self.preview_on, self.mode == ViewMode::Details, self.tabs.len());
        let (vw, vh, row_w, mode) = (self.frame.items.w, self.frame.items.h, self.row_w(), self.mode);
        for t in self.tabs.list.iter_mut() {
            t.layout = if t.layout.mode == mode {
                t.layout.resized(t.shown.len(), vw, vh, row_w)
            } else {
                Layout::new(mode, t.shown.len(), vw, vh, row_w).with_groups(t.layout.groups.clone())
            };
        }
    }

    /// Filter, sort and lay out the active tab's entries, keeping the selection.
    pub fn rebuild(&mut self) {
        let vis = self.visibility();
        let sort = self.sort;
        let (vw, vh, row_w, mode) = (self.frame.items.w, self.frame.items.h, self.row_w(), self.mode);
        let t = self.tabs.current_mut();
        // A selection to restore waits until the item it names has been listed.
        let keep = match &t.restore {
            Some(r) if t.loading => r.clone(),
            Some(_) => t.restore.take().unwrap_or_default(),
            None => t.sel.remember(|i| t.shown.get(i).and_then(|&k| t.all.get(k)).map(|e| e.key.clone()).unwrap_or_default()),
        };
        let filter = Filter::new(&t.filter);
        let kind = t.kind;
        let key = OrderKey { sort, vis, kind, len: t.all.len(), gen: t.all_gen };
        if t.order.as_ref().map(|(k, _)| *k) != Some(key) {
            let mut order: Vec<usize> = (0..t.all.len()).filter(|&i| vis.shows(&t.all[i]) && kind.shows(&t.all[i])).collect();
            wex_core::files::entry::sort_indices(&t.all, &mut order, sort);
            t.order = Some((key, order));
        }
        let order = t.order.as_ref().map(|(_, o)| o.as_slice()).unwrap_or_default();
        let mut shown: Vec<usize> =
            if t.filter.is_empty() { order.to_vec() } else { order.iter().copied().filter(|&i| filter.matches(&t.all[i].name)).collect() };
        // This PC groups its items: folders, then drives, then network places.
        // Cards put folders above files, each under a heading.
        let groups = if t.loc == THIS_PC {
            shown.sort_by_key(|&i| nav::this_pc_group(&t.all[i].key));
            nav::group_starts(shown.iter().map(|&i| nav::this_pc_group(&t.all[i].key)))
        } else if mode == ViewMode::Cards {
            shown.sort_by_key(|&i| !t.all[i].folder);
            let starts = nav::group_starts(shown.iter().map(|&i| usize::from(!t.all[i].folder)));
            if starts.len() > 1 {
                starts
            } else {
                Vec::new()
            }
        } else {
            Vec::new()
        };
        t.shown = shown;
        let all = &t.all;
        let shown_ref = &t.shown;
        t.sel = Selection::restore(t.shown.len(), &keep, |i| all[shown_ref[i]].key.clone());
        let scroll = t.layout.scroll_y;
        t.layout = Layout::new(mode, t.shown.len(), vw, vh, row_w).with_groups(groups);
        t.layout.scroll_y = scroll;
        if let Some(y) = t.scroll_to.filter(|_| !t.loading) {
            t.layout.scroll_y = y;
            t.scroll_to = None;
        }
        t.layout.clamp_scroll();
        // Keep the restored focus in view when the selection came from elsewhere.
        if !keep.selected.is_empty() && keep.focus.is_some() {
            if let Some(f) = t.sel.focus {
                t.layout.ensure_visible(f);
            }
        }
    }

    fn set_status(&mut self, text: impl Into<String>) {
        self.status = Some((text.into(), Instant::now()));
    }
}

/// Minutes local time is ahead of UTC (now).
pub fn utc_offset_min() -> i64 {
    use windows::Win32::Foundation::FILETIME;
    use windows::Win32::Storage::FileSystem::FileTimeToLocalFileTime;
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0);
    let ticks = wex_core::files::entry::UNIX_EPOCH_TICKS + now * 10_000_000;
    let utc = FILETIME { dwLowDateTime: ticks as u32, dwHighDateTime: (ticks >> 32) as u32 };
    let mut local = FILETIME::default();
    unsafe {
        if FileTimeToLocalFileTime(&utc, &mut local).is_err() {
            return 0;
        }
    }
    let l = (local.dwHighDateTime as u64) << 32 | local.dwLowDateTime as u64;
    (l as i64 - ticks as i64) / 600_000_000
}

/// Places in the navigation pane: the user's folders, This PC and its drives, the Recycle Bin.
fn nav_entries() -> Vec<NavEntry> {
    use windows::Win32::UI::Shell::*;
    let mut out = Vec::new();
    let known = [
        (&FOLDERID_Desktop, tr("Desktop"), '\u{E8FC}'),
        (&FOLDERID_Downloads, tr("Downloads"), '\u{E896}'),
        (&FOLDERID_Documents, tr("Documents"), '\u{E8A5}'),
        (&FOLDERID_Pictures, tr("Pictures"), '\u{EB9F}'),
        (&FOLDERID_Music, tr("Music"), '\u{EC4F}'),
        (&FOLDERID_Videos, tr("Videos"), '\u{E714}'),
    ];
    let home = super::paths::user_profile().display().to_string();
    out.push(NavEntry::new(tr("Quick access"), home, '\u{E734}').in_group(GROUP_QUICK, true));
    for (id, label, glyph) in known {
        if let Ok(p) = unsafe { SHGetKnownFolderPath(id, KNOWN_FOLDER_FLAG(0), None) } {
            let path = unsafe { super::shellitem::take_string(p) };
            if !path.is_empty() {
                out.push(NavEntry::new(label, path, glyph).in_group(GROUP_QUICK, false));
            }
        }
    }
    out.push(NavEntry::new(tr("This PC"), THIS_PC, '\u{E7F8}').gap().in_group(GROUP_PC, true));
    let mask = unsafe { GetLogicalDrives() };
    for i in 0..26u32 {
        if mask & (1 << i) == 0 {
            continue;
        }
        let root = format!("{}:\\", (b'A' + i as u8) as char);
        let w = wide(&root);
        let kind = unsafe { GetDriveTypeW(windows::core::PCWSTR(w.as_ptr())) };
        // 2 removable, 3 fixed, 4 network, 5 optical, 6 RAM disk.
        if !matches!(kind, 2..=6) {
            continue;
        }
        let glyph = match kind {
            2 => '\u{E88E}',
            4 => '\u{E8CE}',
            5 => '\u{E958}',
            _ => '\u{EDA2}',
        };
        let letter = root.trim_end_matches('\\');
        // Named as Explorer names them ("Temp (D:)", "Local Disk (C:)"); a
        // network drive keeps its letter, as it can be slow to answer.
        let name = match (kind, volume_label(&w)) {
            (4, _) => letter.to_owned(),
            (_, Some(l)) => format!("{l} ({letter})"),
            (3, None) => format!("{} ({letter})", tr("Local Disk")),
            _ => letter.to_owned(),
        };
        out.push(NavEntry::new(name, root.clone(), glyph).in_group(GROUP_PC, false));
    }
    // OneDrive, when it is set up.
    if let Some(od) = std::env::var_os("OneDrive").map(|v| v.to_string_lossy().into_owned()).filter(|p| std::path::Path::new(p).is_dir()) {
        out.push(NavEntry::new("OneDrive", od, '\u{E753}').gap());
    }
    out.push(NavEntry::new(tr("Recycle Bin"), nav::RECYCLE_BIN, '\u{E74D}').gap());
    out
}

/// A local drive's volume label ("Temp"), when it has one. `root` is
/// "D:\\" as a wide string.
fn volume_label(root: &[u16]) -> Option<String> {
    let mut label = [0u16; 64];
    let ok = unsafe {
        windows::Win32::Storage::FileSystem::GetVolumeInformationW(
            windows::core::PCWSTR(root.as_ptr()),
            Some(&mut label),
            None,
            None,
            None,
            None,
        )
    };
    let end = label.iter().position(|&c| c == 0).unwrap_or(label.len());
    let s = String::from_utf16_lossy(&label[..end]);
    (ok.is_ok() && !s.trim().is_empty()).then_some(s)
}

/// A drive's label as Explorer shows it ("Local Disk (C:)"); asked once.
fn drive_label(cache: &mut HashMap<String, String>, root: &str) -> String {
    if let Some(l) = cache.get(root) {
        return l.clone();
    }
    // A mapped network drive that has gone can take long to answer.
    let r = root.to_owned();
    let label = wex_win::util::within(PATH_LOOK, move || unsafe {
        let _ = windows::Win32::System::Com::CoInitializeEx(None, windows::Win32::System::Com::COINIT_APARTMENTTHREADED);
        let l = item_from_parsing_name(&r).ok().map(|i| display_name(&i, SIGDN_NORMALDISPLAY));
        windows::Win32::System::Com::CoUninitialize();
        l
    })
    .flatten()
    .filter(|s| !s.is_empty());
    let label = label.unwrap_or_else(|| root.trim_end_matches('\\').to_owned());
    cache.insert(root.to_owned(), label.clone());
    label
}

/// The title of a location (the tab and window caption).
fn location_title(loc: &str, drives: &mut HashMap<String, String>) -> String {
    if let Some((scope, q)) = nav::parse_search(loc) {
        return format!("\u{201c}{q}\u{201d} in {}", location_title(scope, drives));
    }
    if nav::is_shell(loc) || loc.to_ascii_lowercase().starts_with("shell:") {
        return item_from_parsing_name(loc).ok().map(|i| display_name(&i, SIGDN_NORMALDISPLAY)).unwrap_or_else(|| loc.to_owned());
    }
    let crumbs = nav::crumbs(loc);
    match crumbs.len() {
        0 => loc.to_owned(),
        1 if !loc.starts_with(r"\\") => drive_label(drives, &crumbs[0].target),
        _ => crumbs.last().map(|c| c.label.clone()).unwrap_or_default(),
    }
}

/// The breadcrumbs shown for a location: This PC and the drive's label first.
pub fn breadcrumbs(loc: &str, drives: &mut HashMap<String, String>, title: &str) -> Vec<nav::Crumb> {
    if let Some((scope, q)) = nav::parse_search(loc) {
        let scope_title = location_title(scope, drives);
        let mut v = breadcrumbs(scope, drives, &scope_title);
        v.push(nav::Crumb { label: tr_fmt("Search \u{201c}{q}\u{201d}", &[("q", &q)]), target: loc.to_owned() });
        return v;
    }
    if nav::is_shell(loc) {
        let mut v = Vec::new();
        if loc != THIS_PC && loc.contains('\\') {
            v.push(nav::Crumb { label: tr("This PC").into(), target: THIS_PC.into() });
        }
        v.push(nav::Crumb { label: title.to_owned(), target: loc.to_owned() });
        return v;
    }
    let mut c = nav::crumbs(loc);
    if let Some(first) = c.first_mut() {
        if !loc.starts_with(r"\\") {
            first.label = drive_label(drives, &first.target);
            c.insert(0, nav::Crumb { label: tr("This PC").into(), target: THIS_PC.into() });
        }
    }
    c
}

/// A real location for what the address bar or a link names: `shell:`
/// names and environment variables resolved; None if it does not exist.
fn resolve(text: &str) -> Option<String> {
    let t = wex_win::util::expand_env(text);
    if nav::is_shell(&t) {
        return Some(t);
    }
    let item = item_from_parsing_name(&t).ok()?;
    let key = display_name(&item, SIGDN_DESKTOPABSOLUTEPARSING);
    (!key.is_empty()).then_some(key)
}

const TEXT_PREVIEW: &[&str] = &[
    "txt",
    "md",
    "log",
    "ini",
    "cfg",
    "conf",
    "toml",
    "json",
    "xml",
    "yaml",
    "yml",
    "csv",
    "tsv",
    "rs",
    "c",
    "h",
    "cpp",
    "hpp",
    "cs",
    "py",
    "js",
    "ts",
    "tsx",
    "jsx",
    "java",
    "go",
    "rb",
    "php",
    "html",
    "htm",
    "css",
    "scss",
    "ps1",
    "psm1",
    "bat",
    "cmd",
    "sh",
    "sql",
    "reg",
    "gitignore",
    "editorconfig",
    "lua",
    "kt",
    "swift",
    "vb",
    "props",
    "targets",
    "csproj",
    "sln",
    "inf",
];
const IMAGE_PREVIEW: &[&str] = &["jpg", "jpeg", "png", "gif", "bmp", "tif", "tiff", "webp", "ico", "heic", "heif", "avif", "jxl", "jfif"];

/// The folder a launch request names, if any, and an item to select in it:
/// `explorer.exe` with its arguments, a folder's path, or a shell folder.
pub(super) fn folder_for(req: &launch::Request) -> Option<(String, Option<String>)> {
    if req.elevate {
        return None;
    }
    let file = req.file.trim().trim_matches('"');
    let base = file.rsplit(['\\', '/']).next().unwrap_or(file).to_ascii_lowercase();
    if base == "explorer.exe" || base == "explorer" {
        let a = nav::explorer_args(&req.params);
        let loc = match a.loc {
            Some(l) => resolve(&l).filter(|l| is_folder_loc(l))?,
            None => super::paths::user_profile().display().to_string(),
        };
        return Some((loc, a.select));
    }
    if !req.params.trim().is_empty() {
        return None;
    }
    if file.starts_with("::") || file.to_ascii_lowercase().starts_with("shell:") {
        return resolve(file).filter(|l| is_folder_loc(l)).map(|l| (l, None));
    }
    let p = std::path::Path::new(file);
    (p.is_absolute() && looks_like_folder(file)).then(|| (nav::tidy(file), None))
}

/// How long the window waits for a drive to say what a path is. A drive
/// that takes longer (asleep, or a network that has gone) gets a window
/// anyway, and the listing says what happened.
pub const PATH_LOOK: std::time::Duration = std::time::Duration::from_millis(300);

/// A folder, or a place that did not answer in time (which may be one).
fn looks_like_folder(path: &str) -> bool {
    matches!(wex_win::util::path_kind(path, PATH_LOOK), PathKind::Folder | PathKind::NoAnswer)
}

/// Places a folder window can show: folders, This PC and the Recycle Bin.
fn is_folder_loc(loc: &str) -> bool {
    loc == THIS_PC || loc == nav::RECYCLE_BIN || (!loc.starts_with("::") && looks_like_folder(loc))
}

/// Read a preview of `key` on a worker thread.
fn spawn_preview(target: HWND, key: String, ext: String, w: u32, h: u32) {
    let target = target.0 as isize;
    log::spawn("fm", move || {
        let mut msg = PreviewMsg { key: key.clone(), image: None, text: None };
        if IMAGE_PREVIEW.contains(&ext.as_str()) {
            msg.image = wex_win::gfx::decode_image(&key, DecodeFit::Contain(w.max(1), h.max(1))).ok();
        } else if TEXT_PREVIEW.contains(&ext.as_str()) {
            use std::io::Read;
            let mut buf = Vec::new();
            if let Ok(f) = std::fs::File::open(&key) {
                let _ = f.take(64 * 1024).read_to_end(&mut buf);
            }
            msg.text = Some(decode_text(&buf).lines().take(200).collect::<Vec<_>>().join("\n"));
        }
        let ptr = Box::into_raw(Box::new(msg));
        unsafe {
            if PostMessageW(Some(HWND(target as *mut _)), WM_WEX_PREVIEW, WPARAM(0), LPARAM(ptr as isize)).is_err() {
                drop(Box::from_raw(ptr));
            }
        }
    });
}

/// Text from bytes: UTF-16 with a BOM, else UTF-8 (lossy).
fn decode_text(b: &[u8]) -> String {
    if b.len() >= 2 && b[0] == 0xFF && b[1] == 0xFE {
        let units: Vec<u16> = b[2..].chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).collect();
        return String::from_utf16_lossy(&units);
    }
    let b = b.strip_prefix(&[0xEF, 0xBB, 0xBF]).unwrap_or(b);
    String::from_utf8_lossy(b).replace('\t', "    ")
}

fn key_down(vk: VIRTUAL_KEY) -> bool {
    unsafe { GetKeyState(vk.0 as i32) < 0 }
}

// ---------------------------------------------------------------- the shell's side

impl Shell {
    fn fm_index(&self, hwnd: HWND) -> Option<usize> {
        self.folders.iter().position(|f| f.hwnd == hwnd)
    }

    pub fn fm(&mut self, hwnd: HWND) -> Option<&mut FolderWindow> {
        self.folders.iter_mut().find(|f| f.hwnd == hwnd)
    }

    pub fn is_folder_window(&self, hwnd: HWND) -> bool {
        self.folders.iter().any(|f| f.hwnd == hwnd)
    }

    /// Start what `req` names, unless it is a folder: those open here.
    pub fn launch(&mut self, req: launch::Request) {
        if self.cfg.files.open_folders && req.origin != Origin::SelfTest {
            if let Some((loc, select)) = folder_for(&req) {
                log::info(&format!("opening {:?} here (asked for {:?} {:?})", loc, req.file, req.params));
                if self.open_folder_window_selecting(&loc, select).is_some() {
                    self.on_launched(launch::Outcome { request: req, error: None, pid: None });
                    return;
                }
            }
        }
        launch::spawn(req, self.controller);
    }

    /// Open a folder window at `loc` (a path, `::{CLSID}` or `shell:` name).
    pub fn open_folder_window(&mut self, loc: &str) -> Option<HWND> {
        self.open_folder_window_selecting(loc, None)
    }

    /// Open a folder window at `loc`, selecting `select` (a parsing name) once it is listed.
    pub fn open_folder_window_selecting(&mut self, loc: &str, select: Option<String>) -> Option<HWND> {
        let t0 = std::time::Instant::now();
        let loc = resolve(loc).unwrap_or_else(|| loc.to_owned());
        // Files opened from archives in earlier runs: once, with the first window.
        static CLEANED: std::sync::Once = std::sync::Once::new();
        CLEANED.call_once(|| {
            log::spawn("fm", archives::clean_old_temp);
        });
        let mon = window::monitor_of_window(unsafe { GetForegroundWindow() }).or_else(window::primary_monitor)?;
        let scale = wex_win::gfx::ui_scale(mon.dpi);
        let (w, h) = (((1100.0 * scale) as i32).min(mon.work.width() - 40), ((720.0 * scale) as i32).min(mon.work.height() - 40));
        // Cascade from the last window, like Explorer.
        let n = self.folders.len() as i32 % 8;
        let off = (28.0 * scale) as i32 * n;
        let left = mon.work.left + (mon.work.width() - w) / 2 + off - (28.0 * scale) as i32 * 3;
        let top = mon.work.top + (mon.work.height() - h) / 2 + off - (28.0 * scale) as i32 * 2;
        let rect = PxRect::new(left.max(mon.work.left), top.max(mon.work.top), left.max(mon.work.left) + w, top.max(mon.work.top) + h);
        let hwnd = match window::create_window(&CreateSpec {
            class: CLASS_FOLDER,
            title: tr("File Explorer"),
            style: WS_OVERLAPPEDWINDOW,
            ex_style: WS_EX_APPWINDOW | WS_EX_NOREDIRECTIONBITMAP,
            rect,
            owner: None,
        }) {
            Ok(h) => h,
            Err(e) => {
                log::error(&format!("folder window: {e}"));
                return None;
            }
        };
        // Have Windows measure the frame again now that the wndproc knows
        // this is a folder window: the caption becomes client area.
        unsafe {
            let _ = SetWindowPos(hwnd, None, 0, 0, 0, 0, SWP_FRAMECHANGED | SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE);
        }
        let (cw, ch) = window::client_size(hwnd);
        let surface = match Surface::new(&self.gfx, hwnd, cw, ch, window::dpi_of_window(hwnd)) {
            Ok(mut s) => {
                // A right-to-left layout is the left-to-right one, mirrored.
                s.set_mirror(self.cfg.theme.rtl);
                s.set_label("folder");
                s
            }
            Err(e) => {
                log::error(&format!("folder surface: {e}"));
                unsafe {
                    let _ = DestroyWindow(hwnd);
                }
                return None;
            }
        };
        wex_win::backdrop::apply_window(hwnd, folder_backdrop(&self.cfg), self.cfg.theme.files.dark);
        set_window_icon(hwnd);
        let theme = &self.cfg.theme;
        let mut search = TextBox::new(TextStyle::new(&theme.font_family, theme.font_size));
        search.placeholder = tr("Search").into();
        search.a11y = Some((hwnd, wex_core::a11y::id(fax::EDIT, 1)));
        let mode = ViewMode::parse(&self.cfg.files.view).unwrap_or_default();
        let sort = Sort { column: Column::parse(&self.cfg.files.sort).unwrap_or_default(), descending: self.cfg.files.sort_descending };
        let columns = Columns::parse(&self.cfg.files.columns).unwrap_or_default();
        let fw = FolderWindow {
            hwnd,
            surface,
            tabs: Tabs::new(Tab::new(&loc)),
            mode,
            sort,
            columns,
            prefs: folder::explorer_prefs(),
            frame: Frame::default(),
            nav_w: 220.0,
            nav: nav_entries(),
            nav_scroll: 0.0,
            nav_collapsed: HashSet::new(),
            preview_on: self.cfg.files.preview,
            preview: None,
            icons: HashMap::new(),
            worker: IconWorker::new(hwnd, 2),
            last_wanted: Vec::new(),
            focus: Focus::Items,
            focused: true,
            caret_on: true,
            address: None,
            search,
            rename: None,
            rename_new: None,
            search_pending: false,
            hover: Hit::None,
            press: None,
            band: None,
            typed: (String::new(), Instant::now()),
            cut: HashSet::new(),
            noted: HashSet::new(),
            status: None,
            progress: None,
            drive_labels: HashMap::new(),
            drive_space: HashMap::new(),
            mode_outside_pc: None,
            op: None,
            utc_offset_min: utc_offset_min(),
            watcher: None,
            stats: FmStats::default(),
            next_generation: 1,
            drop_hover: None,
            tweens: Default::default(),
            shown_hover: Hit::None,
            chip_moved: None,
            entered_gen: u64::MAX,
            sel_bar: false,
            sel_last: 0,
        };
        self.folders.push(fw);
        if let Some(fw) = self.fm(hwnd) {
            fw.relayout();
        }
        self.fm_go(hwnd, &loc, None);
        if let (Some(k), Some(fw)) = (select, self.fm(hwnd)) {
            fw.tab_mut().restore = Some(Remembered::keys([k]));
        }
        dragdrop::register(hwnd);
        // Drawn before it shows: DWM opens it with its content.
        self.fm_paint(hwnd);
        window::show_drawn(hwnd, SW_SHOWNORMAL);
        unsafe {
            let _ = SetForegroundWindow(hwnd);
        }
        self.refresh_window(hwnd);
        self.fm_paint(hwnd);
        let ms = t0.elapsed().as_secs_f64() * 1000.0;
        wex_win::gfx::record_latency(wex_core::perf::lat::FOLDER_OPEN, ms);
        log::info(&format!("folder window opened at {loc:?} in {ms:.1} ms"));
        Some(hwnd)
    }

    fn fm_closed(&mut self, hwnd: HWND) {
        if let Some(i) = self.fm_index(hwnd) {
            dragdrop::revoke(hwnd);
            self.folders.remove(i);
            log::info("folder window closed");
            if self.folders.is_empty() {
                super::shell::free_unused_com_dlls();
            }
        }
        self.refresh_window(hwnd);
    }

    /// Show `loc` in the active tab. `back`: returning to a visit (no new history entry).
    pub fn fm_go(&mut self, hwnd: HWND, loc: &str, back: Option<Visit>) {
        let Some(fw) = self.fm(hwnd) else { return };
        let loc = loc.to_owned();
        let title = location_title(&loc, &mut fw.drive_labels);
        let gen = fw.next_generation;
        fw.next_generation += 1;
        let first = fw.tab().generation == 0;
        let t = fw.tabs.current_mut();
        if !first && back.is_none() && t.loc != loc {
            let v = t.visit();
            t.history.visit(v);
        }
        t.loc = loc.clone();
        t.archive = if nav::parse_search(&loc).is_some() { None } else { archives::split(&loc) };
        t.title = title;
        t.generation = gen;
        t.all.clear();
        t.all_gen += 1;
        t.shown.clear();
        t.sel = Selection::new(0);
        t.loading = true;
        t.incoming = None;
        t.error = None;
        t.filter.clear();
        t.kind = Kind::All;
        t.started = Instant::now();
        t.first_batch_ms = None;
        t.stale = false;
        t.restore = back.as_ref().and_then(|v| v.focus.clone()).map(|k| Remembered::keys([k]));
        t.scroll_to = back.map(|v| v.scroll);
        fw.search.edit.set_text("");
        fw.address = None;
        fw.rename = None;
        if fw.focus != Focus::Items {
            fw.focus = Focus::Items;
        }
        fw.preview = None;
        // This PC reads best as tiles (with how full each drive is); the
        // details view comes back on leaving it.
        if loc == THIS_PC && fw.mode == ViewMode::Details {
            fw.mode_outside_pc = Some(fw.mode);
            fw.mode = ViewMode::Tiles;
            fw.relayout();
        } else if loc != THIS_PC {
            if let Some(m) = fw.mode_outside_pc.take() {
                fw.mode = m;
                fw.relayout();
            }
        }
        fw.rebuild();
        let hide = fw.prefs.hide_extensions;
        folder::spawn_list(hwnd, gen, loc.clone(), hide);
        self.fm_watch(hwnd);
        self.fm_update_title(hwnd);
        shell::invalidate(hwnd);
        // A folder's notes come and go with it.
        if unsafe { GetForegroundWindow() } == hwnd || self.sticky.shown_for == hwnd.0 as isize {
            self.notes_sync();
        }
    }

    /// Search the folder in view and every folder below it for what the
    /// search box holds, through the file search index: the tab shows the
    /// results (one Back returns to the folder). Without an index, the
    /// box goes on filtering this folder only.
    pub fn fm_search_everywhere(&mut self, hwnd: HWND) {
        let Some(fw) = self.fm(hwnd) else { return };
        fw.search_pending = false;
        let q = fw.search.edit.text().trim().to_owned();
        let loc = fw.tab().loc.clone();
        let in_results = nav::parse_search(&loc);
        let scope = match in_results {
            Some((scope, _)) => scope.to_owned(),
            None if !nav::is_shell(&loc) && !loc.starts_with(r"\\") && !loc.to_ascii_lowercase().starts_with("shell:") => loc.clone(),
            None => return,
        };
        if q.is_empty() {
            if in_results.is_some() {
                self.fm_go(hwnd, &scope, None);
                if let Some(fw) = self.fm(hwnd) {
                    fw.focus = Focus::Search;
                }
            }
            return;
        }
        let target = nav::search_loc(&scope, &q);
        if target == loc {
            return;
        }
        // Asked once per pause in typing; cheap (a local pipe).
        if wex_win::search::available().is_none() {
            log::info("file search: no index; filtering this folder only");
            return;
        }
        let text = fw.search.edit.text().to_owned();
        // New results replace the last ones in place; the first leave the
        // folder behind in Back.
        let back = in_results.map(|_| Visit { loc: target.clone(), scroll: 0.0, focus: None });
        self.fm_go(hwnd, &target, back);
        let Some(fw) = self.fm(hwnd) else { return };
        fw.search.edit.set_text(&text);
        fw.focus = Focus::Search;
        fw.stats.searches += 1;
        shell::invalidate(hwnd);
    }

    /// List the active tab again (after a change), keeping the selection and scroll.
    pub fn fm_refresh(&mut self, hwnd: HWND) {
        let Some(fw) = self.fm(hwnd) else { return };
        let gen = fw.next_generation;
        fw.next_generation += 1;
        let hide = fw.prefs.hide_extensions;
        let t = fw.tab_mut();
        t.generation = gen;
        t.incoming = Some(Vec::new());
        t.loading = true;
        t.started = Instant::now();
        t.stale = false;
        let loc = t.loc.clone();
        folder::spawn_list(hwnd, gen, loc, hide);
    }

    fn fm_watch(&mut self, hwnd: HWND) {
        let Some(fw) = self.fm(hwnd) else { return };
        fw.watcher = None;
        let loc = fw.tab().loc.clone();
        // In an archive: its folder, which tells when the archive changes.
        let loc = match &fw.tab().archive {
            Some((a, _)) => Path::new(a).parent().map(|p| p.to_string_lossy().into_owned()).unwrap_or_default(),
            None => loc,
        };
        if !loc.is_empty() && !nav::is_shell(&loc) && !loc.starts_with(r"\\") {
            fw.watcher = watch::start_dirs(vec![PathBuf::from(&loc)], hwnd, WM_WEX_FMCHANGED, false);
        }
    }

    fn fm_update_title(&mut self, hwnd: HWND) {
        let Some(fw) = self.fm(hwnd) else { return };
        let title = fw.tab().title.clone();
        let w = wide(&title);
        unsafe {
            let _ = SetWindowTextW(hwnd, windows::core::PCWSTR(w.as_ptr()));
        }
        self.refresh_window(hwnd);
    }

    fn fm_listed(&mut self, hwnd: HWND, msg: FolderMsg) {
        let started = Instant::now();
        let entries_msg = matches!(msg, FolderMsg::Entries { .. });
        self.fm_listed_inner(hwnd, msg);
        if entries_msg {
            if let Some(fw) = self.fm(hwnd) {
                let took = started.elapsed().as_secs_f64() * 1000.0;
                fw.stats.batches += 1;
                fw.stats.max_batch_ms = fw.stats.max_batch_ms.max(took);
            }
        }
    }

    fn fm_listed_inner(&mut self, hwnd: HWND, msg: FolderMsg) {
        let gfx = self.gfx.clone();
        let Some(fw) = self.fm(hwnd) else { return };
        match msg {
            FolderMsg::Entries { generation, entries, done, ms, error } => {
                // A listing for a tab that has moved on is dropped.
                let Some(ti) = fw.tabs.list.iter().position(|t| t.generation == generation) else { return };
                let active = ti == fw.tabs.active;
                let t = &mut fw.tabs.list[ti];
                if t.first_batch_ms.is_none() {
                    t.first_batch_ms = Some(ms);
                }
                match &mut t.incoming {
                    Some(buf) => buf.extend(entries),
                    None => {
                        t.all.extend(entries);
                        t.all_gen += 1;
                    }
                }
                if done {
                    if let Some(buf) = t.incoming.take() {
                        // Remember the selection by key before the indices change.
                        if t.restore.is_none() {
                            let (all, shown) = (&t.all, &t.shown);
                            t.restore =
                                Some(t.sel.remember(|i| shown.get(i).and_then(|&k| all.get(k)).map(|e| e.key.clone()).unwrap_or_default()));
                        }
                        t.shown.clear();
                        t.all = buf;
                        t.all_gen += 1;
                    }
                    t.loading = false;
                    t.error = error;
                    t.list_ms = Some(ms);
                    let (count, first) = (t.all.len(), t.first_batch_ms.unwrap_or(ms));
                    fw.stats.lists += 1;
                    fw.stats.last_list_ms = ms;
                    fw.stats.last_first_batch_ms = first;
                    fw.stats.last_count = count;
                    log::info(&format!("folder {:?}: {count} items in {ms:.1} ms (first batch {first:.1} ms)", fw.tabs.list[ti].loc));
                }
                if active && (done || fw.tabs.list[ti].incoming.is_none()) {
                    fw.rebuild();
                    if done {
                        // A new folder waits to be renamed.
                        if let Some(k) = fw.rename_new.clone() {
                            let t = fw.tab();
                            if let Some(i) = (0..t.shown.len()).find(|&i| t.entry(i).is_some_and(|e| e.key.eq_ignore_ascii_case(&k))) {
                                fw.rename_new = None;
                                self.fm_start_rename(hwnd, i);
                            }
                        }
                        self.fm_selection_changed(hwnd);
                    }
                    shell::invalidate(hwnd);
                }
            }
            FolderMsg::Kinds { generation, kinds } => {
                let Some(ti) = fw.tabs.list.iter().position(|t| t.generation == generation) else { return };
                let active = ti == fw.tabs.active;
                let t = &mut fw.tabs.list[ti];
                let named: std::collections::HashMap<String, String> = kinds.into_iter().collect();
                let incoming = t.incoming.iter_mut().flatten();
                for e in t.all.iter_mut().chain(incoming) {
                    if !e.folder && e.kind.is_empty() {
                        if let Some(k) = named.get(&e.ext()) {
                            e.kind = k.clone();
                        }
                    }
                }
                t.all_gen += 1;
                if active && t.incoming.is_none() {
                    fw.rebuild();
                    shell::invalidate(hwnd);
                }
            }
            FolderMsg::Icons { px, icons } => {
                fw.stats.icons_received += icons.len();
                for (key, pixels) in icons {
                    let bmp = if pixels.is_empty() {
                        None
                    } else {
                        let img = DecodedImage { width: px, height: px, stride: px * 4, pixels, source_size: (px, px) };
                        gfx.bitmap_from_pixels(&img).ok()
                    };
                    fw.last_wanted.retain(|k| *k != key);
                    fw.icons.insert(key, bmp);
                }
                shell::invalidate(hwnd);
            }
        }
    }

    /// Ask for the icons of what is visible (called while painting).
    pub fn fm_want_icons(fw: &mut FolderWindow) {
        let px = fw.icon_px();
        let thumbs = fw.mode.thumbnails();
        let t = fw.tabs.current();
        let mut jobs = Vec::new();
        let mut keys = Vec::new();
        for i in t.layout.visible() {
            if let Some(e) = t.entry(i) {
                let job = IconJob::for_entry(e, px, thumbs);
                if !fw.icons.contains_key(&job.key) && !keys.contains(&job.key) {
                    keys.push(job.key.clone());
                    jobs.push(job);
                }
            }
        }
        // The preview pane's big icon, for a file with nothing to preview.
        if let Some(ps) = fw.preview.as_ref().filter(|ps| matches!(ps.content, PreviewContent::Nothing)) {
            if let Some(e) = t.sel.first().and_then(|i| t.entry(i)).filter(|e| e.key == ps.key) {
                let job = IconJob::for_entry(e, fw.preview_icon_px(), false);
                if !fw.icons.contains_key(&job.key) && !keys.contains(&job.key) {
                    keys.push(job.key.clone());
                    jobs.push(job);
                }
            }
        }
        // Navigation pane icons (small).
        let npx = (16.0 * fw.scale()).round() as u32;
        for n in &fw.nav {
            let e = Entry { key: n.loc.clone(), file_name: n.loc.clone(), folder: true, attrs: 0x1, ..Default::default() };
            let job = IconJob::for_entry(&e, npx, false);
            if !fw.icons.contains_key(&job.key) && !keys.contains(&job.key) {
                keys.push(job.key.clone());
                jobs.push(job);
            }
        }
        if keys != fw.last_wanted {
            let gen = t.generation;
            fw.last_wanted = keys;
            fw.worker.want(gen, jobs);
        }
    }

    fn fm_selection_changed(&mut self, hwnd: HWND) {
        let Some(fw) = self.fm(hwnd) else { return };
        if !fw.preview_on {
            return;
        }
        let one = {
            let t = fw.tab();
            let sel = t.selected_entries();
            (sel.len() == 1).then(|| sel[0].clone())
        };
        let Some(e) = one else {
            fw.preview = None;
            return;
        };
        if fw.preview.as_ref().is_some_and(|p| p.key == e.key) {
            return;
        }
        let ext = e.ext();
        let wants = !e.folder && (IMAGE_PREVIEW.contains(&ext.as_str()) || TEXT_PREVIEW.contains(&ext.as_str()));
        fw.preview =
            Some(PreviewState { key: e.key.clone(), content: if wants { PreviewContent::Loading } else { PreviewContent::Nothing } });
        if wants {
            let s = fw.scale();
            let (w, h) = ((fw.frame.preview.w * s) as u32, (fw.frame.preview.h * 0.6 * s) as u32);
            spawn_preview(hwnd, e.key, ext, w, h);
        }
    }

    fn fm_previewed(&mut self, hwnd: HWND, msg: PreviewMsg) {
        let gfx = self.gfx.clone();
        let Some(fw) = self.fm(hwnd) else { return };
        let Some(p) = fw.preview.as_mut().filter(|p| p.key == msg.key) else { return };
        p.content = if let Some(img) = msg.image {
            let s = fw.surface.scale();
            match gfx.bitmap_from_pixels(&img) {
                Ok(b) => PreviewContent::Image(b, img.width as f32 / s, img.height as f32 / s),
                Err(_) => PreviewContent::Nothing,
            }
        } else if let Some(t) = msg.text {
            PreviewContent::Text(t)
        } else {
            PreviewContent::Nothing
        };
        shell::invalidate(hwnd);
    }

    // ------------------------------------------------------------ opening

    /// Open item `i` of the active tab: folders here (or in a new tab), files with their program.
    pub(super) fn fm_open_items(&mut self, hwnd: HWND, items: Vec<usize>, new_tab: bool) {
        let Some(fw) = self.fm(hwnd) else { return };
        let mut entries: Vec<Entry> = items.iter().filter_map(|&i| fw.tab().entry(i).cloned()).collect();
        // Files in an archive are taken out to a temporary folder, then opened.
        if let Some((archive, _)) = fw.tab().archive.clone() {
            let inner: Vec<String> = entries.iter().filter(|e| !e.folder).filter_map(|e| archives::split(&e.key).map(|(_, i)| i)).collect();
            entries.retain(|e| e.folder);
            if !inner.is_empty() {
                let dest = archives::fresh_temp().to_string_lossy().into_owned();
                self.fm_fileop(hwnd, FileOp::Extract { archive, items: inner, dest, then: Then::Open });
            }
        }
        // An archive opens as a folder.
        for e in &mut entries {
            if !e.folder && !e.key.starts_with("::") && archives::is_archive_name(&e.file_name) {
                e.folder = true;
            }
        }
        let folders: Vec<&Entry> = entries.iter().filter(|e| e.folder).collect();
        let media: Vec<String> = entries
            .iter()
            .filter(|e| !e.folder && !e.key.starts_with("::") && wex_core::media::is_media(std::path::Path::new(&e.key)))
            .map(|e| e.key.clone())
            .collect();
        let media_opened = !media.is_empty() && super::quicklook::open_media(&media);
        for e in entries.iter().filter(|e| !e.folder && !(media_opened && media.contains(&e.key))) {
            let file = if e.key.starts_with("::") { format!("shell:{}", e.key) } else { e.key.clone() };
            self.launch_simple(&file, "", Origin::Menu);
        }
        match folders.as_slice() {
            [] => {}
            [one] if !new_tab => {
                let k = one.key.clone();
                self.fm_go(hwnd, &k, None);
            }
            many => {
                let keys: Vec<String> = many.iter().map(|e| e.key.clone()).collect();
                for k in keys {
                    self.fm_new_tab(hwnd, &k, false);
                }
            }
        }
    }

    pub fn fm_new_tab(&mut self, hwnd: HWND, loc: &str, activate: bool) {
        let Some(fw) = self.fm(hwnd) else { return };
        let prev = fw.tabs.active;
        let at = fw.tabs.open(Tab::new(loc), true);
        fw.relayout();
        self.fm_go(hwnd, loc, None);
        if !activate {
            if let Some(fw) = self.fm(hwnd) {
                fw.tabs.active = if prev >= at { prev + 1 } else { prev };
                fw.relayout();
            }
            self.fm_tab_switched(hwnd);
        }
    }

    fn fm_close_tab(&mut self, hwnd: HWND, i: usize) {
        let Some(fw) = self.fm(hwnd) else { return };
        if fw.tabs.len() <= 1 {
            unsafe {
                let _ = PostMessageW(Some(hwnd), WM_CLOSE, WPARAM(0), LPARAM(0));
            }
            return;
        }
        fw.tabs.close(i);
        self.fm_tab_switched(hwnd);
    }

    fn fm_tab_switched(&mut self, hwnd: HWND) {
        let Some(fw) = self.fm(hwnd) else { return };
        fw.relayout();
        fw.rename = None;
        fw.address = None;
        fw.focus = Focus::Items;
        fw.preview = None;
        let (filter, stale) = (fw.tab().filter.clone(), fw.tab().stale);
        fw.search.edit.set_text(&filter);
        fw.rebuild();
        self.fm_watch(hwnd);
        if stale {
            self.fm_refresh(hwnd);
        }
        self.fm_update_title(hwnd);
        self.fm_selection_changed(hwnd);
        shell::invalidate(hwnd);
    }

    pub(super) fn fm_back(&mut self, hwnd: HWND) {
        let Some(fw) = self.fm(hwnd) else { return };
        let cur = fw.tab().visit();
        if let Some(v) = fw.tab_mut().history.back(cur) {
            let loc = v.loc.clone();
            self.fm_go(hwnd, &loc, Some(v));
        }
    }

    fn fm_forward(&mut self, hwnd: HWND) {
        let Some(fw) = self.fm(hwnd) else { return };
        let cur = fw.tab().visit();
        if let Some(v) = fw.tab_mut().history.forward(cur) {
            let loc = v.loc.clone();
            self.fm_go(hwnd, &loc, Some(v));
        }
    }

    fn fm_up(&mut self, hwnd: HWND) {
        let Some(fw) = self.fm(hwnd) else { return };
        let loc = fw.tab().loc.clone();
        if let Some(p) = nav::parent(&loc) {
            // Land on the folder we came out of.
            let v = Visit { loc: p.clone(), scroll: 0.0, focus: Some(loc.clone()) };
            let t = fw.tab_mut();
            let cur = t.visit();
            t.history.visit(cur);
            self.fm_go(hwnd, &p, Some(v));
        }
    }

    /// The address bar was submitted.
    pub(super) fn fm_address_submit(&mut self, hwnd: HWND, text: &str) {
        let Some(fw) = self.fm(hwnd) else { return };
        let cur = fw.tab().loc.clone();
        fw.address = None;
        fw.focus = Focus::Items;
        match parse_address(text, &cur) {
            Address::Empty => {}
            Address::Url(u) => self.launch_simple(&u, "", Origin::Menu),
            Address::Path(p) if archives::split(&p).is_some() => self.fm_go(hwnd, &p, None),
            Address::Path(p) => match wex_win::util::path_kind(&p, PATH_LOOK) {
                PathKind::Folder | PathKind::NoAnswer => self.fm_go(hwnd, &p, None),
                PathKind::File => self.launch_simple(&p, "", Origin::Menu),
                PathKind::Missing => {
                    if let Some(fw) = self.fm(hwnd) {
                        fw.set_status(tr_fmt("Can't find '{p}'.", &[("p", &p)]));
                    }
                }
            },
            Address::Shell(s) => match resolve(&s) {
                Some(loc) if wex_win::util::path_kind(&loc, PATH_LOOK) == PathKind::File => self.launch_simple(&loc, "", Origin::Menu),
                Some(loc) => self.fm_go(hwnd, &loc, None),
                // Not a place: run it, like the Run box (e.g. "cmd", "notepad").
                None => self.launch_simple(&s, "", Origin::Menu),
            },
        }
        shell::invalidate(hwnd);
    }

    // ------------------------------------------------------------ commands

    pub fn fm_command(&mut self, hwnd: HWND, id: u32) -> bool {
        use cmd::*;
        let Some(fw) = self.fm(hwnd) else { return false };
        let loc = fw.tab().loc.clone();
        let keys = fw.tab().selected_keys();
        match id {
            dcmd::OPEN => {
                let sel: Vec<usize> = fw.tab().sel.iter().collect();
                self.fm_open_items(hwnd, sel, false);
            }
            OPEN_NEW_TAB => {
                let sel: Vec<usize> = fw.tab().sel.iter().filter(|&i| fw.tab().entry(i).is_some_and(|e| e.folder)).collect();
                self.fm_open_items(hwnd, sel, true);
            }
            ADD_NOTE => {
                if let Some(e) = fw.tab().selected_entries().first() {
                    let target = if e.folder {
                        wex_core::sticky::Target::Folder(e.key.clone())
                    } else {
                        wex_core::sticky::Target::Document(e.key.clone())
                    };
                    self.new_note(target, "", Some(hwnd));
                }
            }
            BATCH_RENAME | RESIZE | HOLDERS | DUPLICATES => {
                use super::filetool::Tool;
                let dir = fw.tab().loc.clone();
                let tool = match id {
                    BATCH_RENAME => Tool::Rename,
                    RESIZE => Tool::Resize,
                    HOLDERS => Tool::Holders,
                    _ => Tool::Duplicates,
                };
                let sel = fw.tab().selected_entries();
                let mut paths: Vec<String> = match tool {
                    Tool::Resize => sel.iter().filter(|e| !e.folder && filetools::resizable(&e.file_name)).map(|e| e.key.clone()).collect(),
                    Tool::Holders => sel.iter().filter(|e| !e.folder).map(|e| e.key.clone()).collect(),
                    Tool::Duplicates => sel.iter().filter(|e| e.folder).map(|e| e.key.clone()).collect(),
                    Tool::Rename => keys.clone(),
                };
                if tool == Tool::Duplicates && paths.is_empty() {
                    paths.push(dir.clone());
                }
                if !paths.is_empty() {
                    self.open_file_tool(hwnd, tool, dir, paths);
                }
                return true;
            }
            UNDO_RENAME => {
                self.undo_batch_rename();
                return true;
            }
            PIN_STACK => {
                if let Some(folder) = fw.tab().selected_entries().iter().find(|e| e.folder).map(|e| e.key.clone()) {
                    self.pin_stack(&folder);
                }
            }
            OPEN_NEW_WINDOW => {
                let folders: Vec<String> = fw.tab().selected_entries().iter().filter(|e| e.folder).map(|e| e.key.clone()).collect();
                for k in folders {
                    self.open_folder_window(&k);
                }
            }
            dcmd::COPY if fw.tab().in_archive() => {
                if let Some((archive, items)) = archives::inner_paths(&keys) {
                    let dest = archives::fresh_temp().to_string_lossy().into_owned();
                    self.fm_fileop(hwnd, FileOp::Extract { archive, items, dest, then: Then::Clipboard });
                }
            }
            dcmd::CUT | dcmd::PASTE | dcmd::DELETE | dcmd::RENAME | dcmd::NEW_FOLDER | NEW_TEXT | TERMINAL_HERE
                if fw.tab().in_archive() => {}
            EXTRACT => {
                // Selected items go beside the archive.
                if let Some((archive, items)) = archives::inner_paths(&keys) {
                    let dest = Path::new(&archive).parent().map(|p| p.to_string_lossy().into_owned()).unwrap_or_default();
                    self.fm_fileop(hwnd, FileOp::Extract { archive, items, dest, then: Then::Show });
                }
            }
            EXTRACT_ALL => {
                // From inside an archive, or on one selected archive file.
                let archive = fw.tab().archive.as_ref().map(|(a, _)| a.clone()).or_else(|| match keys.as_slice() {
                    [k] if archives::is_archive_name(k) => Some(k.clone()),
                    _ => None,
                });
                if let Some(archive) = archive {
                    let dest = archives::extract_all_dest(&archive).to_string_lossy().into_owned();
                    self.fm_fileop(hwnd, FileOp::Extract { archive, items: Vec::new(), dest, then: Then::Show });
                }
            }
            COMPRESS_ZIP | COMPRESS_7Z => {
                let format = if id == COMPRESS_ZIP { wex_archive::NewFormat::Zip } else { wex_archive::NewFormat::SevenZ };
                if !fw.tab().in_archive() && !nav::is_shell(&loc) && keys.iter().all(|k| !k.starts_with("::")) {
                    if let Some(out) = archives::compress_dest(&keys, format) {
                        let out = out.to_string_lossy().into_owned();
                        self.fm_fileop(hwnd, FileOp::Compress { keys, out, format });
                    }
                }
            }
            dcmd::CUT | dcmd::COPY => {
                let cut = id == dcmd::CUT;
                if keys.is_empty() || fw.tab().is_shell() && !keys.iter().all(|k| !k.starts_with("::")) {
                    return true;
                }
                match fileops::set_clipboard(&keys, cut) {
                    Ok(()) => {
                        fw.cut = if cut { keys.iter().map(|k| k.to_lowercase()).collect() } else { HashSet::new() };
                        let n = keys.len();
                        let a: [(&str, &dyn std::fmt::Display); 1] = [("n", &n)];
                        fw.set_status(match (cut, n == 1) {
                            (true, true) => tr("Cut 1 item to the clipboard").to_owned(),
                            (true, false) => tr_fmt("Cut {n} items to the clipboard", &a),
                            (false, true) => tr("Copied 1 item to the clipboard").to_owned(),
                            (false, false) => tr_fmt("Copied {n} items to the clipboard", &a),
                        });
                    }
                    Err(e) => fw.set_status(tr_fmt("Clipboard: {error}", &[("error", &e.message())])),
                }
                shell::invalidate(hwnd);
            }
            dcmd::PASTE => {
                if !nav::is_shell(&loc) {
                    self.paste_checked(loc, super::conflict::PasteTo::Folder(hwnd.0 as isize));
                }
            }
            dcmd::DELETE => {
                if !keys.is_empty() {
                    let permanent = key_down(VK_SHIFT);
                    self.fm_fileop(hwnd, FileOp::Delete { keys, permanent });
                }
            }
            dcmd::RENAME => {
                if let Some(i) = fw.tab().sel.focus.filter(|&f| fw.tab().sel.contains(f)).or_else(|| fw.tab().sel.first()) {
                    self.fm_start_rename(hwnd, i);
                }
            }
            dcmd::PROPERTIES => {
                // In an archive: the archive's own.
                let keys = match &fw.tab().archive {
                    Some((a, _)) => vec![a.clone()],
                    None if keys.is_empty() => vec![loc],
                    None => keys,
                };
                self.show_properties(keys);
            }
            dcmd::NEW_FOLDER => {
                if nav::is_shell(&loc) {
                    return true;
                }
                let taken: Vec<&str> = fw.tab().all.iter().map(|e| e.file_name.as_str()).collect();
                let name = unique_name(tr("New folder"), "", &taken);
                fw.rename_new = Some(format!("{}\\{name}", loc.trim_end_matches('\\')));
                self.fm_fileop(hwnd, FileOp::NewFolder { dest: loc, name });
            }
            NEW_TEXT => {
                if nav::is_shell(&loc) {
                    return true;
                }
                let taken: Vec<&str> = fw.tab().all.iter().map(|e| e.file_name.as_str()).collect();
                let name = unique_name(tr("New Text Document"), "txt", &taken);
                fw.rename_new = Some(format!("{}\\{name}", loc.trim_end_matches('\\')));
                self.fm_fileop(hwnd, FileOp::NewFile { dest: loc, name });
            }
            SORT_ASC | SORT_DESC => {
                fw.sort.descending = id == SORT_DESC;
                fw.rebuild();
                self.fm_save_view(hwnd);
            }
            n if (SORT_BASE..SORT_BASE + Column::ALL.len() as u32).contains(&n) => {
                fw.sort = Sort { column: Column::ALL[(n - SORT_BASE) as usize], descending: fw.sort.descending };
                fw.rebuild();
                self.fm_save_view(hwnd);
            }
            n if (VIEW_BASE..VIEW_BASE + ViewMode::ALL.len() as u32).contains(&n) => {
                self.fm_set_mode(hwnd, ViewMode::ALL[(n - VIEW_BASE) as usize]);
            }
            n if (COLUMN_BASE..COLUMN_BASE + Column::ALL.len() as u32).contains(&n) => {
                fw.columns.toggle(Column::ALL[(n - COLUMN_BASE) as usize]);
                fw.relayout();
                self.fm_save_view(hwnd);
            }
            PREVIEW => {
                fw.preview_on = !fw.preview_on;
                fw.preview = None;
                fw.relayout();
                self.fm_selection_changed(hwnd);
                self.fm_save_view(hwnd);
            }
            SHOW_HIDDEN => {
                fw.prefs.show_hidden = !fw.prefs.show_hidden;
                fw.rebuild();
            }
            SHOW_EXTENSIONS => {
                fw.prefs.hide_extensions = !fw.prefs.hide_extensions;
                self.fm_refresh(hwnd);
            }
            COPY_PATH => {
                let text = if keys.is_empty() { loc } else { keys.iter().map(|k| format!("\"{k}\"")).collect::<Vec<_>>().join("\r\n") };
                wex_win::clipboard::set_text(hwnd, &text);
                fw.set_status(tr("Copied the path"));
            }
            NEW_TAB => {
                let home = super::paths::user_profile().display().to_string();
                self.fm_new_tab(hwnd, &home, true);
            }
            CLOSE_TAB => {
                let a = fw.tabs.active;
                self.fm_close_tab(hwnd, a);
            }
            SELECT_ALL => fw.tab_mut().sel.select_all(),
            SELECT_NONE => fw.tab_mut().sel.clear(),
            INVERT => fw.tab_mut().sel.invert(),
            TERMINAL_HERE => {
                if !nav::is_shell(&loc) {
                    let mut req = launch::request(&launch::terminal(), "", Origin::Menu);
                    if req.file.eq_ignore_ascii_case("wt.exe") {
                        req.params = format!("-d \"{loc}\"");
                    }
                    req.dir = Some(loc);
                    launch::spawn(req, self.controller);
                }
            }
            REFRESH | super::popup::ids::REFRESH => {
                if let Some(fw) = self.fm(hwnd) {
                    fw.drive_space.clear();
                    fw.prefs = folder::explorer_prefs();
                    fw.icons.clear();
                    fw.last_wanted.clear();
                }
                self.fm_refresh(hwnd);
            }
            _ => return false,
        }
        self.fm_selection_changed(hwnd);
        shell::invalidate(hwnd);
        true
    }

    fn fm_set_mode(&mut self, hwnd: HWND, mode: ViewMode) {
        let Some(fw) = self.fm(hwnd) else { return };
        if fw.mode == mode {
            return;
        }
        let focus = fw.tab().sel.focus;
        fw.mode = mode;
        // A view picked here is kept.
        fw.mode_outside_pc = None;
        fw.last_wanted.clear();
        fw.relayout();
        // Cards group folders above files; the other views do not.
        fw.rebuild();
        if let Some(f) = focus {
            fw.tab_mut().layout.ensure_visible(f);
        }
        self.fm_save_view(hwnd);
        shell::invalidate(hwnd);
    }

    /// Show only one kind of item (a filter chip).
    pub fn fm_set_kind(&mut self, hwnd: HWND, kind: Kind) {
        let anim = self.animations;
        let Some(fw) = self.fm(hwnd) else { return };
        if fw.tab().kind == kind {
            return;
        }
        fw.tab_mut().kind = kind;
        fw.tab_mut().layout.scroll_y = 0.0;
        fw.rebuild();
        fw.chip_moved = anim.then(super::mat::now);
        shell::invalidate(hwnd);
    }

    /// New windows open the way the last one was left.
    fn fm_save_view(&mut self, hwnd: HWND) {
        let Some(fw) = self.folders.iter().find(|f| f.hwnd == hwnd) else { return };
        self.cfg.files.view = fw.mode.as_str().into();
        self.cfg.files.sort = fw.sort.column.as_str().into();
        self.cfg.files.sort_descending = fw.sort.descending;
        self.cfg.files.columns = fw.columns.to_text();
        self.cfg.files.preview = fw.preview_on;
    }

    /// A paste whose conflicts were settled.
    pub(super) fn fm_paste_op(&mut self, hwnd: HWND, op: FileOp) {
        if self.fm(hwnd).is_some() {
            self.fm_fileop(hwnd, op);
        }
    }

    /// Duplicates the person chose to delete: to the Recycle Bin.
    pub fn fm_delete_keys(&mut self, hwnd: HWND, keys: Vec<String>) {
        self.fm_fileop(hwnd, FileOp::Delete { keys, permanent: false });
    }

    fn fm_fileop(&mut self, hwnd: HWND, op: FileOp) {
        log::info(&format!("folder {}: {op:?}", op.name()));
        let ui = if self.selftest.is_some() { Ui::Quiet } else { Ui::OwnProgress };
        let title = match &op {
            FileOp::Paste { .. } => self.fm(hwnd).map(|fw| tr_fmt("Pasting into {folder}", &[("folder", &fw.tab().title)])),
            FileOp::Delete { keys, permanent } => {
                let n = keys.len();
                let what = if n == 1 { tr("1 item").to_owned() } else { tr_fmt("{n} items", &[("n", &n)]) };
                let a: [(&str, &dyn std::fmt::Display); 1] = [("what", &what)];
                Some(if *permanent { tr_fmt("Deleting {what}", &a) } else { tr_fmt("Moving {what} to the Recycle Bin", &a) })
            }
            FileOp::Extract { archive, then: Then::Show, .. } => Some(tr_fmt(
                "Extracting {name}",
                &[("name", &Path::new(archive).file_name().map(|n| n.to_string_lossy()).unwrap_or_default())],
            )),
            FileOp::Compress { out, .. } => Some(tr_fmt(
                "Compressing to {name}",
                &[("name", &Path::new(out).file_name().map(|n| n.to_string_lossy()).unwrap_or_default())],
            )),
            _ => None,
        };
        let label = op.progress_label().to_owned();
        let cancel = fileops::spawn(op, hwnd, hwnd, ui);
        if let Some(fw) = self.fm(hwnd) {
            fw.progress = Some((label, 0.0));
            fw.op = title.map(|title| OpCard { title, started: Instant::now(), progress: Default::default(), cancel });
        }
        shell::invalidate(hwnd);
    }

    fn fm_fileop_done(&mut self, hwnd: HWND, done: FileOpDone) {
        log::info(&format!(
            "folder {} {} in {:.1} ms{}",
            done.op.name(),
            if done.ok { "done" } else { "failed" },
            done.ms,
            done.error.as_deref().map(|e| format!(": {e}")).unwrap_or_default()
        ));
        // The shelf and notes follow a renamed item.
        if let (true, FileOp::Rename { key, .. }, Some(to)) = (done.ok, &done.op, done.created.first()) {
            self.shelf_renamed(key, to);
            self.notes_renamed(key, to);
        }
        let Some(fw) = self.fm(hwnd) else { return };
        fw.progress = None;
        fw.op = None;
        fw.stats.fileops += 1;
        fw.stats.last_fileop = Some((done.op.name().to_owned(), done.ok, done.ms));
        if let Some(e) = &done.error {
            fw.set_status(e.clone());
            fw.rename_new = None;
        }
        if !done.created.is_empty() {
            fw.tab_mut().restore = Some(Remembered::keys(&done.created));
        }
        if matches!(done.op, FileOp::Paste { .. }) {
            fw.cut.clear();
        }
        if let (true, FileOp::Extract { dest, then, .. }) = (done.ok, &done.op) {
            match then {
                Then::Open => {
                    fw.tab_mut().restore = None;
                    for k in &done.created {
                        self.launch_simple(k, "", Origin::Menu);
                    }
                    return;
                }
                Then::Clipboard => {
                    fw.tab_mut().restore = None;
                    match fileops::set_clipboard(&done.created, false) {
                        Ok(()) => {
                            let n = done.created.len();
                            fw.set_status(if n == 1 {
                                tr("Copied 1 item to the clipboard").to_owned()
                            } else {
                                tr_fmt("Copied {n} items to the clipboard", &[("n", &n)])
                            });
                        }
                        Err(e) => fw.set_status(tr_fmt("Clipboard: {error}", &[("error", &e.message())])),
                    }
                    shell::invalidate(hwnd);
                    return;
                }
                Then::Show => {
                    // Show what came out where it went (Extract all: in its new folder).
                    let dest = dest.clone();
                    if !fw.tab().loc.eq_ignore_ascii_case(&dest) {
                        fw.tab_mut().restore = None;
                        self.fm_go(hwnd, &dest, None);
                        if let Some(fw) = self.fm(hwnd) {
                            fw.tab_mut().restore = Some(Remembered::keys(&done.created));
                        }
                        return;
                    }
                }
            }
        }
        self.fm_refresh(hwnd);
        shell::invalidate(hwnd);
    }

    // ------------------------------------------------------------ rename

    fn fm_start_rename(&mut self, hwnd: HWND, i: usize) {
        let theme = self.cfg.theme.clone();
        let Some(fw) = self.fm(hwnd) else { return };
        let Some(e) = fw.tab().entry(i).cloned() else { return };
        if e.key.starts_with("::") {
            return;
        }
        fw.tab_mut().sel.only(i);
        fw.tab_mut().layout.ensure_visible(i);
        let mut text = TextBox::new(TextStyle::new(&theme.font_family, theme.font_size));
        text.edit.set_text(&e.name);
        let stem = if e.name == e.file_name { wex_core::files::entry::stem_len(&e.name, e.folder) } else { e.name.len() };
        text.edit.move_to(0, false);
        text.edit.move_to(stem, true);
        let rect = fm_rename_rect(fw, i);
        fw.rename = Some(Rename { key: e.key.clone(), original: e.name.clone(), text, rect });
        fw.focus = Focus::Rename;
        fw.caret_on = true;
        unsafe { SetTimer(Some(hwnd), TIMER_CARET, GetCaretBlinkTime().max(200), None) };
        shell::invalidate(hwnd);
    }

    fn fm_commit_rename(&mut self, hwnd: HWND) {
        let Some(fw) = self.fm(hwnd) else { return };
        fw.focus = Focus::Items;
        let Some(rn) = fw.rename.take() else { return };
        let typed = rn.text.edit.text().to_owned();
        shell::invalidate(hwnd);
        if typed.trim() == rn.original || typed.trim().is_empty() {
            return;
        }
        match check_name(&typed) {
            Ok(name) => {
                let name = keep_hidden_extension(&rn.key, &rn.original, name);
                self.fm_fileop(hwnd, FileOp::Rename { key: rn.key, name });
            }
            Err(e) => fw.set_status(e.to_string()),
        }
    }

    // ------------------------------------------------------------ menus

    fn fm_context_menu(&mut self, hwnd: HWND, at: (i32, i32), on_item: bool) {
        use cmd::*;
        let can_paste = fileops::can_paste();
        let Some(fw) = self.fm(hwnd) else { return };
        let loc = fw.tab().loc.clone();
        let shell_loc = nav::is_shell(&loc);
        if on_item {
            let sel = fw.tab().selected_entries();
            let keys: Vec<String> = sel.iter().map(|e| e.key.clone()).collect();
            let any_folder = sel.iter().any(|e| e.folder);
            let any_file = sel.iter().any(|e| !e.folder);
            let pictures = sel.iter().any(|e| !e.folder && filetools::resizable(&e.file_name));
            let one = sel.len() == 1;
            let virt = keys.iter().any(|k| k.starts_with("::"));
            let noteable = one && !virt && !fw.tab().in_archive();
            let mut items = vec![MenuItem::action(dcmd::OPEN, tr("&Open")).hint("Enter")];
            if fw.tab().in_archive() {
                // Nothing here is on disk: no shell menu, nothing that changes the archive.
                items.push(MenuItem::Separator);
                items.push(MenuItem::action(dcmd::COPY, tr("&Copy")).hint("Ctrl+C"));
                items.push(MenuItem::action(EXTRACT, tr("E&xtract here")).hint(tr("beside the archive")));
                items.push(MenuItem::action(EXTRACT_ALL, tr("Extract &all")));
                let builtin = wex_core::menu::tidy(items);
                let raw = hwnd.0 as isize;
                self.open_context_menu(Purpose::FolderItems(raw, keys), builtin, None, at);
                return;
            }
            if any_folder {
                items.push(MenuItem::action(OPEN_NEW_TAB, tr("Open in new &tab")));
                items.push(MenuItem::action(OPEN_NEW_WINDOW, tr("Open in new &window")));
                if one && !virt {
                    let pinned = self.stack_pinned(&keys[0]);
                    items.push(MenuItem::action(PIN_STACK, tr("Pin to taskbar as a &stack")).enabled(!pinned));
                }
            }
            items.push(MenuItem::Separator);
            if !virt {
                items.push(MenuItem::action(dcmd::CUT, tr("Cu&t")).hint("Ctrl+X"));
                items.push(MenuItem::action(dcmd::COPY, tr("&Copy")).hint("Ctrl+C"));
                items.push(MenuItem::action(COPY_PATH, tr("Copy as &path")).hint("Ctrl+Shift+C"));
                items.push(MenuItem::action(dcmd::DELETE, tr("&Delete")).hint("Delete"));
                if one {
                    items.push(MenuItem::action(dcmd::RENAME, tr("Rena&me")).hint("F2"));
                }
                items.push(MenuItem::Separator);
                if one && archives::is_archive_name(&keys[0]) && !any_folder {
                    items.push(MenuItem::action(EXTRACT_ALL, tr("Extract &all")));
                }
                if !shell_loc {
                    let mut tools = vec![MenuItem::action(BATCH_RENAME, tr("&Rename\u{2026}")).hint(if one { "" } else { "F2" })];
                    if pictures {
                        tools.push(MenuItem::action(RESIZE, tr("Resize &pictures\u{2026}")));
                    }
                    if any_file {
                        tools.push(MenuItem::action(HOLDERS, tr("What's &using this?")));
                    }
                    if any_folder {
                        tools.push(MenuItem::action(DUPLICATES, tr("Find &duplicates\u{2026}")));
                    }
                    items.push(MenuItem::submenu(tr("Too&ls"), tools));
                    items.push(MenuItem::submenu(
                        tr("Compress t&o"),
                        vec![MenuItem::action(COMPRESS_ZIP, tr("&ZIP file")), MenuItem::action(COMPRESS_7Z, tr("&7z file"))],
                    ));
                }
            }
            items.push(MenuItem::Separator);
            if noteable {
                items.push(MenuItem::action(ADD_NOTE, tr("Add a &note")));
            }
            items.push(MenuItem::action(dcmd::PROPERTIES, tr("P&roperties")).hint("Alt+Enter"));
            let builtin = wex_core::menu::tidy(items);
            let raw = hwnd.0 as isize;
            self.open_context_menu(Purpose::FolderItems(raw, keys.clone()), builtin, Some(Target::Items(keys)), at);
        } else {
            let views: Vec<MenuItem> = ViewMode::ALL
                .iter()
                .enumerate()
                .map(|(i, m)| MenuItem::action(VIEW_BASE + i as u32, m.title()).checked(fw.mode == *m))
                .collect();
            let mut sort: Vec<MenuItem> = Column::ALL
                .iter()
                .enumerate()
                .map(|(i, c)| MenuItem::action(SORT_BASE + i as u32, c.title()).checked(fw.sort.column == *c))
                .collect();
            sort.push(MenuItem::Separator);
            sort.push(MenuItem::action(SORT_ASC, tr("&Ascending")).checked(!fw.sort.descending));
            sort.push(MenuItem::action(SORT_DESC, tr("&Descending")).checked(fw.sort.descending));
            let mut builtin = vec![
                MenuItem::submenu(tr("&View"), views),
                MenuItem::submenu(tr("&Sort by"), sort),
                MenuItem::action(REFRESH, tr("R&efresh")).hint("F5"),
                MenuItem::Separator,
            ];
            let in_archive = fw.tab().in_archive();
            if in_archive {
                builtin.push(MenuItem::action(EXTRACT_ALL, tr("Extract &all")));
                builtin.push(MenuItem::Separator);
            } else if !shell_loc {
                builtin.push(MenuItem::action(dcmd::PASTE, tr("&Paste")).hint("Ctrl+V").enabled(can_paste));
                builtin.push(MenuItem::Separator);
                builtin.push(MenuItem::action(TERMINAL_HERE, tr("Open in &Terminal")));
                builtin.push(MenuItem::action(DUPLICATES, tr("Find d&uplicates here\u{2026}")));
                if self.rename_undo.is_some() {
                    builtin.push(MenuItem::action(UNDO_RENAME, tr("&Undo the rename")).hint("Ctrl+Z"));
                }
            }
            builtin.push(MenuItem::action(SELECT_ALL, tr("Select &all")).hint("Ctrl+A"));
            builtin.push(MenuItem::Separator);
            builtin.push(MenuItem::action(dcmd::PROPERTIES, tr("P&roperties")));
            let target = (!shell_loc && !in_archive).then(|| Target::Background(loc.clone()));
            let raw = hwnd.0 as isize;
            self.open_context_menu(Purpose::FolderBackground(raw, loc), builtin, target, at);
        }
    }

    fn fm_button_menu(&mut self, hwnd: HWND, b: CmdButton) {
        use cmd::*;
        let Some(fw) = self.fm(hwnd) else { return };
        let r = fw.frame.cmds.iter().find(|(c, _)| *c == b).map(|(_, r)| *r).unwrap_or_default();
        // In a mirrored window the menu hangs from the button's right edge.
        let (x, y) = fw.screen_px(Point::new(r.x, r.bottom()));
        let pt = POINT { x, y };
        let shell_loc = fw.tab().is_shell();
        let n_sel = fw.tab().sel.count();
        let items = match b {
            CmdButton::New => vec![
                MenuItem::action(dcmd::NEW_FOLDER, tr("&Folder")).hint("Ctrl+Shift+N").enabled(!shell_loc),
                MenuItem::Separator,
                MenuItem::action(NEW_TEXT, tr("&Text document")).enabled(!shell_loc),
            ],
            CmdButton::Select => vec![
                MenuItem::action(SELECT_ALL, tr("Select &all")).hint("Ctrl+A"),
                MenuItem::action(SELECT_NONE, tr("Select &none")).enabled(n_sel > 0),
                MenuItem::action(INVERT, tr("&Invert selection")),
            ],
            CmdButton::More => vec![
                MenuItem::action(COPY_PATH, tr("Copy as &path")).hint("Ctrl+Shift+C").enabled(n_sel > 0),
                MenuItem::action(dcmd::PROPERTIES, tr("P&roperties")).hint("Alt+Enter"),
                MenuItem::Separator,
                MenuItem::action(TERMINAL_HERE, tr("Open in &Terminal")).enabled(!shell_loc),
                MenuItem::action(PREVIEW, tr("&Preview pane")).checked(fw.preview_on).hint("Alt+P"),
                MenuItem::action(SHOW_HIDDEN, tr("&Hidden items")).checked(fw.prefs.show_hidden),
            ],
            CmdButton::View => {
                let mut v: Vec<MenuItem> = ViewMode::ALL
                    .iter()
                    .enumerate()
                    .map(|(i, m)| MenuItem::action(VIEW_BASE + i as u32, m.title()).checked(fw.mode == *m))
                    .collect();
                v.push(MenuItem::Separator);
                v.push(MenuItem::action(PREVIEW, tr("&Preview pane")).checked(fw.preview_on).hint("Alt+P"));
                v.push(MenuItem::action(SHOW_HIDDEN, tr("&Hidden items")).checked(fw.prefs.show_hidden));
                v.push(MenuItem::action(SHOW_EXTENSIONS, tr("File name &extensions")).checked(!fw.prefs.hide_extensions));
                let cols: Vec<MenuItem> = Column::ALL
                    .iter()
                    .enumerate()
                    .skip(1)
                    .map(|(i, c)| MenuItem::action(COLUMN_BASE + i as u32, c.title()).checked(fw.columns.has(*c)))
                    .collect();
                v.push(MenuItem::submenu(tr("&Columns"), cols));
                v
            }
            _ => {
                let mut v: Vec<MenuItem> = Column::ALL
                    .iter()
                    .enumerate()
                    .map(|(i, c)| MenuItem::action(SORT_BASE + i as u32, c.title()).checked(fw.sort.column == *c))
                    .collect();
                v.push(MenuItem::Separator);
                v.push(MenuItem::action(SORT_ASC, tr("&Ascending")).checked(!fw.sort.descending));
                v.push(MenuItem::action(SORT_DESC, tr("&Descending")).checked(fw.sort.descending));
                v
            }
        };
        let raw = hwnd.0 as isize;
        let loc = fw.tab().loc.clone();
        self.show_menu(Purpose::FolderBackground(raw, loc), items, (pt.x, pt.y), super::popup::AnchorKind::AtPoint);
    }

    // ------------------------------------------------------------ hit testing

    pub(super) fn fm_hit(&self, fw: &FolderWindow, p: Point) -> Hit {
        let f = &fw.frame;
        if fw.op.as_ref().is_some_and(|o| o.shown()) {
            if op_cancel_rect(f).contains(p) {
                return Hit::OpCancel;
            }
            if op_card_rect(f).contains(p) {
                return Hit::OpCard;
            }
        }
        for (k, r) in f.caption.iter().enumerate() {
            if r.contains(p) {
                return Hit::Caption(k);
            }
        }
        if f.nav_more.contains(p) {
            return Hit::NavMore;
        }
        if f.settings.contains(p) {
            return Hit::Settings;
        }
        if f.storage.contains(p) {
            return Hit::Storage;
        }
        for (k, r) in f.view_seg.iter().enumerate() {
            if r.contains(p) {
                return Hit::ViewSeg(k);
            }
        }
        if f.row.contains(p) {
            // Paste asks the clipboard only here.
            for (c, r) in fw.actions(fileops::can_paste()) {
                if r.contains(p) {
                    return Hit::Cmd(c);
                }
            }
            if fw.tab().sel.count() > 0 {
                return if f.clear_sel.contains(p) { Hit::ClearSel } else { Hit::None };
            }
            for (k, r) in &f.chips {
                if r.contains(p) {
                    return Hit::Chip(*k);
                }
            }
        }
        if f.tabs.contains(p) {
            let n = fw.tabs.len();
            let tw = f.tab_w(n);
            if let Some(i) = f.tab_at(p.x, n, tw) {
                return if f.tab_close(i, tw).contains(p) { Hit::TabClose(i) } else { Hit::Tab(i) };
            }
            return if f.new_tab(n, tw).contains(p) { Hit::NewTab } else { Hit::None };
        }
        for (r, h) in [(f.back, Hit::Back), (f.forward, Hit::Forward), (f.up, Hit::Up), (f.refresh, Hit::Refresh), (f.search, Hit::Search)]
        {
            if r.contains(p) {
                return h;
            }
        }
        if f.address.contains(p) {
            if fw.address.is_none() {
                if let Some(i) = super::fm_paint::crumb_at(self, fw, p) {
                    return Hit::Crumb(i);
                }
            }
            return Hit::Address;
        }
        for (c, r) in &f.cmds {
            if r.contains(p) && fw.cmd_enabled(*c, false) {
                return Hit::Cmd(*c);
            }
        }
        if f.nav.contains(p) {
            for (i, r) in nav_rows(fw) {
                if r.contains(p) {
                    let toggle = fw.nav[i].group.is_some_and(|g| g.header) && p.x >= r.right() - 34.0;
                    return if toggle { Hit::NavToggle(i) } else { Hit::Nav(i) };
                }
            }
            return Hit::None;
        }
        if f.header.contains(p) {
            let x = p.x - f.header.x + fw.tab().layout.scroll_x - wex_core::files::view::PAD;
            return fw.columns.hit(x).map(Hit::Header).unwrap_or(Hit::None);
        }
        if f.scrollbar.contains(p) {
            return Hit::Scrollbar;
        }
        if f.items.contains(p) {
            let local = Point::new(p.x - f.items.x, p.y - f.items.y);
            let t = fw.tab();
            return match t.layout.hit(local) {
                // In details view only the name column takes clicks, like Explorer.
                Some(i) if fw.mode != ViewMode::Details || local.x + t.layout.scroll_x < fw.columns.x(1) + wex_core::files::view::PAD => {
                    Hit::Item(i)
                }
                _ => Hit::Items,
            };
        }
        if f.preview.contains(p) {
            return Hit::Preview;
        }
        if f.status.contains(p) {
            return Hit::Status;
        }
        Hit::None
    }

    /// What a drag over a folder window is on.
    pub(super) fn fm_drop_spot(&self, hwnd: HWND, at: (i32, i32), own: bool) -> Option<Spot> {
        let fw = self.folders.iter().find(|f| f.hwnd == hwnd)?;
        let mut pt = POINT { x: at.0, y: at.1 };
        unsafe {
            let _ = windows::Win32::Graphics::Gdi::ScreenToClient(hwnd, &mut pt);
        }
        let p = fw.layout_point(pt.x, pt.y);
        let t = fw.tab();
        let hit = self.fm_hit(fw, p);
        if t.in_archive() && matches!(hit, Hit::Item(_) | Hit::Items | Hit::Scrollbar | Hit::Header(_)) {
            return Some(Spot::Nothing);
        }
        match hit {
            Hit::Item(i) => {
                let e = t.entry(i)?;
                if own && t.sel.contains(i) {
                    return Some(Spot::Nothing);
                }
                if e.folder || e.key.starts_with("::") || matches!(e.ext().as_str(), "exe" | "lnk" | "bat" | "cmd") {
                    return Some(Spot::Item(e.key.clone()));
                }
                folder_spot(&t.loc, own)
            }
            Hit::Items | Hit::Scrollbar | Hit::Header(_) => folder_spot(&t.loc, own),
            Hit::Nav(i) => Some(Spot::Item(fw.nav.get(i)?.loc.clone())),
            Hit::Tab(i) => match fw.tabs.list.get(i)? {
                t if t.in_archive() => Some(Spot::Nothing),
                t => Some(Spot::Folder(t.loc.clone())),
            },
            _ => Some(Spot::Nothing),
        }
    }

    // ------------------------------------------------------------ messages

    pub fn folder_message(&mut self, hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> Option<LRESULT> {
        if !self.is_folder_window(hwnd) {
            return None;
        }
        if msg == WM_NCHITTEST {
            return Some(self.fm_nc_hit(hwnd, lp));
        }
        if msg == super::quicklook::nav_message() {
            // Quick Look's arrow keys move the selection here.
            if let Some(fw) = self.fm(hwnd) {
                fw.focus = Focus::Items;
            }
            self.fm_key(hwnd, VIRTUAL_KEY(wp.0 as u16), false);
            return Some(LRESULT(0));
        }
        let scale = self.fm(hwnd).map(|f| f.scale()).unwrap_or(1.0);
        let pt = match self.folders.iter().find(|f| f.hwnd == hwnd) {
            Some(fw) => fw.layout_point(x_of(lp), y_of(lp)),
            None => Point::new(x_of(lp) as f32 / scale, y_of(lp) as f32 / scale),
        };
        match msg {
            WM_PAINT => self.fm_paint(hwnd),
            WM_SIZE => {
                let (w, h) = (loword(WPARAM(lp.0 as usize)), (lp.0 as u32 >> 16) & 0xFFFF);
                if w > 0 && h > 0 {
                    let fw = self.fm(hwnd)?;
                    let dpi = window::dpi_of_window(hwnd);
                    let _ = fw.surface.resize(w, h, dpi);
                    fw.relayout();
                    self.fm_paint(hwnd);
                }
                // Minimized or restored: the taskbar button shows it.
                self.refresh_window(hwnd);
            }
            WM_DPICHANGED => {
                let r = unsafe { &*(lp.0 as *const windows::Win32::Foundation::RECT) };
                unsafe {
                    let _ = SetWindowPos(hwnd, None, r.left, r.top, r.right - r.left, r.bottom - r.top, SWP_NOZORDER | SWP_NOACTIVATE);
                }
                let (w, h) = window::client_size(hwnd);
                let fw = self.fm(hwnd)?;
                let _ = fw.surface.resize(w, h, window::dpi_of_window(hwnd));
                fw.icons.clear();
                fw.last_wanted.clear();
                fw.relayout();
                shell::invalidate(hwnd);
            }
            WM_GETMINMAXINFO => {
                let mmi = unsafe { &mut *(lp.0 as *mut MINMAXINFO) };
                // Tiled, the tile decides; still not so small it can't be read.
                let (mw, mh) = if self.tile_sizes(hwnd) { (200.0, 160.0) } else { (520.0, 360.0) };
                mmi.ptMinTrackSize = POINT { x: (mw * scale) as i32, y: (mh * scale) as i32 };
            }
            WM_ACTIVATE => {
                let active = loword(wp) != WA_INACTIVE;
                if let Some(fw) = self.fm(hwnd) {
                    fw.focused = active;
                }
                if active {
                    self.on_foreground(hwnd);
                }
                shell::invalidate(hwnd);
                return None;
            }
            WM_SETFOCUS | WM_KILLFOCUS => {
                let on = msg == WM_SETFOCUS;
                let fw = self.fm(hwnd)?;
                fw.focused = on;
                fw.caret_on = true;
                unsafe {
                    if on && fw.focus != Focus::Items {
                        SetTimer(Some(hwnd), TIMER_CARET, GetCaretBlinkTime().max(200), None);
                    } else if !on {
                        let _ = KillTimer(Some(hwnd), TIMER_CARET);
                    }
                }
                shell::invalidate(hwnd);
            }
            WM_TIMER if wp.0 == TIMER_CARET => {
                let fw = self.fm(hwnd)?;
                fw.caret_on = !fw.caret_on;
                shell::invalidate(hwnd);
            }
            WM_TIMER if wp.0 == TIMER_FM_SEARCH => {
                unsafe {
                    let _ = KillTimer(Some(hwnd), TIMER_FM_SEARCH);
                }
                self.fm_search_everywhere(hwnd);
            }
            WM_TIMER if wp.0 == TIMER_FM_RELIST => {
                unsafe {
                    let _ = KillTimer(Some(hwnd), TIMER_FM_RELIST);
                }
                self.fm_refresh(hwnd);
            }
            m if m == WM_WEX_FOLDER => {
                let msg = unsafe { Box::from_raw(lp.0 as *mut FolderMsg) };
                self.fm_listed(hwnd, *msg);
            }
            m if m == WM_WEX_FMCHANGED => unsafe {
                SetTimer(Some(hwnd), TIMER_FM_RELIST, 250, None);
            },
            m if m == WM_WEX_PREVIEW => {
                let msg = unsafe { Box::from_raw(lp.0 as *mut PreviewMsg) };
                self.fm_previewed(hwnd, *msg);
            }
            m if m == WM_WEX_FILEOP => {
                let done = unsafe { Box::from_raw(lp.0 as *mut FileOpDone) };
                self.fm_fileop_done(hwnd, *done);
            }
            m if m == WM_WEX_FILEOP_PROGRESS => {
                let fw = self.fm(hwnd)?;
                let frac = wp.0 as f32 / 1000.0;
                if let Some(p) = &mut fw.progress {
                    p.1 = frac;
                }
                if let Some(op) = &mut fw.op {
                    op.progress.add(op.started.elapsed().as_secs_f32(), frac);
                }
                shell::invalidate(hwnd);
            }
            WM_MOUSEMOVE => self.fm_mouse_move(hwnd, pt),
            WM_MOUSELEAVE => {
                let fw = self.fm(hwnd)?;
                fw.hover = Hit::None;
                shell::invalidate(hwnd);
            }
            WM_SETCURSOR => {
                if loword(WPARAM(lp.0 as usize)) != HTCLIENT {
                    return None;
                }
                let fw = self.folders.iter().find(|f| f.hwnd == hwnd)?;
                let ibeam = matches!(fw.hover, Hit::Search) || (matches!(fw.hover, Hit::Address) && fw.address.is_some());
                let resize = matches!(fw.hover, Hit::Header(HeaderHit::Divider(_))) || matches!(fw.press, Some(Press::Column { .. }));
                let cursor = if resize {
                    IDC_SIZEWE
                } else if ibeam {
                    IDC_IBEAM
                } else {
                    IDC_ARROW
                };
                unsafe {
                    if let Ok(c) = LoadCursorW(None, cursor) {
                        SetCursor(Some(c));
                    }
                }
                return Some(LRESULT(1));
            }
            WM_LBUTTONDOWN | WM_LBUTTONDBLCLK => self.fm_left_down(hwnd, pt, msg == WM_LBUTTONDBLCLK),
            WM_LBUTTONUP => self.fm_left_up(hwnd, pt),
            WM_MBUTTONUP => {
                let fw = self.folders.iter().find(|f| f.hwnd == hwnd)?;
                match self.fm_hit(fw, pt) {
                    Hit::Item(i) => self.fm_open_items(hwnd, vec![i], true),
                    Hit::Tab(i) => self.fm_close_tab(hwnd, i),
                    Hit::Nav(i) => {
                        let loc = fw.nav[i].loc.clone();
                        self.fm_new_tab(hwnd, &loc, false);
                    }
                    _ => {}
                }
            }
            WM_RBUTTONUP => {
                let fw = self.folders.iter().find(|f| f.hwnd == hwnd)?;
                let hit = self.fm_hit(fw, pt);
                let mut sp = POINT { x: x_of(lp), y: y_of(lp) };
                unsafe {
                    let _ = windows::Win32::Graphics::Gdi::ClientToScreen(hwnd, &mut sp);
                }
                let fw = self.fm(hwnd)?;
                match hit {
                    Hit::Item(i) => {
                        if !fw.tab().sel.contains(i) {
                            fw.tab_mut().sel.only(i);
                        }
                        fw.focus = Focus::Items;
                        shell::invalidate(hwnd);
                        self.fm_context_menu(hwnd, (sp.x, sp.y), true);
                    }
                    Hit::Items | Hit::Scrollbar => {
                        fw.tab_mut().sel.clear();
                        shell::invalidate(hwnd);
                        self.fm_context_menu(hwnd, (sp.x, sp.y), false);
                    }
                    Hit::Header(_) => self.fm_button_menu(hwnd, CmdButton::View),
                    _ => return None,
                }
            }
            WM_CONTEXTMENU if lp.0 == -1 => {
                // The menu key or Shift+F10.
                let fw = self.fm(hwnd)?;
                let t = fw.tab();
                let on = t.sel.focus.filter(|&f| t.sel.contains(f)).or_else(|| t.sel.first());
                let r = match on {
                    Some(i) => t.layout.rect(i),
                    None => Rect::new(20.0, 20.0, 0.0, 0.0),
                };
                let sp = fw.screen_px(Point::new(fw.frame.items.x + r.x + 24.0, fw.frame.items.y + r.y + r.h / 2.0));
                self.fm_context_menu(hwnd, sp, on.is_some());
            }
            WM_MOUSEWHEEL => {
                let delta = (wp.0 >> 16) as u16 as i16 as f32 / 120.0;
                let fw = self.fm(hwnd)?;
                if key_down(VK_CONTROL) {
                    let m = fw.mode.zoom(delta > 0.0);
                    self.fm_set_mode(hwnd, m);
                } else {
                    let mut screen = POINT { x: x_of(lp), y: y_of(lp) };
                    unsafe {
                        let _ = windows::Win32::Graphics::Gdi::ScreenToClient(hwnd, &mut screen);
                    }
                    let p = fw.layout_point(screen.x, screen.y);
                    if fw.frame.nav.contains(p) {
                        let rows = nav_rows(fw);
                        let content = rows.last().map(|(_, r)| r.bottom() + fw.nav_scroll - fw.frame.nav.y).unwrap_or(0.0);
                        let max = (content + 8.0 - fw.frame.nav.h).max(0.0);
                        fw.nav_scroll = (fw.nav_scroll - delta * 3.0 * NAV_ROW).clamp(0.0, max);
                    } else {
                        let step = if fw.mode == ViewMode::Details { 3.0 * wex_core::files::view::ROW_H } else { fw.tab().layout.cell_h };
                        fw.tab_mut().layout.scroll_by(-delta * step);
                    }
                }
                shell::invalidate(hwnd);
            }
            WM_MOUSEHWHEEL => {
                let delta = (wp.0 >> 16) as u16 as i16 as f32 / 120.0;
                let fw = self.fm(hwnd)?;
                let l = &mut fw.tab_mut().layout;
                l.scroll_x += delta * 40.0;
                l.clamp_scroll();
                shell::invalidate(hwnd);
            }
            WM_KEYDOWN | WM_SYSKEYDOWN => {
                if !self.fm_key(hwnd, VIRTUAL_KEY(wp.0 as u16), msg == WM_SYSKEYDOWN) {
                    return None;
                }
            }
            WM_CHAR => self.fm_char(hwnd, wp.0 as u16),
            WM_XBUTTONUP => {
                if (wp.0 >> 16) & 0xFFFF == 1 {
                    self.fm_back(hwnd);
                } else {
                    self.fm_forward(hwnd);
                }
                return Some(LRESULT(1));
            }
            WM_APPCOMMAND => {
                let c = ((lp.0 as u32 >> 16) & 0x0FFF) as u16;
                match c {
                    1 => self.fm_back(hwnd),    // APPCOMMAND_BROWSER_BACKWARD
                    2 => self.fm_forward(hwnd), // APPCOMMAND_BROWSER_FORWARD
                    3 => self.fm_refresh(hwnd), // APPCOMMAND_BROWSER_REFRESH
                    _ => return None,
                }
                return Some(LRESULT(1));
            }
            // Forget the window first: DestroyWindow sends WM_DESTROY while
            // the shell state is borrowed here, so it would not reach us.
            WM_CLOSE => {
                window::hide_at_once(hwnd);
                self.fm_closed(hwnd);
                unsafe {
                    let _ = DestroyWindow(hwnd);
                }
                self.refresh_window(hwnd);
            }
            WM_DESTROY => self.fm_closed(hwnd),
            _ => return None,
        }
        Some(LRESULT(0))
    }

    fn fm_track_leave(hwnd: HWND) {
        let mut tme =
            TRACKMOUSEEVENT { cbSize: std::mem::size_of::<TRACKMOUSEEVENT>() as u32, dwFlags: TME_LEAVE, hwndTrack: hwnd, dwHoverTime: 0 };
        unsafe {
            let _ = TrackMouseEvent(&mut tme);
        }
    }

    fn fm_mouse_move(&mut self, hwnd: HWND, pt: Point) {
        let gfx = self.gfx.clone();
        let Some(i) = self.fm_index(hwnd) else { return };
        let hit = self.fm_hit(&self.folders[i], pt);
        let fw = &mut self.folders[i];
        if fw.hover != hit {
            fw.hover = hit;
            Self::fm_track_leave(hwnd);
            shell::invalidate(hwnd);
        }
        // Text boxes drag-select.
        match fw.focus {
            Focus::Search => {
                if fw.search.mouse_move(&gfx, pt) != TextInput::None {
                    shell::invalidate(hwnd);
                }
            }
            Focus::Address => {
                if let Some(a) = &mut fw.address {
                    if a.mouse_move(&gfx, pt) != TextInput::None {
                        shell::invalidate(hwnd);
                    }
                }
            }
            Focus::Rename => {
                if let Some(r) = &mut fw.rename {
                    if r.text.mouse_move(&gfx, pt) != TextInput::None {
                        shell::invalidate(hwnd);
                    }
                }
            }
            Focus::Items => {}
        }
        let items = fw.frame.items;
        match fw.press.clone() {
            Some(Press::Item { pt: start, .. }) => {
                if (pt.x - start.x).abs() > 4.0 || (pt.y - start.y).abs() > 4.0 {
                    fw.press = None;
                    let keys = fw.tab().selected_keys();
                    unsafe {
                        let _ = ReleaseCapture();
                    }
                    // Items in an archive are not files to drag (Copy takes them out).
                    if fw.tab().in_archive() {
                        return;
                    }
                    dragdrop::begin_drag(hwnd, keys, start, move |sh| {
                        if let Some(fw) = sh.fm(hwnd) {
                            fw.drop_hover = None;
                        }
                        shell::invalidate(hwnd);
                    });
                }
            }
            Some(Press::Band { start, base }) => {
                let t = fw.tab_mut();
                // Scroll when the band reaches past the top or bottom.
                if pt.y > items.bottom() {
                    t.layout.scroll_by((pt.y - items.bottom()).min(40.0));
                } else if pt.y < items.y {
                    t.layout.scroll_by(-(items.y - pt.y).min(40.0));
                }
                let cur = Point::new(pt.x - items.x + t.layout.scroll_x, pt.y - items.y + t.layout.scroll_y);
                let band = wex_core::desktop::band(start, cur);
                let hits = t.layout.in_band(band);
                t.sel.band(&hits, base.as_ref());
                fw.band = Some(band);
                shell::invalidate(hwnd);
            }
            Some(Press::Scroll { grab }) => {
                let l = &mut fw.tab_mut().layout;
                let track = items.h;
                let thumb = (track * l.view_h / l.content_h().max(1.0)).clamp(24.0, track);
                let frac = ((pt.y - items.y - grab) / (track - thumb).max(1.0)).clamp(0.0, 1.0);
                l.scroll_y = frac * l.max_scroll_y();
                shell::invalidate(hwnd);
            }
            Some(Press::Column { i, start_x, start_w }) => {
                fw.columns.resize(i, start_w + pt.x - start_x);
                fw.relayout();
                shell::invalidate(hwnd);
            }
            _ => {}
        }
    }

    fn fm_left_down(&mut self, hwnd: HWND, pt: Point, double: bool) {
        let gfx = self.gfx.clone();
        let Some(idx) = self.fm_index(hwnd) else { return };
        let hit = self.fm_hit(&self.folders[idx], pt);
        let (ctrl, shift) = (key_down(VK_CONTROL), key_down(VK_SHIFT));
        let fw = &mut self.folders[idx];
        unsafe {
            let _ = SetFocus(Some(hwnd));
        }
        // A click anywhere else ends a rename (keeping it) or address editing.
        if fw.focus == Focus::Rename && !fw.rename.as_ref().is_some_and(|r| r.rect.contains(pt)) {
            self.fm_commit_rename(hwnd);
        }
        let fw = &mut self.folders[idx];
        if fw.focus == Focus::Address && hit != Hit::Address {
            fw.address = None;
            fw.focus = Focus::Items;
        }
        let set_focus = |fw: &mut FolderWindow, f: Focus| {
            fw.focus = f;
            fw.caret_on = true;
            unsafe {
                if f == Focus::Items {
                    let _ = KillTimer(Some(hwnd), TIMER_CARET);
                } else {
                    SetTimer(Some(hwnd), TIMER_CARET, GetCaretBlinkTime().max(200), None);
                }
            }
        };
        match hit {
            Hit::Item(i) => {
                set_focus(fw, Focus::Items);
                if double {
                    fw.press = None;
                    self.fm_open_items(hwnd, vec![i], ctrl);
                    return;
                }
                let t = fw.tab_mut();
                let keep = t.sel.press_keeps(i, ctrl, shift);
                if !keep {
                    t.sel.click(i, ctrl, shift);
                }
                fw.press = Some(Press::Item { pt, item: i, select_on_release: keep, ctrl, shift });
                unsafe { SetCapture(hwnd) };
                self.fm_selection_changed(hwnd);
            }
            Hit::Items => {
                set_focus(fw, Focus::Items);
                let items = fw.frame.items;
                let t = fw.tab_mut();
                let base = ctrl.then(|| t.sel.clone());
                if !ctrl {
                    t.sel.clear();
                }
                let start = Point::new(pt.x - items.x + t.layout.scroll_x, pt.y - items.y + t.layout.scroll_y);
                fw.press = Some(Press::Band { start, base });
                unsafe { SetCapture(hwnd) };
                self.fm_selection_changed(hwnd);
            }
            Hit::Scrollbar => {
                let items = fw.frame.items;
                let l = &mut fw.tab_mut().layout;
                let track = items.h;
                let thumb = (track * l.view_h / l.content_h().max(1.0)).clamp(24.0, track);
                let top = items.y + (track - thumb) * if l.max_scroll_y() > 0.0 { l.scroll_y / l.max_scroll_y() } else { 0.0 };
                let grab = if pt.y >= top && pt.y < top + thumb {
                    pt.y - top
                } else {
                    // A click on the track pages toward it.
                    let page = l.view_h - wex_core::files::view::ROW_H;
                    l.scroll_by(if pt.y < top { -page } else { page });
                    thumb / 2.0
                };
                fw.press = Some(Press::Scroll { grab });
                unsafe { SetCapture(hwnd) };
            }
            Hit::Header(HeaderHit::Divider(i)) => {
                if double {
                    return;
                }
                let w = fw.columns.list[i].width;
                fw.press = Some(Press::Column { i, start_x: pt.x, start_w: w });
                unsafe { SetCapture(hwnd) };
            }
            Hit::Header(HeaderHit::Column(i)) => fw.press = Some(Press::Sort(i)),
            Hit::Search => {
                set_focus(fw, Focus::Search);
                fw.search.mouse_down(&gfx, pt, shift, double);
                unsafe { SetCapture(hwnd) };
            }
            Hit::Address => {
                if fw.address.is_none() {
                    let loc = fw.tab().loc.clone();
                    let theme = &self.cfg.theme;
                    let mut tb = TextBox::new(TextStyle::new(&theme.font_family, theme.font_size));
                    let shown = if nav::is_shell(&loc) { fw.tab().title.clone() } else { loc };
                    tb.edit.set_text_selected(&shown, true);
                    tb.a11y = Some((hwnd, wex_core::a11y::id(fax::EDIT, 0)));
                    let fw = &mut self.folders[idx];
                    fw.address = Some(tb);
                    set_focus(fw, Focus::Address);
                } else if let Some(a) = &mut fw.address {
                    a.mouse_down(&gfx, pt, shift, double);
                    unsafe { SetCapture(hwnd) };
                }
            }
            Hit::Tab(i) => {
                if double {
                    return;
                }
                fw.press = Some(Press::Tab { i, start_x: pt.x });
                if fw.tabs.active != i {
                    fw.tabs.active = i;
                    self.fm_tab_switched(hwnd);
                }
            }
            Hit::None if double && fw.frame.tabs.contains(pt) => {
                let home = super::paths::user_profile().display().to_string();
                self.fm_new_tab(hwnd, &home, true);
            }
            h @ (Hit::TabClose(_)
            | Hit::NewTab
            | Hit::Back
            | Hit::Forward
            | Hit::Up
            | Hit::Refresh
            | Hit::Crumb(_)
            | Hit::Cmd(_)
            | Hit::Nav(_)
            | Hit::NavToggle(_)
            | Hit::NavMore
            | Hit::Settings
            | Hit::OpCancel
            | Hit::Caption(_)) => fw.press = Some(Press::Button(h)),
            _ => {}
        }
        shell::invalidate(hwnd);
    }

    fn fm_left_up(&mut self, hwnd: HWND, pt: Point) {
        unsafe {
            let _ = ReleaseCapture();
        }
        let Some(idx) = self.fm_index(hwnd) else { return };
        let hit = self.fm_hit(&self.folders[idx], pt);
        let fw = &mut self.folders[idx];
        fw.search.mouse_up();
        if let Some(a) = &mut fw.address {
            a.mouse_up();
        }
        if let Some(r) = &mut fw.rename {
            r.text.mouse_up();
        }
        fw.band = None;
        let press = fw.press.take();
        shell::invalidate(hwnd);
        match press {
            Some(Press::Item { item, select_on_release: true, ctrl, shift, .. }) => {
                fw.tab_mut().sel.click(item, ctrl, shift);
                self.fm_selection_changed(hwnd);
            }
            Some(Press::Sort(i)) if hit == Hit::Header(HeaderHit::Column(i)) => {
                let c = fw.columns.list[i].column;
                fw.sort = fw.sort.clicked(c);
                fw.rebuild();
                self.fm_save_view(hwnd);
            }
            Some(Press::Column { .. }) => self.fm_save_view(hwnd),
            Some(Press::Tab { i, start_x }) => {
                // Dropped somewhere else in the strip: move it there.
                let n = fw.tabs.len();
                let tw = fw.frame.tab_w(n);
                if (pt.x - start_x).abs() > tw / 2.0 {
                    let center = fw.frame.tab_rect(i, tw).x + tw / 2.0 + (pt.x - start_x);
                    let to = wex_core::files::tabs::drop_slot(center - fw.frame.tabs.x - 8.0, n, tw, 0.0);
                    fw.tabs.move_tab(i, to);
                }
            }
            Some(Press::Button(h)) if h == hit => match h {
                Hit::TabClose(i) => self.fm_close_tab(hwnd, i),
                Hit::NewTab => {
                    let home = super::paths::user_profile().display().to_string();
                    self.fm_new_tab(hwnd, &home, true);
                }
                Hit::Back => self.fm_back(hwnd),
                Hit::Forward => self.fm_forward(hwnd),
                Hit::Up => self.fm_up(hwnd),
                Hit::Refresh => {
                    self.fm_command(hwnd, cmd::REFRESH);
                }
                Hit::Crumb(i) => {
                    let target = {
                        let fw = &mut self.folders[idx];
                        let title = fw.tab().title.clone();
                        let loc = fw.tab().loc.clone();
                        breadcrumbs(&loc, &mut fw.drive_labels, &title).get(i).map(|c| c.target.clone())
                    };
                    if let Some(t) = target {
                        if t != self.folders[idx].tab().loc {
                            self.fm_go(hwnd, &t, None);
                        }
                    }
                }
                Hit::Nav(i) => {
                    let loc = self.folders[idx].nav[i].loc.clone();
                    self.fm_go(hwnd, &loc, None);
                }
                Hit::Cmd(c) => self.fm_cmd_button(hwnd, c),
                Hit::NavToggle(i) => {
                    let fw = &mut self.folders[idx];
                    if let Some(g) = fw.nav.get(i).and_then(|n| n.group) {
                        if !fw.nav_collapsed.remove(&g.id) {
                            fw.nav_collapsed.insert(g.id);
                        }
                    }
                }
                Hit::NavMore => self.fm_chrome(hwnd, 0),
                Hit::Settings => self.fm_chrome(hwnd, 1),
                Hit::Chip(k) => self.fm_set_kind(hwnd, k),
                Hit::ViewSeg(k) => self.fm_set_mode(hwnd, if k == 0 { ViewMode::Cards } else { ViewMode::Details }),
                Hit::Storage => self.fm_go(hwnd, THIS_PC, None),
                Hit::ClearSel => {
                    self.fm_command(hwnd, cmd::SELECT_NONE);
                }
                Hit::Caption(k) => self.fm_chrome(hwnd, 2 + k),
                Hit::OpCancel => {
                    if let Some(op) = &mut self.folders[idx].op {
                        op.cancel.store(true, std::sync::atomic::Ordering::Relaxed);
                        op.title = tr("Cancelling…").into();
                    }
                }
                _ => {}
            },
            _ => {}
        }
    }

    /// Where the window can be dragged and resized from: the top edge, and
    /// the empty parts of the title row (tab strip, the pane's header).
    fn fm_nc_hit(&self, hwnd: HWND, lp: LPARAM) -> LRESULT {
        let def = unsafe { DefWindowProcW(hwnd, WM_NCHITTEST, WPARAM(0), lp) };
        if def.0 != HTCLIENT as isize {
            return def;
        }
        let mut pt = POINT { x: x_of(lp), y: y_of(lp) };
        unsafe {
            let _ = windows::Win32::Graphics::Gdi::ScreenToClient(hwnd, &mut pt);
        }
        let border = resize_border(hwnd);
        if !unsafe { IsZoomed(hwnd).as_bool() } && pt.y < border {
            let (w, _) = window::client_size(hwnd);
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
        let Some(fw) = self.folders.iter().find(|f| f.hwnd == hwnd) else { return def };
        let p = fw.layout_point(pt.x, pt.y);
        let f = &fw.frame;
        let title_row = p.y < TOP_H || f.tabs.contains(p);
        if title_row && self.fm_hit(fw, p) == Hit::None {
            LRESULT(HTCAPTION as isize)
        } else {
            def
        }
    }

    /// The window's own controls: 0 options, 1 settings, 2 minimize,
    /// 3 maximize/restore, 4 close.
    fn fm_chrome(&mut self, hwnd: HWND, k: usize) {
        unsafe {
            match k {
                0 => self.fm_options_menu(hwnd),
                1 => {
                    self.open_settings(None);
                }
                2 => {
                    let _ = ShowWindow(hwnd, SW_MINIMIZE);
                }
                3 => {
                    let _ = ShowWindow(hwnd, if IsZoomed(hwnd).as_bool() { SW_RESTORE } else { SW_MAXIMIZE });
                }
                _ => {
                    let _ = PostMessageW(Some(hwnd), WM_CLOSE, WPARAM(0), LPARAM(0));
                }
            }
        }
    }

    /// "⋮" in the navigation pane: window and view options.
    fn fm_options_menu(&mut self, hwnd: HWND) {
        use cmd::*;
        let Some(fw) = self.fm(hwnd) else { return };
        let r = fw.frame.nav_more;
        // In a mirrored window the menu hangs from the button's right edge.
        let (x, y) = fw.screen_px(Point::new(r.x, r.bottom()));
        let pt = POINT { x, y };
        let items = vec![
            MenuItem::action(NEW_TAB, tr("New &tab")).hint("Ctrl+T"),
            MenuItem::action(OPEN_NEW_WINDOW, tr("New &window")).hint("Ctrl+N"),
            MenuItem::action(TERMINAL_HERE, tr("Open in &Terminal")),
            MenuItem::Separator,
            MenuItem::action(PREVIEW, tr("&Preview pane")).checked(fw.preview_on).hint("Alt+P"),
            MenuItem::action(SHOW_HIDDEN, tr("&Hidden items")).checked(fw.prefs.show_hidden),
            MenuItem::action(SHOW_EXTENSIONS, tr("File name &extensions")).checked(!fw.prefs.hide_extensions),
        ];
        let raw = hwnd.0 as isize;
        let loc = fw.tab().loc.clone();
        self.show_menu(Purpose::FolderBackground(raw, loc), items, (pt.x, pt.y), super::popup::AnchorKind::AtPoint);
    }

    fn fm_cmd_button(&mut self, hwnd: HWND, c: CmdButton) {
        let id = match c {
            CmdButton::Cut => dcmd::CUT,
            CmdButton::Copy => dcmd::COPY,
            CmdButton::Paste => dcmd::PASTE,
            CmdButton::Rename => dcmd::RENAME,
            CmdButton::Delete => dcmd::DELETE,
            CmdButton::New | CmdButton::Select | CmdButton::Sort | CmdButton::View | CmdButton::More => {
                return self.fm_button_menu(hwnd, c)
            }
        };
        self.fm_command(hwnd, id);
    }

    /// A text box took a key or a character.
    fn fm_text_input(&mut self, hwnd: HWND, input: TextInput) {
        let index = self.cfg.files.search_index;
        let Some(fw) = self.fm(hwnd) else { return };
        let pending = fw.search_pending;
        fw.caret_on = true;
        shell::invalidate(hwnd);
        match (fw.focus, input) {
            (Focus::Search, TextInput::Changed) => {
                let q = fw.search.edit.text().to_owned();
                // This folder at once; every folder below once typing pauses.
                if nav::parse_search(&fw.tab().loc).is_none() {
                    fw.tab_mut().filter = q;
                    fw.tab_mut().layout.scroll_y = 0.0;
                    fw.rebuild();
                }
                if index {
                    fw.search_pending = true;
                    unsafe {
                        SetTimer(Some(hwnd), TIMER_FM_SEARCH, SEARCH_PAUSE_MS, None);
                    }
                }
            }
            (Focus::Search, TextInput::Cancel) => {
                fw.search.edit.set_text("");
                fw.tab_mut().filter.clear();
                fw.focus = Focus::Items;
                fw.rebuild();
                unsafe {
                    let _ = KillTimer(Some(hwnd), TIMER_FM_SEARCH);
                }
                // Out of the results, back to the folder searched.
                if let Some((scope, _)) = nav::parse_search(&fw.tab().loc) {
                    let scope = scope.to_owned();
                    self.fm_go(hwnd, &scope, None);
                }
            }
            (Focus::Search, TextInput::Submit) if pending => {
                self.fm_search_everywhere(hwnd);
            }
            (Focus::Search, TextInput::Submit) | (Focus::Search, TextInput::HistoryNewer) => {
                fw.focus = Focus::Items;
                if fw.tab().sel.is_empty() && !fw.tab().shown.is_empty() {
                    fw.tab_mut().sel.only(0);
                }
            }
            (Focus::Address, TextInput::Submit) => {
                let text = fw.address.as_ref().map(|a| a.edit.text().to_owned()).unwrap_or_default();
                self.fm_address_submit(hwnd, &text);
            }
            (Focus::Address, TextInput::Cancel) => {
                fw.address = None;
                fw.focus = Focus::Items;
            }
            (Focus::Rename, TextInput::Submit) => self.fm_commit_rename(hwnd),
            (Focus::Rename, TextInput::Cancel) => {
                fw.rename = None;
                fw.focus = Focus::Items;
            }
            _ => {}
        }
    }

    /// Keys. Returns false to let Windows handle it (Alt+F4, Alt+Space...).
    fn fm_key(&mut self, hwnd: HWND, vk: VIRTUAL_KEY, sys: bool) -> bool {
        let (ctrl, shift, alt) = (key_down(VK_CONTROL), key_down(VK_SHIFT), sys || key_down(VK_MENU));
        let can_undo = self.rename_undo.is_some();
        let Some(fw) = self.fm(hwnd) else { return false };
        // Window-wide keys first.
        match (vk, ctrl, shift, alt) {
            (VK_LEFT, false, false, true) | (VK_BROWSER_BACK, ..) => {
                self.fm_back(hwnd);
                return true;
            }
            (VK_RIGHT, false, false, true) | (VK_BROWSER_FORWARD, ..) => {
                self.fm_forward(hwnd);
                return true;
            }
            (VK_UP, false, false, true) => {
                self.fm_up(hwnd);
                return true;
            }
            (VK_D, false, false, true) | (VK_L, true, false, false) | (VK_F4, false, false, false) => {
                let loc = fw.tab().loc.clone();
                let shown = if nav::is_shell(&loc) { fw.tab().title.clone() } else { loc };
                let theme = &self.cfg.theme;
                let mut tb = TextBox::new(TextStyle::new(&theme.font_family, theme.font_size));
                tb.edit.set_text_selected(&shown, true);
                tb.a11y = Some((hwnd, wex_core::a11y::id(fax::EDIT, 0)));
                let fw = self.fm(hwnd).unwrap();
                fw.address = Some(tb);
                fw.focus = Focus::Address;
                fw.caret_on = true;
                unsafe { SetTimer(Some(hwnd), TIMER_CARET, GetCaretBlinkTime().max(200), None) };
                shell::invalidate(hwnd);
                return true;
            }
            (VK_E, true, false, false) | (VK_F, true, false, false) | (VK_F3, false, false, false) => {
                fw.focus = Focus::Search;
                fw.search.edit.select_all();
                fw.caret_on = true;
                unsafe { SetTimer(Some(hwnd), TIMER_CARET, GetCaretBlinkTime().max(200), None) };
                shell::invalidate(hwnd);
                return true;
            }
            (VK_T, true, false, false) => {
                self.fm_command(hwnd, cmd::NEW_TAB);
                return true;
            }
            (VK_W, true, false, false) | (VK_F4, true, false, false) => {
                self.fm_command(hwnd, cmd::CLOSE_TAB);
                return true;
            }
            (VK_TAB, true, s, false) => {
                fw.tabs.cycle(!s);
                self.fm_tab_switched(hwnd);
                return true;
            }
            (VK_N, true, false, false) => {
                let loc = fw.tab().loc.clone();
                self.open_folder_window(&loc);
                return true;
            }
            (VK_P, false, false, true) => {
                self.fm_command(hwnd, cmd::PREVIEW);
                return true;
            }
            (VK_F5, ..) | (VK_R, true, false, false) => {
                self.fm_command(hwnd, cmd::REFRESH);
                return true;
            }
            (k, true, false, false) if (0x31..=0x39).contains(&k.0) => {
                fw.tabs.pick(k.0 as u32 - 0x30);
                self.fm_tab_switched(hwnd);
                return true;
            }
            _ => {}
        }
        if alt {
            if vk == VK_RETURN {
                self.fm_command(hwnd, dcmd::PROPERTIES);
                return true;
            }
            return false;
        }
        // Text boxes take the rest while they have the focus.
        let focus = fw.focus;
        let input = match focus {
            Focus::Search => Some(fw.search.key(hwnd, vk)),
            Focus::Address => fw.address.as_mut().map(|a| a.key(hwnd, vk)),
            Focus::Rename => fw.rename.as_mut().map(|r| r.text.key(hwnd, vk)),
            Focus::Items => None,
        };
        if let Some(input) = input {
            // Down from the search box goes to the items.
            if focus == Focus::Search && vk == VK_DOWN {
                self.fm_text_input(hwnd, TextInput::HistoryNewer);
            } else {
                self.fm_text_input(hwnd, input);
            }
            return true;
        }
        let nav_key = match vk {
            VK_UP => Some(NavKey::Up),
            VK_DOWN => Some(NavKey::Down),
            VK_LEFT => Some(NavKey::Left),
            VK_RIGHT => Some(NavKey::Right),
            VK_PRIOR => Some(NavKey::PageUp),
            VK_NEXT => Some(NavKey::PageDown),
            VK_HOME => Some(NavKey::Home),
            VK_END => Some(NavKey::End),
            _ => None,
        };
        if let Some(k) = nav_key {
            let t = fw.tab_mut();
            if let Some(to) = t.layout.step(t.sel.focus, k) {
                t.sel.key_move(to, ctrl, shift);
                t.layout.ensure_visible(to);
                wex_win::uia::focus_changed(hwnd, wex_core::a11y::id(fax::ITEM, to));
            }
            if let Some(p) = fw.focused_file() {
                super::quicklook::show(&p);
            }
            self.fm_selection_changed(hwnd);
            shell::invalidate(hwnd);
            return true;
        }
        match (vk, ctrl, shift) {
            (VK_RETURN, ..) => {
                let sel: Vec<usize> = fw.tab().sel.iter().collect();
                self.fm_open_items(hwnd, sel, ctrl);
            }
            (VK_BACK, ..) => self.fm_back(hwnd),
            (VK_F2, ..) => {
                // One item is renamed in place; several get batch rename.
                let many = fw.tab().sel.count() > 1 && !fw.tab().is_shell() && !fw.tab().in_archive();
                self.fm_command(hwnd, if many { cmd::BATCH_RENAME } else { dcmd::RENAME });
            }
            (VK_Z, true, false) if can_undo => {
                self.undo_batch_rename();
            }
            (VK_DELETE, ..) => {
                self.fm_command(hwnd, dcmd::DELETE);
            }
            (VK_SPACE, true, _) => {
                fw.tab_mut().sel.toggle_focus();
                shell::invalidate(hwnd);
            }
            // Space alone: Quick Look (unless it is part of a name being typed).
            (VK_SPACE, false, false) if fw.typed.0.is_empty() || fw.typed.1.elapsed().as_millis() > 1000 => match fw.focused_file() {
                Some(p) => super::quicklook::toggle(hwnd, &p),
                None if super::quicklook::window().is_some() => super::quicklook::toggle(hwnd, std::path::Path::new("")),
                None => {}
            },
            (VK_A, true, false) => {
                self.fm_command(hwnd, cmd::SELECT_ALL);
            }
            (VK_C, true, false) => {
                self.fm_command(hwnd, dcmd::COPY);
            }
            (VK_C, true, true) => {
                self.fm_command(hwnd, cmd::COPY_PATH);
            }
            (VK_X, true, false) => {
                self.fm_command(hwnd, dcmd::CUT);
            }
            (VK_V, true, false) => {
                self.fm_command(hwnd, dcmd::PASTE);
            }
            (VK_N, true, true) => {
                self.fm_command(hwnd, dcmd::NEW_FOLDER);
            }
            (VK_ESCAPE, ..) => {
                if !fw.tab().filter.is_empty() {
                    fw.search.edit.set_text("");
                    fw.tab_mut().filter.clear();
                    fw.rebuild();
                } else {
                    fw.tab_mut().sel.clear();
                }
                shell::invalidate(hwnd);
            }
            (VK_APPS, ..) => return false,
            _ => return false,
        }
        true
    }

    fn fm_char(&mut self, hwnd: HWND, unit: u16) {
        let Some(fw) = self.fm(hwnd) else { return };
        let input = match fw.focus {
            Focus::Search => Some(fw.search.char(unit)),
            Focus::Address => fw.address.as_mut().map(|a| a.char(unit)),
            Focus::Rename => fw.rename.as_mut().map(|r| r.text.char(unit)),
            Focus::Items => None,
        };
        if let Some(input) = input {
            self.fm_text_input(hwnd, input);
            return;
        }
        // Type-to-find.
        let Some(c) = char::from_u32(unit as u32).filter(|c| !c.is_control()) else { return };
        if key_down(VK_CONTROL) {
            return;
        }
        let (typed, at) = &mut fw.typed;
        if at.elapsed().as_millis() > 1000 {
            typed.clear();
        }
        // A space starting a search was Quick Look's key.
        if c == ' ' && typed.is_empty() {
            return;
        }
        typed.push(c);
        *at = Instant::now();
        let prefix = typed.clone();
        let t = fw.tab_mut();
        let all = &t.all;
        let shown = &t.shown;
        if let Some(i) = find_prefix(|i| all[shown[i]].name.as_str(), shown.len(), &prefix, t.sel.focus) {
            t.sel.only(i);
            t.layout.ensure_visible(i);
            self.fm_selection_changed(hwnd);
        }
        shell::invalidate(hwnd);
    }

    // ------------------------------------------------------------ self-test hooks

    /// Screen centre of item `i` of the active tab (its icon, or its name in details).
    pub fn fm_item_screen_point(&self, hwnd: HWND, i: usize) -> Option<(i32, i32)> {
        let fw = self.folders.iter().find(|f| f.hwnd == hwnd)?;
        let r = fw.tab().layout.rect(i);
        let x = if fw.mode == ViewMode::Details { fw.frame.items.x + r.x + 40.0 } else { fw.frame.items.x + r.x + r.w / 2.0 };
        let y = fw.frame.items.y + r.y + if fw.mode == ViewMode::Details { r.h / 2.0 } else { r.h * 0.35 };
        Some(fw.screen_px(Point::new(x, y)))
    }
}

/// UI Automation ids of a folder window's parts.
mod fax {
    pub const TAB: u32 = 1;
    pub const TAB_CLOSE: u32 = 2;
    pub const NEW_TAB: u32 = 3;
    /// Back, Forward, Up, Refresh.
    pub const NAV_BUTTON: u32 = 4;
    /// Address, search.
    pub const EDIT: u32 = 5;
    pub const CMD: u32 = 6;
    pub const NAV: u32 = 7;
    pub const ITEM: u32 = 8;
    pub const SECTION: u32 = 9;
    pub const STATUS: u32 = 10;
    /// Options, Settings, minimize, maximize, close.
    pub const CHROME: u32 = 11;
    /// The filter chips (by index in `Kind::ALL`).
    pub const CHIP: u32 = 12;
    /// Cards, details.
    pub const VIEW: u32 = 13;
    /// The drive card at the foot of the rail.
    pub const STORAGE: u32 = 14;
    /// Clears the selection.
    pub const CLEAR_SEL: u32 = 15;
}

impl Shell {
    pub fn folder_a11y(&mut self, hwnd: HWND) -> Option<wex_core::a11y::Tree> {
        use wex_core::a11y::{id, Node, Role, Tree};
        let fw = self.folders.iter().find(|f| f.hwnd == hwnd)?;
        let s = fw.scale();
        let (ox, oy) = client_to_screen(hwnd, s, Point::new(0.0, 0.0));
        let origin = PxRect::new(ox, oy, ox, oy);
        let px = |r: Rect| super::a11y::to_px(origin, s, fw.surface.mirror_rect(r));
        let f = &fw.frame;
        let t = fw.tab();
        let mut tree = Tree::new(Role::Window, format!("{} - File Explorer", t.title), wex_win::window::window_rect(hwnd));
        // Tabs.
        let n = fw.tabs.len();
        let tw = f.tab_w(n);
        let strip = tree.add(0, Node::new(id(fax::SECTION, 0), Role::Tab, tr("Tabs"), px(f.tabs)));
        let current = fw.tabs.active;
        for (i, tab) in fw.tabs.list.iter().enumerate() {
            let r = f.tab_rect(i, tw);
            let item = tree.add(strip, Node::item(id(fax::TAB, i), Role::TabItem, tab.title.clone(), px(r)).with_selected(i == current));
            tree.add(item, Node::button(id(fax::TAB_CLOSE, i), tr_fmt("Close {name}", &[("name", &tab.title)]), px(f.tab_close(i, tw))));
        }
        tree.add(strip, Node::button(id(fax::NEW_TAB, 0), tr("New tab"), px(f.new_tab(n, tw))));
        for (k, (r, name, keys)) in [
            (f.back, tr("Back"), "Alt+Left"),
            (f.forward, tr("Forward"), "Alt+Right"),
            (f.up, "Up", "Alt+Up"),
            (f.refresh, tr("Refresh"), "F5"),
        ]
        .into_iter()
        .enumerate()
        {
            tree.add(0, Node::button(id(fax::NAV_BUTTON, k), name, px(r)).with_shortcut(keys));
        }
        let addr = fw.address.as_ref().map(|a| a.edit.text().to_owned()).unwrap_or_else(|| t.loc.clone());
        let addr_sel = fw.address.as_ref().map(|a| a.sel_chars()).unwrap_or((0, 0));
        let focus = if fw.focused { Some(fw.focus) } else { None };
        tree.add(
            0,
            Node::new(id(fax::EDIT, 0), Role::Edit, tr("Address"), px(f.address))
                .with_text(addr, true, addr_sel)
                .with_focus(focus == Some(Focus::Address))
                .with_shortcut("Alt+D"),
        );
        tree.add(
            0,
            Node::new(id(fax::EDIT, 1), Role::Edit, tr_fmt("Search {folder}", &[("folder", &t.title)]), px(f.search))
                .with_text(fw.search.edit.text(), true, fw.search.sel_chars())
                .with_focus(focus == Some(Focus::Search))
                .with_shortcut("Ctrl+F"),
        );
        let toolbar = fw.toolbar(fileops::can_paste());
        let span = toolbar.iter().map(|c| c.1).reduce(|a, b| a.union(b)).unwrap_or_default();
        let bar = tree.add(0, Node::new(id(fax::SECTION, 1), Role::ToolBar, tr("Command bar"), px(span)));
        for (k, (c, r)) in toolbar.iter().enumerate() {
            let tip = c.tip();
            let (name, keys) = match tip.split_once(" (") {
                Some((a, b)) => (a.to_string(), b.trim_end_matches(')').to_string()),
                None => (tip.to_string(), String::new()),
            };
            let node = Node::button(id(fax::CMD, k), name, px(*r)).with_shortcut(keys);
            let node = match c {
                c if c.dropdown() || *c == CmdButton::More => node.with_expanded(false),
                _ => node,
            };
            tree.add(bar, node);
        }
        let n_sel = t.sel.count();
        if n_sel > 0 {
            tree.add(0, Node::button(id(fax::CLEAR_SEL, 0), tr_fmt("Clear selection ({n} selected)", &[("n", &n_sel)]), px(f.clear_sel)));
        }
        let span = f.chips.iter().map(|c| c.1).reduce(|a, b| a.union(b)).unwrap_or_default();
        let chips = tree.add(0, Node::new(id(fax::SECTION, 4), Role::Group, tr("Show"), px(span)));
        for (k, r) in f.chips.iter().filter(|_| n_sel == 0) {
            let i = Kind::ALL.iter().position(|x| x == k).unwrap_or(0);
            tree.add(chips, Node::item(id(fax::CHIP, i), Role::ToggleButton, k.label(), px(*r)).with_toggle(t.kind == *k));
        }
        for (k, name) in [tr("Cards"), tr("Details")].into_iter().enumerate() {
            let on = (k == 0 && fw.mode == ViewMode::Cards) || (k == 1 && fw.mode == ViewMode::Details);
            tree.add(0, Node::item(id(fax::VIEW, k), Role::ToggleButton, name, px(f.view_seg[k])).with_toggle(on));
        }
        if f.storage.h > 0.0 {
            tree.add(0, Node::button(id(fax::STORAGE, 0), tr("This PC"), px(f.storage)).with_help(tr("How full the system drive is")));
        }
        let pane = tree.add(0, Node::new(id(fax::SECTION, 2), Role::Tree, tr("Navigation pane"), px(f.nav)));
        let mut parent = pane;
        for (i, r) in nav_rows(fw) {
            let e = &fw.nav[i];
            let r = if r.y >= f.nav.y && r.bottom() <= f.nav.bottom() { px(r) } else { PxRect::default() };
            let mut node = Node::item(id(fax::NAV, i), Role::TreeItem, e.label.clone(), r).with_selected(e.loc == t.loc);
            match e.group {
                Some(g) if g.header => {
                    node = node.with_expanded(!fw.nav_collapsed.contains(&g.id));
                    parent = tree.add(pane, node);
                }
                Some(_) => {
                    tree.add(parent, node);
                }
                None => {
                    parent = pane;
                    tree.add(pane, node);
                }
            }
        }
        tree.add(0, Node::button(id(fax::CHROME, 0), tr("Options"), px(f.nav_more)));
        tree.add(0, Node::button(id(fax::CHROME, 1), tr("Settings"), px(f.settings)));
        for (k, name) in [tr("Minimize"), tr("Maximize"), tr("Close")].into_iter().enumerate() {
            tree.add(0, Node::button(id(fax::CHROME, 2 + k), name, px(f.caption[k])));
        }
        let list = tree.add(0, Node::new(id(fax::SECTION, 3), Role::List, tr("Items View"), px(f.items)));
        for i in t.layout.visible() {
            let Some(e) = t.entry(i) else { continue };
            let r = t.layout.rect(i);
            let r = Rect::new(f.items.x + r.x, f.items.y + r.y, r.w, r.h);
            let help = if e.folder { tr("Folder").to_string() } else { wex_core::files::entry::size_short(e.size) };
            let has_focus = focus == Some(Focus::Items) && t.sel.focus == Some(i);
            tree.add(
                list,
                Node::item(id(fax::ITEM, i), Role::ListItem, e.name.clone(), px(r))
                    .with_help(help)
                    .with_selected(t.sel.contains(i))
                    .with_focus(has_focus),
            );
        }
        let status = if t.sel.count() > 0 {
            tr_fmt("{n} items, {sel} selected", &[("n", &t.shown.len()), ("sel", &t.sel.count())])
        } else {
            tr_fmt("{n} items", &[("n", &t.shown.len())])
        };
        tree.add(0, Node::new(id(fax::STATUS, 0), Role::StatusBar, status, px(f.status)));
        Some(tree)
    }

    pub fn folder_a11y_act(&mut self, hwnd: HWND, node: u32, action: wex_core::a11y::Action) {
        use wex_core::a11y::Action;
        let Some(idx) = self.fm_index(hwnd) else { return };
        let (cat, i) = wex_core::a11y::split_id(node);
        match (cat, action) {
            (fax::TAB, Action::Invoke | Action::Select) => {
                if i < self.folders[idx].tabs.len() {
                    self.folders[idx].tabs.active = i;
                }
                self.fm_tab_switched(hwnd);
            }
            (fax::TAB_CLOSE, Action::Invoke) => self.fm_close_tab(hwnd, i),
            (fax::NEW_TAB, Action::Invoke) => {
                let home = super::paths::user_profile().display().to_string();
                self.fm_new_tab(hwnd, &home, true);
            }
            (fax::NAV_BUTTON, Action::Invoke) => match i {
                0 => self.fm_back(hwnd),
                1 => self.fm_forward(hwnd),
                2 => self.fm_up(hwnd),
                _ => {
                    self.fm_command(hwnd, cmd::REFRESH);
                }
            },
            (fax::EDIT, Action::SetValue(text)) if i == 0 => self.fm_address_submit(hwnd, &text),
            (fax::EDIT, Action::SetValue(text)) => {
                let fw = &mut self.folders[idx];
                fw.focus = Focus::Search;
                fw.search.edit.set_text(&text);
                self.fm_text_input(hwnd, TextInput::Changed);
            }
            (fax::EDIT, Action::SelectText(a, b)) => {
                let fw = &mut self.folders[idx];
                match (i, fw.address.as_mut()) {
                    (0, Some(tb)) => tb.select_chars(a, b),
                    (0, None) => {}
                    _ => fw.search.select_chars(a, b),
                }
                shell::invalidate(hwnd);
            }
            (fax::CMD, Action::Invoke | Action::Toggle | Action::Expand) => {
                if let Some(&(c, _)) = self.folders[idx].toolbar(fileops::can_paste()).get(i) {
                    self.fm_cmd_button(hwnd, c);
                }
            }
            (fax::NAV, a @ (Action::Expand | Action::Collapse)) => {
                let fw = &mut self.folders[idx];
                if let Some(g) = fw.nav.get(i).and_then(|n| n.group).filter(|g| g.header) {
                    if a == Action::Expand {
                        fw.nav_collapsed.remove(&g.id);
                    } else {
                        fw.nav_collapsed.insert(g.id);
                    }
                    shell::invalidate(hwnd);
                }
            }
            (fax::CHROME, Action::Invoke) => self.fm_chrome(hwnd, i),
            (fax::CHIP, Action::Invoke | Action::Toggle | Action::Select) => {
                if let Some(&k) = Kind::ALL.get(i) {
                    self.fm_set_kind(hwnd, k);
                }
            }
            (fax::VIEW, Action::Invoke | Action::Toggle | Action::Select) => {
                self.fm_set_mode(hwnd, if i == 0 { ViewMode::Cards } else { ViewMode::Details });
            }
            (fax::STORAGE, Action::Invoke) => self.fm_go(hwnd, THIS_PC, None),
            (fax::CLEAR_SEL, Action::Invoke) => {
                self.fm_command(hwnd, cmd::SELECT_NONE);
            }
            (fax::NAV, Action::Invoke | Action::Select) => {
                if let Some(loc) = self.folders[idx].nav.get(i).map(|n| n.loc.clone()) {
                    self.fm_go(hwnd, &loc, None);
                }
            }
            (fax::ITEM, Action::Invoke) => self.fm_open_items(hwnd, vec![i], false),
            (fax::ITEM, Action::Select | Action::Focus) => {
                let fw = &mut self.folders[idx];
                if i < fw.tab().shown.len() {
                    fw.tab_mut().sel.only(i);
                    fw.tab_mut().layout.ensure_visible(i);
                    self.fm_selection_changed(hwnd);
                    shell::invalidate(hwnd);
                }
            }
            _ => {}
        }
    }
}

pub fn client_to_screen(hwnd: HWND, scale: f32, p: Point) -> (i32, i32) {
    let mut pt = POINT { x: (p.x * scale) as i32, y: (p.y * scale) as i32 };
    unsafe {
        let _ = windows::Win32::Graphics::Gdi::ClientToScreen(hwnd, &mut pt);
    }
    (pt.x, pt.y)
}

/// Dropping on a folder's background: into the folder, unless the drag came from it.
fn folder_spot(loc: &str, own: bool) -> Option<Spot> {
    if own || nav::is_shell(loc) && loc != nav::RECYCLE_BIN {
        return Some(Spot::Nothing);
    }
    Some(Spot::Folder(loc.to_owned()))
}

/// Where the rename box goes for item `i` (window DIPs).
pub(super) fn fm_rename_rect(fw: &FolderWindow, i: usize) -> Rect {
    let r = fw.tab().layout.rect(i);
    let (x, y) = (fw.frame.items.x + r.x, fw.frame.items.y + r.y);
    if fw.mode == ViewMode::Details {
        let w = fw.columns.list.first().map(|c| c.width).unwrap_or(200.0) - 30.0;
        Rect::new(x + 28.0, y + 1.0, w.max(80.0), r.h - 2.0)
    } else if fw.mode == ViewMode::Tiles {
        Rect::new(x + r.h, y + 8.0, r.w - r.h - 8.0, 26.0)
    } else {
        let icon = fw.mode.icon();
        Rect::new(x + 2.0, y + 8.0 + icon + 4.0, r.w - 4.0, 26.0)
    }
}

/// The folder icon on the window and its taskbar button. The stock icons
/// are loaded once and shared by every folder window: a window does not
/// own the icons it is given, so loading them per window leaked two icons
/// (four GDI objects) each time one opened.
fn set_window_icon(hwnd: HWND) {
    use std::sync::OnceLock;
    use windows::Win32::UI::Shell::{SHGetStockIconInfo, SHGSI_ICON, SHGSI_LARGEICON, SHGSI_SMALLICON, SHSTOCKICONINFO, SIID_FOLDER};
    static ICONS: OnceLock<[isize; 2]> = OnceLock::new();
    let icons = ICONS.get_or_init(|| {
        [SHGSI_LARGEICON, SHGSI_SMALLICON].map(|flag| {
            let mut info = SHSTOCKICONINFO { cbSize: std::mem::size_of::<SHSTOCKICONINFO>() as u32, ..Default::default() };
            if unsafe { SHGetStockIconInfo(SIID_FOLDER, SHGSI_ICON | flag, &mut info) }.is_ok() {
                info.hIcon.0 as isize
            } else {
                0
            }
        })
    });
    for (icon, which) in icons.iter().zip([ICON_BIG, ICON_SMALL]) {
        if *icon != 0 {
            unsafe {
                SendMessageW(hwnd, WM_SETICON, Some(WPARAM(which as usize)), Some(LPARAM(*icon)));
            }
        }
    }
}

/// Touch: drag to scroll, pinch to change the view.
impl Shell {
    /// A finger at `at` drags something here (the scroll bar, a column's
    /// edge or header): leave it to the mouse a touch becomes.
    pub(super) fn fm_touch_drags(&self, hwnd: HWND, at: Point) -> bool {
        let Some(fw) = self.folders.iter().find(|f| f.hwnd == hwnd) else { return false };
        let at = Point::new(fw.surface.mirror_x(at.x), at.y);
        matches!(self.fm_hit(fw, at), Hit::Scrollbar | Hit::Header(_))
    }

    /// A finger at `at` is on a text box (the address or the search box).
    pub(super) fn fm_touch_text(&self, hwnd: HWND, at: Point) -> bool {
        let Some(fw) = self.folders.iter().find(|f| f.hwnd == hwnd) else { return false };
        let at = Point::new(fw.surface.mirror_x(at.x), at.y);
        matches!(self.fm_hit(fw, at), Hit::Address | Hit::Search)
    }

    /// Scroll what is under `at` by a finger's `dy` (DIPs). False if nothing moved.
    pub(super) fn fm_touch_scroll(&mut self, hwnd: HWND, at: Point, dy: f32) -> bool {
        let Some(fw) = self.fm(hwnd) else { return false };
        let at = Point::new(fw.surface.mirror_x(at.x), at.y);
        let moved = if fw.frame.nav.contains(at) {
            let rows = nav_rows(fw);
            let content = rows.last().map(|(_, r)| r.bottom() + fw.nav_scroll - fw.frame.nav.y).unwrap_or(0.0);
            let max = (content + 8.0 - fw.frame.nav.h).max(0.0);
            let before = fw.nav_scroll;
            fw.nav_scroll = (fw.nav_scroll - dy).clamp(0.0, max);
            fw.nav_scroll != before
        } else {
            let before = fw.tab().layout.scroll_y;
            fw.tab_mut().layout.scroll_by(-dy);
            fw.tab().layout.scroll_y != before
        };
        if moved {
            fw.hover = Hit::None;
            shell::invalidate(hwnd);
        }
        moved
    }

    /// Pinch: one view size bigger (spread) or smaller (pinch).
    pub(super) fn fm_touch_zoom(&mut self, hwnd: HWND, bigger: bool) {
        let Some(fw) = self.fm(hwnd) else { return };
        let m = fw.mode.zoom(bigger);
        if m != fw.mode {
            self.fm_set_mode(hwnd, m);
        }
    }
}
