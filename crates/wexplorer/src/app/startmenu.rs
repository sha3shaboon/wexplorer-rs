//! Start: a greeting, search, pinned apps (or the All apps list and search
//! results: apps, Settings pages and a "Run" fallback), a side panel with
//! today (date, weather, the focus timer) and recently opened files, and
//! the user with lock, restart and power.
//!
//! The window is created hidden once the shell is up and only shown and
//! hidden afterwards, so opening Start costs one paint.

use std::time::{Instant, SystemTime, UNIX_EPOCH};

use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows::Win32::System::Threading::GetCurrentThreadId;
use windows::Win32::UI::Input::Ime::{ImmGetContext, ImmReleaseContext, ImmSetCompositionWindow, CFS_POINT, COMPOSITIONFORM};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetKeyState, ReleaseCapture, SetCapture, SetFocus, TrackMouseEvent, TME_LEAVE, TRACKMOUSEEVENT, VIRTUAL_KEY, VK_APPS, VK_CONTROL,
    VK_DOWN, VK_ESCAPE, VK_F10, VK_LEFT, VK_NEXT, VK_PRIOR, VK_RETURN, VK_RIGHT, VK_SHIFT, VK_UP,
};
use windows::Win32::UI::WindowsAndMessaging::*;

use wex_core::catalog::{index_letter, SETTINGS_PAGES};
use wex_core::config::{Edge, StartAlign};
use wex_core::geom::PxRect;
use wex_core::i18n::{tr, tr_fmt};
use wex_core::menu::MenuItem;
use wex_core::search::{rank, Candidate};
use wex_core::start::{home_move, layout, layout_full, list_move, Dir, ListLayout, StartLayout, StartState};
use wex_core::{Color, Point, Rect};
use wex_win::backdrop;
use wex_win::gfx::{Align, Surface, TextStyle, Weight};
use wex_win::textbox::{TextBox, TextInput};
use wex_win::util::{loword, x_of, y_of, WM_MOUSELEAVE};
use wex_win::window::{self, CreateSpec};

use super::launch::{self, Origin};
use super::mat;
use super::motion::OpenMotion;
use super::popup::{AnchorKind, Purpose};
use super::shell::{self, Shell, CLASS_START, TIMER_CARET};
use super::sysactions::Power;
use wex_core::motion::{dur, stagger, Easing, Tween, Tweens};
use wex_core::symbols;

/// Hides Start once its exit animation has played.
const TIMER_HIDE: usize = 20;
/// Ends the "click again to restart" state.
const TIMER_CONFIRM: usize = 21;
/// Typing paused: ask the file search index.
const TIMER_FILES: usize = 22;
/// Files shown in Start's results.
const FILES_SHOWN: usize = 8;
const CONFIRM_MS: u32 = 4000;

/// Tween keys: hover lifts, presses, the entrance and view changes.
const LIFT: u32 = 10_000;
const PRESS: u32 = 15_000;
const POP: u32 = 20_000;
const CARD: u32 = 30_000;
const VIEW: u32 = 30_050;
const HEAD: u32 = 30_060;
const SPIN: u32 = 30_070;
const RECENT_IN: u32 = 30_100;
/// An app folder opening over Start.
const FOLDER_IN: u32 = 30_080;
use super::{log, paths};

mod styles;
pub use styles::HomeMenu;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum View {
    Home,
    AllApps,
    Search,
}

/// Something search found.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Found {
    /// Index into the catalog.
    App(usize),
    /// Index into [`SETTINGS_PAGES`].
    Setting(usize),
    /// Run what was typed, like the Run box.
    Run(String),
    /// Index into the files the search index found.
    File(usize),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Row {
    Header(String),
    Item(Found),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Target {
    Search,
    Pin(usize),
    /// A "Jump back in" file.
    Recent(usize),
    HeaderButton,
    Row(usize),
    User,
    /// The sparkle: the next colour style.
    Sparkle,
    /// Start or stop the focus timer.
    Focus,
    /// A folder shortcut.
    Place(usize),
    Files,
    Settings,
    Lock,
    Restart,
    Power,
    // The styles' own parts (see `styles`).
    /// A pin, folder or live tile.
    Tile(usize),
    /// A group's title in Mosaic.
    Head(usize),
    /// A suggestion.
    Chip(usize),
    /// A group's tab.
    Tab(usize),
    /// A search filter.
    Filter(usize),
    /// An action in the search preview.
    Action(usize),
    /// Deck's toggles: focus, dark, awake.
    Toggle(usize),
    /// Spotlight's live cards: weather, next, media.
    Strip(usize),
    /// Media controls: previous, play or pause, next.
    Media(usize),
    /// Deck's "Next" card.
    Next,
    /// An app in the open folder, and the folder's name.
    FolderApp(usize),
    FolderTitle,
    /// Around the open folder: closes it.
    Scrim,
}

impl Target {
    /// Its key among the hover and press tweens (list rows have none).
    fn key(self) -> Option<u32> {
        Some(match self {
            Target::Search => 1,
            Target::HeaderButton => 2,
            Target::User => 3,
            Target::Sparkle => 4,
            Target::Focus => 5,
            Target::Files => 6,
            Target::Settings => 7,
            Target::Lock => 8,
            Target::Restart => 9,
            Target::Power => 10,
            Target::Pin(i) => 100 + i as u32,
            Target::Recent(i) => 300 + i as u32,
            Target::Place(i) => 400 + i as u32,
            Target::Next => 11,
            Target::FolderTitle => 12,
            Target::Tile(i) => 500 + i.min(199) as u32,
            Target::Chip(i) => 700 + i.min(9) as u32,
            Target::Tab(i) => 720 + i.min(39) as u32,
            Target::Filter(i) => 760 + i.min(9) as u32,
            Target::Action(i) => 770 + i.min(9) as u32,
            Target::Toggle(i) => 780 + i.min(9) as u32,
            Target::Strip(i) => 790 + i.min(9) as u32,
            Target::Media(i) => 800 + i.min(9) as u32,
            Target::FolderApp(i) => 820 + i.min(99) as u32,
            Target::Row(_) | Target::Head(_) | Target::Scrim => return None,
        })
    }
}

/// A recently opened file, from the shortcuts in the Recent folder.
#[derive(Debug, Clone, PartialEq)]
pub struct RecentFile {
    /// "Report.pdf"
    pub name: String,
    /// Its shortcut in the Recent folder: opening it opens the file.
    pub link: String,
    /// When it was last opened (seconds since the Unix epoch).
    pub opened: u64,
}

impl RecentFile {
    pub fn ext(&self) -> &str {
        self.name.rsplit_once('.').map_or("", |(_, e)| e)
    }
}

/// The files opened last, newest first. Reading the folder's listing is
/// cheap (no shortcut is resolved), and happens while Start is hidden.
pub fn recent_files(limit: usize) -> Vec<RecentFile> {
    let Some(dir) = super::deskitems::known_folder(&windows::Win32::UI::Shell::FOLDERID_Recent) else { return Vec::new() };
    let Ok(entries) = std::fs::read_dir(&dir) else { return Vec::new() };
    let mut files: Vec<RecentFile> = entries
        .filter_map(|e| {
            let e = e.ok()?;
            let path = e.path();
            if !path.extension().is_some_and(|x| x.eq_ignore_ascii_case("lnk")) {
                return None;
            }
            // "Report.pdf.lnk": files only (a folder's shortcut has no extension of its own).
            let name = path.file_stem()?.to_string_lossy().into_owned();
            if !name.contains('.') || name.ends_with('.') {
                return None;
            }
            let opened = e.metadata().ok()?.modified().ok()?.duration_since(UNIX_EPOCH).ok()?.as_secs();
            Some(RecentFile { name, link: path.to_string_lossy().into_owned(), opened })
        })
        .collect();
    files.sort_by_key(|f| std::cmp::Reverse(f.opened));
    files.truncate(limit);
    files
}

/// The tweens of Start's entrance: the greeting, then the pins popping in
/// one after another, the today card and the recent files sliding in.
fn entrance(tw: &mut Tweens, pins: usize, recent: usize) {
    let now = mat::now();
    tw.set(HEAD, Tween::new(now, 0.0, 1.0, dur::CONTENT, Easing::EmphasizedDecelerate));
    for i in 0..pins {
        tw.set(POP + i as u32, Tween::new(now, 0.0, 1.0, dur::CONTENT, Easing::SPRING).after(stagger(i, 0.012, dur::STAGGER_MAX)));
    }
    tw.set(CARD, Tween::new(now, 0.0, 1.0, dur::CONTENT, Easing::EmphasizedDecelerate).after(0.04));
    for k in 0..recent {
        tw.set(
            RECENT_IN + k as u32,
            Tween::new(now, 0.0, 1.0, dur::CONTENT, Easing::EmphasizedDecelerate).after(0.04 + stagger(k, dur::STAGGER_STEP, 0.08)),
        );
    }
}

pub struct StartMenu {
    pub hwnd: HWND,
    surface: Surface,
    pub textbox: TextBox,
    pub visible: bool,
    pub view: View,
    pub rows: Vec<Row>,
    list: ListLayout,
    rows_revision: u64,
    /// Selected item: home index (pins then recents) or row index.
    pub sel: Option<usize>,
    /// Show the selection (keyboard use); the mouse shows hover instead.
    keyboard: bool,
    scroll: f32,
    hover: Option<Target>,
    pressed: Option<Target>,
    tracking: bool,
    focused: bool,
    caret_on: bool,
    pub layout: StartLayout,
    pub rect: PxRect,
    /// Catalog indices on the home view.
    pub pins: Vec<usize>,
    /// "Jump back in": the recent files shown.
    pub recent: Vec<RecentFile>,
    /// Recent files as last read (while hidden).
    files: Vec<RecentFile>,
    tweens: Tweens,
    shown_hover: Option<Target>,
    shown_pressed: Option<Target>,
    /// Restart was clicked once: a second click restarts.
    confirm_restart: bool,
    pub last_open_ms: f64,
    pub last_search_ms: f64,
    pub opens: u32,
    /// The account picture, once [`account`](super::account) has read it.
    picture: Option<windows::Win32::Graphics::Direct2D::ID2D1Bitmap1>,
    /// Folder shortcuts: name, path, symbol.
    places: Vec<(&'static str, String, char)>,
    /// Files the search index found, and what for.
    pub file_hits: Vec<wex_core::findex::proto::HitOut>,
    pub file_query: String,
    pub file_ms: f64,
    /// Mosaic, Spotlight and Deck's own state.
    pub sx: styles::Styled,
}

impl StartMenu {
    /// Pinned apps and folders on the home view, in any style.
    pub fn pins_shown(&self) -> usize {
        self.pins.len() + self.sx.tiles.iter().filter(|t| !matches!(t, styles::Tile::Widget(_))).count()
    }

    /// Live tiles on the home view (Mosaic).
    pub fn live_tiles_shown(&self) -> usize {
        self.sx.tiles.iter().filter(|t| matches!(t, styles::Tile::Widget(_))).count()
    }

    /// The search filter in the styles.
    pub fn search_filter(&self) -> wex_core::startstyle::Filter {
        self.sx.filter
    }
}

/// The folder shortcuts: those that exist, in this order.
fn footer_places() -> Vec<(&'static str, String, char)> {
    use windows::Win32::UI::Shell::{FOLDERID_Documents, FOLDERID_Downloads, FOLDERID_Pictures};
    [
        (&FOLDERID_Documents, tr("Documents"), symbols::DESCRIPTION),
        (&FOLDERID_Downloads, tr("Downloads"), symbols::DOWNLOAD),
        (&FOLDERID_Pictures, tr("Pictures"), symbols::IMAGE),
    ]
    .into_iter()
    .filter_map(|(id, name, glyph)| super::deskitems::known_folder(id).map(|p| (name, p, glyph)))
    .collect()
}

pub fn unix_now() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0)
}

pub fn state_file() -> std::path::PathBuf {
    paths::state_dir().join("start.txt")
}

pub fn load_state() -> StartState {
    StartState::parse(&std::fs::read_to_string(state_file()).unwrap_or_default())
}

/// The account's name as a person reads it: its full name when it has one
/// (as Windows greets you), else the sign-in name. Read once.
pub(super) fn user_name() -> String {
    static NAME: std::sync::OnceLock<String> = std::sync::OnceLock::new();
    NAME.get_or_init(|| {
        let login = std::env::var("USERNAME").unwrap_or_else(|_| "User".into());
        full_name(&login).unwrap_or(login)
    })
    .clone()
}

