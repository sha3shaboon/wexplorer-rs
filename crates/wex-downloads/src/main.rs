//! wex-downloads: wexplorer's download manager. Its own program, like the
//! Task Manager: a window with its own taskbar button, which the shell's
//! island and the browser extension talk to.
//!
//! - `wex-downloads [URL...]` opens the window (or the running one) and
//!   adds the links; `--add URL` the same.
//! - Browsers start it as their native messaging host (the extension's
//!   origin as the argument, or `--native-messaging`): then it answers on
//!   stdin and stdout and hands downloads to the window.
//! - `--selftest DIR` runs the checks against a server of its own.
#![cfg_attr(windows, windows_subsystem = "windows")]
// Off Windows only the logic is built (for its tests).
#![cfg_attr(not(windows), allow(dead_code))]

#[cfg(windows)]
mod access;
#[cfg(windows)]
mod app;
#[cfg(windows)]
mod drop;
mod engine;
mod layout;
mod native;
#[cfg(windows)]
mod paint;
#[cfg(windows)]
mod selftest;
mod server;

/// The config file the native messaging host reads, when not the account's
/// own (the self-test sets it for the hosts it starts).
pub const CONFIG_ENV: &str = "WEX_DOWNLOADS_CONFIG";
#[cfg(windows)]
mod shellmsg;
#[cfg(windows)]
mod theme;
#[cfg(windows)]
mod winhttp;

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

/// A line in the log (the self-test's folder, else %TEMP%\wex-downloads.log).
#[cfg(windows)]
pub fn log(line: &str) {
    log_file::write(line);
}

#[derive(Debug, Default, PartialEq)]
struct Args {
    add: Vec<String>,
    selftest: Option<std::path::PathBuf>,
    config: Option<std::path::PathBuf>,
    native: bool,
    background: bool,
}

fn parse_args(args: &[String]) -> Args {
    let mut a = Args::default();
    let mut it = args.iter();
    while let Some(s) = it.next() {
        match s.as_str() {
            "--add" => a.add.extend(it.next().cloned()),
            "--selftest" => a.selftest = it.next().map(Into::into),
            "--config" => a.config = it.next().map(Into::into),
            "--native-messaging" => a.native = true,
            "--background" => a.background = true,
            // Chrome and Edge pass the extension's origin; Firefox the
            // host manifest's path and the extension's id.
            o if o.starts_with("chrome-extension://") => a.native = true,
            o if o.to_ascii_lowercase().ends_with(".json") && args.len() == 2 => a.native = true,
            o if wex_core::downloads::can_fetch(o) => a.add.push(o.to_owned()),
            _ => {}
        }
    }
    a
}

/// The native messaging host: answer the extension until it goes.
#[cfg(windows)]
fn native_host() {
    // A browser starts it with the account's config; the self-test names its own.
    let path = std::env::var_os(CONFIG_ENV).map(std::path::PathBuf::from);
    let cfg = theme::load(path.as_deref());
    let (enabled, exclude, _) = app::host_settings(&cfg);
    log(&format!("native messaging host: hand-off {}", if enabled { "on" } else { "off" }));
    let mut input = std::io::stdin().lock();
    let mut output = std::io::stdout().lock();
    let r = native::serve(&mut input, &mut output, |req| native::decide(req, enabled, &exclude, app::deliver));
    if let Err(e) = r {
        log(&format!("native messaging host: {e}"));
    }
}

#[cfg(windows)]
fn main() {
    use windows::Win32::System::Ole::OleInitialize;
    use windows::Win32::UI::HiDpi::{SetProcessDpiAwarenessContext, DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2};
    use windows::Win32::UI::WindowsAndMessaging::*;

    let raw: Vec<String> = std::env::args().skip(1).collect();
    let args = parse_args(&raw);
    let log_path = match &args.selftest {
        Some(dir) => {
            let _ = std::fs::create_dir_all(dir);
            dir.join("wex-downloads.log")
        }
        None if args.native => std::env::temp_dir().join("wex-downloads-host.log"),
        None => std::env::temp_dir().join("wex-downloads.log"),
    };
    if !args.native {
        let _ = std::fs::remove_file(&log_path);
    }
    if let Ok(mut p) = log_file::PATH.lock() {
        *p = Some(log_path);
    }
    log(&format!("wex-downloads {} starting: {} argument(s)", env!("CARGO_PKG_VERSION"), raw.len()));
    wex_win::crash::install("wex-downloads", if args.selftest.is_some() { "selftest" } else { "app" }, log);
    if args.native {
        native_host();
        return;
    }
    unsafe {
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        let _ = OleInitialize(None);
    }
    // One window: a second start hands its links to the first.
    if args.selftest.is_none() {
        if let Some(h) = app::existing() {
            for url in &args.add {
                let m = native::AddMsg { url: url.clone(), origin: wex_core::downloads::Origin::Palette, ..Default::default() };
                app::send(h, app::COPY_ADD, &serde_json::to_vec(&m).unwrap_or_default());
            }
            if !args.background {
                app::send(h, app::COPY_SHOW, &[]);
            }
            return;
        }
    }
    let (config, store) = match &args.selftest {
        Some(dir) => {
            let _ = std::fs::write(
                dir.join("config.toml"),
                format!("[theme]\nmode = \"light\"\n\n[downloads]\nfolder = {}\n", toml_str(&dir.join("files").to_string_lossy())),
            );
            (Some(dir.join("config.toml")), Some(dir.join("downloads.toml")))
        }
        None => (args.config.clone(), None),
    };
    let opts = app::Options { config, store, hidden: args.background };
    let hwnd = match app::App::create(&opts) {
        Ok(h) => h,
        Err(e) => {
            log(&format!("couldn't open the window: {e}"));
            std::process::exit(2);
        }
    };
    for url in &args.add {
        app::with(|a| a.add(&native::AddMsg { url: url.clone(), origin: wex_core::downloads::Origin::Palette, ..Default::default() }));
    }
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

#[cfg(windows)]
fn toml_str(s: &str) -> String {
    toml::Value::String(s.to_owned()).to_string()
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
    eprintln!("wex-downloads runs on Windows.");
}

#[cfg(test)]
mod tests {
    use super::*;

    fn s(v: &[&str]) -> Vec<String> {
        v.iter().map(|x| x.to_string()).collect()
    }

    #[test]
    fn arguments() {
        assert_eq!(parse_args(&s(&["https://a/b", "--add", "http://c/d"])).add, vec!["https://a/b", "http://c/d"]);
        assert!(parse_args(&s(&["chrome-extension://abcdefghijklmnop/"])).native);
        assert!(parse_args(&s(&["C:\\x\\com.wexplorer.downloads.json", "downloads@wexplorer"])).native);
        assert!(!parse_args(&s(&["notes.json"])).native);
        assert!(parse_args(&s(&["--background"])).background);
        assert!(parse_args(&s(&["ftp://x"])).add.is_empty());
    }
}
