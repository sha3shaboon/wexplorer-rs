//! The supervisor: the process Windows starts as the shell. It runs the
//! real shell as a child process and applies [`CrashPolicy`] when it exits,
//! so a crash costs a second of flicker instead of a black screen. A shell
//! that stops answering (its taskbar silent for `shell.hang_secs`) is
//! dumped, ended and counted as a crash too.

use std::os::windows::io::AsRawHandle;
use std::process::{Child, Command};
use std::time::{Duration, Instant};

use wex_core::watchdog::{CrashPolicy, Decision, HangClock, EXIT_HUNG};
use windows::Win32::Foundation::{HANDLE, HWND, LPARAM, WPARAM};
use windows::Win32::UI::WindowsAndMessaging::{
    EnumWindows, GetClassNameW, GetSystemMetrics, GetWindowThreadProcessId, SendMessageTimeoutW, SMTO_ABORTIFHUNG, SMTO_BLOCK,
    SM_SHUTTINGDOWN, WM_NULL,
};
use windows_core::BOOL;

use super::log;
use super::Options;

/// Set in the child's environment so it knows a supervisor is watching.
pub const SUPERVISED_ENV: &str = "WEXPLORER_SUPERVISED";

pub fn run(opts: &Options) -> u32 {
    let cfg = super::shell::load_config(opts).0;
    if super::shellreg::another_shell_running() {
        // Started by hand while explorer.exe is the shell: run next to it.
        log::info("another shell is running; starting in dev mode instead of supervising");
        return super::shell::run(Options { dev: true, ..opts.clone() });
    }
    let mut policy = CrashPolicy::new(cfg.shell.watchdog_max_restarts, cfg.shell.watchdog_window_secs);
    let exe = match std::env::current_exe() {
        Ok(p) => p,
        Err(e) => {
            log::error(&format!("cannot find own executable: {e}"));
            return start_fallback(&cfg.shell.fallback_shell, true);
        }
    };
    let started = Instant::now();
    loop {
        log::info(&format!("starting shell: {} {:?}", exe.display(), opts.child_args()));
        let child = Command::new(&exe).args(opts.child_args()).env(SUPERVISED_ENV, "1").spawn();
        let code = match child {
            Ok(c) => watch(c, cfg.shell.hang_secs),
            Err(e) => {
                log::error(&format!("failed to start shell: {e}"));
                return start_fallback(&cfg.shell.fallback_shell, true);
            }
        };
        let ending = unsafe { GetSystemMetrics(SM_SHUTTINGDOWN) } != 0;
        let now_ms = started.elapsed().as_millis() as u64;
        let decision = policy.on_exit(code, now_ms, ending);
        log::info(&format!("shell exited with 0x{code:08X}; session ending: {ending}; decision: {decision:?}"));
        match decision {
            Decision::Stop => return 0,
            Decision::Restart => std::thread::sleep(Duration::from_millis(300)),
            Decision::Fallback => return start_fallback(&cfg.shell.fallback_shell, true),
        }
    }
}

/// Wait for the shell to exit, checking every two seconds that its taskbar
/// answers; one silent for `hang_secs` is dumped and ended. Its exit code.
fn watch(mut child: Child, hang_secs: u64) -> u32 {
    let pid = child.id();
    let mut clock = HangClock::new(hang_secs);
    let t0 = Instant::now();
    loop {
        match child.wait_timeout_ms(2000) {
            Some(code) => return code,
            None => {
                // Before its taskbar exists there is nothing to ask.
                let Some(h) = taskbar_of(pid) else { continue };
                let answered =
                    unsafe { SendMessageTimeoutW(h, WM_NULL, WPARAM(0), LPARAM(0), SMTO_ABORTIFHUNG | SMTO_BLOCK, 1500, None).0 != 0 };
                let now = t0.elapsed().as_millis() as u64;
                if !answered {
                    log::warn(&format!("shell not answering for {:.1} s", clock.silent_ms(now) as f64 / 1000.0));
                }
                if clock.observe(answered, now) {
                    let secs = clock.silent_ms(now) / 1000;
                    let process = HANDLE(child.as_raw_handle());
                    let report = wex_win::crash::report_hang("wexplorer", "shell", process, pid, secs);
                    log::error(&format!("shell not responding for {secs} s; ending it (report: {report:?})"));
                    let _ = child.kill();
                    let _ = child.wait();
                    return EXIT_HUNG;
                }
            }
        }
    }
}

trait WaitTimeout {
    fn wait_timeout_ms(&mut self, ms: u64) -> Option<u32>;
}

impl WaitTimeout for Child {
    /// The exit code once it has exited, waiting up to `ms`.
    fn wait_timeout_ms(&mut self, ms: u64) -> Option<u32> {
        let until = Instant::now() + Duration::from_millis(ms);
        loop {
            match self.try_wait() {
                Ok(Some(s)) => return Some(s.code().map(|c| c as u32).unwrap_or(u32::MAX)),
                Ok(None) if Instant::now() < until => std::thread::sleep(Duration::from_millis(100)),
                Ok(None) => return None,
                Err(_) => return Some(u32::MAX),
            }
        }
    }
}

/// The shell's taskbar window (`Shell_TrayWnd` of process `pid`), which its
/// UI thread owns.
fn taskbar_of(pid: u32) -> Option<HWND> {
    struct Find {
        pid: u32,
        found: Option<HWND>,
    }
    unsafe extern "system" fn each(h: HWND, lp: LPARAM) -> BOOL {
        let f = unsafe { &mut *(lp.0 as *mut Find) };
        let mut owner = 0u32;
        unsafe { GetWindowThreadProcessId(h, Some(&mut owner)) };
        if owner == f.pid {
            let mut buf = [0u16; 32];
            let n = unsafe { GetClassNameW(h, &mut buf) } as usize;
            if String::from_utf16_lossy(&buf[..n]) == "Shell_TrayWnd" {
                f.found = Some(h);
                return false.into();
            }
        }
        true.into()
    }
    let mut f = Find { pid, found: None };
    unsafe {
        let _ = EnumWindows(Some(each), LPARAM(&mut f as *mut Find as isize));
    }
    f.found
}

/// Start the fallback shell (explorer.exe). The supervisor `wait`s until it
/// exits: Winlogon restarts the configured shell when its process ends
/// (`AutoRestartShell`), and that must not happen while explorer runs.
pub fn start_fallback(program: &str, wait: bool) -> u32 {
    log::warn(&format!("starting fallback shell {program}"));
    super::apphost::stop();
    match Command::new(program).spawn() {
        Ok(mut child) => {
            if wait {
                let _ = child.wait();
            }
            0
        }
        Err(e) => {
            log::error(&format!("fallback shell failed to start: {e}"));
            1
        }
    }
}

pub fn is_supervised() -> bool {
    std::env::var_os(SUPERVISED_ENV).is_some()
}
