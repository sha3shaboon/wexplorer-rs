//! Automated end-to-end test, run on a real Windows desktop (CI kills
//! explorer.exe first, so this exercises true shell mode).
//!
//! It drives the shell through the same code paths as mouse clicks and key
//! presses, checks the effects with Win32 queries, saves screenshots, and
//! writes `report.json`. The process exit code is 0 only if every check passed.

use std::path::PathBuf;
use std::time::{Duration, Instant};

use windows::Win32::Foundation::FILETIME;
use windows::Win32::System::ProcessStatus::{GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS};
use windows::Win32::System::Threading::{GetCurrentProcess, GetProcessTimes};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    SendInput, INPUT, INPUT_0, INPUT_KEYBOARD, INPUT_MOUSE, KEYBDINPUT, KEYEVENTF_KEYUP, KEYEVENTF_UNICODE, MOUSEEVENTF_LEFTDOWN,
    MOUSEEVENTF_LEFTUP, MOUSEINPUT, VIRTUAL_KEY, VK_ESCAPE,
};
use windows::Win32::UI::WindowsAndMessaging::{GetForegroundWindow, IsWindowVisible, KillTimer, SetCursorPos};

use wex_core::config::DEFAULT_CONFIG_TOML;
use wex_core::taskbar::WindowId;
use wex_win::capture;
use wex_win::icons::window_exe;
use wex_win::window;

use super::launch::{self, Origin, Outcome};
use super::shell::{Mode, Shell, TIMER_SELFTEST};
use super::{log, sysactions, tracker};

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
        match sh.taskbar.button_screen_rect(&sh.model, id) {
            Some(r) => {
                click_at((r.left + r.right) / 2, (r.top + r.bottom) / 2);
                true
            }
            None => false,
        }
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

const CLEANUP: u32 = 14;

pub fn tick(sh: &mut Shell) {
    let Some(mut st) = sh.selftest.take() else { return };
    run_step(sh, &mut st);
    sh.selftest = Some(st);
}

