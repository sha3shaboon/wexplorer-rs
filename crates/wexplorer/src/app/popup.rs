//! Popup menus: the window that hosts a [`MenuView`], and what each command does.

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
use super::shell::{self, Shell, CLASS_MENU};
use super::sysactions::{self, Power};
use super::{log, tracker};

/// Menu command ids.
pub mod ids {
    pub const RUN: u32 = 1;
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
    pub const WIN_RESTORE: u32 = 20;
    pub const WIN_MINIMIZE: u32 = 21;
    pub const WIN_MAXIMIZE: u32 = 22;
    pub const WIN_CLOSE: u32 = 23;
    pub const GROUP_NEW: u32 = 30;
    pub const GROUP_CLOSE_ALL: u32 = 31;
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
    /// Keyboard layouts (HKL values).
    Language(Vec<isize>),
    Volume,
    /// Right-click menu of an app in Start, by catalog id.
    StartApp(String),
    /// Start's power button or user picture.
    StartPower,
}

impl Purpose {
    /// Menus opened from Start, which stays open behind them.
    pub fn opened_from_start(&self) -> bool {
        matches!(self, Purpose::StartApp(_) | Purpose::StartPower)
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
}

pub struct Popup {
    pub hwnd: HWND,
    surface: Surface,
    view: MenuView,
    pub purpose: Purpose,
    tracking_mouse: bool,
}

impl Shell {
    pub fn show_menu(&mut self, purpose: Purpose, items: Vec<MenuItem>, anchor: (i32, i32), kind: AnchorKind) {
        self.close_menu();
        let view = MenuView::new(&self.gfx, items, &self.cfg.theme);
        let mon = window::monitor_info(unsafe { MonitorFromPoint(POINT { x: anchor.0, y: anchor.1 }, MONITOR_DEFAULTTONEAREST) });
        let Some(mon) = mon else { return };
        let scale = mon.dpi as f32 / 96.0;
        let (w, h) = view.size();
        let (w, h) = ((w * scale).ceil(), (h * scale).ceil());
        let work = mon.work;
        let area = wex_core::Rect::new(work.left as f32, work.top as f32, work.width() as f32, work.height() as f32);
        let gap = (4.0 * scale).round();
        let at = match kind {
            AnchorKind::Above => Point::new(anchor.0 as f32, (anchor.1 as f32 - h - gap).max(area.y)),
            AnchorKind::Below => Point::new(anchor.0 as f32, anchor.1 as f32 + gap),
            AnchorKind::AtPoint => Point::new(anchor.0 as f32, anchor.1 as f32),
        };
        let pos = place_popup(at, w, h, area);
        let rect = PxRect::new(pos.x as i32, pos.y as i32, (pos.x + w) as i32, (pos.y + h) as i32);
        let hwnd = match window::create_window(&CreateSpec {
            class: CLASS_MENU,
            title: "",
            style: WS_POPUP,
            ex_style: WS_EX_TOOLWINDOW | WS_EX_TOPMOST | WS_EX_NOREDIRECTIONBITMAP,
            rect,
            owner: None,
        }) {
            Ok(h) => h,
            Err(e) => {
                log::error(&format!("menu window: {e}"));
                return;
            }
        };
        let surface = match Surface::new(&self.gfx, hwnd, rect.width() as u32, rect.height() as u32, mon.dpi) {
            Ok(s) => s,
            Err(e) => {
                log::error(&format!("menu surface: {e}"));
                unsafe {
                    let _ = DestroyWindow(hwnd);
                }
                return;
            }
        };
        backdrop::round_corners(hwnd, false);
        backdrop::apply(hwnd, self.cfg.taskbar.backdrop, self.cfg.theme.menu_background);
        self.menu = Some(Popup { hwnd, surface, view, purpose, tracking_mouse: false });
        // Draw the first frame before showing, so it never flashes empty.
        self.paint_menu();
        unsafe {
            let _ = ShowWindow(hwnd, SW_SHOW);
            let _ = SetForegroundWindow(hwnd);
            let _ = SetFocus(Some(hwnd));
        }
    }

    /// Close the open menu. Returns true if one was open.
    pub fn close_menu(&mut self) -> bool {
        self.menu_deactivated_to = None;
        match self.menu.take() {
            Some(m) => {
                unsafe {
                    let _ = DestroyWindow(m.hwnd);
                }
                true
            }
            None => false,
        }
    }

    pub fn menu_is_open(&self) -> bool {
        self.menu.is_some()
    }

