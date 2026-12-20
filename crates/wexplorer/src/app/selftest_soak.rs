//! The soak test (`--selftest DIR --soak MINUTES`): the shell goes through
//! the same actions over and over (Start and its search, quick settings,
//! the notification center, Alt-Tab, Task View, folder windows, Settings)
//! while Task Manager and Media cycle their own pages in their own soak
//! mode. Every few seconds each process's private memory, handles and
//! GDI/USER objects are sampled; at the end each series is judged by
//! [`wex_core::soak::judge`], and soak.csv and report.json are written.

use std::os::windows::io::AsRawHandle;
use std::path::PathBuf;
use std::process::Child;
use std::time::Instant;

use windows::Win32::Foundation::{HANDLE, HWND, LPARAM, WPARAM};
use windows::Win32::System::ProcessStatus::{GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS, PROCESS_MEMORY_COUNTERS_EX};
use windows::Win32::System::Threading::{GetCurrentProcess, GetGuiResources, GetProcessHandleCount, GR_GDIOBJECTS, GR_USEROBJECTS};
use windows::Win32::UI::WindowsAndMessaging::{KillTimer, PostMessageW, WM_CLOSE};

use wex_core::keys::Command;
use wex_core::settings::PageId;
use wex_core::soak::{self, Series};

use super::flyout::Page;
use super::log;
use super::selftest::{type_text, SelfTest};
use super::shell::{Shell, TIMER_SELFTEST};

/// One process's counters: private MB, handles, GDI objects, USER objects.
fn counters(h: HANDLE) -> Option<[f64; 4]> {
    let mut pmc = PROCESS_MEMORY_COUNTERS_EX { cb: std::mem::size_of::<PROCESS_MEMORY_COUNTERS_EX>() as u32, ..Default::default() };
    unsafe {
        GetProcessMemoryInfo(h, &mut pmc as *mut PROCESS_MEMORY_COUNTERS_EX as *mut PROCESS_MEMORY_COUNTERS, pmc.cb).ok()?;
        let mut handles = 0u32;
        GetProcessHandleCount(h, &mut handles).ok()?;
        let gdi = GetGuiResources(h, GR_GDIOBJECTS);
        let user = GetGuiResources(h, GR_USEROBJECTS);
        Some([pmc.PrivateUsage as f64 / (1024.0 * 1024.0), handles as f64, gdi as f64, user as f64])
    }
}

/// A program the soak runs beside the shell.
struct App {
    name: &'static str,
    child: Child,
    /// Its exit code once it has quit.
    exit: Option<i32>,
}

pub struct Run {
    minutes: f64,
    started: Instant,
    /// When the next action and the next sample are due (seconds in).
    next_action: f64,
    next_sample: f64,
    sample_every: f64,
    action: usize,
    cycles: u32,
    apps: Vec<App>,
    series: Vec<Series>,
    /// Windows the actions opened, to close on the next action.
    folder: Option<HWND>,
    settings: Option<HWND>,
    crashes_before: usize,
}

/// The actions, in order; one runs every [`ACTION_SECS`].
const ACTIONS: usize = 14;
const ACTION_SECS: f64 = 1.2;

fn close(h: &mut Option<HWND>) {
    if let Some(w) = h.take() {
        unsafe {
            let _ = PostMessageW(Some(w), WM_CLOSE, WPARAM(0), LPARAM(0));
        }
    }
}