/// The local account's full name, if it has one set.
fn full_name(login: &str) -> Option<String> {
    use windows::core::PCWSTR;
    use windows::Win32::NetworkManagement::NetManagement::{NetApiBufferFree, NetUserGetInfo, USER_INFO_10};
    let wide: Vec<u16> = login.encode_utf16().chain(Some(0)).collect();
    let mut buf: *mut u8 = std::ptr::null_mut();
    unsafe {
        if NetUserGetInfo(PCWSTR::null(), PCWSTR(wide.as_ptr()), 10, &mut buf) != 0 || buf.is_null() {
            return None;
        }
        let info = &*(buf as *const USER_INFO_10);
        let name = if info.usri10_full_name.is_null() { String::new() } else { info.usri10_full_name.to_string().unwrap_or_default() };
        NetApiBufferFree(Some(buf as *const _));
        let name = name.trim().to_owned();
        (!name.is_empty()).then_some(name)
    }
}

/// The name to greet: the user name's first word, capitalised.
pub(super) fn first_name() -> String {
    let full = user_name();
    let word = full.split(|c: char| c.is_whitespace() || c == '.' || c == '_').find(|w| !w.is_empty()).unwrap_or("there");
    let mut c = word.chars();
    c.next().map(|f| f.to_uppercase().chain(c).collect()).unwrap_or_default()
}

fn initials(name: &str) -> String {
    let w: Vec<char> = name.split(|c: char| !c.is_alphanumeric()).filter_map(|w| w.chars().next()).collect();
    match w.as_slice() {
        [] => "?".into(),
        [a] => a.to_uppercase().collect(),
        [a, .., b] => format!("{}{}", a.to_uppercase(), b.to_uppercase()),
    }
}

fn key_down(vk: VIRTUAL_KEY) -> bool {
    unsafe { GetKeyState(vk.0 as i32) < 0 }
}

/// Bring our window to the front even when another app is in front, by
/// briefly sharing its input state (the foreground lock otherwise refuses).
pub fn force_foreground(hwnd: HWND) {
    unsafe {
        if SetForegroundWindow(hwnd).as_bool() && GetForegroundWindow() == hwnd {
            let _ = SetFocus(Some(hwnd));
            return;
        }
        let fg = GetForegroundWindow();
        let fg_thread = if fg.is_invalid() { 0 } else { GetWindowThreadProcessId(fg, None) };
        let me = GetCurrentThreadId();
        if fg_thread != 0 && fg_thread != me {
            let _ = windows::Win32::System::Threading::AttachThreadInput(me, fg_thread, true);
            let _ = SetForegroundWindow(hwnd);
            let _ = BringWindowToTop(hwnd);
            let _ = windows::Win32::System::Threading::AttachThreadInput(me, fg_thread, false);
        }
        let _ = SetFocus(Some(hwnd));
    }
}

/// Leave a hidden pop-up's surface empty. The next opening presents its
/// new frame on the swap chain's queue, but its animation starts at the
/// compositor's next commit, which can come first: what that first frame
/// shows is whatever the surface last held, the menu as it was last time,
/// fading in over the new one.
pub(super) fn blank(surface: &mut wex_win::gfx::Surface) {
    if let Err(e) = surface.draw(|_| {}) {
        log::warn(&format!("blank surface: {e}"));
    }
}

impl Shell {
    pub fn start_visible(&self) -> bool {
        self.start.as_ref().is_some_and(|s| s.visible)
    }

    /// Where Start goes and at which DPI.
    fn start_rect(&self) -> Option<(PxRect, u32)> {
        let mon = window::primary_monitor()?;
        let s = wex_win::gfx::ui_scale(mon.dpi);
        // Above the taskbar it was opened from (another monitor's, or the main one).
        let edge = self.taskbar.edge;
        let work = self
            .taskbar
            .monitor
            .map(|m| if m.simulated { wex_core::taskbar::free_area(m.bounds, self.taskbar.rect, edge) } else { m.work })
            .unwrap_or(mon.work);
        // An auto-hidden taskbar keeps none of the screen, but comes up with
        // Start: above it, then.
        let work = if self.taskbar.autohide.on { wex_core::taskbar::free_area(work, self.taskbar.rect, edge) } else { work };
        // Surface mode: the whole screen above the taskbar.
        if self.start_full() {
            let tb = self.taskbar.rect;
            let mut r = work;
            if !self.taskbar.collapsed {
                r = wex_core::taskbar::free_area(r, tb, edge);
            }
            return Some((r, mon.dpi));
        }
        let margin = (12.0 * s).round() as i32;
        let (want_w, want_h) = self.cfg.start.style.size((self.cfg.start.width, self.cfg.start.height));
        let w = ((want_w * s).round() as i32).min(work.width() - 2 * margin).max(100);
        // No taller than the pins need: no empty rows under them.
        let need = if self.start_styled() {
            self.styled_height(w as f32 / s)
        } else {
            let apps = &self.catalog.apps;
            let pins = self.start_state.effective_pins(apps).iter().filter(|id| apps.iter().any(|a| &a.id == *id)).count();
            wex_core::start::natural_height(w as f32 / s, self.cfg.start.columns as usize, pins)
        };
        let h = ((want_h.min(need) * s).round() as i32).min(work.height() - 2 * margin).max(100);
        let (x, y) = if edge.vertical() {
            // Beside a side taskbar: at its top by the Start button, or centred.
            let x = if edge == Edge::Left { work.left + margin } else { work.right - margin - w };
            let y = match self.cfg.start.align {
                StartAlign::Left => work.top + margin,
                StartAlign::Center => work.top + (work.height() - h) / 2,
            };
            (x, y)
        } else {
            let lo = work.left + margin;
            let hi = (work.right - margin - w).max(lo);
            let x = match self.cfg.start.align {
                // By the Start button: centred over a dock that holds it,
                // else lined up with the button from the reading direction's
                // start (its right edge right to left).
                StartAlign::Left => match self.start_anchor() {
                    Some((_, Some(dock))) if dock.width() * 10 < work.width() * 6 => (dock.left + dock.right) / 2 - w / 2,
                    Some((button, _)) if self.cfg.theme.rtl => button.right + margin / 2 - w,
                    Some((button, _)) => button.left - margin / 2,
                    None if self.cfg.theme.rtl => hi,
                    None => lo,
                }
                .clamp(lo, hi),
                StartAlign::Center => work.left + (work.width() - w) / 2,
            };
            let y = if edge == Edge::Top { work.top + margin } else { work.bottom - margin - h };
            (x, y)
        };
        Some((PxRect::new(x, y, x + w, y + h), mon.dpi))
    }

    /// The Start button on screen, and the taskbar island holding it.
    fn start_anchor(&self) -> Option<(PxRect, Option<PxRect>)> {
        if self.taskbar.collapsed {
            return None;
        }
        let l = self.taskbar.last_layout.clone().unwrap_or_else(|| self.current_layout());
        if l.launcher.w <= 0.0 {
            return None;
        }
        let dock = l.islands.iter().copied().find(|r| r.contains(wex_core::Point::new(l.launcher.x + 1.0, l.launcher.y + 1.0)));
        Some((self.taskbar.to_screen(l.launcher), dock.map(|d| self.taskbar.to_screen(d))))
    }

    /// Start fills the screen (surface mode, the main taskbar's Start).
    fn start_full(&self) -> bool {
        self.cfg.surface.active && self.taskbar.monitor.is_none()
    }

    /// Where Start's parts go in a window of `w` x `h` DIPs.
    fn start_layout(&self, w: f32, h: f32) -> StartLayout {
        if self.start_styled() {
            return self.styled_layout(w, h);
        }
        if self.start_full() {
            layout_full(w, h)
        } else {
            layout(w, h, self.cfg.start.columns as usize)
        }
    }

    /// Create the (hidden) Start window ahead of time.
    pub fn create_start(&mut self) {
        if self.start.is_some() {
            return;
        }
        let Some((rect, dpi)) = self.start_rect() else { return };
        let hwnd = match window::create_window(&CreateSpec {
            class: CLASS_START,
            title: tr("Start"),
            style: WS_POPUP,
            ex_style: WS_EX_TOOLWINDOW | WS_EX_TOPMOST | WS_EX_NOREDIRECTIONBITMAP,
            rect,
            owner: None,
        }) {
            Ok(h) => h,
            Err(e) => {
                log::error(&format!("start window: {e}"));
                return;
            }
        };
        let surface = match Surface::new(&self.gfx, hwnd, rect.width() as u32, rect.height() as u32, dpi) {
            Ok(mut s) => {
                s.set_label("start");
                s
            }
            Err(e) => {
                log::error(&format!("start surface: {e}"));
                unsafe {
                    let _ = DestroyWindow(hwnd);
                }
                return;
            }
        };
        backdrop::round_corners(hwnd, false);
        backdrop::apply(hwnd, self.cfg.taskbar.backdrop, self.cfg.theme.menu_background, self.cfg.theme.tokens.dark);
        let mut textbox =
            TextBox::new(TextStyle::new(&self.cfg.theme.font_family, wex_core::design::ty::snap(self.cfg.theme.font_size + 2.0)));
        textbox.placeholder = tr("Search apps and settings").into();
        textbox.a11y = Some((hwnd, wex_core::a11y::id(ax::SEARCH, 0)));
        let s = wex_win::gfx::ui_scale(dpi);
        let lay = self.start_layout(rect.width() as f32 / s, rect.height() as f32 / s);
        super::account::load_in_background((40.0 * s).ceil() as u32);
        self.start = Some(StartMenu {
            hwnd,
            surface,
            textbox,
            visible: false,
            view: View::Home,
            rows: Vec::new(),
            list: ListLayout::default(),
            rows_revision: u64::MAX,
            sel: None,
            keyboard: false,
            scroll: 0.0,
            hover: None,
            pressed: None,
            tracking: false,
            focused: false,
            caret_on: true,
            layout: lay,
            rect,
            pins: Vec::new(),
            recent: Vec::new(),
            files: recent_files(8),
            tweens: Tweens::default(),
            shown_hover: None,
            shown_pressed: None,
            confirm_restart: false,
            last_open_ms: 0.0,
            last_search_ms: 0.0,
            opens: 0,
            picture: None,
            places: footer_places(),
            file_hits: Vec::new(),
            file_query: String::new(),
            file_ms: 0.0,
            sx: styles::Styled::default(),
        });
        // Draw once while hidden: text formats, glyph fonts and icon bitmaps
        // are then ready, and the first open costs no more than later ones.
        self.start_prewarm();
    }

    /// Paint the hidden window with the current pins.
    fn start_prewarm(&mut self) {
        if self.start.as_ref().is_some_and(|s| !s.visible) {
            self.start_home_items();
            self.paint_start();
        }
    }

    /// Rebuild the window when the config changes (size, colors, font).
    pub fn recreate_start(&mut self) {
        // Open and the same size: restyle in place, so a colour change (the
        // sparkle) keeps Start open, its animations running, without a flash.
        if self.start_visible() {
            let (kind, tint, dark) = (self.cfg.taskbar.backdrop, self.cfg.theme.menu_background, self.cfg.theme.tokens.dark);
            let place = self.start_rect().map(|(rect, dpi)| {
                let s = wex_win::gfx::ui_scale(dpi);
                (rect, dpi, self.start_layout(rect.width() as f32 / s, rect.height() as f32 / s))
            });
            if let (Some((rect, dpi, lay)), Some(st)) = (place, self.start.as_mut()) {
                if rect == st.rect && st.surface.dpi() == dpi as f32 {
                    st.layout = lay;
                    backdrop::apply(st.hwnd, kind, tint, dark);
                    let hwnd = st.hwnd;
                    self.start_home_items();
                    shell::invalidate(hwnd);
                    return;
                }
            }
        }
        let was_visible = self.hide_start();
        if let Some(s) = self.start.take() {
            unsafe {
                let _ = DestroyWindow(s.hwnd);
            }
        }
        self.create_start();
        if was_visible {
            self.show_start(false);
        }
    }

    pub fn toggle_start(&mut self) {
        if !self.hide_start() {
            self.show_start(false);
        }
    }

