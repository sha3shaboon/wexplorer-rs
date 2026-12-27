//! wex-lock: wexplorer's lock screen (M28).
//!
//! - `wex-lock --preview` shows the lock screen on your own desktop, to
//!   see how it looks: nothing is locked, and no password is checked.
//!   Esc on the curtain closes it.
//! - `wex-lock --selftest DIR` goes through the curtain and the sign-in
//!   with sample data, takes screenshots and writes `report.json`.
//!
//! On a locked PC, a small system service starts it on Windows' secure
//! desktop, and the password typed goes to Windows through wexplorer's
//! credential provider (later steps of M28).
#![cfg_attr(windows, windows_subsystem = "windows")]
// Off Windows only the logic is built (for its tests).
#![cfg_attr(not(windows), allow(dead_code))]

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
mod theme;

#[derive(Debug, Default, PartialEq)]
struct Args {
    preview: bool,
    selftest: Option<std::path::PathBuf>,
    config: Option<std::path::PathBuf>,
}

fn parse_args(args: &[String]) -> Args {
    let mut a = Args::default();
    let mut it = args.iter();
    while let Some(s) = it.next() {
        match s.as_str() {
            "--preview" => a.preview = true,
            "--selftest" => a.selftest = it.next().map(Into::into),
            "--config" => a.config = it.next().map(Into::into),
            _ => {}
        }
    }
    a
}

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
            let _ = writeln!(f, "[{:9.3}] {line}", crate::app::now());
        }
    }
}

/// A line in the log (the self-test's folder, else %TEMP%\wex-lock.log).
#[cfg(windows)]
pub fn log(line: &str) {
    log_file::write(line);
}

#[cfg(windows)]
fn main() {
    use windows::Win32::UI::HiDpi::{SetProcessDpiAwarenessContext, DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2};
    use windows::Win32::UI::WindowsAndMessaging::*;

    let raw: Vec<String> = std::env::args().skip(1).collect();
    let args = parse_args(&raw);
    let log_path = match &args.selftest {
        Some(dir) => {
            let _ = std::fs::create_dir_all(dir);
            dir.join("wex-lock.log")
        }
        None => std::env::temp_dir().join("wex-lock.log"),
    };
    let _ = std::fs::remove_file(&log_path);
    if let Ok(mut p) = log_file::PATH.lock() {
        *p = Some(log_path);
    }
    log(&format!("wex-lock {} starting: {} argument(s)", env!("CARGO_PKG_VERSION"), raw.len()));
    wex_win::crash::install("wex-lock", if args.selftest.is_some() { "selftest" } else { "app" }, log);
    if !args.preview && args.selftest.is_none() {
        log("nothing to do: wex-lock --preview shows the lock screen, --selftest DIR tests it");
        return;
    }
    unsafe {
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
    }
    let config = match &args.selftest {
        Some(dir) => {
            let _ = std::fs::write(dir.join("config.toml"), "[theme]\nmode = \"dark\"\n");
            Some(dir.join("config.toml"))
        }
        None => args.config.clone(),
    };
    let opts = app::Options { config, sample: args.selftest.is_some() };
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

/// Let the window's graphics go while everything they use is still there,
/// then end the process at once.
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
    eprintln!("wex-lock runs on Windows.");
}

#[cfg(test)]
mod tests {
    use super::*;

    fn s(v: &[&str]) -> Vec<String> {
        v.iter().map(|x| x.to_string()).collect()
    }

    #[test]
    fn arguments() {
        assert!(parse_args(&s(&["--preview"])).preview);
        assert_eq!(parse_args(&s(&["--selftest", "C:\\t"])).selftest, Some("C:\\t".into()));
        assert_eq!(parse_args(&s(&["--other"])), Args::default());
    }
}