impl Run {
    fn new(sh: &Shell, minutes: f64) -> Run {
        let dir = sh.opts.selftest.clone().unwrap_or_default();
        let exe_dir = std::env::current_exe().ok().and_then(|p| p.parent().map(PathBuf::from)).unwrap_or_default();
        let mut apps = Vec::new();
        let spawn = |name: &'static str, extra: Vec<String>| -> Option<App> {
            let exe = exe_dir.join(format!("{name}.exe"));
            let mut cmd = std::process::Command::new(&exe);
            cmd.arg("--soak").arg(minutes.to_string()).arg("--config").arg(dir.join(format!("{name}.toml"))).args(extra);
            match cmd.spawn() {
                Ok(child) => {
                    log::info(&format!("soak: started {name} (pid {})", child.id()));
                    Some(App { name, child, exit: None })
                }
                Err(e) => {
                    log::error(&format!("soak: couldn't start {}: {e}", exe.display()));
                    None
                }
            }
        };
        apps.extend(spawn("wex-taskmgr", Vec::new()));
        let samples = std::env::var("WEX_MEDIA_SAMPLES").ok().filter(|s| !s.is_empty());
        let media_args = samples
            .map(|s| vec!["--samples".into(), s.clone(), "--music-dir".into(), PathBuf::from(&s).join("music").display().to_string()])
            .unwrap_or_default();
        apps.extend(spawn("wex-media", media_args));
        let sample_every = (minutes * 60.0 / 60.0).clamp(5.0, 30.0);
        Run {
            minutes,
            started: Instant::now(),
            next_action: 2.0,
            next_sample: 0.0,
            sample_every,
            action: 0,
            cycles: 0,
            apps,
            series: Vec::new(),
            folder: None,
            settings: None,
            crashes_before: wex_win::crash::list(&wex_win::crash::crash_dir()).len(),
        }
    }

    fn secs(&self) -> f64 {
        self.started.elapsed().as_secs_f64()
    }

    fn record(&mut self, process: &str, t: f64, c: [f64; 4]) {
        for (k, (name, _, _)) in soak::COUNTERS.iter().enumerate() {
            match self.series.iter_mut().find(|s| s.process == process && s.counter == *name) {
                Some(s) => s.samples.push((t, c[k])),
                None => self.series.push(Series { process: process.into(), counter: (*name).into(), samples: vec![(t, c[k])] }),
            }
        }
    }

    fn sample(&mut self) {
        let t = self.secs();
        if let Some(c) = counters(unsafe { GetCurrentProcess() }) {
            self.record("wexplorer", t, c);
        }
        let mut got = Vec::new();
        for a in &mut self.apps {
            if a.exit.is_none() {
                if let Ok(Some(status)) = a.child.try_wait() {
                    a.exit = Some(status.code().unwrap_or(-1));
                    log::info(&format!("soak: {} quit with {:?}", a.name, a.exit));
                }
            }
            if a.exit.is_none() {
                if let Some(c) = counters(HANDLE(a.child.as_raw_handle())) {
                    got.push((a.name, c));
                }
            }
        }
        for (name, c) in got {
            self.record(name, t, c);
        }
    }

    /// The next action in the cycle.
    fn act(&mut self, sh: &mut Shell) {
        match self.action {
            0 => sh.show_start(false),
            1 => {
                sh.hide_start();
                sh.show_start(true);
                type_text("note");
            }
            2 => {
                sh.hide_start();
            }
            3 => sh.open_quick_settings(None, Page::Main),
            4 => {
                sh.close_flyout();
            }
            5 => sh.open_center(),
            6 => {
                sh.close_center();
            }
            7 => sh.key_command(Command::SwitcherOpen { back: false }),
            8 => sh.cancel_switcher(),
            9 => sh.key_command(Command::TaskView),
            10 => sh.close_task_view(),
            11 => {
                let home = std::env::var("USERPROFILE").unwrap_or_else(|_| "C:\\".into());
                self.folder = sh.open_folder_window(&home);
            }
            12 => {
                close(&mut self.folder);
                self.settings = sh.open_settings(Some(PageId::Shell));
            }
            _ => {
                close(&mut self.settings);
                self.cycles += 1;
            }
        }
        self.action = (self.action + 1) % ACTIONS;
    }

    /// Puts everything away and lets the programs finish.
    fn wind_down(&mut self, sh: &mut Shell) {
        sh.hide_start();
        sh.close_flyout();
        sh.close_center();
        sh.cancel_switcher();
        sh.close_task_view();
        close(&mut self.folder);
        close(&mut self.settings);
    }

    fn finish(&mut self, sh: &Shell, st: &mut SelfTest) {
        let dir = sh.opts.selftest.clone().unwrap_or_default();
        let _ = std::fs::write(dir.join("soak.csv"), soak::csv(&self.series));
        let warmup = soak::warmup_secs(self.minutes);
        let mut lines = vec![format!(
            "soak of {:.1} minutes, {} cycles, a sample every {:.0} s, judged after {:.0} s",
            self.minutes, self.cycles, self.sample_every, warmup
        )];
        st.check("soak_cycled", self.cycles >= 2, format!("{} cycles of {ACTIONS} actions", self.cycles));
        for s in &self.series {
            let v = soak::judge(s, warmup, soak::limit_of(&s.counter));
            lines.push(v.line());
            st.check(&format!("soak_{}_{}", s.process, s.counter), v.ok, v.line());
        }
        for name in ["wexplorer", "wex-taskmgr", "wex-media"] {
            let n = self.series.iter().find(|s| s.process == name).map_or(0, |s| s.samples.len());
            st.check(&format!("soak_{name}_sampled"), n >= 4, format!("{n} samples"));
        }
        for a in &self.apps {
            st.check(&format!("soak_{}_finished", a.name), a.exit == Some(0), format!("exit code {:?}", a.exit));
        }
        let crashes = wex_win::crash::list(&wex_win::crash::crash_dir());
        let new = crashes.len().saturating_sub(self.crashes_before);
        st.check("soak_no_crashes", new == 0, crashes.iter().take(new).map(|(_, r)| r.title()).collect::<Vec<_>>().join("; "));
        let _ = std::fs::write(dir.join("soak.txt"), lines.join("\n") + "\n");
        for l in &lines {
            log::info(&format!("soak: {l}"));
        }
    }
}

