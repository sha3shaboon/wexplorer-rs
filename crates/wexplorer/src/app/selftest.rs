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
use windows::Win32::System::Registry::{HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE, KEY_READ};
use windows::Win32::System::Threading::{GetCurrentProcess, GetProcessTimes};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    SendInput, INPUT, INPUT_0, INPUT_KEYBOARD, INPUT_MOUSE, KEYBDINPUT, KEYEVENTF_KEYUP, KEYEVENTF_UNICODE, MOUSEEVENTF_LEFTDOWN,
    MOUSEEVENTF_LEFTUP, MOUSEEVENTF_RIGHTDOWN, MOUSEEVENTF_RIGHTUP, MOUSEINPUT, MOUSE_EVENT_FLAGS, VIRTUAL_KEY, VK_ESCAPE, VK_LWIN,
    VK_RETURN, VK_X,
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
use super::popup::{ids, Purpose};
use super::shell::{Mode, Shell, TIMER_SELFTEST};
use super::startmenu::{Found, Row, Target, View};
use super::testclient::{TRAY_TIP, TRAY_TIP_SELECTED};
use super::trayhost::hwnd_from_u32;
use super::{log, reg, startup, sysactions, tracker};

struct Check {
    name: String,
    ok: bool,
    detail: String,
}

pub struct SelfTest {
    pub(super) dir: PathBuf,
    pub(super) step: u32,
    step_started: Instant,
    checks: Vec<Check>,
    launch_errors: Vec<String>,
    /// The self-test's Active Setup components are registered (HKLM was writable).
    active_setup_planted: bool,
    notepads: Vec<WindowId>,
    cpu_mark: Option<CpuMark>,
    /// Frames drawn per surface when the idle measurement began.
    idle_frames: Vec<(String, u64)>,
    /// The idle measurement was taken again after a busy one.
    idle_retried: bool,
    /// The live meters were paused for the idle measurement (and are
    /// measured on their own after it).
    meters_paused: bool,
    /// Each thread's processor time when the idle measurement began.
    idle_threads: Vec<(u32, String, u64)>,
    idle_pct: f64,
    pub(super) screenshots: Vec<String>,
    /// Buttons on the taskbar before the test opened any window.
    buttons_before: usize,
    /// The window the window-list step picks.
    list_target: Option<WindowId>,
    /// Stand-in app processes (killed at the end if still running).
    clients: Vec<std::process::Child>,
    /// The stand-in app window under test (tray icon owner or appbar).
    client_hwnd: u32,
    /// Start's saved state before the test, put back at the end.
    saved_start_state: Option<String>,
    /// Catalog id of the app the Start steps work with.
    start_app: Option<String>,
    start_app_pinned: bool,
    notepads_before: usize,
    /// Desktop steps: when the current measurement started, and a counter to compare with.
    pub mark: Instant,
    pub counter: u32,
    pub cell_before: Option<(u32, u32)>,
    /// The wallpaper was still decoding at the first look: checked at the end.
    wallpaper_late: bool,
    /// The soak test's state (`--soak`).
    pub(super) soak: Option<Box<super::selftest_soak::Run>>,
    /// The current step has started its work ([`SelfTest::step_just_started`]).
    entered: bool,
}

/// Where a CPU measurement starts: the wall clock, the process's times
/// (in timer ticks) and its exact cycles.
#[derive(Clone, Copy)]
pub(super) struct CpuMark {
    at: Instant,
    times: u64,
    exact: Option<wex_win::perf::CpuReading>,
}

impl CpuMark {
    fn now() -> CpuMark {
        CpuMark { at: Instant::now(), times: cpu_time_100ns(), exact: wex_win::perf::CpuReading::now() }
    }