    /// Show Start. `search`: the user asked to search (Win+S); typing works either way.
    pub fn show_start(&mut self, search: bool) {
        let t0 = Instant::now();
        self.create_start();
        self.close_menu();
        self.close_flyout();
        self.hide_tip();
        let Some((rect, dpi)) = self.start_rect() else { return };
        let lay = {
            let s = wex_win::gfx::ui_scale(dpi);
            self.start_layout(rect.width() as f32 / s, rect.height() as f32 / s)
        };
        let gfx = self.gfx.clone();
        {
            let Some(st) = self.start.as_mut() else { return };
            if st.rect.width() != rect.width() || st.rect.height() != rect.height() || st.surface.dpi() != dpi as f32 {
                if let Err(e) = st.surface.resize(rect.width() as u32, rect.height() as u32, dpi) {
                    log::error(&format!("start resize: {e}"));
                }
            }
            st.layout = lay;
            st.rect = rect;
            st.textbox.edit.set_text("");
            st.view = View::Home;
            st.rows.clear();
            st.list = ListLayout::default();
            st.sel = None;
            st.keyboard = search;
            st.scroll = 0.0;
            st.hover = None;
            st.pressed = None;
            st.focused = true;
            st.caret_on = true;
            st.sx.filter = Default::default();
            st.sx.folder = None;
            st.sx.drag = None;
            st.sx.rename = None;
            st.sx.tile_scroll = 0.0;
            let _ = &gfx;
        }
        self.start_home_items();
        let animations = self.animations;
        if let Some(st) = self.start.as_mut() {
            st.tweens.clear();
            st.shown_hover = None;
            st.shown_pressed = None;
            st.confirm_restart = false;
            if animations {
                entrance(&mut st.tweens, st.pins.len().max(st.sx.tiles.len()), st.recent.len().max(st.sx.chips.len()));
            }
        }
        // Reopened while its exit still plays: it starts over from where
        // the opening starts before its new frame shows.
        if let Some(s) = self.start.as_ref().filter(|s| unsafe { IsWindowVisible(s.hwnd) }.as_bool()) {
            let x = if self.cfg.start.align == StartAlign::Left { 0.15 } else { 0.5 };
            self.motion().prime(&s.surface, OpenMotion::Rise { x });
        }
        self.paint_start();
        if let Some(s) = &self.start {
            // It grows from where Start sits: the left or the centre.
            let x = if self.cfg.start.align == StartAlign::Left { 0.15 } else { 0.5 };
            unsafe {
                let _ = KillTimer(Some(s.hwnd), TIMER_HIDE);
            }
            self.motion().open(&s.surface, OpenMotion::Rise { x });
        }
        let painted_ms = t0.elapsed().as_secs_f64() * 1000.0;
        let hwnd = self.start.as_ref().map(|s| s.hwnd).unwrap_or_default();
        unsafe {
            let _ = SetWindowPos(hwnd, Some(HWND_TOPMOST), rect.left, rect.top, rect.width(), rect.height(), SWP_SHOWWINDOW);
        }
        force_foreground(hwnd);
        unsafe {
            SetTimer(Some(hwnd), TIMER_CARET, GetCaretBlinkTime().max(200), None);
        }
        if let Some(st) = self.start.as_mut() {
            st.visible = true;
            st.opens += 1;
            st.last_open_ms = t0.elapsed().as_secs_f64() * 1000.0;
            log::info(&format!("Start opened in {:.1} ms ({painted_ms:.1} ms to draw)", st.last_open_ms));
            wex_win::gfx::record_latency(wex_core::perf::lat::START_OPEN, st.last_open_ms);
        }
        self.taskbar.invalidate();
        // The live tiles' meters and agenda, while they show.
        if self.start_styled() && self.cfg.start.live_tiles {
            self.widgets_sync();
        }
        // Pick up apps installed since the last look (in the background).
        self.catalog.refresh(self.controller, 60);
    }

    /// Hide Start. Returns true if it was open.
    pub fn hide_start(&mut self) -> bool {
        let motion = self.motion();
        let x = if self.cfg.start.align == StartAlign::Left { 0.15 } else { 0.5 };
        let Some(st) = self.start.as_mut() else { return false };
        if !st.visible {
            return false;
        }
        st.visible = false;
        st.focused = false;
        st.pressed = None;
        st.sx.folder = None;
        st.sx.drag = None;
        st.sx.rename = None;
        let exit = motion.close(&st.surface, OpenMotion::Rise { x });
        st.confirm_restart = false;
        // Pick up files opened meanwhile, for the next open.
        st.files = recent_files(8);
        // Found files may have changed by the next search.
        st.file_query.clear();
        st.file_hits.clear();
        unsafe {
            let _ = KillTimer(Some(st.hwnd), TIMER_CARET);
            let _ = KillTimer(Some(st.hwnd), TIMER_CONFIRM);
            match exit {
                // Hidden once the exit has played (see TIMER_HIDE).
                Some(wait) => {
                    SetTimer(Some(st.hwnd), TIMER_HIDE, wait.as_millis() as u32, None);
                }
                None => {
                    let _ = ShowWindow(st.hwnd, SW_HIDE);
                    blank(&mut st.surface);
                }
            }
        }
        self.taskbar.invalidate();
        if self.start_styled() && self.cfg.start.live_tiles {
            self.widgets_sync();
        }
        true
    }

    /// Refresh what the home view shows (pins and recents).
    pub fn start_home_items(&mut self) {
        if self.start_styled() {
            return self.styled_home_items();
        }
        let apps = &self.catalog.apps;
        let Some(st) = self.start.as_mut() else { return };
        st.pins = self.start_state.effective_pins(apps).iter().filter_map(|id| apps.iter().position(|a| &a.id == id)).collect();
        st.pins.truncate(st.layout.pins.len());
        st.recent = if self.cfg.start.show_recent { st.files.iter().take(st.layout.recent.len()).cloned().collect() } else { Vec::new() };
    }

    /// The catalog changed: refresh whatever Start shows.
    pub fn start_catalog_changed(&mut self) {
        // Apps installed since the last look are new (suggestions).
        if !self.catalog.apps.is_empty() && self.start_state.note_apps(&self.catalog.apps, unix_now()) {
            self.save_start_state();
        }
        if !self.start_visible() {
            self.start_prewarm();
            return;
        }
        self.start_home_items();
        let view = self.start.as_ref().map(|s| s.view);
        match view {
            Some(View::AllApps) => self.start_show_all_apps(false),
            Some(View::Search) => self.start_search(),
            _ => {}
        }
        if let Some(st) = &self.start {
            shell::invalidate(st.hwnd);
        }
    }

    /// The main column changed (home, all apps, results): it slides up and fades in.
    fn start_view_tween(&mut self) {
        if !self.animations {
            return;
        }
        if let Some(st) = self.start.as_mut() {
            st.tweens.set(VIEW, Tween::new(mat::now(), 0.0, 1.0, 0.35, Easing::EmphasizedDecelerate));
        }
    }

    fn start_show_all_apps(&mut self, reset: bool) {
        if reset {
            self.start_view_tween();
        }
        let revision = self.catalog.revision;
        let apps = &self.catalog.apps;
        let Some(st) = self.start.as_mut() else { return };
        st.view = View::AllApps;
        if st.rows_revision != revision || reset || st.rows.is_empty() {
            let mut rows = Vec::with_capacity(apps.len() + 30);
            let mut letter = None;
            for (i, a) in apps.iter().enumerate() {
                let l = index_letter(&a.name);
                if letter != Some(l) {
                    rows.push(Row::Header(l.to_string()));
                    letter = Some(l);
                }
                rows.push(Row::Item(Found::App(i)));
            }
            st.list = ListLayout::new(rows.iter().map(|r| matches!(r, Row::Header(_))));
            st.rows = rows;
            st.rows_revision = revision;
        }
        if reset {
            st.scroll = 0.0;
            st.sel = None;
        }
        let vp = st.layout.apps_list.h;
        st.scroll = st.list.clamp(st.scroll, vp);
        shell::invalidate(st.hwnd);
    }

    fn start_show_home(&mut self) {
        if self.start.as_ref().is_some_and(|s| s.view != View::Home) {
            self.start_view_tween();
        }
        let Some(st) = self.start.as_mut() else { return };
        st.view = View::Home;
        st.rows.clear();
        st.list = ListLayout::default();
        st.rows_revision = u64::MAX;
        st.sel = None;
        st.scroll = 0.0;
        shell::invalidate(st.hwnd);
    }

    /// Run the search for the typed text and lay out the results.
    pub fn start_search(&mut self) {
        let t0 = Instant::now();
        let Some(st) = self.start.as_ref() else { return };
        let query = st.textbox.edit.text().trim().to_owned();
        if query.is_empty() {
            if let Some(st) = self.start.as_mut() {
                st.sx.filter = Default::default();
            }
            self.start_show_home();
            return;
        }
        let now = unix_now();
        let apps = &self.catalog.apps;
        let mut cands: Vec<Candidate> =
            apps.iter().map(|a| Candidate { name: &a.name, keywords: "", boost: self.start_state.boost(&a.id, now) }).collect();
        let n_apps = cands.len();
        cands.extend(SETTINGS_PAGES.iter().map(|p| Candidate { name: p.name, keywords: p.keywords, boost: 0 }));
        let hits = rank(&query, &cands, 40);
        let mut found: Vec<Found> =
            hits.iter().map(|&(i, _)| if i < n_apps { Found::App(i) } else { Found::Setting(i - n_apps) }).collect();
        // Files from the index, once it has answered for this very text.
        let files = self.cfg.start.search_files && query.chars().count() >= 2;
        if let Some(st) = self.start.as_ref().filter(|st| files && st.file_query == query) {
            found.extend((0..st.file_hits.len().min(FILES_SHOWN)).map(Found::File));
        }
        let run = Found::Run(query.clone());
        let rows = if self.start_styled() { self.styled_rows(&found, run) } else { classic_rows(&found, run) };
        if self.start.as_ref().is_some_and(|s| s.view != View::Search) {
            self.start_view_tween();
        }
        let Some(st) = self.start.as_mut() else { return };
        if files && st.file_query != query {
            unsafe {
                SetTimer(Some(st.hwnd), TIMER_FILES, 120, None);
            }
        }
        // The selection stays on the row it was on while files come in.
        let keep_sel = st.view == View::Search && st.rows.len() > 1 && st.file_query == query;
        st.view = View::Search;
        st.list = ListLayout::new(rows.iter().map(|r| matches!(r, Row::Header(_))));
        st.rows = rows;
        st.rows_revision = u64::MAX;
        if !keep_sel || st.sel.is_none_or(|s| !matches!(st.rows.get(s), Some(Row::Item(_)))) {
            st.sel = st.rows.iter().position(|r| matches!(r, Row::Item(_)));
            st.scroll = 0.0;
        }
        st.keyboard = true;
        st.last_search_ms = t0.elapsed().as_secs_f64() * 1000.0;
        shell::invalidate(st.hwnd);
    }

    fn start_list_rect(&self) -> Rect {
        let Some(st) = &self.start else { return Rect::default() };
        match st.view {
            View::Search => st.layout.results_list,
            _ => st.layout.apps_list,
        }
    }

    /// What is under `pt` (DIPs in the Start window).
    pub fn start_target(&self, pt: Point) -> Option<Target> {
        if self.start_styled() {
            return self.styled_target(pt);
        }
        let st = self.start.as_ref()?;
        let l = &st.layout;
        if l.search.contains(pt) {
            return Some(Target::Search);
        }
        for (t, r) in [
            (Target::User, l.user),
            (Target::Sparkle, l.sparkle),
            (Target::Focus, l.focus_chip),
            (Target::Files, l.files),
            (Target::Settings, l.settings),
            (Target::Lock, l.lock),
            (Target::Restart, l.restart),
            (Target::Power, l.power),
        ] {
            if r.w > 0.0 && r.contains(pt) {
                return Some(t);
            }
        }
        if let Some(k) = l.places.iter().take(st.places.len()).position(|r| r.contains(pt)) {
            return Some(Target::Place(k));
        }
        // The side panel shows in every view.
        if let Some(k) = l.recent.iter().take(st.recent.len()).position(|r| r.contains(pt)) {
            return Some(Target::Recent(k));
        }
        match st.view {
            View::Home => {
                if l.header_button.contains(pt) {
                    return Some(Target::HeaderButton);
                }
                l.pins.iter().take(st.pins.len()).position(|r| r.contains(pt)).map(Target::Pin)
            }
            View::AllApps | View::Search => {
                if st.view == View::AllApps && l.header_button.contains(pt) {
                    return Some(Target::HeaderButton);
                }
                let lr = self.start_list_rect();
                if !lr.contains(pt) {
                    return None;
                }
                let i = st.list.row_at(pt.y - lr.y, st.scroll)?;
                matches!(st.rows.get(i), Some(Row::Item(_))).then_some(Target::Row(i))
            }
        }
    }