fn run_step(sh: &mut Shell, st: &mut SelfTest) {
    match st.step {
        0 if st.waited(1500) => {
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
            if sh.mode == Mode::Shell {
                st.check("desktop_present", sh.desktop.is_some(), "");
                st.check("wallpaper_loaded", sh.desktop.as_ref().is_some_and(|d| d.wallpaper_ready()), "decoded off the UI thread");
                let first = sh.stats.first_paint_ms.unwrap_or(f64::MAX);
                st.check("first_frame_under_300ms", first < 300.0, format!("{first:.1} ms"));
                st.check("shell_claimed", sh.claimed, "SetShellWindow / SetTaskmanWindow");
                let work = super::shellreg::work_area();
                st.check("work_area_reserved", work.bottom <= tb.rect.top || work.top >= tb.rect.bottom, format!("work area {work:?}"));
            }
            st.next();
        }
        1 => {
            // One at a time, so the second window cannot steal the front later.
            launch::spawn(launch::request("notepad.exe", "", Origin::SelfTest), sh.controller);
            st.next();
        }
        2 if !SelfTest::find_notepads(sh).is_empty() && st.waited(500) => {
            launch::spawn(launch::request("notepad.exe", "", Origin::SelfTest), sh.controller);
            st.next();
        }
        2 if st.waited(15_000) => {
            st.check("windows_get_buttons", false, format!("no notepad button; launch errors {:?}", st.launch_errors));
            st.goto(CLEANUP);
        }
        3 => {
            let found = SelfTest::find_notepads(sh);
            let fg = tracker::id_of(unsafe { GetForegroundWindow() });
            if found.len() >= 2 && st.waited(1000) && found.contains(&fg) {
                st.notepads = found;
                st.check("windows_get_buttons", true, format!("{} notepad buttons", st.notepads.len()));
                st.shot(sh, "02-windows");
                st.next();
            } else if st.waited(15_000) {
                st.check("windows_get_buttons", false, format!("found {found:?}; launch errors {:?}", st.launch_errors));
                st.goto(CLEANUP);
            }
        }
        4 => {
            // The button of the notepad that is *not* in front.
            let fg = tracker::id_of(unsafe { GetForegroundWindow() });
            let target = st.notepads.iter().copied().find(|id| *id != fg).unwrap_or(st.notepads[0]);
            st.notepads.retain(|id| *id != target);
            st.notepads.insert(0, target);
            SelfTest::click_button(sh, target);
            st.next();
        }
        5 if st.waited(800) => {
            let id = st.notepads[0];
            let fg = unsafe { GetForegroundWindow() };
            st.check("click_activates", tracker::id_of(fg) == id, format!("foreground {:?}, expected {:#x}", fg.0, id));
            SelfTest::click_button(sh, id);
            st.next();
        }
        6 if st.waited(800) => {
            let id = st.notepads[0];
            st.check("click_minimizes", tracker::is_minimized(tracker::hwnd_of(id)), "");
            SelfTest::click_button(sh, id);
            st.next();
        }
        7 if st.waited(800) => {
            let id = st.notepads[0];
            let hwnd = tracker::hwnd_of(id);
            let fg = unsafe { GetForegroundWindow() };
            st.check("click_restores", !tracker::is_minimized(hwnd) && fg == hwnd, format!("foreground {:?}", fg.0));
            SelfTest::click_launcher(sh);
            st.next();
        }
        8 if st.waited(600) => {
            let open = sh.menu.as_ref().is_some_and(|m| unsafe { IsWindowVisible(m.hwnd).as_bool() });
            st.check("launcher_click_opens_menu", open, "");
            st.shot(sh, "03-launcher-menu");
            key(VK_ESCAPE);
            st.next();
        }
        9 if st.waited(400) => {
            st.check("escape_closes_menu", !sh.menu_is_open(), "");
            sh.open_run(Some(""), None);
            st.next();
        }
        10 if st.waited(300) => {
            type_text("notepad");
            st.next();
        }
        11 if st.waited(500) => {
            let r = sh.run.as_ref();
            let open = r.is_some_and(|r| unsafe { IsWindowVisible(r.hwnd).as_bool() });
            let text = r.map(|r| r.textbox.edit.text().to_owned()).unwrap_or_default();
            st.check("run_box_opens", open, "");
            st.check("run_box_typing", text == "notepad", format!("text {text:?}"));
            st.shot(sh, "04-run-box");
            key(VK_ESCAPE);
            st.next();
        }
        12 if st.waited(400) => {
            st.check("escape_closes_run_box", sh.run.is_none(), "");
            let cfg = DEFAULT_CONFIG_TOML.replace("height = 48.0", "height = 36.0").replace("show_labels = true", "show_labels = false");
            let _ = std::fs::write(&sh.cfg_path, cfg);
            st.next();
        }
        13 => {
            let expected = (36.0 * sh.taskbar.scale()).round() as i32;
            if sh.taskbar.rect.height() == expected {
                st.check("config_hot_reload", true, format!("taskbar now {expected} px"));
                st.shot(sh, "05-config-reloaded");
                let _ = std::fs::write(&sh.cfg_path, DEFAULT_CONFIG_TOML);
                st.next();
            } else if st.waited(5000) {
                st.check("config_hot_reload", false, format!("taskbar still {} px", sh.taskbar.rect.height()));
                let _ = std::fs::write(&sh.cfg_path, DEFAULT_CONFIG_TOML);
                st.next();
            }
        }
        CLEANUP => {
            for &id in &st.notepads {
                sysactions::close(tracker::hwnd_of(id));
            }
            st.next();
        }
        15 => {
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
        16 if st.waited(1000) => {
            st.cpu_mark = Some((Instant::now(), cpu_time_100ns()));
            st.next();
        }
        17 if st.waited(3000) => {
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