    /// The share of one processor used since the mark: exactly, from
    /// the cycles, where they can be read; and as the timer ticks say.
    fn percent(&self) -> (f64, f64) {
        let wall_100ns = self.at.elapsed().as_nanos() as f64 / 100.0;
        let ticks = (cpu_time_100ns() - self.times) as f64 / wall_100ns.max(1.0) * 100.0;
        let exact = match (self.exact, wex_win::perf::CpuReading::now()) {
            (Some(a), Some(b)) => b.percent_since(&a),
            _ => ticks,
        };
        (exact, ticks)
    }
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

/// Log the memory now, at `what` (to see which step keeps what it used).
pub(super) fn memory_note(what: &str) {
    log::info(&format!(
        "memory {what}: private {:.1} MB, heap in use {:.1} MB (Rust {:.1}); threads: {}",
        private_mb(),
        wex_win::perf::heap_in_use_mb(),
        wex_core::perf::rust_live_bytes() as f64 / 1048576.0,
        thread_census()
    ));
}

/// How many threads the process has, and of the named ones how many of
/// each name ("41: fm 3, winkey 1, ..."): a thread that outlives its
/// window keeps what it holds.
fn thread_census() -> String {
    let all = wex_win::perf::thread_times();
    let mut names: std::collections::BTreeMap<String, u32> = Default::default();
    for (_, n, _) in &all {
        if !n.is_empty() {
            *names.entry(n.clone()).or_default() += 1;
        }
    }
    let named: Vec<String> = names.into_iter().map(|(n, c)| format!("{n} {c}")).collect();
    format!("{}: {}", all.len(), named.join(", "))
}

/// Memory the process holds that no other can share (MB).
fn private_mb() -> f64 {
    use windows::Win32::System::ProcessStatus::PROCESS_MEMORY_COUNTERS_EX;
    let mut pmc = PROCESS_MEMORY_COUNTERS_EX { cb: std::mem::size_of::<PROCESS_MEMORY_COUNTERS_EX>() as u32, ..Default::default() };
    unsafe {
        let _ = GetProcessMemoryInfo(GetCurrentProcess(), &mut pmc as *mut _ as *mut PROCESS_MEMORY_COUNTERS, pmc.cb);
    }
    pmc.PrivateUsage as f64 / (1024.0 * 1024.0)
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
            active_setup_planted: false,
            notepads: Vec::new(),
            cpu_mark: None,
            idle_frames: Vec::new(),
            idle_retried: false,
            meters_paused: false,
            idle_threads: Vec::new(),
            idle_pct: 0.0,
            screenshots: Vec::new(),
            buttons_before: 0,
            list_target: None,
            clients: Vec::new(),
            client_hwnd: 0,
            saved_start_state: None,
            start_app: None,
            start_app_pinned: false,
            notepads_before: 0,
            mark: Instant::now(),
            counter: 0,
            cell_before: None,
            wallpaper_late: false,
            soak: None,
            entered: false,
        }
    }

    pub fn launched(&mut self, outcome: &Outcome) {
        if let Some(e) = &outcome.error {
            self.launch_errors.push(format!("{}: {e}", outcome.request.display));
        }
    }

    pub(super) fn check(&mut self, name: &str, ok: bool, detail: impl Into<String>) {
        let detail = detail.into();
        log::info(&format!("selftest check {name}: {} {detail}", if ok { "PASS" } else { "FAIL" }));
        self.checks.push(Check { name: name.to_owned(), ok, detail });
    }

    /// Whether check `name` has been made.
    pub(super) fn has(&self, name: &str) -> bool {
        self.checks.iter().any(|c| c.name == name)
    }

    pub(super) fn next(&mut self) {
        log::info(&format!("selftest step {} -> {}", self.step, self.step + 1));
        self.step += 1;
        super::selftest_tour::hide_stray_notifications(self.step);
        self.step_started = Instant::now();
        self.entered = false;
        wex_win::gfx::set_frame_note(&format!("step {}", self.step));
    }

    pub(super) fn goto(&mut self, step: u32) {
        log::info(&format!("selftest step {} -> {step}", self.step));
        // Each stage's memory, to see which keeps what it used.
        if step / 100 != self.step / 100 {
            log::info(&format!(
                "memory entering stage {}: private {:.1} MB, heap in use {:.1} MB (Rust {:.1}); threads: {}",
                step / 100,
                private_mb(),
                wex_win::perf::heap_in_use_mb(),
                wex_core::perf::rust_live_bytes() as f64 / 1048576.0,
                thread_census()
            ));
            super::selftest_tour::close_system_popups();
        }
        super::selftest_tour::hide_stray_notifications(step);
        self.step = step;
        self.step_started = Instant::now();
        self.entered = false;
        wex_win::gfx::set_frame_note(&format!("step {step}"));
    }

    /// Start the current step's clock again (a step that repeats itself).
    pub(super) fn restart(&mut self) {
        self.step_started = Instant::now();
    }

    /// Milliseconds since the current step started.
    pub(super) fn step_ms(&self) -> u128 {
        self.step_started.elapsed().as_millis()
    }

    /// True the first time it is asked in each step.
    pub(super) fn step_just_started(&mut self) -> bool {
        !std::mem::replace(&mut self.entered, true)
    }

    pub(super) fn waited(&self, ms: u64) -> bool {
        self.step_started.elapsed() >= Duration::from_millis(ms)
    }

    pub(super) fn shot(&mut self, sh: &Shell, name: &str) {
        let file = format!("{name}.png");
        let path = self.dir.join(&file);
        match capture::capture_png(&sh.gfx, window::virtual_screen(), &path.display().to_string()) {
            Ok(()) => self.screenshots.push(file),
            Err(e) => log::warn(&format!("screenshot {name} failed: {e}")),
        }
    }

    pub(super) fn find_notepads(sh: &Shell) -> Vec<WindowId> {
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

    pub(super) fn start_client(&mut self, kind: &str) {
        let exe = std::env::current_exe().unwrap_or_default();
        match std::process::Command::new(exe).arg("--test-client").arg(kind).arg(&self.dir).spawn() {
            Ok(c) => self.clients.push(c),
            Err(e) => log::warn(&format!("test client {kind}: {e}")),
        }
    }

    pub(super) fn client_log(&self, kind: &str) -> String {
        std::fs::read_to_string(self.dir.join(format!("{kind}-client.txt"))).unwrap_or_default()
    }

    /// Model index of the test client's tray icon.
    fn test_icon(sh: &Shell) -> Option<usize> {
        sh.tray.model.icons().iter().position(|i| i.tip == TRAY_TIP || i.tip == TRAY_TIP_SELECTED)
    }

    fn launcher_center(sh: &Shell) -> Option<(i32, i32)> {
        let l = sh.taskbar.last_layout.as_ref()?;
        let s = sh.taskbar.scale();
        let (cx, cy) = (l.launcher.x + l.launcher.w / 2.0, l.launcher.y + l.launcher.h / 2.0);
        Some((sh.taskbar.rect.left + (cx * s) as i32, sh.taskbar.rect.top + (cy * s) as i32))
    }

    fn click_launcher(sh: &Shell) {
        if let Some((x, y)) = Self::launcher_center(sh) {
            click_at(x, y);
        }
    }

    fn right_click_launcher(sh: &Shell) {
        if let Some((x, y)) = Self::launcher_center(sh) {
            right_click_at(x, y);
        }
    }

    fn start_hwnd_visible(sh: &Shell) -> bool {
        sh.start_visible() && sh.start.as_ref().is_some_and(|s| unsafe { IsWindowVisible(s.hwnd).as_bool() })
    }

    fn start_is_foreground(sh: &Shell) -> bool {
        sh.start.as_ref().is_some_and(|s| unsafe { GetForegroundWindow() } == s.hwnd)
    }

    pub(super) fn write_report(&self, sh: &Shell, idle_cpu_pct: f64) -> bool {
        let passed = self.checks.iter().all(|c| c.ok);
        let avg_paint = if sh.stats.paints > 0 { sh.stats.paint_total_ms / sh.stats.paints as f64 } else { 0.0 };
        let checks: Vec<String> = self
            .checks
            .iter()
            .map(|c| format!("    {{\"name\": {}, \"ok\": {}, \"detail\": {}}}", json_str(&c.name), c.ok, json_str(&c.detail)))
            .collect();
        let shots: Vec<String> = self.screenshots.iter().map(|s| json_str(s)).collect();
        let report = format!(
            "{{\n  \"passed\": {passed},\n  \"mode\": {},\n  \"shell_claimed\": {},\n  \"renderer\": {},\n  \"shell_ready_events\": [{}],\n  \"checks\": [\n{}\n  ],\n  \"perf\": {{\n    \"first_frame_ms\": {:.1},\n    \"paints\": {},\n    \"paint_avg_ms\": {:.2},\n    \"paint_max_ms\": {:.2},\n    \"idle_cpu_percent\": {:.3},\n    \"working_set_mb\": {:.1},\n    \"private_mb\": {:.1},\n    \"measured\": {}\n  }},\n  \"launch_errors\": [{}],\n  \"screenshots\": [{}]\n}}\n",
            json_str(if sh.mode == Mode::Shell { "shell" } else { "dev" }),
            sh.claimed,
            json_str(if sh.gfx.software { "warp" } else { "gpu" }),
            sh.stats.shell_ready.iter().map(|e| json_str(e)).collect::<Vec<_>>().join(", "),
            checks.join(",\n"),
            sh.stats.first_paint_ms.unwrap_or(-1.0),
            sh.stats.paints,
            avg_paint,
            sh.stats.paint_max_ms,
            idle_cpu_pct,
            working_set_mb(),
            private_mb(),
            wex_win::gfx::perf().to_json(),
            self.launch_errors.iter().map(|e| json_str(e)).collect::<Vec<_>>().join(", "),
            shots.join(", "),
        );
        let _ = std::fs::write(self.dir.join("report.json"), report);
        passed
    }
}

