//! Automated end-to-end test, run on a real Windows desktop (CI kills
//! explorer.exe first, so this exercises true shell mode).
//!
//! It drives the shell through the same code paths as mouse clicks and key
//! presses, checks the effects with Win32 queries, saves screenshots, and
//! writes `report.json`. The process exit code is 0 only if every check passed.

use std::path::PathBuf;
use std::time::{Duration, Instant};

use windows::core::w;
use windows::Win32::Foundation::{FILETIME, LPARAM, WPARAM};
use windows::Win32::System::ProcessStatus::{GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS};
use windows::Win32::System::Registry::{HKEY_CURRENT_USER, KEY_READ};
use windows::Win32::System::Threading::{GetCurrentProcess, GetProcessTimes};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    SendInput, INPUT, INPUT_0, INPUT_KEYBOARD, INPUT_MOUSE, KEYBDINPUT, KEYEVENTF_KEYUP, KEYEVENTF_UNICODE, MOUSEEVENTF_LEFTDOWN,
    MOUSEEVENTF_LEFTUP, MOUSEEVENTF_RIGHTDOWN, MOUSEEVENTF_RIGHTUP, MOUSEINPUT, MOUSE_EVENT_FLAGS, VIRTUAL_KEY, VK_ESCAPE,
};
use windows::Win32::UI::WindowsAndMessaging::{
    GetForegroundWindow, IsWindowVisible, KillTimer, PostMessageW, SendMessageTimeoutW, SetCursorPos, HWND_BROADCAST, SMTO_ABORTIFHUNG,
    WM_CLOSE, WM_SETTINGCHANGE,
};

use wex_core::config::{Indicator, DEFAULT_CONFIG_TOML};
use wex_core::taskbar::{group_of, WindowId};
use wex_win::capture;
use wex_win::icons::window_exe;
use wex_win::window;

use super::launch::{self, Origin, Outcome};
use super::popup::Purpose;
use super::shell::{Mode, Shell, TIMER_SELFTEST};
use super::testclient::{TRAY_TIP, TRAY_TIP_SELECTED};
use super::trayhost::hwnd_from_u32;
use super::{log, reg, startup, sysactions, tracker};

struct Check {
    name: String,
    ok: bool,
    detail: String,
}

pub struct SelfTest {
    dir: PathBuf,
    step: u32,
    step_started: Instant,
    checks: Vec<Check>,
    launch_errors: Vec<String>,
    notepads: Vec<WindowId>,
    cpu_mark: Option<(Instant, u64)>,
    screenshots: Vec<String>,
    /// Buttons on the taskbar before the test opened any window.
    buttons_before: usize,
    /// The window the window-list step picks.
    list_target: Option<WindowId>,
    /// Stand-in app processes (killed at the end if still running).
    clients: Vec<std::process::Child>,
    /// The stand-in app window under test (tray icon owner or appbar).
    client_hwnd: u32,
}

fn cpu_time_100ns() -> u64 {
    let (mut c, mut e, mut k, mut u) = (FILETIME::default(), FILETIME::default(), FILETIME::default(), FILETIME::default());
    unsafe {
        let _ = GetProcessTimes(GetCurrentProcess(), &mut c, &mut e, &mut k, &mut u);
    }
    let f = |t: FILETIME| ((t.dwHighDateTime as u64) << 32) | t.dwLowDateTime as u64;
    f(k) + f(u)
}

fn working_set_mb() -> f64 {
    let mut pmc = PROCESS_MEMORY_COUNTERS { cb: std::mem::size_of::<PROCESS_MEMORY_COUNTERS>() as u32, ..Default::default() };
    unsafe {
        let _ = GetProcessMemoryInfo(GetCurrentProcess(), &mut pmc, pmc.cb);
    }
    pmc.WorkingSetSize as f64 / (1024.0 * 1024.0)
}

