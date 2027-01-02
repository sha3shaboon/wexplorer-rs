//! Popup menus: the window that hosts a [`MenuView`], and what each command does.

use wex_core::i18n::tr;
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, WPARAM};
use windows::Win32::Graphics::Gdi::{MonitorFromPoint, MONITOR_DEFAULTTONEAREST};
use windows::Win32::UI::Input::KeyboardAndMouse::{SetFocus, TrackMouseEvent, TME_LEAVE, TRACKMOUSEEVENT, VIRTUAL_KEY};
use windows::Win32::UI::WindowsAndMessaging::*;

use wex_core::geom::PxRect;
use wex_core::menu::{place_popup, MenuItem};
use wex_core::taskbar::{Group, WindowId};
use wex_core::tray::TrayMouse;
use wex_core::Point;
use wex_win::backdrop;
use wex_win::gfx::Surface;
use wex_win::menu::{MenuInput, MenuView};
use wex_win::util::{loword, x_of, y_of, WM_MOUSELEAVE};
use wex_win::window::{self, CreateSpec};

use super::launch::Origin;
use super::motion::OpenMotion;
use super::shell::{self, Shell, CLASS_MENU, TIMER_SUBMENU};
use super::sysactions::{self, Power};
use super::{log, tracker};

/// Menu command ids.
pub mod ids {
    pub const RUN: u32 = 1;
    pub const WEATHER_REFRESH: u32 = 95;
    pub const FILE_EXPLORER: u32 = 2;
    pub const TASK_MANAGER: u32 = 3;
    pub const SETTINGS: u32 = 4;
    pub const EDIT_CONFIG: u32 = 5;
    pub const RELOAD_CONFIG: u32 = 6;
    pub const RESTART_SHELL: u32 = 7;
    pub const EXIT_SHELL: u32 = 8;
    pub const SIGN_OUT: u32 = 9;
    pub const REBOOT: u32 = 10;
    pub const SHUTDOWN: u32 = 11;
    pub const SHOW_DESKTOP: u32 = 12;
    pub const PERSONALIZE: u32 = 13;
    pub const TERMINAL: u32 = 14;
    pub const REFRESH: u32 = 15;
    pub const NEXT_BACKGROUND: u32 = 16;
    pub const WIN_RESTORE: u32 = 20;
    pub const WIN_MINIMIZE: u32 = 21;
    pub const WIN_MAXIMIZE: u32 = 22;
    pub const WIN_CLOSE: u32 = 23;
    pub const GROUP_NEW: u32 = 30;
    pub const GROUP_CLOSE_ALL: u32 = 31;
    /// Bring back the snap group a button's window is in.
    pub const GROUP_SNAP: u32 = 32;
    /// A note on what a button's window has open.
    pub const GROUP_NOTE: u32 = 33;
    pub const VOL_MUTE: u32 = 40;
    pub const VOL_MIXER: u32 = 41;
    pub const SOUND_SETTINGS: u32 = 42;
    pub const START_OPEN: u32 = 50;
    pub const START_ADMIN: u32 = 51;
    pub const START_LOCATION: u32 = 52;
    pub const START_PIN: u32 = 53;
    pub const START_UNPIN: u32 = 54;
    pub const START_FRONT: u32 = 55;
    pub const START_UNINSTALL: u32 = 56;
    /// Start's styles: out of a folder, groups, renaming, live tiles.
    pub const START_TAKE_OUT: u32 = 57;
    pub const START_NEW_GROUP: u32 = 58;
    pub const START_RENAME: u32 = 59;
    pub const START_REMOVE_GROUP: u32 = 62;
    pub const START_HIDE_TILE: u32 = 63;
    pub const START_UNPIN_FOLDER: u32 = 64;
    /// Small, wide, large.
    pub const START_SIZE_BASE: u32 = 65;
    /// Show or hide each live tile.
    pub const START_TILE_BASE: u32 = 90;
    /// Move a pin to group n.
    pub const START_GROUP_BASE: u32 = 8000;
    pub const LOCK: u32 = 60;
    pub const ACCOUNT_SETTINGS: u32 = 61;
    pub const X_APPS: u32 = 70;
    pub const X_POWER_OPTIONS: u32 = 71;
    pub const X_EVENT_VIEWER: u32 = 72;
    pub const X_SYSTEM: u32 = 73;
    pub const X_DEVICE_MANAGER: u32 = 74;
    pub const X_NETWORK: u32 = 75;
    pub const X_DISK_MANAGEMENT: u32 = 76;
    pub const X_COMPUTER_MANAGEMENT: u32 = 77;
    pub const X_TERMINAL_ADMIN: u32 = 78;
    pub const X_SEARCH: u32 = 79;
    pub const PINNED_BASE: u32 = 1000;
    pub const OVERFLOW_BASE: u32 = 2000;
    pub const WINLIST_BASE: u32 = 3000;
    pub const TRAY_BASE: u32 = 4000;
    pub const LANG_BASE: u32 = 5000;
    pub const EJECT_BASE: u32 = 7000;
    /// Widget menus (see `boardshell`).
    pub const WIDGET_BASE: u32 = 6000;
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Purpose {
    Launcher,
    /// Right-click menu of a taskbar button.
    Group(Group),
    /// The windows of a multi-window button.
    WindowList(Vec<WindowId>),
    Taskbar,
    Desktop,
    /// Taskbar buttons that did not fit.
    OverflowGroups(Vec<Group>),
    /// Tray icons that did not fit, as (owner, id).
    TrayOverflow(Vec<(u32, u32)>),
    /// A window's right-click menu in Task View.
    TaskViewWindow(isize),
    /// Keyboard layouts (HKL values).
    Language(Vec<isize>),
    /// Drives to eject, by disk number.
    Eject(Vec<u32>),
    Volume,
    /// Right-click menu of an app in Start, by catalog id.
    StartApp(String),
    /// Start's power button or user picture.
    StartPower,
    /// A folder, a live tile or a group in Start.
    StartHome(super::startmenu::HomeMenu),
    /// Right-click menu of desktop icons, by parsing name.
    DeskItems(Vec<String>),
    /// Right-click menu of the desktop itself (with icons).
    DeskBackground,
    /// Right-click menu of items in a folder window: (window, parsing names).
    FolderItems(isize, Vec<String>),
    /// A folder window's background or command-bar menu: (window, location).
    FolderBackground(isize, String),
    /// A widget's right-click menu: (board, widget id).
    Widget(wex_core::board::Where, u32),
    /// A widget board's own menu (Add widget).
    WidgetBoard(wex_core::board::Where),
    /// The island's menu (timers, position).
    Island,
    /// An app in a taskbar group's pop-up: (pinned entry, app).
    PinMember(usize, usize),
    /// Keep awake's choices (the quick settings tile's chevron).
    Awake,
    /// An item on the drop shelf (by id).
    Shelf(u64),
    /// What a new note goes on.
    NoteTarget,
}

impl Purpose {
    /// Menus opened from Start, which stays open behind them.
    pub fn opened_from_start(&self) -> bool {
        matches!(self, Purpose::StartApp(_) | Purpose::StartPower | Purpose::StartHome(_))
    }
}

/// Where the menu goes relative to its anchor point.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AnchorKind {
    /// Bottom edge at the anchor (menus from a bottom taskbar).
    Above,
    /// Top edge at the anchor (top taskbar).
    Below,
    /// Top-left at the cursor, flipped to stay on screen (desktop).
    AtPoint,
    /// Left edge at the anchor, top at its y (a taskbar on the left).
    RightOf,
    /// Right edge at the anchor, top at its y (a taskbar on the right).
    LeftOf,
}