    /// Screen rect of a target (self-test, menus).
    pub fn start_target_rect(&self, t: Target) -> Option<PxRect> {
        let st = self.start.as_ref()?;
        let l = &st.layout;
        let styled = if self.start_styled() && !matches!(t, Target::Row(_)) { Some(self.styled_box(t)?) } else { None };
        let r = if let Some(r) = styled {
            r
        } else {
            match t {
                Target::Search => l.search,
                Target::Pin(i) => *l.pins.get(i)?,
                Target::Recent(i) => *l.recent.get(i)?,
                Target::HeaderButton => l.header_button,
                Target::Place(k) => *l.places.get(k)?,
                Target::User => l.user,
                Target::Sparkle => l.sparkle,
                Target::Focus => l.focus_chip,
                Target::Files => l.files,
                Target::Settings => l.settings,
                Target::Lock => l.lock,
                Target::Restart => l.restart,
                Target::Power => l.power,
                Target::Row(i) => {
                    let lr = self.start_list_rect();
                    let &(top, h) = st.list.rows.get(i)?;
                    Rect::new(lr.x, lr.y + top - st.scroll, lr.w, h)
                }
                _ => return None,
            }
        };
        let s = st.surface.scale();
        Some(PxRect::new(
            st.rect.left + (r.x * s) as i32,
            st.rect.top + (r.y * s) as i32,
            st.rect.left + (r.right() * s) as i32,
            st.rect.top + (r.bottom() * s) as i32,
        ))
    }

    pub(super) fn glyph_font(&self) -> String {
        self.indicators.as_ref().map(|i| i.glyph_font.clone()).unwrap_or_else(|| "Segoe MDL2 Assets".into())
    }