fn json_str(s: &str) -> String {
    let mut out = String::from("\"");
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 => out.push_str(&format!("\\u{:04x}", c as u32)),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

impl SelfTest {
    pub fn new(dir: PathBuf) -> Self {
        Self {
            dir,
            step: 0,
            step_started: Instant::now(),
            checks: Vec::new(),
            launch_errors: Vec::new(),
            notepads: Vec::new(),
            cpu_mark: None,
            screenshots: Vec::new(),
            buttons_before: 0,
            list_target: None,
            clients: Vec::new(),
            client_hwnd: 0,
        }
    }

    pub fn launched(&mut self, outcome: &Outcome) {
        if let Some(e) = &outcome.error {
            self.launch_errors.push(format!("{}: {e}", outcome.request.display));
        }
    }

    fn check(&mut self, name: &str, ok: bool, detail: impl Into<String>) {
        let detail = detail.into();
        log::info(&format!("selftest check {name}: {} {detail}", if ok { "PASS" } else { "FAIL" }));
        self.checks.push(Check { name: name.to_owned(), ok, detail });
    }

    fn next(&mut self) {
        self.step += 1;
        self.step_started = Instant::now();
    }

    fn goto(&mut self, step: u32) {
        self.step = step;
        self.step_started = Instant::now();
    }

    fn waited(&self, ms: u64) -> bool {
        self.step_started.elapsed() >= Duration::from_millis(ms)
    }

    fn shot(&mut self, sh: &Shell, name: &str) {
        let file = format!("{name}.png");
        let path = self.dir.join(&file);
        match capture::capture_png(&sh.gfx, window::virtual_screen(), &path.display().to_string()) {
            Ok(()) => self.screenshots.push(file),
            Err(e) => log::warn(&format!("screenshot {name} failed: {e}")),
        }
    }

    fn find_notepads(sh: &Shell) -> Vec<WindowId> {
        sh.model
            .items()
            .iter()
            .filter(|i| window_exe(tracker::hwnd_of(i.id)).is_some_and(|e| e.to_ascii_lowercase().ends_with("notepad.exe")))
            .map(|i| i.id)
            .collect()
    }

    /// Click a window's taskbar button with the real mouse, like a user.
    fn click_button(sh: &Shell, id: WindowId) -> bool {
        match sh.button_screen_rect(id) {
            Some(r) => {
                click_at((r.left + r.right) / 2, (r.top + r.bottom) / 2);
                true
            }
            None => false,
        }
    }

    fn start_client(&mut self, kind: &str) {
        let exe = std::env::current_exe().unwrap_or_default();
        match std::process::Command::new(exe).arg("--test-client").arg(kind).arg(&self.dir).spawn() {
            Ok(c) => self.clients.push(c),
            Err(e) => log::warn(&format!("test client {kind}: {e}")),
        }
    }

    fn client_log(&self, kind: &str) -> String {
        std::fs::read_to_string(self.dir.join(format!("{kind}-client.txt"))).unwrap_or_default()
    }

    /// Model index of the test client's tray icon.
    fn test_icon(sh: &Shell) -> Option<usize> {
        sh.tray.model.icons().iter().position(|i| i.tip == TRAY_TIP || i.tip == TRAY_TIP_SELECTED)
    }

    fn click_launcher(sh: &Shell) {
        let Some(l) = sh.taskbar.last_layout.as_ref() else { return };
        let s = sh.taskbar.scale();
        let (cx, cy) = (l.launcher.x + l.launcher.w / 2.0, l.launcher.y + l.launcher.h / 2.0);
        click_at(sh.taskbar.rect.left + (cx * s) as i32, sh.taskbar.rect.top + (cy * s) as i32);
    }

    fn write_report(&self, sh: &Shell, idle_cpu_pct: f64) -> bool {
        let passed = self.checks.iter().all(|c| c.ok);
        let avg_paint = if sh.stats.paints > 0 { sh.stats.paint_total_ms / sh.stats.paints as f64 } else { 0.0 };
        let checks: Vec<String> = self
            .checks
            .iter()
            .map(|c| format!("    {{\"name\": {}, \"ok\": {}, \"detail\": {}}}", json_str(&c.name), c.ok, json_str(&c.detail)))
            .collect();
        let shots: Vec<String> = self.screenshots.iter().map(|s| json_str(s)).collect();
        let report = format!(
            "{{\n  \"passed\": {passed},\n  \"mode\": {},\n  \"shell_claimed\": {},\n  \"renderer\": {},\n  \"checks\": [\n{}\n  ],\n  \"perf\": {{\n    \"first_frame_ms\": {:.1},\n    \"paints\": {},\n    \"paint_avg_ms\": {:.2},\n    \"paint_max_ms\": {:.2},\n    \"idle_cpu_percent\": {:.3},\n    \"working_set_mb\": {:.1}\n  }},\n  \"launch_errors\": [{}],\n  \"screenshots\": [{}]\n}}\n",
            json_str(if sh.mode == Mode::Shell { "shell" } else { "dev" }),
            sh.claimed,
            json_str(if sh.gfx.software { "warp" } else { "gpu" }),
            checks.join(",\n"),
            sh.stats.first_paint_ms.unwrap_or(-1.0),
            sh.stats.paints,
            avg_paint,
            sh.stats.paint_max_ms,
            idle_cpu_pct,
            working_set_mb(),
            self.launch_errors.iter().map(|e| json_str(e)).collect::<Vec<_>>().join(", "),
            shots.join(", "),
        );
        let _ = std::fs::write(self.dir.join("report.json"), report);
        passed
    }
}

/// Real input through the OS: the shell sees exactly what a user's click or
/// keystroke produces (hit testing, capture, foreground rights).
fn click_at(x: i32, y: i32) {
    unsafe {
        let _ = SetCursorPos(x, y);
    }
    let mouse = |flags| INPUT {
        r#type: INPUT_MOUSE,
        Anonymous: INPUT_0 { mi: MOUSEINPUT { dx: 0, dy: 0, mouseData: 0, dwFlags: flags, time: 0, dwExtraInfo: 0 } },
    };
    send(&[mouse(MOUSEEVENTF_LEFTDOWN), mouse(MOUSEEVENTF_LEFTUP)]);
}

fn key(vk: VIRTUAL_KEY) {
    let k = |up: bool| INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 {
            ki: KEYBDINPUT { wVk: vk, wScan: 0, dwFlags: if up { KEYEVENTF_KEYUP } else { Default::default() }, time: 0, dwExtraInfo: 0 },
        },
    };
    send(&[k(false), k(true)]);
}

