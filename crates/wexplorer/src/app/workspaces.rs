//! Workspaces (M21): the open apps, where each window is on which
//! monitor, and the Files folders, saved under a name; opening one starts
//! what isn't running and puts every window back in its place.

use std::collections::HashSet;
use std::path::PathBuf;
use std::time::{Duration, Instant};

use windows::Win32::Foundation::{HWND, RECT};
use windows::Win32::Graphics::Gdi::{GetMonitorInfoW, MonitorFromRect, MonitorFromWindow, MONITORINFOEXW, MONITOR_DEFAULTTONEAREST};
use windows::Win32::UI::WindowsAndMessaging::*;

use wex_core::i18n::{tr, tr_fmt};
use wex_core::menu::MenuItem;
use wex_core::utilities::{self, Running, Screen, Show, Step, Workspace, Workspaces, WsWindow};

use super::launch::{self, Origin};
use super::log;
use super::osd::OsdKind;
use super::shell::Shell;
use super::tracker;

/// Placing the windows of apps a workspace started (on the controller).
pub const TIMER_WORKSPACE: usize = 41;
/// How long to wait for a started app's window.
const WAIT: Duration = Duration::from_secs(25);

/// The app name Files windows are saved under.
const FILES: &str = "wexplorer:files";

/// Menu ids: open one, save, delete one.
pub const MENU_OPEN: u32 = 9100;
pub const MENU_SAVE: u32 = 9090;
pub const MENU_DELETE: u32 = 9300;

/// A saved window whose app was started: placed when its window appears.
#[derive(Debug, Clone)]
pub struct Pending {
    pub window: WsWindow,
    pub until: Instant,
    /// Placed once, at this time: placed again a moment later, as apps
    /// often move their own window as they finish starting.
    pub placed: Option<(HWND, Instant)>,
}

/// Restoring under way.
#[derive(Debug, Default)]
pub struct Restoring {
    pub name: String,
    pub pending: Vec<Pending>,
    /// Windows that were open before, or have been placed: not taken.
    pub taken: HashSet<isize>,
}

fn monitor_name(mon: windows::Win32::Graphics::Gdi::HMONITOR) -> String {
    let mut mi = MONITORINFOEXW::default();
    mi.monitorInfo.cbSize = std::mem::size_of::<MONITORINFOEXW>() as u32;
    unsafe {
        if GetMonitorInfoW(mon, &mut mi as *mut _ as *mut _).as_bool() {
            let n = mi.szDevice.iter().position(|&c| c == 0).unwrap_or(mi.szDevice.len());
            return String::from_utf16_lossy(&mi.szDevice[..n]);
        }
    }
    String::new()
}

fn screens() -> Vec<Screen> {
    wex_win::window::all_monitors()
        .into_iter()
        .map(|m| Screen {
            name: monitor_name(m.handle),
            work: [m.work.left, m.work.top, m.work.width(), m.work.height()],
            primary: m.primary,
        })
        .collect()
}

fn window_rect(hwnd: HWND) -> RECT {
    let mut r = RECT::default();
    unsafe {
        let _ = GetWindowRect(hwnd, &mut r);
    }
    r
}

/// A window as a workspace keeps it: its normal place in screen pixels,
/// how it is shown, and the monitor it is on.
fn capture(hwnd: HWND, app: String, args: String, title: String) -> Option<WsWindow> {
    let mut wp = WINDOWPLACEMENT { length: std::mem::size_of::<WINDOWPLACEMENT>() as u32, ..Default::default() };
    unsafe { GetWindowPlacement(hwnd, &mut wp).ok()? };
    let show = if wp.showCmd == SW_SHOWMAXIMIZED.0 as u32 {
        Show::Maximized
    } else if wp.showCmd == SW_SHOWMINIMIZED.0 as u32 || unsafe { IsIconic(hwnd) }.as_bool() {
        Show::Minimized
    } else {
        Show::Normal
    };
    // A normal window's own rectangle; else its normal place, which
    // Windows keeps relative to its monitor's work area.
    let normal = wp.rcNormalPosition;
    let mon = match show {
        Show::Normal => unsafe { MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST) },
        _ => unsafe { MonitorFromRect(&normal, MONITOR_DEFAULTTONEAREST) },
    };
    let info = wex_win::window::monitor_info(mon)?;
    let rect = match show {
        Show::Normal => window_rect(hwnd),
        _ => {
            let (dx, dy) = (info.work.left - info.bounds.left, info.work.top - info.bounds.top);
            RECT { left: normal.left + dx, top: normal.top + dy, right: normal.right + dx, bottom: normal.bottom + dy }
        }
    };
    Some(WsWindow {
        app,
        args,
        title,
        monitor: monitor_name(mon),
        work: [info.work.left, info.work.top, info.work.width(), info.work.height()],
        rect: [rect.left, rect.top, rect.right - rect.left, rect.bottom - rect.top],
        show,
    })
}