    pub fn paint_start(&mut self) {
        if self.start_styled() {
            return self.paint_styled();
        }
        let t0 = Instant::now();
        let Some(st) = self.start.as_ref() else { return };
        shell::validate_paint(st.hwnd);
        let view = st.view;
        // Apps on screen.
        let mut wanted: Vec<usize> = Vec::new();
        match view {
            View::Home => wanted.extend(&st.pins),
            View::AllApps | View::Search => {
                let lr = self.start_list_rect();
                for (i, row) in st.rows.iter().enumerate() {
                    let Some(&(top, h)) = st.list.rows.get(i) else { break };
                    if top + h < st.scroll || top > st.scroll + lr.h {
                        continue;
                    }
                    if let Row::Item(Found::App(a)) = row {
                        wanted.push(*a);
                    }
                }
            }
        }
        let gfx = self.gfx.clone();
        let symbols_on = self.cfg.theme.app_icons == wex_core::config::AppIcons::Symbols;
        // How each app is drawn (a symbol, its icon or a letter) and its key.
        let marks: std::collections::HashMap<usize, (mat::Mark, String)> = wanted
            .into_iter()
            .filter_map(|i| {
                let a = self.catalog.apps.get(i)?.clone();
                let target = a.target.clone().unwrap_or_else(|| a.id.clone());
                // Its icon only when no symbol stands for it.
                let symbol = symbols_on && symbols::for_app(&a.name, &target).is_some();
                let picture = if symbol { None } else { self.catalog.bitmap(&gfx, &a.id) };
                Some((i, (mat::mark(symbols_on, &a.name, &target, picture), a.name.to_lowercase())))
            })
            .collect();
        let list_rect = self.start_list_rect();
        let catalog_ready = !self.catalog.apps.is_empty();
        let weather = self.weather_lines();
        let focus_label = self.focus_timer.label();
        let focus_running = self.focus_timer.running();
        let date = mat::weekday_date();
        let hello = wex_core::start::greeting(mat::local_hour());
        let now_unix = unix_now();
        let animations = self.animations;
        let apps = &self.catalog.apps;
        let theme = &self.cfg.theme;
        let user = user_name();
        let account = super::account::get();
        let name = first_name();
        let Some(st) = self.start.as_mut() else { return };
        let file_hits = if st.view == View::Search { st.file_hits.clone() } else { Vec::new() };
        if st.picture.is_none() {
            if let Some(img) = account.and_then(|a| a.picture.as_ref()) {
                st.picture = gfx.bitmap_from_pixels(img).ok();
            }
        }

        // Hover lifts and presses squeeze, with springs.
        let now = mat::now();
        let (secs, ease, out) = mat::hover_motion(animations);
        if st.shown_hover != st.hover {
            if let Some(k) = st.shown_hover.and_then(Target::key) {
                st.tweens.toward(LIFT + k, now, 1.0, 0.0, secs, out);
            }
            if let Some(k) = st.hover.and_then(Target::key) {
                st.tweens.toward(LIFT + k, now, 0.0, 1.0, secs, ease);
            }
            st.shown_hover = st.hover;
        }
        if st.shown_pressed != st.pressed {
            if let Some(k) = st.shown_pressed.and_then(Target::key) {
                st.tweens.toward(PRESS + k, now, 1.0, 0.0, secs, ease);
            }
            if let Some(k) = st.pressed.and_then(Target::key) {
                st.tweens.toward(PRESS + k, now, 0.0, 1.0, secs * 0.6, out);
            }
            st.shown_pressed = st.pressed;
        }

        let picture = st.picture.clone();
        let places = st.places.clone();
        let l = st.layout.clone();
        let (hover, sel, keyboard, scroll, focused, caret_on) = (st.hover, st.sel, st.keyboard, st.scroll, st.focused, st.caret_on);
        let confirm = st.confirm_restart;
        let pins = st.pins.clone();
        let recent = st.recent.clone();
        let rows = st.rows.clone();
        let list = st.list.clone();
        let query = st.textbox.edit.text().trim().to_owned();
        let tweens = &st.tweens;
        let tb = &mut st.textbox;

        let t = &theme.tokens;
        let m = &t.m;
        let family = theme.font_family.as_str();
        let fs = theme.font_size;
        let body = mat::text(family, fs, Weight::Normal);
        let small = mat::text(family, fs - 1.5, Weight::Normal);
        let label = mat::text(family, fs - 1.5, Weight::Normal).align(Align::Center);
        let section = mat::text(family, fs, Weight::SemiBold);
        let get = |k: u32, d: f32| tweens.get(k, now, d);
        let lift = |t: Target| t.key().map_or(if hover == Some(t) { 1.0 } else { 0.0 }, |k| get(LIFT + k, 0.0)).clamp(0.0, 1.3);
        let squeeze = |t: Target| t.key().map_or(0.0, |k| get(PRESS + k, 0.0)).clamp(0.0, 1.0);
        let head = get(HEAD, 1.0);
        let card_in = get(CARD, 1.0);
        let view_in = get(VIEW, 1.0);
        let spin = get(SPIN, 0.0);
        let s = |c: char| c.to_string();
        // A line icon on a quiet rounded square in its kind's colour.
        let tile = |p: &mut wex_win::gfx::Painter, r: Rect, icon: char, tint: wex_core::material::Tint| {
            p.fill_round(r, wex_core::design::shape::SMALL, tint.container);
            p.text(&icon.to_string(), r, &mat::sym((r.h * 0.6).round()), tint.on_container);
        };

        let result = st.surface.draw(|p| {
            // The surface: tonal over glass, big rounded corners.
            let bounds = Rect::new(0.0, 0.0, l.width, l.height);
            // Full screen: square, edge to edge.
            let big = if l.full { 0.0 } else { wex_core::design::shape::SURFACE };
            let tint = if p.backdrop(bounds, big) { t.flyout } else { t.solid(t.flyout) };
            p.fill_round(bounds, big, tint);
            if !l.full {
                p.stroke_round_gradient(bounds.inset(0.5, 0.5), big - 0.5, t.rim, t.stroke, 1.0);
            }
            if l.side.w > 0.0 {
                mat::group(p, l.side, wex_core::design::shape::CARD + 2.0, t, 0.0);
            }

            // "Good morning," and the name, gliding in.
            let dy = (1.0 - head) * 12.0;
            let g = Rect::new(l.greeting.x, l.greeting.y + dy, l.greeting.w, l.greeting.h);
            p.text(hello, g, &mat::text(family, fs, Weight::Normal), m.on_surface_variant.with_alpha(head));
            let n = Rect::new(l.name.x, l.name.y + dy * 1.4, l.name.w, l.name.h);
            p.text(&name, n, &mat::text(family, wex_core::design::ty::TITLE, Weight::SemiBold), m.on_surface.with_alpha(head));

            // The sparkle: a soft burst that turns on hover and spins on a click.
            let sp = mat::scaled(l.sparkle, 1.0 + 0.06 * lift(Target::Sparkle) - 0.1 * squeeze(Target::Sparkle));
            p.fill_circle(sp.x + sp.w / 2.0, sp.y + sp.h / 2.0, sp.w / 2.0, t.group);
            if lift(Target::Sparkle) > 0.0 {
                p.fill_circle(
                    sp.x + sp.w / 2.0,
                    sp.y + sp.h / 2.0,
                    sp.w / 2.0,
                    t.subtle_hover.with_alpha(t.subtle_hover.a * lift(Target::Sparkle)),
                );
            }
            let glyph = if spin > 0.0 && spin < 1.0 { mat::sym_filled(20.0) } else { mat::sym(20.0) };
            p.text(&s(symbols::AUTO_AWESOME), sp, &glyph, t.text_accent);

            // Search: a pill.
            let sr = l.search;
            let field = wex_core::design::shape::CONTROL + 2.0;
            p.fill_round(sr, field, if focused { t.control_hover } else { t.control });
            if lift(Target::Search) > 0.0 {
                p.fill_round(sr, field, t.subtle_hover.with_alpha(t.subtle_hover.a * lift(Target::Search)));
            }
            p.stroke_round(sr.inset(0.5, 0.5), field - 0.5, if focused { t.accent.with_alpha(0.8) } else { t.control_stroke }, 1.0);
            p.text(&s(symbols::SEARCH), Rect::new(sr.x + 8.0, sr.y, 36.0, sr.h), &mat::sym(20.0), m.on_surface_variant);
            tb.paint_text(p, Rect::new(sr.x + 38.0, sr.y, sr.w - 52.0, sr.h), theme, focused, caret_on);

            // A chip at a header's right: "All apps >" or "< Back".
            let chip = |p: &mut wex_win::gfx::Painter, r: Rect, text: &str, icon: char, leading: bool| {
                let lf = lift(Target::HeaderButton);
                let r = mat::scaled(r, 1.0 - 0.05 * squeeze(Target::HeaderButton));
                mat::group(p, r, r.h / 2.0, t, lf.min(1.0));
                let st = mat::text(family, fs - 1.5, Weight::Normal);
                let (ir, tr) = if leading {
                    (Rect::new(r.x + 6.0 - 2.0 * lf, r.y, 20.0, r.h), Rect::new(r.x + 28.0, r.y, r.w - 34.0, r.h))
                } else {
                    (Rect::new(r.right() - 26.0 + 2.0 * lf, r.y, 20.0, r.h), Rect::new(r.x + 14.0, r.y, r.w - 38.0, r.h))
                };
                p.text(text, tr, &st, m.on_surface);
                p.text(&s(icon), ir, &mat::sym(16.0), m.on_surface_variant);
            };

            // The main column slides in when it changes.
            let vdy = (1.0 - view_in) * 18.0;
            let va = view_in;
            match view {
                View::Home => {
                    p.text(tr("Pinned"), l.header, &section, m.on_surface.with_alpha(va));
                    chip(p, l.header_button, tr("All apps"), symbols::CHEVRON_RIGHT, false);
                    if pins.is_empty() {
                        let msg = if catalog_ready { tr("Pin apps from All apps or search results.") } else { tr("Finding your apps…") };
                        p.text(msg, Rect::new(l.header.x, l.header.bottom() + 8.0, l.header.w, 40.0), &body, m.on_surface_variant);
                    }
                    for (k, (&idx, r)) in pins.iter().zip(&l.pins).enumerate() {
                        let pop = get(POP + k as u32, 1.0);
                        if pop <= 0.001 {
                            continue;
                        }
                        let r = Rect::new(r.x, r.y + vdy, r.w, r.h);
                        let (lf, sq) = (lift(Target::Pin(k)), squeeze(Target::Pin(k)));
                        let is_sel = keyboard && sel == Some(k);
                        if lf > 0.01 || is_sel {
                            let bg = r.inset(4.0, 2.0);
                            let a = t.subtle_hover.a * (lf.min(1.0) + if is_sel { 0.8 } else { 0.0 });
                            p.fill_round(bg, wex_core::design::shape::CARD, t.subtle_hover.with_alpha(a));
                            if is_sel {
                                p.stroke_round(bg.inset(1.0, 1.0), wex_core::design::shape::CARD - 1.0, t.focus, 2.0);
                            }
                        }
                        let size = 48.0;
                        let ir = Rect::new((r.x + (r.w - size) / 2.0).round(), r.y + 8.0, size, size);
                        let k_scale = pop * (1.0 + 0.07 * lf - 0.1 * sq) * mat::lerp(0.9, 1.0, va);
                        if let Some((mark, key)) = marks.get(&idx) {
                            mat::app(p, mat::scaled(ir, k_scale), key, mark, t, family, lf.min(1.0), false);
                        }
                        let name = apps.get(idx).map(|a| a.name.as_str()).unwrap_or("");
                        let a = (pop.min(1.0) * va).clamp(0.0, 1.0);
                        // The name may use the tile's whole width.
                        p.text(name, Rect::new(r.x, r.y + 60.0, r.w, 20.0), &label, m.on_surface.with_alpha(a));
                    }
                }
                View::AllApps | View::Search => {
                    if view == View::AllApps {
                        p.text(tr("All apps"), l.header, &section, m.on_surface.with_alpha(va));
                        chip(p, l.header_button, tr("Back"), symbols::CHEVRON_LEFT, true);
                    }
                    p.push_clip(list_rect);
                    for (i, row) in rows.iter().enumerate() {
                        let Some(&(top, h)) = list.rows.get(i) else { break };
                        let y = list_rect.y + top - scroll + vdy;
                        if y + h < list_rect.y || y > list_rect.bottom() {
                            continue;
                        }
                        let r = Rect::new(list_rect.x, y, list_rect.w, h);
                        match row {
                            Row::Header(text) => {
                                let (st, color) = if view == View::AllApps {
                                    (section.clone(), t.text_accent)
                                } else {
                                    (mat::text(family, fs - 1.5, Weight::Medium), m.on_surface_variant)
                                };
                                p.text(text, Rect::new(r.x + 12.0, r.y + 4.0, r.w - 24.0, r.h - 4.0), &st, color.with_alpha(va));
                            }
                            Row::Item(found) => {
                                let is_sel = keyboard && sel == Some(i);
                                let rr = wex_core::design::shape::CONTROL;
                                if is_sel {
                                    p.fill_round(r.inset(2.0, 1.0), rr, wex_win::calm::chosen_veil(t));
                                } else if hover == Some(Target::Row(i)) {
                                    p.fill_round(r.inset(2.0, 1.0), rr, t.subtle_hover);
                                }
                                let ir = Rect::new(r.x + 10.0, r.y + (r.h - 30.0) / 2.0, 30.0, 30.0);
                                let (name, kind) = match found {
                                    Found::App(a) => {
                                        if let Some((mark, key)) = marks.get(a) {
                                            mat::app(p, ir, key, mark, t, family, 0.0, false);
                                        }
                                        (apps.get(*a).map(|x| x.name.clone()).unwrap_or_default(), tr("App"))
                                    }
                                    Found::Setting(k) => {
                                        tile(p, ir, symbols::SETTINGS, t.tints[1]);
                                        (SETTINGS_PAGES[*k].name.to_owned(), tr("Settings"))
                                    }
                                    Found::Run(q) => {
                                        tile(p, ir, symbols::TERMINAL, t.tints[4]);
                                        (tr_fmt("Run \u{201C}{q}\u{201D}", &[("q", q)]), tr("Command"))
                                    }
                                    Found::File(k) => {
                                        let hit = file_hits.get(*k);
                                        let dir = hit.is_some_and(|h| h.dir);
                                        let icon = if dir { symbols::FOLDER } else { file_symbol(hit.map(|h| h.name()).unwrap_or("")) };
                                        tile(
                                            p,
                                            ir,
                                            icon,
                                            mat::tint_of(t, if dir { "folder" } else { hit.map(|h| h.name()).unwrap_or("") }),
                                        );
                                        (hit.map(|h| h.name().to_owned()).unwrap_or_default(), if dir { tr("Folder") } else { tr("File") })
                                    }
                                };
                                let fg = m.on_surface;
                                let tr = Rect::new(r.x + 52.0, r.y, r.w - 52.0 - 90.0, r.h);
                                p.text(&name, tr, &body, fg.with_alpha(va));
                                if view == View::Search {
                                    let kr = Rect::new(r.right() - 96.0, r.y, 84.0, r.h);
                                    p.text(kind, kr, &small.clone().align(Align::Trailing), m.on_surface_variant.with_alpha(va));
                                }
                            }
                        }
                    }
                    p.pop_clip();
                    if list.total > list_rect.h {
                        let frac = list_rect.h / list.total;
                        let bar_h = (list_rect.h * frac).max(24.0);
                        let y = list_rect.y + (scroll / (list.total - list_rect.h)) * (list_rect.h - bar_h);
                        p.fill_round(Rect::new(list_rect.right() - 4.0, y, 3.0, bar_h), 1.5, m.on_surface_variant.with_alpha(0.35));
                    }
                    if view == View::Search && rows.len() <= 2 && !query.is_empty() {
                        let r = Rect::new(list_rect.x + 12.0, list_rect.y + list.total + 8.0, list_rect.w - 24.0, 24.0);
                        p.text(tr("No apps, settings or files match."), r, &small, m.on_surface_variant);
                    }
                }
            }

            // A quiet round button: a folder, File Explorer, Settings.
            let round = |p: &mut wex_win::gfx::Painter, tg: Target, r: Rect, icon: char| {
                let (lf, sq) = (lift(tg), squeeze(tg));
                let r = mat::scaled(r, 1.0 - 0.08 * sq);
                if lf > 0.0 {
                    p.fill_circle(
                        r.x + r.w / 2.0,
                        r.y + r.h / 2.0,
                        r.w / 2.0,
                        t.subtle_hover.with_alpha(t.subtle_hover.a * 1.4 * lf.min(1.0)),
                    );
                }
                p.text(&s(icon), r, &mat::sym(19.0), if lf > 0.0 { m.on_surface } else { m.on_surface_variant });
            };

            // The side panel: today, then the files opened last.
            if l.side.w > 0.0 {
                let cdy = (1.0 - card_in) * 16.0;
                let c = Rect::new(l.card.x, l.card.y + cdy, l.card.w, l.card.h);
                p.fill_round(c, wex_core::design::shape::CARD, t.group.with_alpha(t.group.a * card_in));
                p.stroke_round(c.inset(0.5, 0.5), wex_core::design::shape::CARD - 0.5, t.stroke.with_alpha(t.stroke.a * card_in), 1.0);
                let on = m.on_surface.with_alpha(card_in);
                p.text(&date, Rect::new(c.x + 16.0, c.y + 14.0, c.w - 92.0, 20.0), &mat::text(family, fs, Weight::Medium), on);
                // The weather's symbol in a sunny burst at the top right.
                let burst = Rect::new(c.right() - 16.0 - 48.0, c.y + 14.0, 48.0, 48.0);
                let icon = weather.as_ref().map_or(symbols::CALENDAR_TODAY, |w| w.2);
                p.text(&s(icon), burst, &mat::sym_filled(34.0), t.warm.with_alpha(card_in));
                match &weather {
                    Some((now_line, outlook, _)) => {
                        // As large as fits beside the symbol, never cut off.
                        let room = c.w - 92.0;
                        let mut style = mat::text(family, wex_core::design::ty::SUBTITLE, Weight::SemiBold);
                        for size in [22.0, 20.0, 18.0, 16.0] {
                            style = mat::text(family, size, Weight::SemiBold);
                            if p.gfx.measure(now_line, &style).0 <= room {
                                break;
                            }
                        }
                        p.text(now_line, Rect::new(c.x + 16.0, c.y + 38.0, room, 32.0), &style, on);
                        p.text(
                            outlook,
                            Rect::new(c.x + 16.0, c.y + 70.0, c.w - 92.0, 18.0),
                            &small,
                            m.on_surface_variant.with_alpha(card_in),
                        );
                    }
                    None => {
                        let line = if focus_running { tr("Focusing") } else { tr("Have a good day") };
                        p.text(
                            line,
                            Rect::new(c.x + 16.0, c.y + 38.0, c.w - 92.0, 32.0),
                            &mat::text(family, wex_core::design::ty::SUBTITLE, Weight::SemiBold),
                            on,
                        );
                    }
                }
                // The focus chip.
                let f = Rect::new(l.focus_chip.x, l.focus_chip.y + cdy, l.focus_chip.w, l.focus_chip.h);
                let f = mat::scaled(f, 1.0 + 0.03 * lift(Target::Focus) - 0.06 * squeeze(Target::Focus));
                let (bg, fg) = if focus_running { (t.group_hover, m.on_surface) } else { (t.accent, t.text_on_accent) };
                p.fill_round(f, f.h / 2.0, bg.with_alpha(card_in));
                if lift(Target::Focus) > 0.0 {
                    p.fill_round(f, f.h / 2.0, fg.with_alpha(0.1 * lift(Target::Focus).min(1.0)));
                }
                let icon = if focus_running { symbols::HOURGLASS_TOP } else { symbols::TIMER };
                p.text(&s(icon), Rect::new(f.x + 8.0, f.y, 24.0, f.h), &mat::sym(17.0), fg.with_alpha(card_in));
                let fl = Rect::new(f.x + 34.0, f.y, f.w - 42.0, f.h);
                p.text(&focus_label, fl, &mat::text(family, fs - 1.5, Weight::Medium), fg.with_alpha(card_in));

                p.text(tr("Jump back in"), l.recent_header, &section, m.on_surface.with_alpha(card_in));
                if recent.is_empty() {
                    let r = Rect::new(l.recent_header.x, l.recent_header.bottom() + 6.0, l.recent_header.w, 40.0);
                    p.text(tr("Files you open show up here."), r, &small.clone().wrapped(), m.on_surface_variant.with_alpha(card_in));
                }
                for (k, (f, r)) in recent.iter().zip(&l.recent).enumerate() {
                    let a = get(RECENT_IN + k as u32, 1.0);
                    if a <= 0.001 {
                        continue;
                    }
                    let r = Rect::new(r.x + (1.0 - a) * 18.0, r.y, r.w, r.h);
                    let home = pins.len() + k;
                    let is_sel = keyboard && view == View::Home && sel == Some(home);
                    let lf = lift(Target::Recent(k)).min(1.0);
                    if lf > 0.01 || is_sel {
                        p.fill_round(
                            r.inset(0.0, 2.0),
                            wex_core::design::shape::CONTROL,
                            if is_sel { wex_win::calm::chosen_veil(t) } else { t.subtle_hover.with_alpha(t.subtle_hover.a * lf) },
                        );
                    }
                    let ir = Rect::new(r.x + 8.0 + 2.0 * lf, r.y + (r.h - 34.0) / 2.0, 34.0, 34.0);
                    let tint = mat::tint_of(t, &f.ext().to_lowercase());
                    p.fill_round(ir, wex_core::design::shape::SMALL + 1.0, tint.container.with_alpha(tint.container.a * a));
                    p.text(&s(symbols::for_file(f.ext())), ir, &mat::sym(19.0), tint.on_container.with_alpha(a));
                    let tx = ir.right() + 12.0;
                    let tw = (r.right() - tx - 6.0).max(0.0);
                    p.text(&f.name, Rect::new(tx, r.y + 5.0, tw, 20.0), &body, m.on_surface.with_alpha(a));
                    let when = tr_fmt("Opened {ago}", &[("ago", &wex_core::start::ago(now_unix.saturating_sub(f.opened)).to_lowercase())]);
                    p.text(&when, Rect::new(tx, r.y + 25.0, tw, 18.0), &small, m.on_surface_variant.with_alpha(a));
                }
            }
            for (k, (place, r)) in places.iter().zip(&l.places).enumerate() {
                round(p, Target::Place(k), *r, place.2);
            }
            round(p, Target::Files, l.files, symbols::FOLDER_OPEN);
            round(p, Target::Settings, l.settings, symbols::SETTINGS);

            // The user.
            let ul = lift(Target::User).min(1.0);
            if ul > 0.0 {
                p.fill_round(l.user, wex_core::design::shape::CONTROL, t.subtle_hover.with_alpha(t.subtle_hover.a * ul));
            }
            let d = 36.0;
            let (cx, cy) = (l.user.x + 8.0 + d / 2.0, l.user.y + l.user.h / 2.0);
            let pic = Rect::new(cx - d / 2.0, cy - d / 2.0, d, d);
            match &picture {
                Some(b) => p.bitmap(b, pic, 1.0),
                None => {
                    p.fill_circle(cx, cy, d / 2.0, wex_win::calm::accent_veil(t));
                    let ini = mat::text(family, wex_core::design::ty::BODY, Weight::SemiBold).align(Align::Center);
                    p.text(&initials(&user), pic, &ini, wex_win::calm::on_accent_veil(t));
                }
            }
            let tx = pic.right() + 12.0;
            let tw = (l.user.right() - tx - 4.0).max(0.0);
            let name_style = mat::text(family, fs, Weight::Medium);
            if confirm {
                p.text(tr("Click restart again to restart now"), Rect::new(tx, l.user.y, tw, l.user.h), &small.clone().wrapped(), m.error);
            } else {
                match account.map(|a| a.subtitle.as_str()) {
                    Some(sub) => {
                        p.text(&user, Rect::new(tx, cy - 19.0, tw, 20.0), &name_style, m.on_surface);
                        p.text(sub, Rect::new(tx, cy + 1.0, tw, 18.0), &small, m.on_surface_variant);
                    }
                    None => p.text(&user, Rect::new(tx, l.user.y, tw, l.user.h), &name_style, m.on_surface),
                }
            }

            // Lock | restart | power: quiet buttons, lit on hover.
            let seg = |p: &mut wex_win::gfx::Painter, tg: Target, r: Rect, icon: char, bg: Color, fg: Color| {
                let (lf, sq) = (lift(tg).min(1.0), squeeze(tg));
                let r = Rect::new(r.x + r.w * 0.04 * sq, r.y, r.w * (1.0 - 0.08 * sq), r.h);
                let radius = wex_core::design::shape::CONTROL;
                p.fill_round(r, radius, bg);
                if lf > 0.0 {
                    p.fill_round(r, radius, t.subtle_hover.with_alpha(t.subtle_hover.a * 1.4 * lf));
                }
                p.text(&s(icon), r, &mat::sym(19.0), fg);
            };
            seg(p, Target::Lock, l.lock, symbols::LOCK, Color::TRANSPARENT, m.on_surface);
            let (rb, rf) = if confirm { (m.error, m.on_error) } else { (Color::TRANSPARENT, m.on_surface) };
            seg(p, Target::Restart, l.restart, symbols::RESTART_ALT, rb, rf);
            seg(p, Target::Power, l.power, symbols::POWER_SETTINGS_NEW, t.group, m.on_surface);
        });
        let moving = st.tweens.running(now);
        let hwnd = st.hwnd;
        if let Err(e) = result {
            self.render_failed("start", &e);
        } else {
            self.record_paint(t0);
            // Keep drawing frames (paced by vsync) while something moves.
            if moving {
                shell::invalidate(hwnd);
            }
        }
    }