fn type_text(text: &str) {
    let mut inputs = Vec::new();
    for unit in text.encode_utf16() {
        for up in [false, true] {
            inputs.push(INPUT {
                r#type: INPUT_KEYBOARD,
                Anonymous: INPUT_0 {
                    ki: KEYBDINPUT {
                        wVk: VIRTUAL_KEY(0),
                        wScan: unit,
                        dwFlags: if up { KEYEVENTF_UNICODE | KEYEVENTF_KEYUP } else { KEYEVENTF_UNICODE },
                        time: 0,
                        dwExtraInfo: 0,
                    },
                },
            });
        }
    }
    send(&inputs);
}

fn send(inputs: &[INPUT]) {
    let sent = unsafe { SendInput(inputs, std::mem::size_of::<INPUT>() as i32) };
    if sent as usize != inputs.len() {
        log::warn(&format!("SendInput sent {sent} of {} events", inputs.len()));
    }
}

fn center(r: wex_core::geom::PxRect) -> (i32, i32) {
    ((r.left + r.right) / 2, (r.top + r.bottom) / 2)
}

fn right_click_at(x: i32, y: i32) {
    mouse_click(x, y, MOUSEEVENTF_RIGHTDOWN, MOUSEEVENTF_RIGHTUP);
}

fn mouse_click(x: i32, y: i32, down: MOUSE_EVENT_FLAGS, up: MOUSE_EVENT_FLAGS) {
    unsafe {
        let _ = SetCursorPos(x, y);
    }
    let mouse = |flags| INPUT {
        r#type: INPUT_MOUSE,
        Anonymous: INPUT_0 { mi: MOUSEINPUT { dx: 0, dy: 0, mouseData: 0, dwFlags: flags, time: 0, dwExtraInfo: 0 } },
    };
    send(&[mouse(down), mouse(up)]);
}

/// Announce an environment change the way the System control panel does,
/// from another thread so our own windows get it through the message loop.
fn broadcast_environment_change() {
    std::thread::spawn(|| unsafe {
        let _ = SendMessageTimeoutW(
            HWND_BROADCAST,
            WM_SETTINGCHANGE,
            WPARAM(0),
            LPARAM(w!("Environment").as_ptr() as isize),
            SMTO_ABORTIFHUNG,
            5000,
            None,
        );
    });
}

const RUN_KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
const RUN_ONCE_KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\RunOnce";
const APPROVED_RUN_KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Explorer\StartupApproved\Run";
const ENV_KEY: &str = "Environment";
const ENV_VAR: &str = "WEX_SELFTEST_ENV";

fn startup_folder_file() -> Option<PathBuf> {
    let appdata = std::env::var_os("APPDATA")?;
    Some(PathBuf::from(appdata).join(r"Microsoft\Windows\Start Menu\Programs\Startup\WexSelftest.cmd"))
}