/// Put `hwnd` where `w` says, on the monitors there are now.
fn place(hwnd: HWND, w: &WsWindow, screens: &[Screen]) {
    let [x, y, cw, ch] = utilities::place(w, screens);
    unsafe {
        if IsIconic(hwnd).as_bool() || IsZoomed(hwnd).as_bool() {
            let _ = ShowWindow(hwnd, SW_RESTORE);
        }
        let _ = SetWindowPos(hwnd, None, x, y, cw, ch, SWP_NOZORDER | SWP_NOACTIVATE);
        match w.show {
            Show::Maximized => {
                let _ = ShowWindow(hwnd, SW_MAXIMIZE);
            }
            Show::Minimized => {
                let _ = ShowWindow(hwnd, SW_MINIMIZE);
            }
            Show::Normal => {}
        }
    }
}

impl Shell {
    fn workspaces_file(&self) -> PathBuf {
        match &self.opts.selftest {
            Some(dir) => dir.join("workspaces.toml"),
            None => super::paths::config_dir().join("workspaces.toml"),
        }
    }

    pub fn load_workspaces(&self) -> Workspaces {
        Workspaces::from_toml(&std::fs::read_to_string(self.workspaces_file()).unwrap_or_default())
    }

    fn store_workspaces(&self, all: &Workspaces) {
        let path = self.workspaces_file();
        if let Some(d) = path.parent() {
            let _ = std::fs::create_dir_all(d);
        }
        if let Err(e) = std::fs::write(&path, all.to_toml()) {
            log::warn(&format!("workspaces: can't save {}: {e}", path.display()));
        }
    }

    pub fn workspace_names(&self) -> Vec<String> {
        self.load_workspaces().list.into_iter().map(|w| w.name).collect()
    }

    /// The app a window is saved as: its Store app id, else its exe.
    fn app_of(&self, hwnd: HWND) -> Option<String> {
        let id = super::apps::window_identity(hwnd);
        id.aumid.filter(|a| a.contains('!')).or(id.exe)
    }

    /// The windows open now, as workspaces see them: (window, app, title).
    fn open_windows(&self) -> Vec<(HWND, String, String)> {
        let mut out: Vec<(HWND, String, String)> = tracker::enumerate(self.own_pid)
            .into_iter()
            .filter_map(|h| {
                let app = self.app_of(h)?;
                Some((h, app, tracker::title(h)))
            })
            .collect();
        for f in &self.folders {
            out.push((f.hwnd, FILES.into(), f.tab().loc.clone()));
        }
        out
    }