pub struct Popup {
    pub hwnd: HWND,
    surface: Surface,
    pub view: MenuView,
    pub purpose: Purpose,
    tracking_mouse: bool,
    pub rect: PxRect,
}

/// Delay before a submenu opens (or closes) under a resting mouse.
const SUBMENU_HOVER_MS: u32 = 300;

impl Shell {
    /// Create a popup window for `view` with its top-left near `at` (screen px).
    fn create_popup(
        &mut self,
        view: MenuView,
        purpose: Purpose,
        place: impl FnOnce(f32, f32, PxRect, f32) -> (i32, i32),
        anchor: (i32, i32),
        child: bool,
    ) -> Option<Popup> {
        let mon = window::monitor_info(unsafe { MonitorFromPoint(POINT { x: anchor.0, y: anchor.1 }, MONITOR_DEFAULTTONEAREST) })?;
        let scale = wex_win::gfx::ui_scale(mon.dpi);
        let (w, h) = view.size();
        let (w, h) = ((w * scale).ceil(), (h * scale).ceil());
        let (x, y) = place(w, h, mon.work, scale);
        let rect = PxRect::new(x, y, x + w as i32, y + h as i32);
        let mut ex_style = WS_EX_TOOLWINDOW | WS_EX_TOPMOST | WS_EX_NOREDIRECTIONBITMAP;
        if child {
            ex_style |= WS_EX_NOACTIVATE;
        }
        let hwnd = match window::create_window(&CreateSpec { class: CLASS_MENU, title: "", style: WS_POPUP, ex_style, rect, owner: None }) {
            Ok(h) => h,
            Err(e) => {
                log::error(&format!("menu window: {e}"));
                return None;
            }
        };
        let surface = match Surface::new(&self.gfx, hwnd, rect.width() as u32, rect.height() as u32, mon.dpi) {
            Ok(mut s) => {
                s.set_label("menu");
                s
            }
            Err(e) => {
                log::error(&format!("menu surface: {e}"));
                unsafe {
                    let _ = DestroyWindow(hwnd);
                }
                return None;
            }
        };
        backdrop::round_corners(hwnd, false);
        backdrop::apply(hwnd, self.cfg.taskbar.backdrop, self.cfg.theme.menu_background, self.cfg.theme.tokens.dark);
        Some(Popup { hwnd, surface, view, purpose, tracking_mouse: false, rect })
    }