    fn start_text_input(&mut self, input: TextInput) {
        // Naming a folder or a group: the box is not a search then.
        if self.start.as_ref().is_some_and(|s| s.sx.rename.is_some()) {
            if let Some(st) = self.start.as_mut() {
                st.caret_on = true;
                shell::invalidate(st.hwnd);
            }
            return;
        }
        match input {
            TextInput::Changed => self.start_search(),
            TextInput::Moved => {}
            _ => return,
        }
        if let Some(st) = self.start.as_mut() {
            st.caret_on = true;
            shell::invalidate(st.hwnd);
        }
    }

    /// Keys Start handles itself before the search box sees them.
    fn start_key(&mut self, vk: VIRTUAL_KEY) -> bool {
        if self.start_styled() {
            if let Some(done) = self.styled_key(vk) {
                return done;
            }
        }
        let Some(st) = self.start.as_mut() else { return false };
        let has_text = !st.textbox.edit.text().is_empty();
        let dir = match vk {
            VK_LEFT => Some(Dir::Left),
            VK_RIGHT => Some(Dir::Right),
            VK_UP => Some(Dir::Up),
            VK_DOWN => Some(Dir::Down),
            _ => None,
        };
        match (vk, st.view) {
            (VK_ESCAPE, _) => {
                if has_text {
                    st.textbox.edit.set_text("");
                    self.start_show_home();
                } else if st.view == View::AllApps {
                    self.start_show_home();
                } else {
                    self.hide_start();
                }
                true
            }
            (VK_RETURN, _) => {
                let elevate = key_down(VK_CONTROL) && key_down(VK_SHIFT);
                let target = match st.view {
                    View::Home => st.sel.map(|s| if s < st.pins.len() { Target::Pin(s) } else { Target::Recent(s - st.pins.len()) }),
                    _ => st.sel.map(Target::Row),
                };
                if let Some(t) = target {
                    self.start_activate(t, elevate);
                }
                true
            }
            (VK_APPS, _) | (VK_F10, _) if vk == VK_APPS || key_down(VK_SHIFT) => {
                let target = match st.view {
                    View::Home => st.sel.map(|s| if s < st.pins.len() { Target::Pin(s) } else { Target::Recent(s - st.pins.len()) }),
                    _ => st.sel.map(Target::Row),
                };
                if let Some(t) = target {
                    let at = self.start_target_rect(t).map(|r| (r.left + 8, r.bottom)).unwrap_or((0, 0));
                    self.start_context_menu(t, at);
                }
                true
            }
            (_, View::Home) if dir.is_some() && !has_text => {
                let total = st.pins.len() + st.recent.len();
                if total > 0 {
                    st.sel = Some(match st.sel {
                        None => 0,
                        Some(s) => home_move(s, st.pins.len(), st.layout.columns, st.recent.len(), dir.unwrap_or(Dir::Down)),
                    });
                    st.keyboard = true;
                    shell::invalidate(st.hwnd);
                }
                self.start_announce_sel();
                true
            }
            (VK_UP | VK_DOWN, View::AllApps | View::Search) => {
                let headers: Vec<bool> = st.rows.iter().map(|r| matches!(r, Row::Header(_))).collect();
                st.sel = list_move(st.sel, &headers, vk == VK_DOWN);
                st.keyboard = true;
                if let Some(s) = st.sel {
                    let vp = if st.view == View::Search { st.layout.results_list.h } else { st.layout.apps_list.h };
                    // Keep the header above the first item in view too.
                    let first_item = headers.iter().position(|h| !h).unwrap_or(0);
                    let reveal = if s == first_item { 0 } else { s };
                    st.scroll = st.list.reveal(reveal, st.scroll, vp);
                }
                shell::invalidate(st.hwnd);
                self.start_announce_sel();
                true
            }
            (VK_PRIOR | VK_NEXT, View::AllApps | View::Search) => {
                let vp = if st.view == View::Search { st.layout.results_list.h } else { st.layout.apps_list.h };
                let d = if vk == VK_NEXT { vp } else { -vp };
                st.scroll = st.list.clamp(st.scroll + d, vp);
                shell::invalidate(st.hwnd);
                true
            }
            _ => false,
        }
    }

    /// Click (or Enter) on a target.
    pub(super) fn start_activate(&mut self, t: Target, elevate: bool) {
        if self.start_styled() && self.styled_activate(t, elevate) {
            return;
        }
        let Some(st) = self.start.as_ref() else { return };
        match t {
            Target::Pin(i) => {
                if let Some(&a) = st.pins.get(i) {
                    self.start_launch_app(a, elevate);
                }
            }
            Target::Recent(i) => {
                let Some(link) = st.recent.get(i).map(|f| f.link.clone()) else { return };
                unsafe {
                    let _ = AllowSetForegroundWindow(ASFW_ANY);
                }
                self.hide_start();
                self.launch_simple(&link, "", Origin::Start);
            }
            Target::Row(i) => match st.rows.get(i).cloned() {
                Some(Row::Item(Found::App(a))) => self.start_launch_app(a, elevate),
                Some(Row::Item(Found::Setting(s))) => {
                    self.hide_start();
                    if let Some(req) = launch::parse(SETTINGS_PAGES[s].uri, Origin::Start, elevate) {
                        self.launch(req);
                    }
                }
                Some(Row::Item(Found::Run(q))) => {
                    self.hide_start();
                    if let Some(req) = launch::parse(&q, Origin::RunBox, elevate) {
                        self.launch(req);
                    }
                }
                Some(Row::Item(Found::File(k))) => {
                    let Some(hit) = st.file_hits.get(k).cloned() else { return };
                    unsafe {
                        let _ = AllowSetForegroundWindow(ASFW_ANY);
                    }
                    self.hide_start();
                    if hit.dir {
                        self.open_folder_window(&hit.path);
                    } else {
                        self.launch_simple(&hit.path, "", Origin::Start);
                    }
                }
                _ => {}
            },
            Target::HeaderButton => {
                if st.view == View::Home {
                    self.start_show_all_apps(true);
                } else {
                    self.start_show_home();
                }
            }
            Target::Files => {
                self.hide_start();
                self.launch_simple("explorer.exe", "", Origin::Start);
            }
            Target::Place(k) => {
                let Some(path) = st.places.get(k).map(|p| p.1.clone()) else { return };
                self.hide_start();
                self.open_folder_window(&path);
            }
            Target::Sparkle => self.start_next_scheme(),
            Target::Focus => {
                self.focus_timer.toggle();
                log::info(&format!("focus timer: {}", if self.focus_timer.running() { "started" } else { "stopped" }));
                self.focus_changed();
            }
            Target::Lock => {
                self.hide_start();
                self.power(Power::Lock);
            }
            Target::Restart => {
                let hwnd = st.hwnd;
                if st.confirm_restart {
                    self.hide_start();
                    self.power(Power::Restart);
                } else if let Some(st) = self.start.as_mut() {
                    // A restart closes everything: ask for a second click.
                    st.confirm_restart = true;
                    unsafe {
                        SetTimer(Some(hwnd), TIMER_CONFIRM, CONFIRM_MS, None);
                    }
                    shell::invalidate(hwnd);
                }
            }
            Target::Settings => {
                self.hide_start();
                self.open_settings(None);
            }
            Target::Power | Target::User => {
                let Some(r) = self.start_target_rect(t) else { return };
                self.open_start_power_menu(t == Target::User, (r.left, r.top));
            }
            Target::Search => {}
            _ => {}
        }
    }

    /// The sparkle: the next colour style, kept in the config file.
    fn start_next_scheme(&mut self) {
        let next = self.cfg_raw.theme.scheme.next();
        super::shell::ensure_config_file(&self.cfg_path);
        let text = std::fs::read_to_string(&self.cfg_path).unwrap_or_default();
        let edited = wex_core::config::set_value(&text, "theme", "scheme", &format!("\"{}\"", next.key()));
        if let Err(e) = std::fs::write(&self.cfg_path, edited) {
            log::warn(&format!("saving the colour style: {e}"));
        }
        log::info(&format!("colour style: {}", next.label()));
        if self.animations {
            if let Some(st) = self.start.as_mut() {
                st.tweens.set(SPIN, Tween::new(mat::now(), 0.0, 1.0, 0.7, Easing::SPRING));
            }
        }
        let mut raw = self.cfg_raw.clone();
        raw.theme.scheme = next;
        // Restyles everything, Start in place (see recreate_start).
        self.apply_config(raw, true);
    }

    /// Launch app `idx` of the catalog and remember it.
    pub fn start_launch_app(&mut self, idx: usize, elevate: bool) {
        let Some(app) = self.catalog.apps.get(idx).cloned() else { return };
        // While Start is in front, let the new app take the foreground.
        unsafe {
            let _ = AllowSetForegroundWindow(ASFW_ANY);
        }
        self.hide_start();
        let req = match (&app.target, elevate && !app.packaged) {
            (Some(target), true) => {
                let mut r = launch::request(target, "", Origin::Start);
                r.elevate = true;
                r
            }
            _ => launch::request(&app.launch_uri(), "", Origin::Start),
        };
        log::info(&format!("start: launching {:?} ({})", app.name, app.id));
        self.launch(req);
        self.start_state.record_launch_at(&app.id, unix_now(), Some(mat::local_hour()));
        self.save_start_state();
    }

    pub fn save_start_state(&self) {
        let _ = std::fs::create_dir_all(paths::state_dir());
        if let Err(e) = std::fs::write(state_file(), self.start_state.to_text()) {
            log::warn(&format!("saving Start state: {e}"));
        }
    }

    fn start_app_of(&self, t: Target) -> Option<usize> {
        if let Some(a) = self.styled_app_of(t) {
            return Some(a);
        }
        let st = self.start.as_ref()?;
        match t {
            Target::Pin(i) => st.pins.get(i).copied(),
            Target::Row(i) => match st.rows.get(i) {
                Some(Row::Item(Found::App(a))) => Some(*a),
                _ => None,
            },
            _ => None,
        }
    }

