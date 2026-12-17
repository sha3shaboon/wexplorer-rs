//! The supervisor: the process Windows starts as the shell. It runs the
//! real shell as a child process and applies [`CrashPolicy`] when it exits,
//! so a crash costs a second of flicker instead of a black screen.

use std::process::Command;
use std::time::{Duration, Instant};

use wex_core::watchdog::{CrashPolicy, Decision};
use windows::Win32::UI::WindowsAndMessaging::{GetSystemMetrics, SM_SHUTTINGDOWN};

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
        let status = Command::new(&exe).args(opts.child_args()).env(SUPERVISED_ENV, "1").status();
        let code = match status {
            Ok(s) => s.code().map(|c| c as u32).unwrap_or(u32::MAX),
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