    pub fn show_menu(&mut self, purpose: Purpose, items: Vec<MenuItem>, anchor: (i32, i32), kind: AnchorKind) {
        let t0 = std::time::Instant::now();
        self.close_menu();
        let view = MenuView::new(&self.gfx, items, &self.cfg.theme);
        let rtl = self.cfg.theme.rtl;
        let place = move |w: f32, h: f32, work: PxRect, scale: f32| {
            let area = wex_core::Rect::new(work.left as f32, work.top as f32, work.width() as f32, work.height() as f32);
            let gap = (4.0 * scale).round();
            // Right to left, menus grow leftwards from the anchor.
            let x = if rtl { anchor.0 as f32 - w } else { anchor.0 as f32 };
            let at = match kind {
                AnchorKind::Above => Point::new(x, (anchor.1 as f32 - h - gap).max(area.y)),
                AnchorKind::Below => Point::new(x, anchor.1 as f32 + gap),
                AnchorKind::AtPoint => Point::new(x, anchor.1 as f32),
                AnchorKind::RightOf => Point::new(anchor.0 as f32 + gap, anchor.1 as f32),
                AnchorKind::LeftOf => Point::new(anchor.0 as f32 - w - gap, anchor.1 as f32),
            };
            let pos = place_popup(at, w, h, area);
            (pos.x as i32, pos.y as i32)
        };
        let Some(popup) = self.create_popup(view, purpose, place, anchor, false) else { return };
        let hwnd = popup.hwnd;
        self.menu = Some(popup);
        // Draw the first frame before showing, so it never flashes empty.
        self.paint_menu(0);
        self.retire_overlapping(window::window_rect(hwnd));
        if let Some(m) = &self.menu {
            self.motion().open(&m.surface, OpenMotion::Pop);
        }
        unsafe {
            let _ = ShowWindow(hwnd, SW_SHOW);
            let _ = SetForegroundWindow(hwnd);
            let _ = SetFocus(Some(hwnd));
        }
        wex_win::gfx::record_latency(wex_core::perf::lat::MENU_OPEN, t0.elapsed().as_secs_f64() * 1000.0);
    }

    /// Put new items in the open menu without closing it (the context-menu
    /// host's entries arriving after the menu opened). The menu keeps its
    /// anchor and the hovered item, and grows to fit.
    pub fn refill_menu(&mut self, items: Vec<MenuItem>, anchor: (i32, i32)) {
        if self.menu.is_none() {
            return;
        }
        self.pending_submenu = None;
        self.close_submenus_below(0);
        let mut view = MenuView::new(&self.gfx, items, &self.cfg.theme);
        let rtl = self.cfg.theme.rtl;
        let Some(m) = self.menu.as_mut() else { return };
        let hot = m.view.hovered().and_then(|i| m.view.items.get(i)).and_then(|it| it.id());
        if let Some(id) = hot {
            view.set_hover(view.items.iter().position(|it| it.id() == Some(id)));
        }
        let scale = m.surface.scale();
        let (w, h) = view.size();
        let (w, h) = ((w * scale).ceil(), (h * scale).ceil());
        let Some(mon) = window::monitor_info(unsafe { MonitorFromPoint(POINT { x: anchor.0, y: anchor.1 }, MONITOR_DEFAULTTONEAREST) })
        else {
            return;
        };
        let work = mon.work;
        let area = wex_core::Rect::new(work.left as f32, work.top as f32, work.width() as f32, work.height() as f32);
        let x = if rtl { anchor.0 as f32 - w } else { anchor.0 as f32 };
        let pos = place_popup(Point::new(x, anchor.1 as f32), w, h, area);
        let rect = PxRect::new(pos.x as i32, pos.y as i32, pos.x as i32 + w as i32, pos.y as i32 + h as i32);
        if let Err(e) = m.surface.resize(rect.width() as u32, rect.height() as u32, mon.dpi) {
            log::warn(&format!("menu resize: {e}"));
        }
        unsafe {
            let _ = SetWindowPos(m.hwnd, None, rect.left, rect.top, rect.width(), rect.height(), SWP_NOZORDER | SWP_NOACTIVATE);
        }
        m.rect = rect;
        m.view = view;
        self.paint_menu(0);
    }