/// Real input through the OS: the shell sees exactly what a user's click or
/// keystroke produces (hit testing, capture, foreground rights).
pub(super) fn click_at(x: i32, y: i32) {
    unsafe {
        let _ = SetCursorPos(x, y);
    }
    let mouse = |flags| INPUT {
        r#type: INPUT_MOUSE,
        Anonymous: INPUT_0 { mi: MOUSEINPUT { dx: 0, dy: 0, mouseData: 0, dwFlags: flags, time: 0, dwExtraInfo: 0 } },
    };
    send(&[mouse(MOUSEEVENTF_LEFTDOWN), mouse(MOUSEEVENTF_LEFTUP)]);
}

pub(super) fn key_event(vk: VIRTUAL_KEY, up: bool) -> INPUT {
    INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 {
            ki: KEYBDINPUT { wVk: vk, wScan: 0, dwFlags: if up { KEYEVENTF_KEYUP } else { Default::default() }, time: 0, dwExtraInfo: 0 },
        },
    }
}

pub(super) fn key(vk: VIRTUAL_KEY) {
    send(&[key_event(vk, false), key_event(vk, true)]);
}

/// A key pressed while the Win key is held (Win+X).
fn win_chord(vk: VIRTUAL_KEY) {
    send(&[key_event(VK_LWIN, false), key_event(vk, false), key_event(vk, true), key_event(VK_LWIN, true)]);
}

