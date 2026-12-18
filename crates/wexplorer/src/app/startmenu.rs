//! Start: pinned apps, recent apps, the All apps list and search (apps,
//! Settings pages and a "Run" fallback), with a user and power area.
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
use wex_core::menu::MenuItem;
use wex_core::search::{rank, Candidate};
use wex_core::start::{home_move, layout, list_move, Dir, ListLayout, StartLayout, StartState};
use wex_core::{Color, Point, Rect};
use wex_win::backdrop;
use wex_win::gfx::{Align, Surface, TextStyle, Weight};
use wex_win::textbox::{TextBox, TextInput};
use wex_win::util::{loword, x_of, y_of, WM_MOUSELEAVE};
use wex_win::window::{self, CreateSpec};

use super::launch::{self, Origin};
use super::motion::OpenMotion;
use super::popup::{AnchorKind, Purpose};
use super::shell::{self, Shell, CLASS_START, TIMER_CARET};

/// Hides Start once its exit animation has played.
const TIMER_HIDE: usize = 20;
use super::{log, paths};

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
    Recent(usize),
    HeaderButton,
    /// "More >" on the Recommended header.
    More,
    Row(usize),
    User,
    /// A folder shortcut in the footer.
    Place(usize),
    Files,
    Settings,
    Power,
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
    pub recent: Vec<usize>,
    pub last_open_ms: f64,
    pub last_search_ms: f64,
    pub opens: u32,
    /// The account picture, once [`account`](super::account) has read it.
    picture: Option<windows::Win32::Graphics::Direct2D::ID2D1Bitmap1>,
    /// Footer folder shortcuts: name, path, glyph.
    places: Vec<(&'static str, String, &'static str)>,
}