/// Phases of the soak.
const RUNNING: u32 = 1;
const WINDING: u32 = 2;
const WAITING: u32 = 3;

pub fn step(sh: &mut Shell, st: &mut SelfTest, minutes: f64) {
    match st.step {
        0 if st.waited(3000) => {
            st.soak = Some(Box::new(Run::new(sh, minutes)));
            log::info(&format!("soak: {minutes} minutes"));
            st.goto(RUNNING);
        }
        RUNNING => {
            let Some(run) = st.soak.as_mut() else { return };
            let t = run.secs();
            if t >= run.next_sample {
                run.sample();
                run.next_sample += run.sample_every;
            }
            if t >= minutes * 60.0 {
                run.wind_down(sh);
                st.goto(WINDING);
                return;
            }
            if t >= run.next_action {
                run.act(sh);
                run.next_action = t + ACTION_SECS;
            }
        }
        WINDING if st.waited(3000) => {
            // The last sample, everything closed.
            if let Some(run) = st.soak.as_mut() {
                run.sample();
            }
            st.goto(WAITING);
        }
        WAITING => {
            let Some(run) = st.soak.as_mut() else { return };
            for a in &mut run.apps {
                if a.exit.is_none() {
                    if let Ok(Some(status)) = a.child.try_wait() {
                        a.exit = Some(status.code().unwrap_or(-1));
                    }
                }
            }
            let done = run.apps.iter().all(|a| a.exit.is_some());
            let late = st.waited(60_000);
            let Some(run) = st.soak.as_mut() else { return };
            if done || late {
                for a in &mut run.apps {
                    if a.exit.is_none() {
                        log::error(&format!("soak: {} still running; stopping it", a.name));
                        let _ = a.child.kill();
                    }
                }
                let mut run = st.soak.take().expect("the soak is running");
                run.finish(sh, st);
                let passed = st.write_report(sh, 0.0);
                unsafe {
                    let _ = KillTimer(Some(sh.controller), TIMER_SELFTEST);
                }
                log::info(&format!("soak finished: {}", if passed { "PASSED" } else { "FAILED" }));
                sh.quit(if passed { 0 } else { 1 });
            }
        }
        _ => {}
    }
}