    /// The window of the open menu, if any.
    pub fn menu_hwnd(&self) -> Option<HWND> {
        self.menu.as_ref().map(|m| m.hwnd)
    }

    /// The popup at `level` (0 is the menu itself, 1.. its open submenus).
    pub fn popup_at(&self, level: usize) -> Option<&Popup> {
        if level == 0 {
            self.menu.as_ref()
        } else {
            self.submenus.get(level - 1)
        }
    }

    fn popup_at_mut(&mut self, level: usize) -> Option<&mut Popup> {
        if level == 0 {
            self.menu.as_mut()
        } else {
            self.submenus.get_mut(level - 1)
        }
    }

    fn popup_level(&self, hwnd: HWND) -> Option<usize> {
        if self.menu.as_ref().is_some_and(|m| m.hwnd == hwnd) {
            return Some(0);
        }
        self.submenus.iter().position(|m| m.hwnd == hwnd).map(|i| i + 1)
    }

    /// Close the submenus deeper than `level`.
    fn close_submenus_below(&mut self, level: usize) {
        while self.submenus.len() > level {
            if let Some(m) = self.submenus.pop() {
                unsafe {
                    let _ = DestroyWindow(m.hwnd);
                }
            }
        }
        if let Some(p) = self.popup_at_mut(level) {
            if p.view.open_child.take().is_some() {
                shell::invalidate(p.hwnd);
            }
        }
    }

    /// Open the submenu of item `index` of the popup at `level`.
    pub fn open_submenu(&mut self, level: usize, index: usize, keyboard: bool) {
        let Some(parent) = self.popup_at(level) else { return };
        if parent.view.open_child == Some(index) && self.submenus.len() > level {
            if keyboard {
                if let Some(c) = self.submenus.get_mut(level) {
                    c.view.select_first();
                    shell::invalidate(c.hwnd);
                }
            }
            return;
        }
        let Some(children) = parent.view.items.get(index).and_then(|i| i.children()).map(|c| c.to_vec()) else { return };
        let Some(row) = parent.view.item_rect(index) else { return };
        let prect = parent.rect;
        let ps = parent.surface.scale();
        let purpose = parent.purpose.clone();
        self.close_submenus_below(level);
        let row_top = prect.top + ((row.y - 4.0) * ps) as i32;
        let anchor = (prect.right, row_top);
        let rtl = self.cfg.theme.rtl;
        let place = move |w: f32, h: f32, work: PxRect, scale: f32| {
            let overlap = (4.0 * scale) as i32;
            let right = prect.right - overlap;
            let left = prect.left - w as i32 + overlap;
            // Submenus open towards the reading direction's end, else the other way.
            let x = if rtl {
                if left >= work.left {
                    left
                } else {
                    right.min(work.right - w as i32)
                }
            } else if right + w as i32 > work.right {
                left.max(work.left)
            } else {
                right
            };
            let y = row_top.min(work.bottom - h as i32).max(work.top);
            (x, y)
        };
        let mut view = MenuView::new(&self.gfx, children, &self.cfg.theme);
        if keyboard {
            view.select_first();
        }
        let Some(popup) = self.create_popup(view, purpose, place, anchor, true) else { return };
        let hwnd = popup.hwnd;
        self.submenus.push(popup);
        if let Some(p) = self.popup_at_mut(level) {
            p.view.open_child = Some(index);
            shell::invalidate(p.hwnd);
        }
        self.paint_menu(level + 1);
        unsafe {
            let _ = SetWindowPos(hwnd, Some(HWND_TOPMOST), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_SHOWWINDOW);
        }
    }

    /// Close the open menu. Returns true if one was open.
    pub fn close_menu(&mut self) -> bool {
        self.menu_deactivated_to = None;
        self.pending_submenu = None;
        self.close_submenus_below(0);
        match self.menu.take() {
            Some(m) => {
                self.retire(m.hwnd, m.surface, OpenMotion::Pop);
                true
            }
            None => false,
        }
    }

