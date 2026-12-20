//! wex-taskmgr: wexplorer's Task Manager. Its own program, so it still
//! opens when the shell hangs, and can restart the shell.
//!
//! Windows starts it for taskmgr.exe (Ctrl+Shift+Esc, Ctrl+Alt+Del, Run)
//! when the installer sets it as taskmgr.exe's debugger: then the first
//! argument is taskmgr.exe's own path, followed by taskmgr's switches.
#![cfg_attr(windows, windows_subsystem = "windows")]

#[cfg(windows)]
mod access;
#[cfg(windows)]
mod app;
#[cfg(windows)]
mod paint;
#[cfg(windows)]
mod selftest;
#[cfg(windows)]
mod sys;
#[cfg(windows)]
mod tables;
#[cfg(windows)]
mod theme;

#[cfg(windows)]
mod log_file {
    use std::io::Write;
    use std::path::PathBuf;
    use std::sync::Mutex;

    pub static PATH: Mutex<Option<PathBuf>> = Mutex::new(None);

    pub fn write(line: &str) {
        let Ok(p) = PATH.lock() else { return };
        let Some(p) = p.as_ref() else { return };
        if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(p) {
            let t = crate::app::now();
            let _ = writeln!(f, "[{t:9.3}] {line}");
        }
    }
}

/// A line in the log (the self-test's folder, else %TEMP%\wex-taskmgr.log).
#[cfg(windows)]
pub fn log(line: &str) {
    log_file::write(line);
}

#[cfg(windows)]
#[derive(Debug, Default, PartialEq)]
struct Args {
    page: Option<wex_core::taskmgr::Page>,
    selftest: Option<std::path::PathBuf>,
    /// Crash on purpose (`panic` or `exception`), to test crash reports.
    crash_test: Option<String>,
    /// Go round the pages for this many minutes, then quit (the soak test).
    soak: Option<f64>,
    config: Option<std::path::PathBuf>,
    elevated_restart: bool,
    /// Sleep this long and quit (the self-test's stand-in processes).
    sleep: Option<u64>,
    /// Start a sleeper, then sleep (a process tree for the self-test).
    sleep_tree: bool,
}

#[cfg(windows)]
fn parse_args(args: &[String]) -> Args {
    use wex_core::taskmgr::Page;
    let mut a = Args::default();
    let mut it = args.iter().peekable();
    while let Some(s) = it.next() {
        match s.as_str() {
            "--page" => a.page = it.next().map(|p| Page::parse(p)),
            "--selftest" => a.selftest = it.next().map(Into::into),
            "--crash-test" => a.crash_test = it.next().cloned(),
            "--soak" => a.soak = it.next().and_then(|v| v.parse().ok()),
            "--config" => a.config = it.next().map(Into::into),
            "--elevated-restart" => a.elevated_restart = true,
            "--sleep" => a.sleep = it.next().and_then(|v| v.parse().ok()),
            "--sleep-tree" => a.sleep_tree = true,
            // taskmgr.exe's switches, as Windows passes them on.
            "/startup" => a.page = Some(Page::Startup),
            other => {
                // The path of taskmgr.exe itself (IFEO), "/0", "/4"... are ignored.
                let _ = other;
            }
        }
    }
    a
}

#[cfg(windows)]
fn main() {
    use windows::Win32::System::Com::{CoInitializeEx, COINIT_APARTMENTTHREADED, COINIT_DISABLE_OLE1DDE};
    use windows::Win32::UI::HiDpi::{SetProcessDpiAwarenessContext, DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2};
    use windows::Win32::UI::WindowsAndMessaging::*;

    let raw: Vec<String> = std::env::args().skip(1).collect();
    let args = parse_args(&raw);
    if args.sleep_tree {
        if let Ok(me) = std::env::current_exe() {
            let _ = std::process::Command::new(me).args(["--sleep", "120"]).spawn();
        }
        std::thread::sleep(std::time::Duration::from_secs(120));
        return;
    }
    if let Some(secs) = args.sleep {
        std::thread::sleep(std::time::Duration::from_secs(secs));
        return;
    }
    let log_path = match &args.selftest {
        Some(dir) => {
            let _ = std::fs::create_dir_all(dir);
            dir.join("wex-taskmgr.log")
        }
        None => std::env::temp_dir().join("wex-taskmgr.log"),
    };
    let _ = std::fs::remove_file(&log_path);
    if let Ok(mut p) = log_file::PATH.lock() {
        *p = Some(log_path);
    }
    log(&format!("wex-taskmgr {} starting: {raw:?}", env!("CARGO_PKG_VERSION")));
    wex_win::crash::install("wex-taskmgr", if args.selftest.is_some() { "selftest" } else { "app" }, log);
    if let Some(how) = &args.crash_test {
        wex_win::crash::crash_test(how);
        std::process::exit(3);
    }
    unsafe {
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE);
    }
    // One window: a second start brings the first to the front.
    if args.selftest.is_none() && args.soak.is_none() {
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(if args.elevated_restart { 3 } else { 0 });
        loop {
            match app::existing() {
                Some(h) if std::time::Instant::now() >= deadline => {
                    log("already open: showing that window");
                    unsafe {
                        if IsIconic(h).as_bool() {
                            let _ = ShowWindow(h, SW_RESTORE);
                        }
                        let _ = SetForegroundWindow(h);
                    }
                    return;
                }
                Some(_) => std::thread::sleep(std::time::Duration::from_millis(100)),
                None => break,
            }
        }
    }
    let opts =
        app::Options { page: args.page, config: args.config.clone().or_else(|| args.selftest.as_ref().map(|d| d.join("config.toml"))) };
    if let Some(dir) = &args.selftest {
        // The self-test's own config, so saving settings touches nothing else.
        let _ = std::fs::write(dir.join("config.toml"), "[theme]\nmode = \"light\"\n");
    }
    let hwnd = match app::App::create(&opts) {
        Ok(h) => h,
        Err(e) => {
            log(&format!("couldn't open the window: {e}"));
            std::process::exit(2);
        }
    };
    if let Some(dir) = args.selftest {
        let ok = selftest::run(hwnd, &dir);
        quit(if ok { 0 } else { 1 });
    }
    if let Some(m) = args.soak {
        selftest::soak(m);
        quit(0);
    }
    unsafe {
        let mut msg = MSG::default();
        while GetMessageW(&mut msg, None, 0, 0).as_bool() {
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    }
    log("closed");
    quit(0);
}

/// Let the window's graphics and the sampler go while everything they use
/// is still there, then end the process at once: what Windows would tear
/// down at exit (thread-local COM and Direct2D objects) has nothing to say.
#[cfg(windows)]
fn quit(code: u32) -> ! {
    let app = app::APP.with(|a| a.borrow_mut().take());
    drop(app);
    unsafe {
        let _ = windows::Win32::System::Threading::TerminateProcess(windows::Win32::System::Threading::GetCurrentProcess(), code);
    }
    std::process::exit(code as i32)
}

#[cfg(not(windows))]
fn main() {
    eprintln!("wex-taskmgr runs on Windows.");
}