/// The footer's folder shortcuts: those that exist, in this order.
fn footer_places() -> Vec<(&'static str, String, &'static str)> {
    use windows::Win32::UI::Shell::{FOLDERID_Documents, FOLDERID_Downloads, FOLDERID_Pictures};
    [
        (&FOLDERID_Documents, "Documents", "\u{E8A5}"),
        (&FOLDERID_Downloads, "Downloads", "\u{E896}"),
        (&FOLDERID_Pictures, "Pictures", "\u{EB9F}"),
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

fn user_name() -> String {
    std::env::var("USERNAME").unwrap_or_else(|_| "User".into())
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

impl Shell {
    pub fn start_visible(&self) -> bool {
        self.start.as_ref().is_some_and(|s| s.visible)
    }

    /// Where Start goes and at which DPI.
    fn start_rect(&self) -> Option<(PxRect, u32)> {
        let mon = window::primary_monitor()?;
        let s = mon.dpi as f32 / 96.0;
        // Above the taskbar it was opened from (another monitor's, or the main one).
        let work = self
            .taskbar
            .monitor
            .map(|m| if m.simulated { PxRect::new(m.bounds.left, m.bounds.top, m.bounds.right, self.taskbar.rect.top) } else { m.work })
            .unwrap_or(mon.work);
        let margin = (12.0 * s).round() as i32;
        let w = ((self.cfg.start.width * s).round() as i32).min(work.width() - 2 * margin).max(100);
        let h = ((self.cfg.start.height * s).round() as i32).min(work.height() - 2 * margin).max(100);
        let x = match self.cfg.start.align {
            // "Left" is the reading direction's start: the right edge right to left.
            StartAlign::Left if self.cfg.theme.rtl => work.right - margin - w,
            StartAlign::Left => work.left + margin,
            StartAlign::Center => work.left + (work.width() - w) / 2,
        };
        let y = match self.cfg.taskbar.position {
            Edge::Bottom => work.bottom - margin - h,
            Edge::Top => work.top + margin,
        };
        Some((PxRect::new(x, y, x + w, y + h), mon.dpi))
    }

    /// Create the (hidden) Start window ahead of time.
    pub fn create_start(&mut self) {
        if self.start.is_some() {
            return;
        }
        let Some((rect, dpi)) = self.start_rect() else { return };
        let hwnd = match window::create_window(&CreateSpec {
            class: CLASS_START,
            title: "Start",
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
            Ok(s) => s,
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
        let mut textbox = TextBox::new(TextStyle::new(&self.cfg.theme.font_family, self.cfg.theme.font_size + 2.0));
        textbox.placeholder = "Search apps, settings and commands".into();
        let s = dpi as f32 / 96.0;
        let lay = layout(rect.width() as f32 / s, rect.height() as f32 / s, self.cfg.start.columns as usize);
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
            last_open_ms: 0.0,
            last_search_ms: 0.0,
            opens: 0,
            picture: None,
            places: footer_places(),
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
        let columns = self.cfg.start.columns as usize;
        let gfx = self.gfx.clone();
        {
            let Some(st) = self.start.as_mut() else { return };
            if st.rect.width() != rect.width() || st.rect.height() != rect.height() || st.surface.dpi() != dpi as f32 {
                if let Err(e) = st.surface.resize(rect.width() as u32, rect.height() as u32, dpi) {
                    log::error(&format!("start resize: {e}"));
                }
            }
            let s = dpi as f32 / 96.0;
            st.layout = layout(rect.width() as f32 / s, rect.height() as f32 / s, columns);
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
            let _ = &gfx;
        }
        self.start_home_items();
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
        }
        self.taskbar.invalidate();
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
        let exit = motion.close(&st.surface, OpenMotion::Rise { x });
        unsafe {
            let _ = KillTimer(Some(st.hwnd), TIMER_CARET);
            match exit {
                // Hidden once the exit has played (see TIMER_HIDE).
                Some(wait) => {
                    SetTimer(Some(st.hwnd), TIMER_HIDE, wait.as_millis() as u32, None);
                }
                None => {
                    let _ = ShowWindow(st.hwnd, SW_HIDE);
                }
            }
        }
        self.taskbar.invalidate();
        true
    }

    /// Refresh what the home view shows (pins and recents).
    pub fn start_home_items(&mut self) {
        let apps = &self.catalog.apps;
        let Some(st) = self.start.as_mut() else { return };
        st.pins = self.start_state.effective_pins(apps).iter().filter_map(|id| apps.iter().position(|a| &a.id == id)).collect();
        st.pins.truncate(st.layout.pins.len());
        st.recent = if self.cfg.start.show_recent {
            self.start_state.recent(30).iter().filter_map(|id| apps.iter().position(|a| &a.id == id)).collect()
        } else {
            Vec::new()
        };
        st.recent.truncate(st.layout.recent.len());
    }

    /// The catalog changed: refresh whatever Start shows.
    pub fn start_catalog_changed(&mut self) {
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

    fn start_show_all_apps(&mut self, reset: bool) {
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
        let found: Vec<Found> = hits.iter().map(|&(i, _)| if i < n_apps { Found::App(i) } else { Found::Setting(i - n_apps) }).collect();
        let mut rows = Vec::new();
        let run = Found::Run(query.clone());
        match found.first() {
            Some(best) => {
                rows.push(Row::Header("Best match".into()));
                rows.push(Row::Item(best.clone()));
                let rest_apps: Vec<&Found> = found[1..].iter().filter(|f| matches!(f, Found::App(_))).collect();
                let rest_settings: Vec<&Found> = found[1..].iter().filter(|f| matches!(f, Found::Setting(_))).collect();
                if !rest_apps.is_empty() {
                    rows.push(Row::Header("Apps".into()));
                    rows.extend(rest_apps.into_iter().take(12).map(|f| Row::Item(f.clone())));
                }
                if !rest_settings.is_empty() {
                    rows.push(Row::Header("Settings".into()));
                    rows.extend(rest_settings.into_iter().take(8).map(|f| Row::Item(f.clone())));
                }
                rows.push(Row::Header("Command".into()));
                rows.push(Row::Item(run));
            }
            None => {
                rows.push(Row::Header("Command".into()));
                rows.push(Row::Item(run));
            }
        }
        let Some(st) = self.start.as_mut() else { return };
        st.view = View::Search;
        st.list = ListLayout::new(rows.iter().map(|r| matches!(r, Row::Header(_))));
        st.rows = rows;
        st.rows_revision = u64::MAX;
        st.sel = Some(1);
        st.keyboard = true;
        st.scroll = 0.0;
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
        let st = self.start.as_ref()?;
        let l = &st.layout;
        if l.search.contains(pt) {
            return Some(Target::Search);
        }
        for (t, r) in [(Target::User, l.user), (Target::Files, l.files), (Target::Settings, l.settings), (Target::Power, l.power)] {
            if r.contains(pt) {
                return Some(t);
            }
        }
        if let Some(k) = l.places.iter().take(st.places.len()).position(|r| r.contains(pt)) {
            return Some(Target::Place(k));
        }
        match st.view {
            View::Home => {
                if l.header_button.contains(pt) {
                    return Some(Target::HeaderButton);
                }
                if !st.recent.is_empty() && !l.recent.is_empty() && l.more_button.contains(pt) {
                    return Some(Target::More);
                }
                if let Some(i) = l.pins.iter().take(st.pins.len()).position(|r| r.contains(pt)) {
                    return Some(Target::Pin(i));
                }
                l.recent.iter().take(st.recent.len()).position(|r| r.contains(pt)).map(Target::Recent)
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
        let r = match t {
            Target::Search => l.search,
            Target::Pin(i) => *l.pins.get(i)?,
            Target::Recent(i) => *l.recent.get(i)?,
            Target::HeaderButton => l.header_button,
            Target::More => l.more_button,
            Target::Place(k) => *l.places.get(k)?,
            Target::User => l.user,
            Target::Files => l.files,
            Target::Settings => l.settings,
            Target::Power => l.power,
            Target::Row(i) => {
                let lr = self.start_list_rect();
                let &(top, h) = st.list.rows.get(i)?;
                Rect::new(lr.x, lr.y + top - st.scroll, lr.w, h)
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
        let t0 = Instant::now();
        let Some(st) = self.start.as_ref() else { return };
        shell::validate_paint(st.hwnd);
        let view = st.view;
        // Icons for what is on screen.
        let mut wanted: Vec<usize> = Vec::new();
        match view {
            View::Home => {
                wanted.extend(&st.pins);
                wanted.extend(&st.recent);
            }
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
        let icons: std::collections::HashMap<usize, Option<windows::Win32::Graphics::Direct2D::ID2D1Bitmap1>> = wanted
            .into_iter()
            .map(|i| {
                let id = self.catalog.apps.get(i).map(|a| a.id.clone()).unwrap_or_default();
                (i, self.catalog.bitmap(&gfx, &id))
            })
            .collect();
        let glyph_font = self.glyph_font();
        let list_rect = self.start_list_rect();
        let catalog_ready = !self.catalog.apps.is_empty();
        let apps = &self.catalog.apps;
        let theme = &self.cfg.theme;
        let user = user_name();
        let account = super::account::get();
        let Some(st) = self.start.as_mut() else { return };
        if st.picture.is_none() {
            if let Some(img) = account.and_then(|a| a.picture.as_ref()) {
                st.picture = gfx.bitmap_from_pixels(img).ok();
            }
        }
        let picture = st.picture.clone();
        let places = st.places.clone();
        let l = st.layout.clone();
        let (hover, sel, keyboard, scroll, focused, caret_on) = (st.hover, st.sel, st.keyboard, st.scroll, st.focused, st.caret_on);
        let pins = st.pins.clone();
        let recent = st.recent.clone();
        let rows = st.rows.clone();
        let list = st.list.clone();
        let query = st.textbox.edit.text().trim().to_owned();
        let tb = &mut st.textbox;

        let body = TextStyle::new(&theme.font_family, theme.font_size);
        let small = TextStyle::new(&theme.font_family, theme.font_size - 1.0);
        let title = TextStyle::new(&theme.font_family, theme.font_size + 2.0).weight(Weight::SemiBold);
        let center = TextStyle::new(&theme.font_family, theme.font_size - 0.5).align(Align::Center);
        let glyph = TextStyle::new(&glyph_font, 16.0).align(Align::Center);
        let radius = theme.corner_radius;
        let highlight = |t: Target, is_sel: bool| -> Option<Color> {
            if keyboard && is_sel {
                Some(theme.menu_hover.mix(theme.accent, 0.25))
            } else if hover == Some(t) {
                Some(theme.menu_hover)
            } else {
                None
            }
        };
        let icon_or_letter = |p: &mut wex_win::gfx::Painter, r: Rect, idx: usize| match icons.get(&idx).cloned().flatten() {
            Some(b) => p.bitmap(&b, r, 1.0),
            None => {
                p.fill_round(r, 4.0, theme.accent.with_alpha(0.3));
                let name = apps.get(idx).map(|a| a.name.as_str()).unwrap_or("?");
                let ch: String = name.chars().find(|c| c.is_alphanumeric()).map(|c| c.to_uppercase().collect()).unwrap_or_default();
                let st = TextStyle::new(&theme.font_family, r.h * 0.5).align(Align::Center).weight(Weight::SemiBold);
                p.text(&ch, r, &st, theme.foreground);
            }
        };

        let result = st.surface.draw(|p| {
            let bounds = Rect::new(0.0, 0.0, l.width, l.height);
            p.glass(bounds, radius + 2.0, theme.menu_background, theme.tokens.rim, theme.menu_border, theme.tokens.sheen);
            tb.paint(p, l.search, theme, focused, caret_on);

            // "All apps >", "< Back" and "More >": small pills at a header's right.
            let pill = |p: &mut wex_win::gfx::Painter, t: Target, r: Rect, label: &str| {
                let bg = if hover == Some(t) { theme.tokens.control_hover } else { theme.tokens.control };
                p.fill_round(r, radius, bg);
                p.stroke_round(r.inset(0.5, 0.5), radius, theme.tokens.control_stroke, 1.0);
                p.text(label, r, &center, theme.foreground);
            };
            let header_button = |p: &mut wex_win::gfx::Painter, label: &str| pill(p, Target::HeaderButton, l.header_button, label);

            match view {
                View::Home => {
                    p.text("Pinned", l.header, &title, theme.foreground);
                    header_button(p, "All apps  \u{203A}");
                    if pins.is_empty() {
                        let msg = if catalog_ready { "Pin apps from All apps or search results." } else { "Finding your apps…" };
                        p.text(msg, Rect::new(l.header.x, l.header.bottom() + 8.0, l.header.w, 40.0), &body, theme.foreground_dim);
                    }
                    for (k, (&idx, r)) in pins.iter().zip(&l.pins).enumerate() {
                        if let Some(bg) = highlight(Target::Pin(k), sel == Some(k)) {
                            p.fill_round(r.inset(4.0, 2.0), radius, bg);
                        }
                        let ir = Rect::new((r.x + (r.w - 32.0) / 2.0).round(), r.y + 12.0, 32.0, 32.0);
                        icon_or_letter(p, ir, idx);
                        let name = apps.get(idx).map(|a| a.name.as_str()).unwrap_or("");
                        p.text(name, Rect::new(r.x + 4.0, r.y + 50.0, r.w - 8.0, 22.0), &center, theme.foreground);
                    }
                    if !l.recent.is_empty() && !recent.is_empty() {
                        p.text("Recommended", l.recent_header, &title, theme.foreground);
                        pill(p, Target::More, l.more_button, "More  \u{203A}");
                        for (k, (&idx, r)) in recent.iter().zip(&l.recent).enumerate() {
                            let home_index = pins.len() + k;
                            if let Some(bg) = highlight(Target::Recent(k), sel == Some(home_index)) {
                                p.fill_round(r.inset(2.0, 2.0), radius, bg);
                            }
                            icon_or_letter(p, Rect::new(r.x + 10.0, r.y + 10.0, 32.0, 32.0), idx);
                            let name = apps.get(idx).map(|a| a.name.as_str()).unwrap_or("");
                            p.text(name, Rect::new(r.x + 52.0, r.y + 7.0, r.w - 60.0, 20.0), &body, theme.foreground);
                            p.text("Recently used", Rect::new(r.x + 52.0, r.y + 26.0, r.w - 60.0, 18.0), &small, theme.foreground_dim);
                        }
                    }
                }
                View::AllApps | View::Search => {
                    if view == View::AllApps {
                        p.text("All apps", l.header, &title, theme.foreground);
                        header_button(p, "\u{2039}  Back");
                    }
                    p.push_clip(list_rect);
                    for (i, row) in rows.iter().enumerate() {
                        let Some(&(top, h)) = list.rows.get(i) else { break };
                        let y = list_rect.y + top - scroll;
                        if y + h < list_rect.y || y > list_rect.bottom() {
                            continue;
                        }
                        let r = Rect::new(list_rect.x, y, list_rect.w, h);
                        match row {
                            Row::Header(text) => {
                                let (st, color) = if view == View::AllApps {
                                    (title.clone(), theme.accent)
                                } else {
                                    (small.clone().weight(Weight::SemiBold), theme.foreground_dim)
                                };
                                p.text(text, Rect::new(r.x + 12.0, r.y + 4.0, r.w - 24.0, r.h - 4.0), &st, color);
                            }
                            Row::Item(found) => {
                                if let Some(bg) = highlight(Target::Row(i), sel == Some(i)) {
                                    p.fill_round(r.inset(2.0, 1.0), radius, bg);
                                }
                                let ir = Rect::new(r.x + 12.0, r.y + (r.h - 24.0) / 2.0, 24.0, 24.0);
                                let (name, kind) = match found {
                                    Found::App(a) => {
                                        icon_or_letter(p, ir, *a);
                                        (apps.get(*a).map(|x| x.name.clone()).unwrap_or_default(), "App")
                                    }
                                    Found::Setting(s) => {
                                        p.text("\u{E713}", ir, &glyph, theme.foreground);
                                        (SETTINGS_PAGES[*s].name.to_owned(), "Settings")
                                    }
                                    Found::Run(q) => {
                                        p.text("\u{E756}", ir, &glyph, theme.foreground);
                                        (format!("Run \u{201C}{q}\u{201D}"), "Command")
                                    }
                                };
                                let tr = Rect::new(r.x + 48.0, r.y, r.w - 48.0 - 90.0, r.h);
                                p.text(&name, tr, &body, theme.foreground);
                                if view == View::Search {
                                    let kr = Rect::new(r.right() - 96.0, r.y, 84.0, r.h);
                                    p.text(kind, kr, &small.clone().align(Align::Trailing), theme.foreground_dim);
                                }
                            }
                        }
                    }
                    p.pop_clip();
                    // Scroll bar.
                    if list.total > list_rect.h {
                        let frac = list_rect.h / list.total;
                        let bar_h = (list_rect.h * frac).max(24.0);
                        let y = list_rect.y + (scroll / (list.total - list_rect.h)) * (list_rect.h - bar_h);
                        p.fill_round(Rect::new(list_rect.right() - 4.0, y, 3.0, bar_h), 1.5, theme.foreground_dim.with_alpha(0.35));
                    }
                    if view == View::Search && rows.len() <= 2 && !query.is_empty() {
                        let r = Rect::new(list_rect.x + 12.0, list_rect.y + list.total + 8.0, list_rect.w - 24.0, 24.0);
                        p.text("No apps or settings match.", r, &small, theme.foreground_dim);
                    }
                }
            }

            // Footer: the user (picture, name, account), then folder
            // shortcuts, File Explorer, Settings and power.
            p.fill_rect(l.footer, theme.tokens.subtle_hover);
            p.line(0.0, l.footer.y + 0.5, l.width, l.footer.y + 0.5, theme.menu_border, 1.0);
            if hover == Some(Target::User) {
                p.fill_round(l.user, radius, theme.menu_hover);
            }
            let d = 40.0;
            let (cx, cy) = (l.user.x + 8.0 + d / 2.0, l.user.y + l.user.h / 2.0);
            let pic = Rect::new(cx - d / 2.0, cy - d / 2.0, d, d);
            match &picture {
                Some(b) => p.bitmap(b, pic, 1.0),
                None => {
                    p.fill_circle(cx, cy, d / 2.0, theme.accent);
                    let ini = TextStyle::new(&theme.font_family, 14.0).align(Align::Center).weight(Weight::SemiBold);
                    p.text(&initials(&user), pic, &ini, super::flyout::on_color(theme.accent));
                }
            }
            let tx = pic.right() + 12.0;
            let tw = (l.user.right() - tx - 4.0).max(0.0);
            let name_style = body.clone().weight(Weight::SemiBold);
            match account.map(|a| a.subtitle.as_str()) {
                Some(sub) => {
                    p.text(&user, Rect::new(tx, cy - 19.0, tw, 20.0), &name_style, theme.foreground);
                    p.text(sub, Rect::new(tx, cy + 1.0, tw, 18.0), &small, theme.foreground_dim);
                }
                None => p.text(&user, Rect::new(tx, l.user.y, tw, l.user.h), &name_style, theme.foreground),
            }
            let buttons = places.iter().zip(&l.places).enumerate().map(|(k, (place, r))| (Target::Place(k), *r, place.2)).chain([
                (Target::Files, l.files, "\u{EC50}"),
                (Target::Settings, l.settings, "\u{E713}"),
                (Target::Power, l.power, "\u{E7E8}"),
            ]);
            for (t, r, g) in buttons {
                if hover == Some(t) {
                    p.fill_round(r, radius, theme.menu_hover);
                }
                p.text(g, r, &glyph, theme.foreground);
            }
        });
        if let Err(e) = result {
            self.render_failed("start", &e);
        } else {
            self.record_paint(t0);
        }
    }

    fn start_text_input(&mut self, input: TextInput) {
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
    fn start_activate(&mut self, t: Target, elevate: bool) {
        let Some(st) = self.start.as_ref() else { return };
        match t {
            Target::Pin(i) => {
                if let Some(&a) = st.pins.get(i) {
                    self.start_launch_app(a, elevate);
                }
            }
            Target::Recent(i) => {
                if let Some(&a) = st.recent.get(i) {
                    self.start_launch_app(a, elevate);
                }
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
            Target::More => {
                // Everything recently opened, not just the apps shown here.
                let recent = super::deskitems::known_folder(&windows::Win32::UI::Shell::FOLDERID_Recent);
                self.hide_start();
                if let Some(path) = recent {
                    self.open_folder_window(&path);
                }
            }
            Target::Settings => {
                self.hide_start();
                self.launch_simple("ms-settings:", "", Origin::Start);
            }
            Target::Power | Target::User => {
                let Some(r) = self.start_target_rect(t) else { return };
                self.open_start_power_menu(t == Target::User, (r.left, r.top));
            }
            Target::Search => {}
        }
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
        self.start_state.record_launch(&app.id, unix_now());
        self.save_start_state();
    }

    pub fn save_start_state(&self) {
        let _ = std::fs::create_dir_all(paths::state_dir());
        if let Err(e) = std::fs::write(state_file(), self.start_state.to_text()) {
            log::warn(&format!("saving Start state: {e}"));
        }
    }

    fn start_app_of(&self, t: Target) -> Option<usize> {
        let st = self.start.as_ref()?;
        match t {
            Target::Pin(i) => st.pins.get(i).copied(),
            Target::Recent(i) => st.recent.get(i).copied(),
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
        let Some(idx) = self.start_app_of(t) else { return };
        let Some(app) = self.catalog.apps.get(idx).cloned() else { return };
        let pinned = self.start_state.is_pinned(&app.id, &self.catalog.apps);
        let desktop = app.target.is_some() && !app.packaged;
        let mut items = vec![
            MenuItem::action(START_OPEN, "&Open"),
            MenuItem::action(START_ADMIN, "Run as &administrator").enabled(desktop),
            MenuItem::action(START_LOCATION, "Open file &location").enabled(app.target.is_some()),
            MenuItem::Separator,
        ];
        if pinned {
            items.push(MenuItem::action(START_UNPIN, "Unpin from &Start"));
            if matches!(t, Target::Pin(i) if i > 0) {
                items.push(MenuItem::action(START_FRONT, "Move to &front"));
            }
        } else {
            items.push(MenuItem::action(START_PIN, "Pin to &Start"));
        }
        items.push(MenuItem::Separator);
        items.push(MenuItem::action(START_UNINSTALL, "&Uninstall"));
        self.show_menu(Purpose::StartApp(app.id.clone()), items, at, AnchorKind::AtPoint);
    }

    fn open_start_power_menu(&mut self, user: bool, at: (i32, i32)) {
        use super::popup::ids::*;
        let items = if user {
            vec![
                MenuItem::action(ACCOUNT_SETTINGS, "Change account &settings"),
                MenuItem::action(LOCK, "&Lock"),
                MenuItem::action(SIGN_OUT, "Sign &out"),
            ]
        } else {
            vec![
                MenuItem::action(LOCK, "&Lock"),
                MenuItem::action(SIGN_OUT, "Sign &out"),
                MenuItem::Separator,
                MenuItem::action(REBOOT, "&Restart"),
                MenuItem::action(SHUTDOWN, "Shut &down"),
            ]
        };
        self.show_menu(Purpose::StartPower, items, at, AnchorKind::Above);
    }

    /// A command from an app's menu in Start.
    pub fn start_app_command(&mut self, id: &str, cmd: u32) {
        use super::popup::ids::*;
        let Some(idx) = self.catalog.index_of(id) else { return };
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
                if !self.start.as_ref()?.visible {
                    unsafe {
                        let _ = ShowWindow(hwnd, SW_HIDE);
                    }
                }
            }
            WM_TIMER if wp.0 == TIMER_CARET => {
                let st = self.start.as_mut()?;
                st.caret_on = !st.caret_on;
                shell::invalidate(hwnd);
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
    pub const MORE: u32 = 10;
    pub const PLACE: u32 = 11;
}

impl Shell {
    fn start_found_name(&self, f: &Found) -> String {
        match f {
            Found::App(a) => self.catalog.apps.get(*a).map(|a| a.name.clone()).unwrap_or_default(),
            Found::Setting(s) => SETTINGS_PAGES.get(*s).map(|p| format!("{} (settings)", p.name)).unwrap_or_default(),
            Found::Run(q) => format!("Run {q}"),
        }
    }

    /// The node of Start's keyboard selection (the search box when none).
    fn start_sel_node(&self) -> u32 {
        use wex_core::a11y::id;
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
            return Some(Tree::new(Role::Window, "Start", PxRect::default()));
        }
        let focus = if st.focused { self.start_sel_node() } else { u32::MAX };
        let rect_of = |t: Target| self.start_target_rect(t).unwrap_or_default();
        let mut t = Tree::new(Role::Window, "Start", st.rect);
        t.add(
            0,
            Node::new(id(ax::SEARCH, 0), Role::Edit, "Search apps, settings and documents", rect_of(Target::Search))
                .with_value(st.textbox.edit.text(), true)
                .with_focus(focus == id(ax::SEARCH, 0)),
        );
        let header = match st.view {
            View::Home => Some("All apps"),
            View::AllApps => Some("Back"),
            View::Search => None,
        };
        if let Some(h) = header {
            t.add(0, Node::button(id(ax::HEADER_BUTTON, 0), h, rect_of(Target::HeaderButton)));
        }
        match st.view {
            View::Home => {
                let pins: Vec<PxRect> = (0..st.pins.len()).map(|i| rect_of(Target::Pin(i))).collect();
                let span = pins
                    .iter()
                    .copied()
                    .reduce(|a, b| PxRect::new(a.left.min(b.left), a.top.min(b.top), a.right.max(b.right), a.bottom.max(b.bottom)));
                let g = t.add(0, Node::new(id(ax::SECTION, 0), Role::List, "Pinned", span.unwrap_or_default()));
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
                if !st.recent.is_empty() && !st.layout.recent.is_empty() {
                    t.add(0, Node::button(id(ax::MORE, 0), "More recent items", rect_of(Target::More)));
                }
                let g = t.add(0, Node::new(id(ax::SECTION, 1), Role::List, "Recommended", span.unwrap_or_default()));
                for (i, &a) in st.recent.iter().enumerate() {
                    let n = self.start_found_name(&Found::App(a));
                    let nid = id(ax::RECENT, i);
                    let sel = st.sel == Some(st.pins.len() + i);
                    t.add(g, Node::item(nid, Role::ListItem, n, recs[i]).with_selected(sel).with_focus(focus == nid));
                }
            }
            View::AllApps | View::Search => {
                let lr = super::a11y::to_px(st.rect, st.surface.scale(), self.start_list_rect());
                let name = if st.view == View::Search { "Search results" } else { "All apps" };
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
        for (k, (target, name)) in
            [(Target::User, user.as_str()), (Target::Files, "File Explorer"), (Target::Settings, "Settings"), (Target::Power, "Power")]
                .into_iter()
                .enumerate()
        {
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
            ax::MORE => Target::More,
            ax::PLACE => Target::Place(i),
            ax::ROW => Target::Row(i),
            ax::FOOTER => [Target::User, Target::Files, Target::Settings, Target::Power][i.min(3)],
            _ => return,
        };
        match action {
            Action::SetValue(text) if target == Target::Search => {
                if let Some(st) = self.start.as_mut() {
                    st.textbox.edit.set_text(&text);
                }
                self.start_search();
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
            Action::Collapse | Action::SetValue(_) | Action::SetRange(_) => {}
        }
    }
}