    /// Screen position of the centre of item `index` of the open menu.
    pub fn menu_item_screen_center(&self, index: usize) -> Option<(i32, i32)> {
        let m = self.menu.as_ref()?;
        let r = m.view.item_rect(index)?;
        let s = m.surface.scale();
        let wr = window::window_rect(m.hwnd);
        Some((wr.left + ((r.x + r.w / 2.0) * s) as i32, wr.top + ((r.y + r.h / 2.0) * s) as i32))
    }

    fn paint_menu(&mut self) {
        let Some(m) = &mut self.menu else { return };
        shell::validate_paint(m.hwnd);
        let theme = &self.cfg.theme;
        let view = &m.view;
        if let Err(e) = m.surface.draw(|p| view.paint(p, theme)) {
            self.render_failed("menu", &e);
        }
    }

    pub fn menu_message(&mut self, hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> Option<LRESULT> {
        if self.menu.as_ref().map(|m| m.hwnd) != Some(hwnd) {
            return None;
        }
        let scale = self.menu.as_ref().map(|m| m.surface.scale()).unwrap_or(1.0);
        let pt = || Point::new(x_of(lp) as f32 / scale, y_of(lp) as f32 / scale);
        let input = match msg {
            WM_PAINT => {
                self.paint_menu();
                return Some(LRESULT(0));
            }
            WM_MOUSEMOVE => {
                let m = self.menu.as_mut()?;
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
                m.view.mouse_move(pt())
            }
            WM_MOUSELEAVE => {
                let m = self.menu.as_mut()?;
                m.tracking_mouse = false;
                m.view.mouse_leave()
            }
            WM_LBUTTONUP | WM_RBUTTONUP => self.menu.as_ref()?.view.click(pt()),
            WM_KEYDOWN | WM_SYSKEYDOWN => self.menu.as_mut()?.view.key(VIRTUAL_KEY(wp.0 as u16)),
            WM_CHAR | WM_SYSCHAR => match char::from_u32(wp.0 as u32) {
                Some(c) if !c.is_control() => self.menu.as_mut()?.view.char(c),
                _ => MenuInput::None,
            },
            WM_ACTIVATE if loword(wp) == WA_INACTIVE => {
                self.menu_deactivated_to = Some(HWND(lp.0 as *mut _));
                MenuInput::Close
            }
            _ => return None,
        };
        self.apply_menu_input(input);
        Some(LRESULT(0))
    }

    pub fn apply_menu_input(&mut self, input: MenuInput) {
        match input {
            MenuInput::None => {}
            MenuInput::Redraw => {
                if let Some(m) = &self.menu {
                    shell::invalidate(m.hwnd);
                }
            }
            MenuInput::Close => {
                let from_start = self.menu.as_ref().is_some_and(|m| m.purpose.opened_from_start());
                self.close_menu();
                if from_start {
                    let to = self.menu_deactivated_to.take();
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

    fn menu_command(&mut self, purpose: Purpose, id: u32) {
        use ids::*;
        log::info(&format!("menu {purpose:?} -> {id}"));
        match &purpose {
            Purpose::Group(g) => {
                match (id, g.windows.as_slice()) {
                    (GROUP_NEW, _) => self.launch_new_instance(g),
                    (GROUP_CLOSE_ALL, wins) => wins.iter().for_each(|w| sysactions::close(tracker::hwnd_of(*w))),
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
            Purpose::Volume => {
                match id {
                    VOL_MUTE => self.toggle_mute(),
                    VOL_MIXER => self.launch_simple("sndvol.exe", "", Origin::Menu),
                    SOUND_SETTINGS => self.launch_simple("ms-settings:sound", "", Origin::Menu),
                    _ => {}
                }
                return;
            }
            _ => {}
        }
        match id {
            RUN => self.open_run(None, None),
            FILE_EXPLORER => self.launch_simple("explorer.exe", "", Origin::Menu),
            TASK_MANAGER => self.launch_simple("taskmgr.exe", "", Origin::Menu),
            SETTINGS => self.launch_simple("ms-settings:", "", Origin::Menu),
            PERSONALIZE => self.launch_simple("ms-settings:personalization-background", "", Origin::Menu),
            TERMINAL => self.launch_simple(&super::launch::terminal(), "", Origin::Menu),
            EDIT_CONFIG => self.edit_config(),
            RELOAD_CONFIG => self.reload_config(),
            REFRESH => {
                if let Some(d) = &mut self.desktop {
                    d.reload_wallpaper(&self.cfg);
                }
                self.resync_windows();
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
                super::launch::spawn(req, self.controller);
            }
            X_SEARCH => self.show_start(true),
            REBOOT => self.power(Power::Restart),
            SHUTDOWN => self.power(Power::Shutdown),
            SHOW_DESKTOP => self.toggle_show_desktop(),
            n if (PINNED_BASE..OVERFLOW_BASE).contains(&n) => self.launch_pinned((n - PINNED_BASE) as usize),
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