/// Startup entries that each leave a marker file in the test directory.
fn plant_startup_entries(dir: &std::path::Path) {
    let marker = |name: &str| format!("cmd.exe /d /c type nul > \"{}\"", dir.join(name).display());
    if let Some((k, _)) = reg::create(HKEY_CURRENT_USER, RUN_KEY, false) {
        k.set_string("WexSelftestRun", &marker("startup-run.txt"));
        k.set_string("WexSelftestDisabled", &marker("startup-disabled.txt"));
    }
    if let Some((k, _)) = reg::create(HKEY_CURRENT_USER, RUN_ONCE_KEY, false) {
        k.set_string("WexSelftestOnce", &marker("startup-once.txt"));
    }
    if let Some((k, _)) = reg::create(HKEY_CURRENT_USER, APPROVED_RUN_KEY, false) {
        // Turned off in Settings > Apps > Startup: an odd first byte.
        k.set_binary("WexSelftestDisabled", &[3, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0]);
    }
    if let Some(f) = startup_folder_file() {
        let _ = std::fs::write(f, format!("@type nul > \"{}\"\r\n", dir.join("startup-folder.txt").display()));
    }
}

fn remove_startup_entries() {
    for (path, names) in [
        (RUN_KEY, &["WexSelftestRun", "WexSelftestDisabled"][..]),
        (RUN_ONCE_KEY, &["WexSelftestOnce"][..]),
        (APPROVED_RUN_KEY, &["WexSelftestDisabled"][..]),
    ] {
        if let Some((k, _)) = reg::create(HKEY_CURRENT_USER, path, false) {
            for n in names {
                k.delete(n);
            }
        }
    }
    if let Some(f) = startup_folder_file() {
        let _ = std::fs::remove_file(f);
    }
}

fn set_user_env(value: Option<&str>) {
    if let Some((k, _)) = reg::create(HKEY_CURRENT_USER, ENV_KEY, false) {
        match value {
            Some(v) => {
                k.set_string(ENV_VAR, v);
            }
            None => {
                k.delete(ENV_VAR);
            }
        }
    }
}

// Steps. Each waits for its condition (or a timeout) and moves on.
const START: u32 = 0;
const ONE_WINDOW: u32 = 2;
const GROUPED: u32 = 6;
const LAUNCHER: u32 = 9;
const HOVER: u32 = 15;
const TRAY: u32 = 19;
const APPBAR: u32 = 25;
const STARTUP: u32 = 28;
const ENV: u32 = 30;
const CLEANUP: u32 = 33;

pub fn tick(sh: &mut Shell) {
    let Some(mut st) = sh.selftest.take() else { return };
    run_step(sh, &mut st);
    sh.selftest = Some(st);
}

