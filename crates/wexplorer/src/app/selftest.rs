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
use windows::Win32::UI::WindowsAndMessaging::{GetForegroundWindow, IsWindowVisible, KillTimer};

use wex_core::config::DEFAULT_CONFIG_TOML;
use wex_core::taskbar::WindowId;
use wex_win::capture;
use wex_win::icons::window_exe;
use wex_win::menu::MenuInput;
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

    fn click_notepad(sh: &mut Shell, id: WindowId) -> bool {
        match sh.model.index_of(id) {
            Some(i) => {
                sh.click_item(i);
                true
            }
            None => false,
        }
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

const CLEANUP: u32 = 12;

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
                st.check("shell_claimed", sh.claimed, "SetShellWindow / SetTaskmanWindow");
                let work = super::shellreg::work_area();
                st.check("work_area_reserved", work.bottom <= tb.rect.top || work.top >= tb.rect.bottom, format!("work area {work:?}"));
            }
            st.next();
        }
        1 => {
            for _ in 0..2 {
                launch::spawn(launch::request("notepad.exe", "", Origin::SelfTest), sh.controller);
            }
            st.next();
        }
        2 => {
            let found = SelfTest::find_notepads(sh);
            if found.len() >= 2 {
                st.notepads = found;
                st.check("windows_get_buttons", true, format!("{} notepad buttons", st.notepads.len()));
                st.shot(sh, "02-windows");
                st.next();
            } else if st.waited(15_000) {
                st.check("windows_get_buttons", false, format!("found {found:?}; launch errors {:?}", st.launch_errors));
                st.goto(CLEANUP);
            }
        }
        3 => {
            let id = st.notepads[0];
            SelfTest::click_notepad(sh, id);
            st.next();
        }
        4 if st.waited(800) => {
            let id = st.notepads[0];
            let fg = unsafe { GetForegroundWindow() };
            st.check("click_activates", tracker::id_of(fg) == id, format!("foreground {:?}", fg.0));
            SelfTest::click_notepad(sh, id);
            st.next();
        }
        5 if st.waited(800) => {
            let id = st.notepads[0];
            st.check("click_minimizes", tracker::is_minimized(tracker::hwnd_of(id)), "");
            SelfTest::click_notepad(sh, id);
            st.next();
        }
        6 if st.waited(800) => {
            let id = st.notepads[0];
            let hwnd = tracker::hwnd_of(id);
            let fg = unsafe { GetForegroundWindow() };
            st.check("click_restores", !tracker::is_minimized(hwnd) && fg == hwnd, format!("foreground {:?}", fg.0));
            sh.open_launcher_menu();
            st.next();
        }
        7 if st.waited(600) => {
            let open = sh.menu.as_ref().is_some_and(|m| unsafe { IsWindowVisible(m.hwnd).as_bool() });
            st.check("launcher_menu_opens", open, "");
            st.shot(sh, "03-launcher-menu");
            sh.apply_menu_input(MenuInput::Close);
            st.next();
        }
        8 if st.waited(300) => {
            st.check("menu_closes", !sh.menu_is_open(), "");
            sh.open_run(Some("notepad"), None);
            st.next();
        }
        9 if st.waited(600) => {
            let open = sh.run.as_ref().is_some_and(|r| unsafe { IsWindowVisible(r.hwnd).as_bool() });
            st.check("run_box_opens", open, "");
            st.shot(sh, "04-run-box");
            sh.close_run();
            st.next();
        }
        10 => {
            let cfg = DEFAULT_CONFIG_TOML.replace("height = 48.0", "height = 36.0").replace("show_labels = true", "show_labels = false");
            let _ = std::fs::write(&sh.cfg_path, cfg);
            st.next();
        }
        11 => {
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
        13 => {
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
        14 if st.waited(1000) => {
            st.cpu_mark = Some((Instant::now(), cpu_time_100ns()));
            st.next();
        }
        15 if st.waited(3000) => {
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