    /// Right-click menu of an app in Start.
    pub fn start_context_menu(&mut self, t: Target, at: (i32, i32)) {
        use super::popup::ids::*;
        if self.start_styled() && self.styled_home_menu(t, at) {
            return;
        }
        let Some(idx) = self.start_app_of(t) else { return };
        let Some(app) = self.catalog.apps.get(idx).cloned() else { return };
        let pinned = self.start_state.is_pinned(&app.id, &self.catalog.apps);
        let desktop = app.target.is_some() && !app.packaged;
        let mut items = vec![
            MenuItem::action(START_OPEN, tr("&Open")),
            MenuItem::action(START_ADMIN, tr("Run as &administrator")).enabled(desktop),
            MenuItem::action(START_LOCATION, tr("Open file &location")).enabled(app.target.is_some()),
            MenuItem::Separator,
        ];
        if pinned {
            items.push(MenuItem::action(START_UNPIN, tr("Unpin from &Start")));
            if matches!(t, Target::Pin(i) if i > 0) {
                items.push(MenuItem::action(START_FRONT, tr("Move to &front")));
            }
        } else {
            items.push(MenuItem::action(START_PIN, tr("Pin to &Start")));
        }
        items.push(MenuItem::Separator);
        items.push(MenuItem::action(START_UNINSTALL, tr("&Uninstall")));
        if self.start_styled() {
            self.styled_app_menu(t, &app.id, &mut items);
        }
        self.show_menu(Purpose::StartApp(app.id.clone()), items, at, AnchorKind::AtPoint);
    }

    /// The power menu (lock, sign out, restart, shut down) above `at`.
    pub(super) fn open_power_menu(&mut self, at: (i32, i32)) {
        self.open_start_power_menu(false, at);
    }

    fn open_start_power_menu(&mut self, user: bool, at: (i32, i32)) {
        use super::popup::ids::*;
        let items = if user {
            vec![
                self.workspace_menu(),
                MenuItem::Separator,
                MenuItem::action(ACCOUNT_SETTINGS, tr("Change account &settings")),
                MenuItem::action(LOCK, tr("&Lock")),
                MenuItem::action(SIGN_OUT, tr("Sign &out")),
            ]
        } else {
            vec![
                MenuItem::action(LOCK, tr("&Lock")),
                MenuItem::action(SIGN_OUT, tr("Sign &out")),
                MenuItem::Separator,
                MenuItem::action(REBOOT, tr("&Restart")),
                MenuItem::action(SHUTDOWN, tr("Shut &down")),
            ]
        };
        self.show_menu(Purpose::StartPower, items, at, AnchorKind::Above);
    }

    /// A command from an app's menu in Start.
    pub fn start_app_command(&mut self, id: &str, cmd: u32) {
        use super::popup::ids::*;
        let Some(idx) = self.catalog.index_of(id) else { return };
        if self.styled_app_command(id, cmd) {
            return;
        }
        let app = self.catalog.apps[idx].clone();
        match cmd {
            START_OPEN => self.start_launch_app(idx, false),
            START_ADMIN => self.start_launch_app(idx, true),
            START_LOCATION => {
                self.hide_start();
                if let Some(t) = &app.target {
                    self.launch_simple("explorer.exe", &format!("/select,\"{t}\""), Origin::Start);
                }
            }
            START_UNINSTALL => {
                self.hide_start();
                self.launch_simple("ms-settings:appsfeatures", "", Origin::Start);
            }
            START_PIN | START_UNPIN | START_FRONT => {
                let apps = &self.catalog.apps;
                let changed = match cmd {
                    START_PIN => self.start_state.pin(&app.id, apps),
                    START_UNPIN => self.start_state.unpin(&app.id, apps),
                    _ => self.start_state.pin_to_front(&app.id, apps),
                };
                if changed {
                    self.save_start_state();
                    self.start_home_items();
                }
                if let Some(st) = &self.start {
                    shell::invalidate(st.hwnd);
                }
            }
            _ => {}
        }
    }

    /// After a menu opened from Start closes: Start keeps the focus, unless
    /// the user clicked into another window.
    pub fn start_after_menu(&mut self, deactivated_to: Option<HWND>) {
        let Some(st) = self.start.as_ref() else { return };
        if !st.visible {
            return;
        }
        let hwnd = st.hwnd;
        match deactivated_to {
            Some(other) if other != hwnd && !other.is_invalid() => {
                self.hide_start();
            }
            _ => {
                force_foreground(hwnd);
                if let Some(st) = self.start.as_mut() {
                    st.focused = true;
                    shell::invalidate(hwnd);
                }
            }
        }
    }

    fn start_track_mouse(&mut self, hwnd: HWND) {
        let Some(st) = self.start.as_mut() else { return };
        if st.tracking {
            return;
        }
        let mut tme =
            TRACKMOUSEEVENT { cbSize: std::mem::size_of::<TRACKMOUSEEVENT>() as u32, dwFlags: TME_LEAVE, hwndTrack: hwnd, dwHoverTime: 0 };
        unsafe {
            let _ = TrackMouseEvent(&mut tme);
        }
        st.tracking = true;
    }

    pub fn start_message(&mut self, hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> Option<LRESULT> {
        if self.start.as_ref().map(|s| s.hwnd) != Some(hwnd) {
            return None;
        }
        let scale = self.start.as_ref().map(|s| s.surface.scale()).unwrap_or(1.0);
        let pt = Point::new(x_of(lp) as f32 / scale, y_of(lp) as f32 / scale);
        match msg {
            WM_PAINT => self.paint_start(),
            WM_MOUSEACTIVATE => return Some(LRESULT(MA_ACTIVATE as isize)),
            WM_ACTIVATE => {
                let active = loword(wp) != WA_INACTIVE;
                if active {
                    unsafe {
                        let _ = SetFocus(Some(hwnd));
                    }
                    if let Some(st) = self.start.as_mut() {
                        st.focused = true;
                    }
                } else {
                    // Our own menu (an app's right-click menu) keeps Start open.
                    let other = HWND(lp.0 as *mut _);
                    let to_menu = self.menu.as_ref().is_some_and(|m| m.hwnd == other);
                    if !to_menu {
                        self.hide_start();
                    }
                }
            }
            WM_SETFOCUS | WM_KILLFOCUS => {
                let st = self.start.as_mut()?;
                st.focused = msg == WM_SETFOCUS;
                st.caret_on = true;
                shell::invalidate(hwnd);
            }
            WM_TIMER if wp.0 == TIMER_HIDE => {
                unsafe {
                    let _ = KillTimer(Some(hwnd), TIMER_HIDE);
                }
                let st = self.start.as_mut()?;
                if !st.visible {
                    unsafe {
                        let _ = ShowWindow(hwnd, SW_HIDE);
                    }
                    blank(&mut st.surface);
                }
            }
            WM_TIMER if wp.0 == TIMER_CONFIRM => {
                unsafe {
                    let _ = KillTimer(Some(hwnd), TIMER_CONFIRM);
                }
                self.start.as_mut()?.confirm_restart = false;
                shell::invalidate(hwnd);
            }
            WM_TIMER if wp.0 == TIMER_CARET => {
                let st = self.start.as_mut()?;
                st.caret_on = !st.caret_on;
                shell::invalidate(hwnd);
            }
            WM_TIMER if wp.0 == TIMER_FILES => {
                unsafe {
                    let _ = KillTimer(Some(hwnd), TIMER_FILES);
                }
                let st = self.start.as_ref()?;
                let q = st.textbox.edit.text().trim().to_owned();
                if st.visible && !q.is_empty() && q != st.file_query {
                    super::filesearch::ask(hwnd, &q, 40);
                }
            }
            super::filesearch::WM_WEX_FILEHITS => {
                let got = unsafe { Box::from_raw(lp.0 as *mut super::filesearch::FileHits) };
                let st = self.start.as_mut()?;
                if let Some(e) = &got.error {
                    log::info(&format!("file search: {e}"));
                }
                // Only for what the box still holds.
                if st.textbox.edit.text().trim() == got.query && st.view == View::Search {
                    st.file_query = got.query;
                    st.file_hits = got.hits;
                    st.file_ms = got.ms;
                    self.start_search();
                }
            }
            WM_KEYDOWN | WM_SYSKEYDOWN => {
                let vk = VIRTUAL_KEY(wp.0 as u16);
                if !self.start_key(vk) {
                    if msg == WM_SYSKEYDOWN {
                        return None;
                    }
                    let input = self.start.as_mut()?.textbox.key(hwnd, vk);
                    self.start_text_input(input);
                }
            }
            WM_CHAR => {
                let unit = wp.0 as u16;
                // Enter, Escape and Tab arrive as characters too; the key handler did them.
                if unit == 0x0D || unit == 0x1B || unit == 0x09 {
                    return Some(LRESULT(0));
                }
                let input = self.start.as_mut()?.textbox.char(unit);
                self.start_text_input(input);
            }
            WM_IME_STARTCOMPOSITION => {
                let st = self.start.as_ref()?;
                let c = st.textbox.caret_point();
                unsafe {
                    let himc = ImmGetContext(hwnd);
                    if !himc.is_invalid() {
                        let form = COMPOSITIONFORM {
                            dwStyle: CFS_POINT,
                            ptCurrentPos: POINT { x: (c.x * scale) as i32, y: (c.y * scale) as i32 },
                            rcArea: RECT::default(),
                        };
                        let _ = ImmSetCompositionWindow(himc, &form);
                        let _ = ImmReleaseContext(hwnd, himc);
                    }
                }
                return None;
            }
            WM_MOUSEMOVE => {
                self.start_track_mouse(hwnd);
                if self.styled_drag_move(pt) {
                    return Some(LRESULT(0));
                }
                let target = self.start_target(pt);
                let gfx = self.gfx.clone();
                let st = self.start.as_mut()?;
                let dragged = st.textbox.mouse_move(&gfx, pt) != TextInput::None;
                if target != st.hover || dragged {
                    st.hover = target;
                    if target.is_some() {
                        st.keyboard = false;
                    }
                    shell::invalidate(hwnd);
                }
                let cursor = if st.textbox.is_dragging() || target == Some(Target::Search) { IDC_IBEAM } else { IDC_ARROW };
                unsafe {
                    if let Ok(c) = LoadCursorW(None, cursor) {
                        SetCursor(Some(c));
                    }
                }
            }
            WM_SETCURSOR => return Some(LRESULT(1)),
            WM_MOUSELEAVE => {
                let st = self.start.as_mut()?;
                st.tracking = false;
                if st.hover.take().is_some() {
                    shell::invalidate(hwnd);
                }
            }
            WM_LBUTTONDOWN | WM_LBUTTONDBLCLK | WM_RBUTTONDOWN => {
                let target = self.start_target(pt);
                if msg == WM_LBUTTONDOWN && self.start_styled() {
                    self.styled_press(target, pt);
                }
                let gfx = self.gfx.clone();
                let st = self.start.as_mut()?;
                st.pressed = target;
                if target == Some(Target::Search) && msg != WM_RBUTTONDOWN {
                    st.textbox.mouse_down(&gfx, pt, key_down(VK_SHIFT), msg == WM_LBUTTONDBLCLK);
                    st.caret_on = true;
                }
                unsafe { SetCapture(hwnd) };
                shell::invalidate(hwnd);
            }
            WM_LBUTTONUP | WM_RBUTTONUP => {
                unsafe {
                    let _ = ReleaseCapture();
                }
                if msg == WM_LBUTTONUP && self.styled_release(pt) {
                    if let Some(st) = self.start.as_mut() {
                        st.pressed = None;
                        st.textbox.mouse_up();
                    }
                    return Some(LRESULT(0));
                }
                let target = self.start_target(pt);
                let st = self.start.as_mut()?;
                st.textbox.mouse_up();
                let pressed = st.pressed.take();
                shell::invalidate(hwnd);
                if let (Some(p), Some(t)) = (pressed, target) {
                    if p == t {
                        if msg == WM_RBUTTONUP {
                            let r = self.start.as_ref().map(|s| s.rect).unwrap_or_default();
                            self.start_context_menu(t, (r.left + x_of(lp), r.top + y_of(lp)));
                        } else {
                            self.start_activate(t, false);
                        }
                    }
                }
            }
            WM_MOUSEWHEEL => {
                let delta = (wp.0 >> 16) as u16 as i16 as f32 / 120.0;
                if self.styled_wheel(delta) {
                    return Some(LRESULT(0));
                }
                let vp = self.start_list_rect().h;
                let st = self.start.as_mut()?;
                if st.view != View::Home {
                    st.scroll = st.list.clamp(st.scroll - delta * 3.0 * wex_core::start::ROW_H, vp);
                    st.hover = None;
                    shell::invalidate(hwnd);
                }
            }
            WM_CLOSE => {
                self.hide_start();
            }
            _ => return None,
        }
        Some(LRESULT(0))
    }
}

/// UI Automation ids of Start's parts.
mod ax {
    pub const SEARCH: u32 = 1;
    pub const PIN: u32 = 2;
    pub const RECENT: u32 = 3;
    pub const HEADER_BUTTON: u32 = 4;
    pub const ROW: u32 = 5;
    pub const HEADER: u32 = 6;
    pub const FOOTER: u32 = 7;
    pub const SECTION: u32 = 9;
    pub const PLACE: u32 = 11;
    pub const TILE: u32 = 12;
    pub const CHIP: u32 = 13;
    pub const TAB: u32 = 14;
    pub const FILTER: u32 = 15;
    pub const ACTION: u32 = 16;
    pub const TOGGLE: u32 = 17;
    pub const STRIP: u32 = 18;
    pub const NEXT: u32 = 19;
    pub const FOLDER_APP: u32 = 20;
}

impl Shell {
    fn start_found_name(&self, f: &Found) -> String {
        match f {
            Found::App(a) => self.catalog.apps.get(*a).map(|a| a.name.clone()).unwrap_or_default(),
            Found::Setting(s) => SETTINGS_PAGES.get(*s).map(|p| tr_fmt("{name} (settings)", &[("name", &p.name)])).unwrap_or_default(),
            Found::Run(q) => tr_fmt("Run {q}", &[("q", q)]),
            Found::File(k) => self
                .start
                .as_ref()
                .and_then(|st| st.file_hits.get(*k))
                .map(|h| format!("{} ({} in {})", h.name(), if h.dir { "folder" } else { "file" }, h.folder()))
                .unwrap_or_default(),
        }
    }