fn run_step(sh: &mut Shell, st: &mut SelfTest) {
    match st.step {
        START if st.waited(1500) => {
            st.shot(sh, "01-startup");
            let tb = &sh.taskbar;
            let visible = unsafe { IsWindowVisible(tb.hwnd).as_bool() };
            let expected_h = (sh.cfg.taskbar.height * tb.scale()).round() as i32;
            st.check("taskbar_visible", visible, format!("rect {:?}", tb.rect));
            st.check("taskbar_height", tb.rect.height() == expected_h, format!("{} px, expected {expected_h}", tb.rect.height()));
            st.check("first_frame", sh.stats.first_paint_ms.is_some(), format!("{:?} ms", sh.stats.first_paint_ms));
            let probe = wex_win::gfx::TextStyle::new(&sh.cfg.theme.font_family, sh.cfg.theme.font_size);
            let (tw, th) = sh.gfx.measure("Run", &probe);
            st.check("text_measures", tw > 1.0 && th > 1.0, format!("\"Run\" is {tw:.1} x {th:.1} DIP"));
            let clock_w = tb.clock_width();
            let clock_box = tb.last_layout.as_ref().map(|l| l.clock.w).unwrap_or(0.0);
            st.check("clock_fits", clock_w > 1.0 && clock_box >= clock_w, format!("text {clock_w:.1} DIP in a {clock_box:.1} DIP box"));
            let kinds: Vec<Indicator> = tb.last_indicators.iter().map(|v| v.kind).collect();
            st.check(
                "indicators_shown",
                kinds.contains(&Indicator::Network) && kinds.contains(&Indicator::Volume),
                format!("{:?}", tb.last_indicators.iter().map(|v| (v.kind, v.tooltip.clone())).collect::<Vec<_>>()),
            );
            let pinned = sh.cfg.taskbar.pinned.len();
            st.check("pinned_buttons", tb.last_groups.len() >= pinned, format!("{} buttons, {pinned} pinned", tb.last_groups.len()));
            if sh.mode == Mode::Shell {
                st.check("desktop_present", sh.desktop.is_some(), "");
                st.check("wallpaper_loaded", sh.desktop.as_ref().is_some_and(|d| d.wallpaper_ready()), "decoded off the UI thread");
                let first = sh.stats.first_paint_ms.unwrap_or(f64::MAX);
                st.check("first_frame_under_300ms", first < 300.0, format!("{first:.1} ms"));
                st.check("shell_claimed", sh.claimed, "SetShellWindow / SetTaskmanWindow");
                let work = super::shellreg::work_area();
                st.check("work_area_reserved", work.bottom <= tb.rect.top || work.top >= tb.rect.bottom, format!("work area {work:?}"));
                let tray_wnd = unsafe { windows::Win32::UI::WindowsAndMessaging::FindWindowW(w!("Shell_TrayWnd"), None) };
                st.check("shell_traywnd_found", tray_wnd.is_ok_and(|h| h == tb.hwnd), "FindWindow(\"Shell_TrayWnd\")");
            }
            st.next();
        }
        1 => {
            st.buttons_before = sh.groups().len();
            launch::spawn(launch::request("notepad.exe", "", Origin::SelfTest), sh.controller);
            st.next();
        }
        ONE_WINDOW => {
            let found = SelfTest::find_notepads(sh);
            let fg = tracker::id_of(unsafe { GetForegroundWindow() });
            if found.len() == 1 && found[0] == fg && st.waited(1000) {
                st.notepads = found;
                let id = st.notepads[0];
                let groups = sh.groups();
                let g = group_of(&groups, id).map(|i| groups[i].clone());
                let app = sh.window_apps.get(&id).map(|a| a.key.clone()).unwrap_or_default();
                let pinned_slot = sh.pinned_keys.iter().position(|k| *k == app);
                st.check(
                    "pinned_slot_merges",
                    groups.len() == st.buttons_before && pinned_slot.is_some() && g.as_ref().map(|g| g.pinned) == Some(pinned_slot),
                    format!("{} buttons (before {}); window app {app:?}; pinned {:?}", groups.len(), st.buttons_before, sh.pinned_keys),
                );
                st.shot(sh, "02-one-window");
                // The window is in front, so a click minimizes it.
                SelfTest::click_button(sh, id);
                st.next();
            } else if st.waited(15_000) {
                st.check("pinned_slot_merges", false, format!("notepads {found:?}; launch errors {:?}", st.launch_errors));
                st.goto(CLEANUP);
            }
        }
        3 if st.waited(800) => {
            let id = st.notepads[0];
            st.check("click_minimizes", tracker::is_minimized(tracker::hwnd_of(id)), "");
            SelfTest::click_button(sh, id);
            st.next();
        }
        4 if st.waited(800) => {
            let id = st.notepads[0];
            let hwnd = tracker::hwnd_of(id);
            let fg = unsafe { GetForegroundWindow() };
            st.check("click_restores", !tracker::is_minimized(hwnd) && fg == hwnd, format!("foreground {:?}", fg.0));
            launch::spawn(launch::request("notepad.exe", "", Origin::SelfTest), sh.controller);
            st.next();
        }
        5 => {
            let found = SelfTest::find_notepads(sh);
            let fg = tracker::id_of(unsafe { GetForegroundWindow() });
            if found.len() >= 2 && found.contains(&fg) && fg != st.notepads[0] && st.waited(1000) {
                st.notepads = found;
                let groups = sh.groups();
                let gi: Vec<Option<usize>> = st.notepads.iter().map(|&id| group_of(&groups, id)).collect();
                let same = gi.iter().all(|g| g.is_some() && *g == gi[0]);
                let count = gi[0].map(|i| groups[i].windows.len()).unwrap_or(0);
                st.check(
                    "same_app_grouped",
                    same && count == 2 && groups.len() == st.buttons_before,
                    format!("groups {gi:?}; {count} windows in the group; {} buttons", groups.len()),
                );
                st.goto(GROUPED);
            } else if st.waited(15_000) {
                st.check("same_app_grouped", false, format!("notepads {found:?}; launch errors {:?}", st.launch_errors));
                st.goto(CLEANUP);
            }
        }
        GROUPED if st.waited(300) => {
            st.shot(sh, "03-grouped");
            // Several windows: a click lists them.
            SelfTest::click_button(sh, st.notepads[0]);
            st.next();
        }
        7 if st.waited(700) => {
            let list = match sh.menu.as_ref().map(|m| &m.purpose) {
                Some(Purpose::WindowList(w)) => w.clone(),
                _ => Vec::new(),
            };
            st.check("group_click_lists_windows", list.len() == 2, format!("{} windows listed", list.len()));
            st.shot(sh, "04-window-list");
            let fg = tracker::id_of(unsafe { GetForegroundWindow() });
            // Pick the window that was not in front before the list opened.
            let pick = list.iter().position(|w| *w != fg && Some(*w) != sh.model.active()).or((!list.is_empty()).then_some(0));
            match pick.and_then(|k| sh.menu_item_screen_center(k).map(|p| (k, p))) {
                Some((k, (x, y))) => {
                    st.list_target = Some(list[k]);
                    click_at(x, y);
                }
                None => key(VK_ESCAPE),
            }
            st.next();
        }
        8 if st.waited(800) => {
            let fg = tracker::id_of(unsafe { GetForegroundWindow() });
            let ok = st.list_target.is_some_and(|t| t == fg);
            st.check("window_list_activates", ok, format!("foreground {fg:#x}, expected {:?}", st.list_target));
            st.check("menu_closed_after_choice", !sh.menu_is_open(), "");
            SelfTest::click_launcher(sh);
            st.goto(LAUNCHER);
        }
        LAUNCHER if st.waited(600) => {
            let open = sh.menu.as_ref().is_some_and(|m| unsafe { IsWindowVisible(m.hwnd).as_bool() });
            st.check("launcher_click_opens_menu", open, "");
            st.shot(sh, "05-launcher-menu");
            key(VK_ESCAPE);
            st.next();
        }
        10 if st.waited(400) => {
            st.check("escape_closes_menu", !sh.menu_is_open(), "");
            sh.open_run(Some(""), None);
            st.next();
        }
        11 if st.waited(300) => {
            type_text("notepad");
            st.next();
        }
        12 if st.waited(500) => {
            let r = sh.run.as_ref();
            let open = r.is_some_and(|r| unsafe { IsWindowVisible(r.hwnd).as_bool() });
            let text = r.map(|r| r.textbox.edit.text().to_owned()).unwrap_or_default();
            st.check("run_box_opens", open, "");
            st.check("run_box_typing", text == "notepad", format!("text {text:?}"));
            st.shot(sh, "06-run-box");
            key(VK_ESCAPE);
            st.next();
        }
        13 if st.waited(400) => {
            st.check("escape_closes_run_box", sh.run.is_none(), "");
            let cfg = DEFAULT_CONFIG_TOML.replace("height = 48.0", "height = 36.0").replace("show_labels = true", "show_labels = false");
            let _ = std::fs::write(&sh.cfg_path, cfg);
            st.next();
        }
        14 => {
            let expected = (36.0 * sh.taskbar.scale()).round() as i32;
            let done = sh.taskbar.rect.height() == expected;
            if done || st.waited(5000) {
                st.check("config_hot_reload", done, format!("taskbar {} px, expected {expected}", sh.taskbar.rect.height()));
                if done {
                    st.shot(sh, "07-config-reloaded");
                }
                let _ = std::fs::write(&sh.cfg_path, DEFAULT_CONFIG_TOML);
                st.goto(HOVER);
            }
        }
        HOVER if st.waited(800) => {
            // Rest the mouse on the clock: a tooltip with the date appears.
            if let Some(l) = sh.taskbar.last_layout.clone() {
                let (x, y) = center(sh.taskbar.to_screen(l.clock));
                unsafe {
                    let _ = SetCursorPos(x - 2, y);
                    let _ = SetCursorPos(x, y);
                }
            }
            st.next();
        }
        16 if st.waited(1500) => {
            st.check("hover_shows_tooltip", sh.tip.is_some(), "clock tooltip");
            st.shot(sh, "08-tooltip");
            let vol = sh.taskbar.last_indicators.iter().position(|v| v.kind == Indicator::Volume);
            let rect = vol.and_then(|i| sh.taskbar.last_layout.as_ref()?.indicators.get(i).copied());
            match rect {
                Some(r) => {
                    let (x, y) = center(sh.taskbar.to_screen(r));
                    click_at(x, y);
                }
                None => log::warn("no volume indicator to click"),
            }
            st.next();
        }
        17 if st.waited(700) => {
            st.check("volume_flyout_opens", sh.flyout_is_open(), format!("{:?}", sh.indicators.as_ref().and_then(|i| i.volume)));
            st.shot(sh, "09-volume-flyout");
            key(VK_ESCAPE);
            st.next();
        }
        18 if st.waited(400) => {
            st.check("escape_closes_flyout", !sh.flyout_is_open(), "");
            if sh.tray_enabled() {
                st.start_client("tray");
                st.goto(TRAY);
            } else {
                st.goto(STARTUP);
            }
        }
        TRAY => {
            let icon = SelfTest::test_icon(sh);
            if icon.is_some() && st.waited(1500) {
                let i = icon.unwrap_or(0);
                let ic = sh.tray.model.icons()[i].clone();
                st.client_hwnd = ic.hwnd;
                st.check("tray_icon_added", true, format!("version {}, callback {:#x}", ic.version, ic.callback));
                st.check("tray_icon_on_taskbar", sh.tray_icon_screen_rect(i).is_some(), format!("{:?}", sh.tray_icon_screen_rect(i)));
                st.check("tray_icon_bitmap", sh.tray_bitmap(ic.hwnd, ic.uid).is_some(), "");
                st.check("tray_balloon_shown", sh.balloon.is_some(), "");
                st.shot(sh, "10-tray-balloon");
                if let Some(r) = sh.tray_icon_screen_rect(i) {
                    let (x, y) = center(r);
                    click_at(x, y);
                }
                st.next();
            } else if st.waited(10_000) {
                st.check("tray_icon_added", false, st.client_log("tray"));
                st.goto(APPBAR - 1);
            }
        }
        20 if st.waited(1000) => {
            if let Some(r) = SelfTest::test_icon(sh).and_then(|i| sh.tray_icon_screen_rect(i)) {
                let (x, y) = center(r);
                right_click_at(x, y);
            }
            st.next();
        }
        21 if st.waited(1000) => {
            let log_text = st.client_log("tray");
            let has = |s: &str| log_text.contains(s);
            st.check("tray_left_click_forwarded", has("msg WM_LBUTTONUP") && has("msg NIN_SELECT"), log_text.clone());
            st.check("tray_right_click_forwarded", has("msg WM_RBUTTONUP") && has("msg WM_CONTEXTMENU"), "");
            st.check("tray_balloon_events", has("msg NIN_BALLOONSHOW"), "");
            let tip = SelfTest::test_icon(sh).map(|i| sh.tray.model.icons()[i].tip.clone()).unwrap_or_default();
            st.check("tray_icon_modified", tip == TRAY_TIP_SELECTED, format!("tip {tip:?}"));
            sh.broadcast_taskbar_created();
            st.next();
        }
        22 if st.waited(1500) => {
            let log_text = st.client_log("tray");
            st.check("taskbar_created_reaches_apps", log_text.contains("TaskbarCreated"), "");
            unsafe {
                let _ = PostMessageW(Some(hwnd_from_u32(st.client_hwnd)), WM_CLOSE, WPARAM(0), LPARAM(0));
            }
            st.next();
        }
        23 => {
            let gone = SelfTest::test_icon(sh).is_none();
            if gone || st.waited(5000) {
                st.check("tray_icon_removed", gone, st.client_log("tray"));
                st.next();
            }
        }
        24 => {
            st.start_client("appbar");
            st.goto(APPBAR);
        }
        APPBAR => {
            let work = super::shellreg::work_area();
            let bar = sh.appbars.bars().first().cloned();
            let log_text = st.client_log("appbar");
            if bar.is_some() && work.left > 0 && log_text.contains("taskbar ok=") && st.waited(1000) {
                let bar = bar.unwrap_or_else(|| unreachable!());
                st.client_hwnd = bar.hwnd;
                st.check("appbar_registered", true, format!("{bar:?}"));
                st.check("appbar_reserves_space", work.left == 100, format!("work area {work:?}"));
                st.check("appbar_got_position", log_text.contains("rect 0 "), log_text.clone());
                st.check("appbar_taskbar_pos", log_text.contains("taskbar ok=1"), "");
                st.shot(sh, "11-appbar");
                unsafe {
                    let _ = PostMessageW(Some(hwnd_from_u32(st.client_hwnd)), WM_CLOSE, WPARAM(0), LPARAM(0));
                }
                st.next();
            } else if st.waited(10_000) {
                st.check("appbar_registered", false, format!("bars {:?}; work {work:?}; log {log_text}", sh.appbars.bars()));
                st.goto(STARTUP);
            }
        }
        26 => {
            let work = super::shellreg::work_area();
            let ok = sh.appbars.bars().is_empty() && work.left == 0;
            if ok || st.waited(5000) {
                st.check("appbar_removed_frees_space", ok, format!("work area {work:?}"));
                st.goto(STARTUP);
            }
        }
        STARTUP => {
            remove_startup_entries();
            plant_startup_entries(&st.dir);
            startup::spawn(Some("WexSelftest".into()));
            st.next();
        }
        29 => {
            let dir = st.dir.clone();
            let exists = |n: &str| dir.join(n).exists();
            let all = exists("startup-run.txt") && exists("startup-once.txt") && exists("startup-folder.txt");
            if (all && st.waited(1500)) || st.waited(10_000) {
                st.check("startup_run_key", exists("startup-run.txt"), "HKCU Run");
                st.check("startup_folder", exists("startup-folder.txt"), "Startup folder");
                st.check("startup_disabled_skipped", !exists("startup-disabled.txt"), "StartupApproved");
                let once_left = reg::open(HKEY_CURRENT_USER, RUN_ONCE_KEY, KEY_READ).and_then(|k| k.get("WexSelftestOnce"));
                st.check("startup_run_once", exists("startup-once.txt") && once_left.is_none(), "ran, and the value is deleted");
                remove_startup_entries();
                st.goto(ENV);
            }
        }
        ENV => {
            set_user_env(Some("fresh"));
            broadcast_environment_change();
            st.next();
        }
        31 => {
            let v = std::env::var(ENV_VAR).ok();
            if v.as_deref() == Some("fresh") || st.waited(5000) {
                st.check("environment_refresh_adds", v.as_deref() == Some("fresh"), format!("{ENV_VAR}={v:?}"));
                set_user_env(None);
                broadcast_environment_change();
                st.next();
            }
        }
        32 => {
            let v = std::env::var(ENV_VAR).ok();
            if v.is_none() || st.waited(5000) {
                st.check("environment_refresh_removes", v.is_none(), format!("{ENV_VAR}={v:?}"));
                st.goto(CLEANUP);
            }
        }
        CLEANUP => {
            for &id in &st.notepads {
                sysactions::close(tracker::hwnd_of(id));
            }
            set_user_env(None);
            remove_startup_entries();
            st.next();
        }
        34 => {
            let left: Vec<_> = st.notepads.iter().filter(|id| sh.model.get(**id).is_some()).collect();
            if left.is_empty() {
                if !st.notepads.is_empty() {
                    st.check("closed_windows_lose_buttons", true, "");
                }
                st.next();
            } else if st.waited(10_000) {
                st.check("closed_windows_lose_buttons", false, format!("{} buttons left", left.len()));
                st.next();
            }
        }
        35 if st.waited(1500) => {
            for c in &mut st.clients {
                let _ = c.kill();
            }
            st.cpu_mark = Some((Instant::now(), cpu_time_100ns()));
            st.next();
        }
        36 if st.waited(3000) => {
            let (t0, c0) = st.cpu_mark.unwrap_or((Instant::now(), cpu_time_100ns()));
            let wall_100ns = t0.elapsed().as_nanos() as f64 / 100.0;
            let pct = (cpu_time_100ns() - c0) as f64 / wall_100ns.max(1.0) * 100.0;
            st.check("idle_cpu_below_1_percent", pct < 1.0, format!("{pct:.3}% over 3 s"));
            st.check("launches_succeeded", st.launch_errors.is_empty(), st.launch_errors.join("; "));
            let passed = st.write_report(sh, pct);
            unsafe {
                let _ = KillTimer(Some(sh.controller), TIMER_SELFTEST);
            }
            log::info(&format!("selftest finished: {}", if passed { "PASSED" } else { "FAILED" }));
            sh.quit(if passed { 0 } else { 1 });
        }
        _ => {}
    }
}