    /// Save the open windows as workspace `name` (a new name when empty).
    pub fn save_workspace(&mut self, name: &str) -> Option<Workspace> {
        let mut all = self.load_workspaces();
        let name = if name.trim().is_empty() { all.new_name() } else { name.trim().to_owned() };
        let windows: Vec<WsWindow> = self
            .open_windows()
            .into_iter()
            .filter_map(|(h, app, title)| {
                let args = if app == FILES { title.clone() } else { String::new() };
                capture(h, app, args, title)
            })
            .collect();
        let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0);
        let ws = Workspace { name: name.clone(), windows, saved: now };
        log::info(&format!("workspaces: saved {name:?} with {} windows", ws.windows.len()));
        all.put(ws.clone());
        self.store_workspaces(&all);
        let n = ws.windows.len();
        self.show_osd(OsdKind::Note(
            wex_core::symbols::WORKSPACES,
            if n == 1 {
                tr_fmt("Saved \u{201C}{name}\u{201D} (1 window)", &[("name", &name)])
            } else {
                tr_fmt("Saved \u{201C}{name}\u{201D} ({n} windows)", &[("name", &name), ("n", &n)])
            },
        ));
        Some(ws)
    }

    pub fn delete_workspace(&mut self, name: &str) {
        let mut all = self.load_workspaces();
        if all.remove(name) {
            self.store_workspaces(&all);
            log::info(&format!("workspaces: deleted {name:?}"));
        }
    }

    /// Put workspace `name` back: move what runs, start the rest.
    pub fn open_workspace(&mut self, name: &str) -> bool {
        let all = self.load_workspaces();
        let Some(ws) = all.find(name).map(|i| all.list[i].clone()) else {
            log::warn(&format!("workspaces: no workspace called {name:?}"));
            return false;
        };
        let open = self.open_windows();
        let running: Vec<Running> = open.iter().map(|(_, a, t)| Running { app: a.clone(), title: t.clone() }).collect();
        let steps = utilities::plan(&ws, &running);
        let screens = screens();
        let mut restoring = Restoring { name: ws.name.clone(), ..Default::default() };
        restoring.taken.extend(open.iter().map(|(h, ..)| h.0 as isize));
        let (mut moved, mut started) = (0, 0);
        for step in steps {
            match step {
                Step::Move { saved, running } => {
                    place(open[running].0, &ws.windows[saved], &screens);
                    moved += 1;
                }
                Step::Launch { saved } => {
                    let w = &ws.windows[saved];
                    if w.app == FILES {
                        if let Some(h) = self.open_folder_window(&w.args) {
                            place(h, w, &screens);
                            restoring.taken.insert(h.0 as isize);
                        }
                    } else if w.app.contains('!') && !w.app.contains('\\') {
                        launch::shell_open(&format!("shell:AppsFolder\\{}", w.app));
                        restoring.pending.push(Pending { window: w.clone(), until: Instant::now() + WAIT, placed: None });
                    } else {
                        launch::spawn(launch::request(&w.app, &w.args, Origin::Menu), self.controller);
                        restoring.pending.push(Pending { window: w.clone(), until: Instant::now() + WAIT, placed: None });
                    }
                    started += 1;
                }
            }
        }
        log::info(&format!("workspaces: opening {:?}: {moved} moved, {started} started", ws.name));
        self.show_osd(OsdKind::Note(wex_core::symbols::WORKSPACES, format!("\u{201C}{}\u{201D}", ws.name)));
        if !restoring.pending.is_empty() {
            unsafe {
                let _ = SetTimer(Some(self.controller), TIMER_WORKSPACE, 300, None);
            }
        }
        self.restoring = Some(restoring);
        true
    }

    /// Place the windows of the apps a workspace started, as they appear.
    pub fn workspace_timer(&mut self) {
        let Some(mut r) = self.restoring.take() else {
            unsafe {
                let _ = KillTimer(Some(self.controller), TIMER_WORKSPACE);
            }
            return;
        };
        let now = Instant::now();
        let screens = screens();
        let open = self.open_windows();
        for p in r.pending.iter_mut() {
            match p.placed {
                Some((h, at)) => {
                    if now.duration_since(at) > Duration::from_millis(900) {
                        place(h, &p.window, &screens);
                        p.until = now;
                    }
                }
                None => {
                    let found = open.iter().find(|(h, app, _)| {
                        !r.taken.contains(&(h.0 as isize))
                            && utilities::same_app(app, &p.window.app)
                            && unsafe { IsWindowVisible(*h) }.as_bool()
                    });
                    if let Some((h, ..)) = found {
                        place(*h, &p.window, &screens);
                        r.taken.insert(h.0 as isize);
                        p.placed = Some((*h, now));
                        p.until = now + Duration::from_secs(2);
                    }
                }
            }
        }
        let before = r.pending.len();
        r.pending.retain(|p| p.until > now);
        if before != r.pending.len() {
            log::info(&format!("workspaces: {:?}: {} still to place", r.name, r.pending.len()));
        }
        if r.pending.is_empty() {
            unsafe {
                let _ = KillTimer(Some(self.controller), TIMER_WORKSPACE);
            }
        }
        self.restoring = Some(r);
    }

    /// The Workspaces submenu: each saved one, Save, and Delete.
    pub fn workspace_menu(&self) -> MenuItem {
        let names = self.workspace_names();
        let mut items: Vec<MenuItem> = names.iter().enumerate().map(|(i, n)| MenuItem::action(MENU_OPEN + i as u32, n.clone())).collect();
        if !items.is_empty() {
            items.push(MenuItem::Separator);
        }
        items.push(MenuItem::action(MENU_SAVE, tr("&Save the open windows")));
        if !names.is_empty() {
            let del: Vec<MenuItem> = names.iter().enumerate().map(|(i, n)| MenuItem::action(MENU_DELETE + i as u32, n.clone())).collect();
            items.push(MenuItem::submenu(tr("&Delete"), del));
        }
        MenuItem::submenu(tr("&Workspaces"), items)
    }

    /// A choice from the Workspaces submenu; false when `id` isn't one.
    pub fn workspace_menu_command(&mut self, id: u32) -> bool {
        let names = self.workspace_names();
        match id {
            MENU_SAVE => {
                self.save_workspace("");
            }
            i if (MENU_OPEN..MENU_OPEN + 100).contains(&i) => {
                if let Some(n) = names.get((i - MENU_OPEN) as usize) {
                    self.open_workspace(&n.clone());
                }
            }
            i if (MENU_DELETE..MENU_DELETE + 100).contains(&i) => {
                if let Some(n) = names.get((i - MENU_DELETE) as usize) {
                    self.delete_workspace(&n.clone());
                }
            }
            _ => return false,
        }
        true
    }
}