    /// The node of Start's keyboard selection (the search box when none).
    fn start_sel_node(&self) -> u32 {
        use wex_core::a11y::id;
        if self.start_styled() {
            return self.styled_sel_node();
        }
        let Some(st) = self.start.as_ref() else { return 0 };
        match (st.view, st.sel) {
            (View::Home, Some(s)) if s < st.pins.len() => id(ax::PIN, s),
            (View::Home, Some(s)) => id(ax::RECENT, s - st.pins.len()),
            (_, Some(s)) => id(ax::ROW, s),
            (_, None) => id(ax::SEARCH, 0),
        }
    }

    /// Tell screen readers where the keyboard selection went.
    fn start_announce_sel(&self) {
        if let Some(st) = self.start.as_ref() {
            wex_win::uia::focus_changed(st.hwnd, self.start_sel_node());
        }
    }

    pub fn start_a11y(&mut self) -> Option<wex_core::a11y::Tree> {
        use wex_core::a11y::{id, Node, Role, Tree};
        let st = self.start.as_ref()?;
        if !st.visible {
            return Some(Tree::new(Role::Window, tr("Start"), PxRect::default()));
        }
        let focus = if st.focused { self.start_sel_node() } else { u32::MAX };
        let rect_of = |t: Target| self.start_target_rect(t).unwrap_or_default();
        let mut t = Tree::new(Role::Window, tr("Start"), st.rect);
        t.add(
            0,
            Node::new(id(ax::SEARCH, 0), Role::Edit, tr("Search apps, settings and documents"), rect_of(Target::Search))
                .with_text(st.textbox.edit.text(), true, st.textbox.sel_chars())
                .with_focus(focus == id(ax::SEARCH, 0)),
        );
        let header = match st.view {
            View::Home => Some(tr("All apps")),
            View::AllApps => Some(tr("Back")),
            View::Search => None,
        };
        if let Some(h) = header {
            t.add(0, Node::button(id(ax::HEADER_BUTTON, 0), h, rect_of(Target::HeaderButton)));
        }
        match st.view {
            View::Home if self.start_styled() => self.styled_a11y_home(&mut t, focus),
            View::Home => {
                let pins: Vec<PxRect> = (0..st.pins.len()).map(|i| rect_of(Target::Pin(i))).collect();
                let span = pins
                    .iter()
                    .copied()
                    .reduce(|a, b| PxRect::new(a.left.min(b.left), a.top.min(b.top), a.right.max(b.right), a.bottom.max(b.bottom)));
                let g = t.add(0, Node::new(id(ax::SECTION, 0), Role::List, tr("Pinned"), span.unwrap_or_default()));
                for (i, &a) in st.pins.iter().enumerate() {
                    let n = self.start_found_name(&Found::App(a));
                    let nid = id(ax::PIN, i);
                    t.add(g, Node::item(nid, Role::ListItem, n, pins[i]).with_selected(st.sel == Some(i)).with_focus(focus == nid));
                }
                let recs: Vec<PxRect> = (0..st.recent.len()).map(|i| rect_of(Target::Recent(i))).collect();
                let span = recs
                    .iter()
                    .copied()
                    .reduce(|a, b| PxRect::new(a.left.min(b.left), a.top.min(b.top), a.right.max(b.right), a.bottom.max(b.bottom)));
                let g = t.add(0, Node::new(id(ax::SECTION, 1), Role::List, tr("Jump back in"), span.unwrap_or_default()));
                for (i, f) in st.recent.iter().enumerate() {
                    let n = f.name.clone();
                    let nid = id(ax::RECENT, i);
                    let sel = st.sel == Some(st.pins.len() + i);
                    t.add(g, Node::item(nid, Role::ListItem, n, recs[i]).with_selected(sel).with_focus(focus == nid));
                }
            }
            View::AllApps | View::Search => {
                if st.view == View::Search && self.start_styled() {
                    self.styled_a11y_search(&mut t);
                }
                let lr = super::a11y::to_px(st.rect, st.surface.scale(), self.start_list_rect());
                let name = if st.view == View::Search { tr("Search results") } else { tr("All apps") };
                let list = t.add(0, Node::new(id(ax::SECTION, 2), Role::List, name, lr));
                for (i, row) in st.rows.iter().enumerate() {
                    let r = rect_of(Target::Row(i));
                    // Rows scrolled out of the list are there but off screen.
                    let r = if lr.covers(&r) { r } else { PxRect::default() };
                    match row {
                        Row::Header(h) => {
                            t.add(list, Node::new(id(ax::HEADER, i), Role::Text, h.clone(), r));
                        }
                        Row::Item(f) => {
                            let nid = id(ax::ROW, i);
                            let n = self.start_found_name(f);
                            t.add(list, Node::item(nid, Role::ListItem, n, r).with_selected(st.sel == Some(i)).with_focus(focus == nid));
                        }
                    }
                }
            }
        }
        let user = user_name();
        let restart = if st.confirm_restart { tr("Restart now") } else { tr("Restart") };
        let focus = self.focus_timer.label();
        for (k, (target, name)) in [
            (Target::User, user.as_str()),
            (Target::Files, tr("File Explorer")),
            (Target::Settings, tr("Settings")),
            (Target::Power, tr("Power")),
            (Target::Lock, tr("Lock")),
            (Target::Restart, restart),
            (Target::Sparkle, tr("Another colour style")),
            (Target::Focus, focus.as_str()),
        ]
        .into_iter()
        .enumerate()
        {
            if self.start_target_rect(target).is_none_or(|r| r.width() <= 0) {
                continue;
            }
            let n = Node::button(id(ax::FOOTER, k), name, rect_of(target));
            let n = if matches!(target, Target::User | Target::Power) { n.with_expanded(false) } else { n };
            t.add(0, n);
        }
        for (k, place) in st.places.iter().enumerate().take(st.layout.places.len()) {
            t.add(0, Node::button(id(ax::PLACE, k), place.0, rect_of(Target::Place(k))));
        }
        Some(t)
    }

    pub fn start_a11y_act(&mut self, node: u32, action: wex_core::a11y::Action) {
        use wex_core::a11y::Action;
        let (cat, i) = wex_core::a11y::split_id(node);
        let target = match cat {
            ax::SEARCH => Target::Search,
            ax::PIN => Target::Pin(i),
            ax::RECENT => Target::Recent(i),
            ax::HEADER_BUTTON => Target::HeaderButton,
            ax::PLACE => Target::Place(i),
            ax::ROW => Target::Row(i),
            ax::TILE => Target::Tile(i),
            ax::CHIP => Target::Chip(i),
            ax::TAB => Target::Tab(i),
            ax::FILTER => Target::Filter(i),
            ax::ACTION => Target::Action(i),
            ax::TOGGLE => Target::Toggle(i),
            ax::STRIP => Target::Strip(i),
            ax::NEXT => Target::Next,
            ax::FOLDER_APP => Target::FolderApp(i),
            ax::FOOTER => [
                Target::User,
                Target::Files,
                Target::Settings,
                Target::Power,
                Target::Lock,
                Target::Restart,
                Target::Sparkle,
                Target::Focus,
            ][i.min(7)],
            _ => return,
        };
        match action {
            Action::SetValue(text) if target == Target::Search => {
                if let Some(st) = self.start.as_mut() {
                    st.textbox.edit.set_text(&text);
                }
                self.start_search();
            }
            Action::SelectText(a, b) if target == Target::Search => {
                if let Some(st) = self.start.as_mut() {
                    st.textbox.select_chars(a, b);
                    shell::invalidate(st.hwnd);
                }
            }
            Action::Focus | Action::Select if self.start_styled() && self.start.as_ref().is_some_and(|s| s.view == View::Home) => {
                let Some(st) = self.start.as_mut() else { return };
                st.sel = styles::home_index(st, target);
                st.keyboard = true;
                shell::invalidate(st.hwnd);
                self.start_announce_sel();
            }
            Action::Focus | Action::Select => {
                let Some(st) = self.start.as_mut() else { return };
                st.sel = match target {
                    Target::Pin(i) => Some(i),
                    Target::Recent(i) => Some(st.pins.len() + i),
                    Target::Row(i) => Some(i),
                    _ => None,
                };
                st.keyboard = true;
                shell::invalidate(st.hwnd);
                self.start_announce_sel();
            }
            Action::Invoke | Action::Expand | Action::Toggle => self.start_activate(target, false),
            Action::Collapse | Action::SetValue(_) | Action::SetRange(_) | Action::SelectText(..) => {}
        }
    }
}

/// Touch: drag the app list to scroll it.
impl Shell {
    /// Scroll the list by a finger's `dy` (DIPs). False if nothing moved.
    pub(super) fn start_touch_scroll(&mut self, dy: f32) -> bool {
        let vp = self.start_list_rect().h;
        let Some(st) = self.start.as_mut() else { return false };
        if st.view == View::Home {
            return false;
        }
        let before = st.scroll;
        st.scroll = st.list.clamp(st.scroll - dy, vp);
        let moved = st.scroll != before;
        if moved {
            st.hover = None;
            shell::invalidate(st.hwnd);
        }
        moved
    }
}

/// Classic's results: the best match, then apps, settings, files and the command.
fn classic_rows(found: &[Found], run: Found) -> Vec<Row> {
    let mut rows = Vec::new();
    match found.first() {
        Some(best) => {
            rows.push(Row::Header(tr("Best match").into()));
            rows.push(Row::Item(best.clone()));
            let rest_apps: Vec<&Found> = found[1..].iter().filter(|f| matches!(f, Found::App(_))).collect();
            let rest_settings: Vec<&Found> = found[1..].iter().filter(|f| matches!(f, Found::Setting(_))).collect();
            let rest_files: Vec<&Found> = found[1..].iter().filter(|f| matches!(f, Found::File(_))).collect();
            if !rest_apps.is_empty() {
                rows.push(Row::Header(tr("Apps").into()));
                rows.extend(rest_apps.into_iter().take(12).map(|f| Row::Item(f.clone())));
            }
            if !rest_settings.is_empty() {
                rows.push(Row::Header(tr("Settings").into()));
                rows.extend(rest_settings.into_iter().take(8).map(|f| Row::Item(f.clone())));
            }
            if !rest_files.is_empty() {
                rows.push(Row::Header(tr("Files").into()));
                rows.extend(rest_files.into_iter().map(|f| Row::Item(f.clone())));
            }
            rows.push(Row::Header(tr("Command").into()));
            rows.push(Row::Item(run));
        }
        None => {
            rows.push(Row::Header(tr("Command").into()));
            rows.push(Row::Item(run));
        }
    }
    rows
}

/// The symbol for a file by its extension.
fn file_symbol(name: &str) -> char {
    let ext = wex_core::files::entry::extension(name).to_ascii_lowercase();
    match ext.as_str() {
        "jpg" | "jpeg" | "png" | "gif" | "bmp" | "webp" | "heic" | "tif" | "tiff" | "svg" => symbols::IMAGE,
        "mp4" | "mkv" | "mov" | "avi" | "webm" | "wmv" | "m4v" => symbols::MOVIE,
        "mp3" | "flac" | "wav" | "m4a" | "ogg" | "opus" | "aac" | "wma" => symbols::MUSIC_NOTE,
        "zip" | "7z" | "rar" | "tar" | "gz" | "cab" => symbols::FOLDER_ZIP,
        _ => symbols::DESCRIPTION,
    }
}