pub(super) fn type_text(text: &str) {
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

pub(super) fn send(inputs: &[INPUT]) {
    let sent = unsafe { SendInput(inputs, std::mem::size_of::<INPUT>() as i32) };
    if sent as usize != inputs.len() {
        log::warn(&format!("SendInput sent {sent} of {} events", inputs.len()));
    }
}

fn center(r: wex_core::geom::PxRect) -> (i32, i32) {
    ((r.left + r.right) / 2, (r.top + r.bottom) / 2)
}

pub(super) fn right_click_at(x: i32, y: i32) {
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

const SETUP_KEY: &str = super::activesetup::COMPONENTS;

/// Active Setup components: one to run, one this user already ran at its
/// version, one switched off. False when HKLM is not writable (not elevated).
fn plant_active_setup(dir: &std::path::Path) -> bool {
    let marker = |name: &str| format!("cmd.exe /d /c type nul > \"{}\"", dir.join(name).display());
    let mut ok = true;
    for (id, file, version, installed) in [
        ("WexSelftestSetup", "activesetup.txt", "1,0,0,1", 1),
        ("WexSelftestSetupDone", "activesetup-done.txt", "2,0", 1),
        ("WexSelftestSetupOff", "activesetup-off.txt", "1", 0),
    ] {
        match reg::create(HKEY_LOCAL_MACHINE, &format!(r"{SETUP_KEY}\{id}"), false) {
            Some((k, _)) => {
                k.set_string("StubPath", &marker(file));
                k.set_string("Version", version);
                k.set_dword("IsInstalled", installed);
            }
            None => ok = false,
        }
    }
    if let Some((k, _)) = reg::create(HKEY_CURRENT_USER, &format!(r"{SETUP_KEY}\WexSelftestSetupDone"), false) {
        k.set_string("Version", "2,0");
    }
    ok
}

fn remove_active_setup() {
    for id in ["WexSelftestSetup", "WexSelftestSetupDone", "WexSelftestSetupOff"] {
        reg::delete_tree(HKEY_LOCAL_MACHINE, &format!(r"{SETUP_KEY}\{id}"));
        reg::delete_tree(HKEY_CURRENT_USER, &format!(r"{SETUP_KEY}\{id}"));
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
const START_MENU: u32 = 100;
const POWER_MENU: u32 = 113;
pub(super) const DESK: u32 = 200;
/// The file manager steps (after the desktop's).
pub(super) const FILES: u32 = 300;
/// The step after the desktop steps.
pub(super) const AFTER_DESK: u32 = FILES;
/// Store apps (selftest_apps), after the file manager.
pub(super) const APPS: u32 = 400;
/// Window switching (selftest_switch), after the Store apps.
pub(super) const SWITCH: u32 = 500;
/// Quick settings, notifications and the calendar (selftest_quick), after window switching.
pub(super) const QUICK: u32 = 600;
/// UI Automation, other monitors' taskbars and accessibility (selftest_m8), after quick settings.
pub(super) const M8: u32 = 700;
/// The look and feel (selftest_m10), after M8.
pub(super) const M10: u32 = 800;
/// The Settings app (selftest_m11), after M10.
pub(super) const M11: u32 = 900;
/// Surface mode (selftest_surface), after M11.
pub(super) const SURFACE: u32 = 1000;
/// The taskbar on each edge (selftest_edges), after surface mode.
pub(super) const EDGES: u32 = 1100;
/// Instant file search (selftest_search), after the taskbar edges.
pub(super) const SEARCH: u32 = 1200;
/// Notifications and accessibility (M13d).
pub(super) const M13D: u32 = 1300;
/// The clipboard and emoji panel, screenshots and recording (M15).
pub(super) const M15: u32 = 1400;
/// Per-monitor taskbars, notifications, snap groups, Bluetooth and Cast (M16).
pub(super) const M16: u32 = 1500;
/// The command palette, window tools and self-update (M17).
pub(super) const M17: u32 = 1600;
/// The widget boards and the Win+W panel (M18).
pub(super) const M18: u32 = 1700;
/// The island (M19).
pub(super) const M19: u32 = 1800;
/// The taskbar's tools: meters, groups and stacks (M20).
pub(super) const M20: u32 = 1900;
/// Utilities: ruler, colour history, workspaces, keep awake, file tools (M21).
pub(super) const M21: u32 = 2000;
/// The drop shelf and notes that stick to things (M22).
pub(super) const M22: u32 = 2100;
/// The download manager in the shell (M23).
pub(super) const M23: u32 = 2200;
/// Other apps on the taskbar: ITaskbarList3 progress, badges, buttons (M24).
pub(super) const M24: u32 = 2300;
/// Real apps with Explorer gone: a tray icon, a file type, the Open
/// dialog, a context menu handler, a browser's jump list (M24).
pub(super) const REAL: u32 = 2400;
/// What a PC goes through in a day: sleep and wake, a new resolution,
/// light and dark switched (M25).
pub(super) const DAILY: u32 = 2500;
/// Guarded internals: the compatibility page and each feature's fallback
/// (M26). A run with `WEX_BREAK` set comes straight here.
pub(super) const COMPAT: u32 = 2600;
/// Tiling with real windows: every layout, the keys, the mouse (M30).
pub(super) const TILING: u32 = 2700;
/// Explorer's leftover gaps (M31).
pub(super) const M31: u32 = 2800;
/// Customization: themes, their files, the look live (M32).
pub(super) const M32: u32 = 2900;
/// The taskbar's own styles and clean edges (M33).
pub(super) const M33: u32 = 3000;
/// Start's styles and the island's looks (M34).
pub(super) const M34: u32 = 3100;
/// The island's hub: its pages in each layout (M35).
pub(super) const M35: u32 = 3200;
/// The step after every stage (stopping stand-ins, idle CPU, the report).
pub(super) const AFTER: u32 = 35;

/// End the self-test now (a run that checks one stage only).
pub(super) fn finish_now(sh: &mut Shell, st: &mut SelfTest) {
    finish(sh, st)
}

/// In the pseudo-language: every string drawn (`drawn-text.txt`), and the
/// ones with English outside pseudo brackets (`untranslated.txt`, one per
/// line: the words, a tab, the string as drawn). CI compares the second
/// with the list of names that are data, not text to translate.
pub(super) fn write_drawn_text(st: &SelfTest) {
    if wex_core::i18n::lang() != wex_core::i18n::Lang::Pseudo {
        return;
    }
    let drawn = wex_win::gfx::drawn_texts();
    let mut out = String::new();
    let mut count = 0;
    for s in &drawn {
        let runs = wex_core::i18n::untranslated_runs(s);
        if !runs.is_empty() {
            count += 1;
            out.push_str(&format!("{}\t{}\n", runs.join(" "), s.replace(['\n', '\r', '\t'], " ")));
        }
    }
    let _ = std::fs::write(st.dir.join("drawn-text.txt"), drawn.join("\n"));
    let _ = std::fs::write(st.dir.join("untranslated.txt"), out);
    log::info(&format!("pseudo-language: {} strings drawn, {count} with English outside tr", drawn.len()));
}

/// Write the report and end the self-test.
fn finish(sh: &mut Shell, st: &mut SelfTest) {
    write_drawn_text(st);
    let passed = st.write_report(sh, st.idle_pct);
    unsafe {
        let _ = KillTimer(Some(sh.controller), TIMER_SELFTEST);
    }
    log::info(&format!("selftest finished: {}", if passed { "PASSED" } else { "FAILED" }));
    sh.quit(if passed { 0 } else { 1 });
}

pub fn tick(sh: &mut Shell) {
    let Some(mut st) = sh.selftest.take() else { return };
    run_step(sh, &mut st);
    sh.selftest = Some(st);
}

fn run_step(sh: &mut Shell, st: &mut SelfTest) {
    if let Some(minutes) = sh.opts.soak {
        return super::selftest_soak::step(sh, st, minutes);
    }
    if sh.opts.tour {
        return super::selftest_tour::step(sh, st);
    }
    if sh.opts.clips {
        return super::selftest_clips::step(sh, st);
    }
    // A run with checks forced to fail (WEX_BREAK) checks their fallbacks only.
    if st.step == START && super::selftest_compat::forced_run(sh) {
        if st.waited(2500) {
            st.goto(COMPAT);
        }
        return;
    }
    match st.step {
        START if st.waited(1500) => {
            st.saved_start_state = Some(sh.start_state.to_text());
            st.shot(sh, "01-startup");
            let tb = &sh.taskbar;
            let visible = unsafe { IsWindowVisible(tb.hwnd).as_bool() };
            // Islands float off the screen edge: their window takes the gap too.
            let margin =
                if sh.cfg.taskbar.style == wex_core::config::TaskbarStyle::Islands { sh.cfg.taskbar.dock_margin.max(0.0) } else { 0.0 };
            let expected_h = (sh.cfg.taskbar.height * tb.scale()).round() as i32 + (margin * tb.scale()).round() as i32;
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
                // A cold disk on a fresh VM can take seconds to read the
                // wallpaper; it decodes off the UI thread either way.
                if sh.desktop.as_ref().is_some_and(|d| d.wallpaper_ready()) {
                    st.check("wallpaper_loaded", true, "decoded off the UI thread");
                } else {
                    st.wallpaper_late = true;
                }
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
            if found.len() == 1 && found[0] != fg && st.waited(4000) {
                // Opened behind something (Windows keeps the foreground
                // from new windows at times): bring it forward.
                super::sysactions::bring_to_front(tracker::hwnd_of(found[0]));
            }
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
                let fg = unsafe { GetForegroundWindow() };
                let front = if fg.is_invalid() {
                    "nothing".to_owned()
                } else {
                    let exe = wex_win::icons::window_exe(fg).unwrap_or_default();
                    format!("{} {:?} of {exe}", tracker::class_name(fg), tracker::title(fg))
                };
                st.check(
                    "pinned_slot_merges",
                    false,
                    format!("notepads {found:?}; in front: {front}; launch errors {:?}", st.launch_errors),
                );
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
            st.goto(START_MENU);
        }
        START_MENU => {
            // The app catalog is filled in the background after the first frame.
            let ready = sh.catalog.scanned && sh.catalog.icons_done;
            if ready || st.waited(60_000) {
                let c = &sh.catalog;
                st.check("catalog_loaded", c.apps.len() >= 10, format!("{} apps, scan {:.0} ms", c.apps.len(), c.scan_ms));
                st.check(
                    "catalog_icons",
                    c.icons.len() >= 10,
                    format!("{} icons at {} px, extraction {:.0} ms", c.icons.len(), c.icon_px, c.icons_ms),
                );
                SelfTest::click_launcher(sh);
                st.next();
            }
        }
        101 if st.waited(700) => {
            let open = SelfTest::start_hwnd_visible(sh);
            let ms = sh.start.as_ref().map(|s| s.last_open_ms).unwrap_or(-1.0);
            st.check("launcher_click_opens_start", open, format!("opened in {ms:.1} ms"));
            st.check("start_takes_focus", SelfTest::start_is_foreground(sh), "");
            st.check("start_opens_fast", open && ms < 100.0, format!("{ms:.1} ms (show + first paint)"));
            let pins = sh.start.as_ref().map(|s| s.pins_shown()).unwrap_or(0);
            st.check("start_default_pins", pins >= 3, format!("{pins} pins"));
            st.shot(sh, "05a-start");
            type_text("notepad");
            st.next();
        }
        102 if st.waited(700) => {
            let (view, best, ms) = match &sh.start {
                Some(s) => (Some(s.view), s.rows.get(1).cloned(), s.last_search_ms),
                None => (None, None, -1.0),
            };
            let best_app = match best {
                Some(Row::Item(Found::App(i))) => sh.catalog.apps.get(i).cloned(),
                _ => None,
            };
            let name = best_app.as_ref().map(|a| a.name.clone()).unwrap_or_default();
            st.check(
                "start_search_best_match",
                view == Some(View::Search) && name.to_lowercase().contains("notepad"),
                format!("best match {name:?} in {ms:.2} ms"),
            );
            st.check("start_search_fast", (0.0..20.0).contains(&ms), format!("{ms:.2} ms"));
            st.shot(sh, "05b-start-search");
            st.start_app = best_app.map(|a| a.id);
            st.start_app_pinned = st.start_app.as_ref().is_some_and(|id| sh.start_state.is_pinned(id, &sh.catalog.apps));
            match sh.start_target_rect(Target::Row(1)) {
                Some(r) => {
                    let (x, y) = center(r);
                    right_click_at(x, y);
                }
                None => log::warn("no search result to right-click"),
            }
            st.next();
        }
        103 if st.waited(700) => {
            let purpose = sh.menu.as_ref().map(|m| m.purpose.clone());
            let ok = matches!(&purpose, Some(Purpose::StartApp(id)) if Some(id) == st.start_app.as_ref());
            st.check("start_context_menu", ok, format!("{purpose:?}"));
            st.shot(sh, "05c-start-context-menu");
            // Open, Run as administrator, Open file location, separator, then Pin or Unpin.
            match sh.menu_item_screen_center(4) {
                Some((x, y)) if ok => click_at(x, y),
                _ => key(VK_ESCAPE),
            }
            st.next();
        }
        104 if st.waited(700) => {
            let id = st.start_app.clone().unwrap_or_default();
            let pinned = sh.start_state.is_pinned(&id, &sh.catalog.apps);
            let saved = std::fs::read_to_string(super::startmenu::state_file()).unwrap_or_default();
            let saved_pinned = super::startmenu::load_state().is_pinned(&id, &sh.catalog.apps);
            st.check(
                "start_pin_toggles",
                pinned != st.start_app_pinned && saved_pinned == pinned,
                format!("{id}: pinned {} -> {pinned}; saved file has {} lines", st.start_app_pinned, saved.lines().count()),
            );
            st.check("start_stays_open_after_menu", SelfTest::start_hwnd_visible(sh) && SelfTest::start_is_foreground(sh), "");
            // Put the pin back as it was.
            sh.start_app_command(&id, if pinned { ids::START_UNPIN } else { ids::START_PIN });
            st.notepads_before = SelfTest::find_notepads(sh).len();
            key(VK_RETURN);
            st.next();
        }
        105 => {
            let now = SelfTest::find_notepads(sh);
            let launched = now.len() > st.notepads_before;
            if (launched && st.waited(1000)) || st.waited(15_000) {
                st.check("start_enter_launches", launched, format!("{} notepads, {} before", now.len(), st.notepads_before));
                st.check("start_closes_on_launch", !sh.start_visible(), "");
                let id = st.start_app.clone().unwrap_or_default();
                let used = sh.start_state.usage.get(&id).map(|u| u.count).unwrap_or(0);
                st.check("start_records_launch", used > 0, format!("{id} used {used} times"));
                // Cleanup closes these too.
                for w in now {
                    if !st.notepads.contains(&w) {
                        st.notepads.push(w);
                    }
                }
                SelfTest::click_launcher(sh);
                st.next();
            }
        }
        106 if st.waited(700) => {
            match sh.start_target_rect(Target::HeaderButton) {
                Some(r) => {
                    let (x, y) = center(r);
                    click_at(x, y);
                }
                None => log::warn("Start is not open"),
            }
            st.next();
        }
        107 if st.waited(600) => {
            let (view, rows) = sh.start.as_ref().map(|s| (Some(s.view), s.rows.len())).unwrap_or((None, 0));
            let apps = sh.catalog.apps.len();
            st.check("start_all_apps", view == Some(View::AllApps) && rows > apps, format!("{rows} rows for {apps} apps"));
            st.shot(sh, "05d-start-all-apps");
            key(VK_ESCAPE);
            st.next();
        }
        108 if st.waited(400) => {
            let view = sh.start.as_ref().map(|s| s.view);
            st.check("start_escape_goes_back", view == Some(View::Home) && sh.start_visible(), format!("{view:?}"));
            key(VK_ESCAPE);
            st.next();
        }
        109 if st.waited(500) => {
            st.check("start_escape_closes", !SelfTest::start_hwnd_visible(sh), "");
            if sh.mode == Mode::Shell {
                key(VK_LWIN);
                st.next();
            } else {
                st.goto(POWER_MENU);
            }
        }
        110 if st.waited(800) => {
            st.check("win_key_opens_start", SelfTest::start_hwnd_visible(sh), "");
            key(VK_LWIN);
            st.next();
        }
        111 if st.waited(800) => {
            st.check("win_key_closes_start", !SelfTest::start_hwnd_visible(sh), "");
            win_chord(VK_X);
            st.next();
        }
        112 if st.waited(800) => {
            let purpose = sh.menu.as_ref().map(|m| m.purpose.clone());
            st.check("win_x_opens_power_menu", purpose == Some(Purpose::Launcher), format!("{purpose:?}"));
            st.check("win_x_leaves_start_closed", !sh.start_visible(), "");
            key(VK_ESCAPE);
            st.next();
        }
        POWER_MENU if st.waited(500) => {
            SelfTest::right_click_launcher(sh);
            st.goto(LAUNCHER);
        }
        LAUNCHER if st.waited(600) => {
            let open = sh.menu.as_ref().is_some_and(|m| m.purpose == Purpose::Launcher && unsafe { IsWindowVisible(m.hwnd).as_bool() });
            st.check("launcher_right_click_opens_power_menu", open, "");
            st.shot(sh, "05e-power-menu");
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
            let cfg = test_config().replace("height = 48.0", "height = 36.0").replace("show_labels = true", "show_labels = false");
            let _ = std::fs::write(&sh.cfg_path, cfg);
            st.next();
        }
        14 => {
            let margin =
                if sh.cfg.taskbar.style == wex_core::config::TaskbarStyle::Islands { sh.cfg.taskbar.dock_margin.max(0.0) } else { 0.0 };
            let expected = (36.0 * sh.taskbar.scale()).round() as i32 + (margin * sh.taskbar.scale()).round() as i32;
            let done = sh.taskbar.rect.height() == expected;
            if done || st.waited(5000) {
                st.check("config_hot_reload", done, format!("taskbar {} px, expected {expected}", sh.taskbar.rect.height()));
                if done {
                    st.shot(sh, "07-config-reloaded");
                }
                let _ = std::fs::write(&sh.cfg_path, test_config());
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
            st.check(
                "quick_settings_opens_from_indicator",
                sh.flyout_is_open(),
                format!("{:?}", sh.indicators.as_ref().and_then(|i| i.volume)),
            );
            st.shot(sh, "09-quick-settings");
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
            // The test client's bar is the one docked at an edge (Windows' own
            // apps may register appbars of their own that reserve nothing).
            let bars = sh.appbars.bars();
            let bar = bars.iter().find(|b| b.edge.is_some()).or(bars.last()).cloned();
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
            let gone = !sh.appbars.bars().iter().any(|b| b.hwnd == st.client_hwnd);
            let ok = gone && work.left == 0;
            if ok || st.waited(5000) {
                st.check("appbar_removed_frees_space", ok, format!("bar gone {gone}, work area {work:?}"));
                st.goto(STARTUP);
            }
        }
        STARTUP => {
            remove_startup_entries();
            remove_active_setup();
            plant_startup_entries(&st.dir);
            st.active_setup_planted = plant_active_setup(&st.dir);
            startup::spawn(Some("WexSelftest".into()), true, true);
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
                if st.active_setup_planted {
                    let rec =
                        reg::open(HKEY_CURRENT_USER, &format!(r"{SETUP_KEY}\WexSelftestSetup"), KEY_READ).and_then(|k| k.string("Version"));
                    st.check(
                        "active_setup_runs_new_component",
                        exists("activesetup.txt") && rec.as_deref() == Some("1,0,0,1"),
                        format!("ran {}, user record {rec:?}", exists("activesetup.txt")),
                    );
                    st.check("active_setup_skips_done_and_off", !exists("activesetup-done.txt") && !exists("activesetup-off.txt"), "");
                } else {
                    log::info("active setup checks skipped: HKLM is not writable here");
                }
                remove_active_setup();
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
            sh.hide_start();
            // Every notepad still open now (some may have been started after the last look).
            for id in SelfTest::find_notepads(sh) {
                if !st.notepads.contains(&id) {
                    st.notepads.push(id);
                }
            }
            for &id in &st.notepads {
                sysactions::close(tracker::hwnd_of(id));
            }
            if let Some(text) = st.saved_start_state.take() {
                sh.start_state = wex_core::start::StartState::parse(&text);
                sh.save_start_state();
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
                st.goto(DESK);
            } else if st.waited(10_000) {
                st.check("closed_windows_lose_buttons", false, format!("{} buttons left", left.len()));
                st.goto(DESK);
            }
        }
        35 if st.waited(1500) => {
            if st.wallpaper_late {
                let ready = sh.desktop.as_ref().is_some_and(|d| d.wallpaper_ready());
                st.check("wallpaper_loaded", ready, "decoded off the UI thread, after the first look");
            }
            for c in &mut st.clients {
                let _ = c.kill();
            }
            sh.ext.stop();
            st.cpu_mark = None;
            st.next();
        }
        // The test clients and the menu host are gone; let what their
        // going set off (and the last stage's config changes) settle first.
        36 if st.cpu_mark.is_none() && st.waited(2000) => {
            // The System widget and the taskbar's meters are live by
            // design (a sample and a redraw every second): measured on
            // their own afterwards, against their own budget.
            if sh.wdata.meters_on() {
                sh.wdata.hold_meters(true);
                sh.wdata.want_meters(false, sh.controller);
                st.meters_paused = true;
            }
            st.cpu_mark = Some(CpuMark::now());
            st.idle_frames = frame_counts();
            st.idle_threads = wex_win::perf::thread_times();
            st.restart();
        }
        36 if st.cpu_mark.is_some() && st.waited(3000) => {
            let (pct, ticks) = st.cpu_mark.unwrap_or_else(CpuMark::now).percent();
            // What drew while nothing should have: the first suspects.
            let before = std::mem::take(&mut st.idle_frames);
            let drew: Vec<String> = frame_counts()
                .into_iter()
                .filter_map(|(k, n)| {
                    let was = before.iter().find(|(b, _)| *b == k).map(|(_, m)| *m).unwrap_or(0);
                    (n > was).then(|| format!("{k} {}", n - was))
                })
                .collect();
            let drew = if drew.is_empty() { "no frames".to_owned() } else { format!("frames: {}", drew.join(", ")) };
            // And which threads kept busy.
            let busy = wex_win::perf::busiest_threads(&std::mem::take(&mut st.idle_threads), &wex_win::perf::thread_times(), 4);
            let drew = format!("{drew}; busiest threads: {}", if busy.is_empty() { "none".to_owned() } else { busy.join(", ") });
            // One busy moment (a system callback, a worker finishing, the
            // clocks' minute coming round) is measured again once: a shell
            // that really keeps busy is busy the second time too.
            if pct >= 1.0 && !st.idle_retried {
                log::info(&format!("idle CPU {pct:.3}% (by timer ticks {ticks:.2}%; {drew}): measuring again"));
                st.idle_retried = true;
                st.cpu_mark = Some(CpuMark::now());
                st.idle_frames = frame_counts();
                st.idle_threads = wex_win::perf::thread_times();
                st.restart();
                return;
            }
            let again = if st.idle_retried { " (measured again)" } else { "" };
            st.check("idle_cpu_below_1_percent", pct < 1.0, format!("{pct:.3}% over 3 s{again} (by timer ticks {ticks:.2}%); {drew}"));
            // Icons made for the size they are drawn at (animations scale
            // some for a moment): most are copied pixel for pixel.
            let icons = wex_win::gfx::icon_draws();
            let all = (icons.exact + icons.resampled).max(1);
            let share = icons.exact as f64 / all as f64 * 100.0;
            st.check(
                "icons_drawn_pixel_for_pixel",
                share >= 75.0,
                format!("{share:.0}% of {all} ({} resampled, e.g. {})", icons.resampled, icons.examples.join(", ")),
            );
            // Slow frames, and whether the buffer was free: reported, not judged
            // (the budgets below judge).
            let slow = wex_win::gfx::slow_frames();
            st.check("slow_frames_listed", true, format!("{} slow: {}", slow.count, slow.examples.join("; ")));
            st.check("launches_succeeded", st.launch_errors.is_empty(), st.launch_errors.join("; "));
            // Speed and memory budgets (wex_core::perf::BUDGETS).
            let measured = wex_win::gfx::perf();
            for v in measured.against(wex_core::perf::BUDGETS, Some(private_mb() as f32)) {
                let unit = if v.name == "private_memory" { "MB" } else { "ms" };
                let mut detail = format!("{:.1} {unit} (budget {:.0} {unit})", v.got, v.limit);
                if v.name == "frames_p95" {
                    // What it counts leaves out waiting past one refresh: show that too.
                    let full = measured
                        .frames
                        .values()
                        .filter(|f| f.total.count() >= wex_core::perf::MIN_FRAMES)
                        .map(|f| f.total.quantile(0.95))
                        .fold(0.0f32, f32::max);
                    detail.push_str(&format!("; with all waiting for the screen {full:.1} ms"));
                }
                st.check(&format!("budget_{}", v.name), v.ok, detail);
            }
            log::info(&format!("measured: {}", measured.to_json()));
            // Where the private memory is: reported, not judged.
            let px = |b: &windows::Win32::Graphics::Direct2D::ID2D1Bitmap1| {
                let s = unsafe { b.GetPixelSize() };
                s.width as f64 * s.height as f64 * 4.0 / (1024.0 * 1024.0)
            };
            let mut caches: Vec<String> =
                sh.gfx.cache_mb().into_iter().filter(|(_, mb)| *mb >= 0.05).map(|(n, mb)| format!("{n} {mb:.1}")).collect();
            let icons: f64 = sh.icons.values().flatten().map(px).sum();
            caches.push(format!("window icons {icons:.1} ({})", sh.icons.len()));
            st.check(
                "private_memory_breakdown",
                true,
                format!(
                    "{:.1} MB: {}; Rust's own data {:.1} MB; pictures (MB, in video memory or not): {}",
                    private_mb(),
                    wex_win::perf::private_memory_breakdown(),
                    wex_core::perf::rust_live_bytes() as f64 / 1048576.0,
                    caches.join(", ")
                ),
            );
            st.check(
                "every_frame_drawn",
                sh.stats.draw_failures == 0,
                format!("{} failed: {}", sh.stats.draw_failures, sh.stats.draw_errors.join("; ")),
            );
            st.idle_pct = pct;
            if st.meters_paused {
                sh.wdata.hold_meters(false);
                sh.widgets_sync();
                st.cpu_mark = Some(CpuMark::now());
                st.idle_frames = frame_counts();
                st.idle_threads = wex_win::perf::thread_times();
                st.next();
                return;
            }
            finish(sh, st);
        }
        // The live meters' own cost: a sample and a redraw each second.
        37 if st.waited(4000) => {
            let (pct, ticks) = st.cpu_mark.unwrap_or_else(CpuMark::now).percent();
            let before = std::mem::take(&mut st.idle_frames);
            let drew: Vec<String> = frame_counts()
                .into_iter()
                .filter_map(|(k, n)| {
                    let was = before.iter().find(|(b, _)| *b == k).map(|(_, m)| *m).unwrap_or(0);
                    (n > was).then(|| format!("{k} {}", n - was))
                })
                .collect();
            let busy = wex_win::perf::busiest_threads(&std::mem::take(&mut st.idle_threads), &wex_win::perf::thread_times(), 4).join(", ");
            st.check(
                "live_meters_cpu_below_3_percent",
                pct < 3.0,
                format!(
                    "{pct:.3}% over 4 s with the meters on (by timer ticks {ticks:.2}%); frames: {}; busiest threads: {}",
                    if drew.is_empty() { "none".into() } else { drew.join(", ") },
                    busy
                ),
            );
            finish(sh, st);
        }
        n if n >= M35 => super::selftest_m35::step(sh, st),
        n if n >= M34 => super::selftest_m34::step(sh, st),
        n if n >= M33 => super::selftest_m33::step(sh, st),
        n if n >= M32 => super::selftest_m32::step(sh, st),
        n if n >= M31 => super::selftest_m31::step(sh, st),
        n if n >= TILING => super::selftest_tiling::step(sh, st),
        n if n >= COMPAT => super::selftest_compat::step(sh, st),
        n if n >= DAILY => super::selftest_daily::step(sh, st),
        n if n >= REAL => super::selftest_real::step(sh, st),
        n if n >= M24 => super::selftest_m24::step(sh, st),
        n if n >= M23 => super::selftest_m23::step(sh, st),
        n if n >= M22 => super::selftest_m22::step(sh, st),
        n if n >= M21 => super::selftest_m21::step(sh, st),
        n if n >= M20 => super::selftest_m20::step(sh, st),
        n if n >= M19 => super::selftest_m19::step(sh, st),
        n if n >= M18 => super::selftest_m18::step(sh, st),
        n if n >= M17 => super::selftest_m17::step(sh, st),
        n if n >= M16 => super::selftest_m16::step(sh, st),
        n if n >= M15 => super::selftest_m15::step(sh, st),
        n if n >= M13D => super::selftest_m13d::step(sh, st),
        n if n >= SEARCH => super::selftest_search::step(sh, st),
        n if n >= EDGES => super::selftest_edges::step(sh, st),
        n if n >= SURFACE => super::selftest_surface::step(sh, st),
        n if n >= M11 => super::selftest_m11::step(sh, st),
        n if n >= M10 => super::selftest_m10::step(sh, st),
        n if n >= M8 => super::selftest_m8::step(sh, st),
        n if n >= QUICK => super::selftest_quick::step(sh, st),
        n if n >= SWITCH => super::selftest_switch::step(sh, st),
        n if n >= APPS => super::selftest_apps::step(sh, st),
        n if n >= FILES => super::selftest_files::step(sh, st),
        n if n >= DESK => super::selftest_desk::step(sh, st),
        _ => {}
    }
}

/// The shipped config with open animations off, so screenshots and pixel
/// checks never catch a surface mid-animation (stage 700 turns them on).
/// The weather comes from a fixed city (the VM has no location), found
/// through the geocoder like a user's would be.
pub fn test_config() -> String {
    // The folder tests were written for the details view; the Material
    // checks switch to cards themselves.
    let cfg = DEFAULT_CONFIG_TOML
        .replace("animations = \"auto\"", "animations = \"off\"")
        .replace("city = \"\"", "city = \"Lisbon, Portugal\"")
        .replace("view = \"cards\"", "view = \"details\"");
    // The runner's own console and terminal won't go narrower than about
    // 470 px, so tiled they would cover their neighbour: they float, as a
    // user would make them with a rule. The tiling checks use our windows.
    let rules = "\n[[tiling.rule]]\nclass = \"CASCADIA_HOSTING_WINDOW_CLASS\"\nfloat = true\n\n[[tiling.rule]]\nclass = \"ConsoleWindowClass\"\nfloat = true\n";
    island_off(&(cfg + rules))
}

/// `cfg` with `[island] enabled` off: earlier stages check the volume
/// pop-up and corner toasts, and the island's own stage turns it on.
/// Line by line, as a Windows checkout may end the file's lines in CRLF.
fn island_off(cfg: &str) -> String {
    let mut section = "";
    cfg.split_inclusive('\n')
        .map(|line| {
            let t = line.trim();
            if t.starts_with('[') {
                section = t.split(']').next().unwrap_or("");
            }
            if section == "[island" && t.starts_with("enabled") && t.contains("true") {
                line.replacen("true", "false", 1)
            } else {
                line.to_owned()
            }
        })
        .collect()
}

/// Frames drawn so far, per surface.
pub(super) fn frame_counts() -> Vec<(String, u64)> {
    wex_win::gfx::perf().frames.iter().map(|(k, v)| (k.clone(), v.total.count() + u64::from(v.first.is_some()))).collect()
}

#[cfg(test)]
mod tests {
    #[test]
    fn test_config_floats_the_runners_consoles() {
        let cfg = wex_core::config::Config::from_toml(&super::test_config()).expect("the test config parses");
        let classes: Vec<_> = cfg.tiling.rules.iter().filter(|r| r.float).filter_map(|r| r.class.clone()).collect();
        assert_eq!(classes, ["CASCADIA_HOSTING_WINDOW_CLASS", "ConsoleWindowClass"]);
    }

    #[test]
    fn island_off_with_either_line_ending() {
        for nl in ["\n", "\r\n"] {
            let cfg = super::DEFAULT_CONFIG_TOML.replace("\r\n", "\n").replace('\n', nl);
            let off = super::island_off(&cfg);
            let island = off.split("\n[").find(|s| s.starts_with("island]")).expect("an [island] section");
            assert!(island.lines().any(|l| l.trim().starts_with("enabled = false")), "with {nl:?}");
            // Only that one word changes.
            assert_eq!(off.len(), cfg.len() + 1);
            assert_eq!(off.matches("= false").count(), cfg.matches("= false").count() + 1);
        }
    }
}