    pub fn menu_is_open(&self) -> bool {
        self.menu.is_some()
    }

    /// Screen position of the centre of item `index` of the popup at `level`.
    pub fn popup_item_screen_center(&self, level: usize, index: usize) -> Option<(i32, i32)> {
        let m = self.popup_at(level)?;
        let r = m.view.item_rect(index)?;
        let s = m.surface.scale();
        Some((m.rect.left + ((r.x + r.w / 2.0) * s) as i32, m.rect.top + ((r.y + r.h / 2.0) * s) as i32))
    }

    /// Screen position of the centre of item `index` of the open menu.
    pub fn menu_item_screen_center(&self, index: usize) -> Option<(i32, i32)> {
        self.popup_item_screen_center(0, index)
    }

    fn paint_menu(&mut self, level: usize) {
        let theme = self.cfg.theme.clone();
        let Some(m) = self.popup_at_mut(level) else { return };
        shell::validate_paint(m.hwnd);
        let view = &m.view;
        if let Err(e) = m.surface.draw(|p| view.paint(p, &theme)) {
            self.render_failed("menu", &e);
        }
    }

    pub fn menu_message(&mut self, hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> Option<LRESULT> {
        let level = self.popup_level(hwnd)?;
        let scale = self.popup_at(level).map(|m| m.surface.scale()).unwrap_or(1.0);
        let pt = || Point::new(x_of(lp) as f32 / scale, y_of(lp) as f32 / scale);
        // Keys arrive at the top-level menu and act on the deepest open level.
        let deepest = self.submenus.len();
        let (input, at, keyboard) = match msg {
            WM_PAINT => {
                self.paint_menu(level);
                return Some(LRESULT(0));
            }
            WM_MOUSEACTIVATE if level > 0 => return Some(LRESULT(MA_NOACTIVATE as isize)),
            WM_MOUSEMOVE => {
                let m = self.popup_at_mut(level)?;
                if !m.tracking_mouse {
                    let mut tme = TRACKMOUSEEVENT {
                        cbSize: std::mem::size_of::<TRACKMOUSEEVENT>() as u32,
                        dwFlags: TME_LEAVE,
                        hwndTrack: hwnd,
                        dwHoverTime: 0,
                    };
                    unsafe {
                        let _ = TrackMouseEvent(&mut tme);
                    }
                    m.tracking_mouse = true;
                }
                let input = m.view.mouse_move(pt());
                let hovered = m.view.hovered();
                let open_child = m.view.open_child;
                let is_sub = hovered.and_then(|i| m.view.items.get(i)).is_some_and(|i| i.is_submenu());
                // Open a hovered submenu, or close one the mouse left, after a short rest.
                let want = match (hovered, is_sub) {
                    (Some(i), true) if open_child != Some(i) => Some((level, Some(i))),
                    (Some(_), false) if open_child.is_some() => Some((level, None)),
                    _ => None,
                };
                if want.is_some() && want != self.pending_submenu {
                    self.pending_submenu = want;
                    if let Some(root) = &self.menu {
                        unsafe { SetTimer(Some(root.hwnd), TIMER_SUBMENU, SUBMENU_HOVER_MS, None) };
                    }
                } else if want.is_none() && level > 0 {
                    // Back on an open submenu: keep it.
                    self.pending_submenu = None;
                }
                (input, level, false)
            }
            WM_TIMER if wp.0 == TIMER_SUBMENU => {
                unsafe {
                    let _ = KillTimer(Some(hwnd), TIMER_SUBMENU);
                }
                match self.pending_submenu.take() {
                    Some((l, Some(i))) => self.open_submenu(l, i, false),
                    Some((l, None)) => self.close_submenus_below(l),
                    None => {}
                }
                return Some(LRESULT(0));
            }
            WM_MOUSELEAVE => {
                let m = self.popup_at_mut(level)?;
                m.tracking_mouse = false;
                (m.view.mouse_leave(), level, false)
            }
            WM_LBUTTONUP | WM_RBUTTONUP => {
                let input = self.popup_at(level)?.view.click(pt());
                // A click on a submenu's padding does nothing.
                let input = if level > 0 && input == MenuInput::Close { MenuInput::None } else { input };
                (input, level, false)
            }
            WM_KEYDOWN | WM_SYSKEYDOWN => (self.popup_at_mut(deepest)?.view.key(VIRTUAL_KEY(wp.0 as u16)), deepest, true),
            WM_CHAR | WM_SYSCHAR => match char::from_u32(wp.0 as u32) {
                Some(c) if !c.is_control() => (self.popup_at_mut(deepest)?.view.char(c), deepest, true),
                _ => (MenuInput::None, deepest, true),
            },
            WM_ACTIVATE if level == 0 && loword(wp) == WA_INACTIVE => {
                self.menu_deactivated_to = Some(HWND(lp.0 as *mut _));
                (MenuInput::Close, 0, false)
            }
            _ => return None,
        };
        self.apply_menu_input(input, at, keyboard);
        Some(LRESULT(0))
    }

    pub fn apply_menu_input(&mut self, input: MenuInput, level: usize, keyboard: bool) {
        match input {
            MenuInput::None => {}
            MenuInput::Redraw => {
                if let Some(m) = self.popup_at(level) {
                    shell::invalidate(m.hwnd);
                    // Screen readers follow the keyboard selection.
                    if keyboard {
                        if let Some(i) = m.view.hovered() {
                            wex_win::uia::focus_changed(m.hwnd, i as u32 + 1);
                        }
                    }
                }
            }
            MenuInput::Open(i) => self.open_submenu(level, i, keyboard),
            MenuInput::Back if level > 0 => {
                self.close_submenus_below(level - 1);
            }
            MenuInput::Back | MenuInput::Close => {
                let from_start = self.menu.as_ref().is_some_and(|m| m.purpose.opened_from_start());
                let to = self.menu_deactivated_to.take();
                self.close_menu();
                if from_start {
                    self.start_after_menu(to);
                }
            }
            MenuInput::Choose(id) => {
                let purpose = self.menu.as_ref().map(|m| m.purpose.clone());
                self.close_menu();
                if let Some(p) = purpose {
                    let from_start = p.opened_from_start();
                    self.menu_command(p, id);
                    if from_start {
                        self.start_after_menu(None);
                    }
                }
            }
        }
    }

    pub(super) fn menu_command(&mut self, purpose: Purpose, id: u32) {
        use ids::*;
        log::info(&format!("menu {purpose:?} -> {id}"));
        match &purpose {
            Purpose::TaskViewWindow(h) => return self.task_view_menu_command(*h, id),
            Purpose::Widget(place, w) => return self.widget_menu_command(*place, Some(*w), id),
            Purpose::WidgetBoard(place) => return self.widget_menu_command(*place, None, id),
            Purpose::Island => return self.island_menu_command(id),
            Purpose::Awake => {
                self.awake_menu_command(id);
                return;
            }
            Purpose::Shelf(item) => return self.shelf_menu_command(*item, id),
            Purpose::NoteTarget => return self.note_menu_command(id),
            Purpose::PinMember(pin, member) => return self.member_menu_command(*pin, *member, id),
            Purpose::Group(g) => {
                if let Some(item) = (id < super::jumplist::JUMP_BASE + 1000).then(|| self.jump.item(id)).flatten() {
                    super::jumplist::open(item);
                    return;
                }
                if self.pin_menu_command(g, id) {
                    return;
                }
                match (id, g.windows.as_slice()) {
                    (GROUP_NEW, _) => self.launch_new_instance(g),
                    (GROUP_NOTE, [w]) => self.add_note_here(Some((tracker::hwnd_of(*w), String::new()))),
                    (GROUP_CLOSE_ALL, wins) => wins.iter().for_each(|w| sysactions::close(tracker::hwnd_of(*w))),
                    (GROUP_SNAP, wins) => {
                        let found = wins.iter().map(|w| tracker::hwnd_of(*w)).find_map(|h| self.snap_group_of(h).map(|g| (g, h)));
                        if let Some((sg, h)) = found {
                            self.restore_snap_group(&sg, Some(h));
                        }
                    }
                    (_, [one]) => window_command(id, tracker::hwnd_of(*one)),
                    _ => {}
                }
                return;
            }
            Purpose::WindowList(wins) => {
                if id == GROUP_CLOSE_ALL {
                    wins.iter().for_each(|w| sysactions::close(tracker::hwnd_of(*w)));
                } else if let Some(&win) = id.checked_sub(WINLIST_BASE).and_then(|k| wins.get(k as usize)) {
                    self.activate_window(win);
                }
                return;
            }
            Purpose::OverflowGroups(groups) => {
                if let Some(g) = id.checked_sub(OVERFLOW_BASE).and_then(|k| groups.get(k as usize)) {
                    self.overflow_chosen(g);
                }
                return;
            }
            Purpose::TrayOverflow(icons) => {
                if let Some(&(h, u)) = id.checked_sub(TRAY_BASE).and_then(|k| icons.get(k as usize)) {
                    if let Some(i) = self.tray.model.find(h, u, None) {
                        // The app sees a click on its icon (with the cursor where the menu was).
                        let cursor = cursor_pos();
                        self.tray_mouse(i, TrayMouse::LeftDown, cursor);
                        self.tray_mouse(i, TrayMouse::LeftUp, cursor);
                    }
                }
                return;
            }
            Purpose::Eject(disks) => {
                if let Some(&disk) = id.checked_sub(EJECT_BASE).and_then(|k| disks.get(k as usize)) {
                    self.eject_disk(disk);
                }
                return;
            }
            Purpose::Language(layouts) => {
                if let Some(&hkl) = id.checked_sub(LANG_BASE).and_then(|k| layouts.get(k as usize)) {
                    // Ask the foreground window to switch, as the language bar does.
                    unsafe {
                        let fg = GetForegroundWindow();
                        let _ = PostMessageW(Some(fg), WM_INPUTLANGCHANGEREQUEST, WPARAM(0), LPARAM(hkl));
                    }
                    if let Some(ind) = &mut self.indicators {
                        if ind.refresh_layouts(Some(windows::Win32::UI::Input::KeyboardAndMouse::HKL(hkl as *mut _))) {
                            self.taskbar.invalidate();
                        }
                    }
                }
                return;
            }
            Purpose::StartApp(app) => {
                let app = app.clone();
                self.start_app_command(&app, id);
                return;
            }
            Purpose::StartHome(m) => {
                self.start_home_command(*m, id);
                return;
            }
            Purpose::FolderItems(raw, _) | Purpose::FolderBackground(raw, _) => {
                if id >= super::exthost::EXT_BASE {
                    self.ext_command(id);
                } else {
                    self.fm_command(HWND(*raw as *mut _), id);
                }
                return;
            }
            Purpose::DeskItems(_) | Purpose::DeskBackground => {
                if id >= super::exthost::EXT_BASE {
                    self.ext_command(id);
                    return;
                }
                if self.desk_command(&purpose, id) {
                    return;
                }
            }
            Purpose::Volume => {
                match id {
                    VOL_MUTE => self.toggle_mute(),
                    VOL_MIXER => self.launch_simple("sndvol.exe", "", Origin::Menu),
                    SOUND_SETTINGS => self.launch_simple("ms-settings:sound", "", Origin::Menu),
                    _ => {}
                }
                return;
            }
            Purpose::Taskbar | Purpose::StartPower if self.workspace_menu_command(id) => return,
            _ => {}
        }
        match id {
            RUN => self.open_run(None, None),
            FILE_EXPLORER => self.launch_simple("explorer.exe", "", Origin::Menu),
            TASK_MANAGER => {
                // wexplorer's Task Manager next to this exe, else Windows' own.
                let ours = std::env::current_exe().ok().map(|p| p.with_file_name("wex-taskmgr.exe")).filter(|p| p.exists());
                let target = ours.map(|p| p.to_string_lossy().into_owned()).unwrap_or_else(|| "taskmgr.exe".into());
                self.launch_simple(&target, "", Origin::Menu)
            }
            SETTINGS => {
                self.open_settings(None);
            }
            PERSONALIZE => self.launch_simple("ms-settings:personalization-background", "", Origin::Menu),
            TERMINAL => self.launch_simple(&super::launch::terminal(), "", Origin::Menu),
            EDIT_CONFIG => self.edit_config(),
            RELOAD_CONFIG => self.reload_config(),
            WEATHER_REFRESH => self.refresh_weather(),
            NEXT_BACKGROUND => self.next_slide(),
            REFRESH => {
                if let Some(d) = &mut self.desktop {
                    d.reload_wallpaper_forced(&self.cfg);
                }
                self.glass_key.clear();
                self.reload_glass();
                self.resync_windows();
                self.desk_rescan();
            }
            RESTART_SHELL => self.request_restart(),
            EXIT_SHELL => self.request_exit(true),
            SIGN_OUT => self.power(Power::SignOut),
            LOCK => self.power(Power::Lock),
            ACCOUNT_SETTINGS => self.launch_simple("ms-settings:yourinfo", "", Origin::Menu),
            X_APPS => self.launch_simple("ms-settings:appsfeatures", "", Origin::Menu),
            X_POWER_OPTIONS => self.launch_simple("ms-settings:powersleep", "", Origin::Menu),
            X_EVENT_VIEWER => self.launch_simple("eventvwr.msc", "", Origin::Menu),
            X_SYSTEM => self.launch_simple("ms-settings:about", "", Origin::Menu),
            X_DEVICE_MANAGER => self.launch_simple("devmgmt.msc", "", Origin::Menu),
            X_NETWORK => self.launch_simple("ms-settings:network", "", Origin::Menu),
            X_DISK_MANAGEMENT => self.launch_simple("diskmgmt.msc", "", Origin::Menu),
            X_COMPUTER_MANAGEMENT => self.launch_simple("compmgmt.msc", "", Origin::Menu),
            X_TERMINAL_ADMIN => {
                let mut req = super::launch::request(&super::launch::terminal(), "", Origin::Menu);
                req.elevate = true;
                self.launch(req);
            }
            X_SEARCH => self.show_start(true),
            REBOOT => self.power(Power::Restart),
            SHUTDOWN => self.power(Power::Shutdown),
            SHOW_DESKTOP => self.toggle_show_desktop(),
            n if (PINNED_BASE..OVERFLOW_BASE).contains(&n) => self.launch_pinned((n - PINNED_BASE) as usize),
            n if (WIDGET_BASE..WIDGET_BASE + 1000).contains(&n) => self.widget_menu_command(wex_core::board::Where::Desktop, None, n),
            _ => {}
        }
    }
}

fn window_command(id: u32, hwnd: HWND) {
    use ids::*;
    match id {
        WIN_RESTORE => sysactions::restore(hwnd),
        WIN_MINIMIZE => sysactions::minimize(hwnd),
        WIN_MAXIMIZE => sysactions::maximize(hwnd),
        WIN_CLOSE => sysactions::close(hwnd),
        _ => {}
    }
}

fn cursor_pos() -> (i32, i32) {
    let mut p = POINT::default();
    unsafe {
        let _ = GetCursorPos(&mut p);
    }
    (p.x, p.y)
}

impl Shell {
    /// A menu's (or submenu's) accessibility tree.
    pub fn menu_a11y(&mut self, hwnd: HWND) -> Option<wex_core::a11y::Tree> {
        use wex_core::a11y::{Node, Role, Tree};
        let level = self.popup_level(hwnd)?;
        let m = self.popup_at(level)?;
        let s = m.surface.scale();
        let mut t = Tree::new(Role::Menu, if level == 0 { tr("Menu") } else { tr("Submenu") }, m.rect);
        let hovered = m.view.hovered();
        for (i, item) in m.view.items.iter().enumerate() {
            let Some(r) = m.view.item_rect(i) else { continue };
            let rect = super::a11y::to_px(m.rect, s, r);
            let node = match item {
                MenuItem::Separator => continue,
                MenuItem::Header(text) => Node::item(i as u32 + 1, Role::Header, text.clone(), rect),
                MenuItem::Action { enabled, checked, hint, .. } => {
                    let n =
                        Node::item(i as u32 + 1, Role::MenuItem, item.display_label(), rect).disabled(!enabled).with_shortcut(hint.clone());
                    if *checked {
                        n.with_toggle(true)
                    } else {
                        n
                    }
                }
                MenuItem::Submenu { enabled, .. } => Node::item(i as u32 + 1, Role::MenuItem, item.display_label(), rect)
                    .disabled(!enabled)
                    .with_expanded(m.view.open_child == Some(i)),
            };
            t.add(0, node.with_focus(hovered == Some(i)));
        }
        Some(t)
    }

    pub fn menu_a11y_act(&mut self, hwnd: HWND, node: u32, action: wex_core::a11y::Action) {
        use wex_core::a11y::Action;
        let Some(level) = self.popup_level(hwnd) else { return };
        let i = (node as usize).wrapping_sub(1);
        let Some(item) = self.popup_at(level).and_then(|m| m.view.items.get(i)).cloned() else { return };
        match (action, &item) {
            (Action::Invoke | Action::Toggle | Action::Select, MenuItem::Action { id, enabled: true, .. }) => {
                self.apply_menu_input(MenuInput::Choose(*id), level, true)
            }
            (Action::Invoke | Action::Expand, MenuItem::Submenu { enabled: true, .. }) => {
                self.apply_menu_input(MenuInput::Open(i), level, true)
            }
            (Action::Collapse, MenuItem::Submenu { .. }) => self.close_submenus_below(level),
            (Action::Focus, _) => {
                if let Some(m) = self.popup_at_mut(level) {
                    m.view.set_hover(Some(i));
                    shell::invalidate(m.hwnd);
                }
            }
            _ => {}
        }
    }
}
