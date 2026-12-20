//! wex-media: wexplorer's media app. Photos (with simple editing), video and
//! music in one program: a library of the Music folder, a queue, subtitles,
//! speed, a mini player, media keys and the lock screen's media card. It
//! also draws Quick Look for the file manager (`--peek`).
//!
//! Decoding is FFmpeg's (LGPL DLLs beside the program, loaded at start);
//! photos go through WIC first.
#![cfg_attr(windows, windows_subsystem = "windows")]

#[cfg(windows)]
mod access;
#[cfg(windows)]
mod app;
#[cfg(windows)]
mod fake_ytdlp;
#[cfg(windows)]
mod ff;
#[cfg(windows)]
mod ffi;
#[cfg(windows)]
mod image;
#[cfg(windows)]
mod library;
#[cfg(windows)]
mod net;
#[cfg(windows)]
mod online;
#[cfg(windows)]
mod paint;
#[cfg(windows)]
mod peek;
#[cfg(windows)]
mod player;
#[cfg(windows)]
mod selftest;
#[cfg(windows)]
mod smtc;
#[cfg(windows)]
mod theme;
#[cfg(windows)]
mod ytdlp;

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

/// A line in the log (the self-test's folder, else %TEMP%\wex-media.log).
#[cfg(windows)]
pub fn log(line: &str) {
    log_file::write(line);
}

#[cfg(windows)]
#[derive(Debug, Default)]
struct Args {
    files: Vec<std::path::PathBuf>,
    peek: Option<std::path::PathBuf>,
    owner: isize,
    selftest: Option<std::path::PathBuf>,
    /// Crash on purpose (`panic` or `exception`), to test crash reports.
    crash_test: Option<String>,
    /// Go round the pages for this many minutes, then quit (the soak test).
    soak: Option<f64>,
    samples: Option<std::path::PathBuf>,
    config: Option<std::path::PathBuf>,
    music_dir: Option<std::path::PathBuf>,
}

#[cfg(windows)]
fn parse_args(args: &[String]) -> Args {
    let mut a = Args::default();
    let mut it = args.iter();
    while let Some(s) = it.next() {
        match s.as_str() {
            "--peek" => a.peek = it.next().map(Into::into),
            "--owner" => a.owner = it.next().and_then(|v| v.parse().ok()).unwrap_or(0),
            "--selftest" => a.selftest = it.next().map(Into::into),
            "--crash-test" => a.crash_test = it.next().cloned(),
            "--soak" => a.soak = it.next().and_then(|v| v.parse().ok()),
            "--samples" => a.samples = it.next().map(Into::into),
            "--config" => a.config = it.next().map(Into::into),
            "--music-dir" => a.music_dir = it.next().map(Into::into),
            other if !other.starts_with("--") => a.files.push(other.into()),
            _ => {}
        }
    }
    a
}

#[cfg(windows)]
fn main() {
    if let Some(code) = fake_ytdlp::run_if_asked() {
        std::process::exit(code);
    }
    use windows::Win32::Foundation::HWND;
    use windows::Win32::Media::timeBeginPeriod;
    use windows::Win32::System::Com::{CoInitializeEx, COINIT_APARTMENTTHREADED, COINIT_DISABLE_OLE1DDE};
    use windows::Win32::UI::HiDpi::{SetProcessDpiAwarenessContext, DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2};
    use windows::Win32::UI::WindowsAndMessaging::*;

    let raw: Vec<String> = std::env::args().skip(1).collect();
    let args = parse_args(&raw);
    let log_path = match &args.selftest {
        Some(dir) => {
            let _ = std::fs::create_dir_all(dir);
            dir.join("wex-media.log")
        }
        None if args.peek.is_some() => std::env::temp_dir().join("wex-media-peek.log"),
        None => std::env::temp_dir().join("wex-media.log"),
    };
    let _ = std::fs::remove_file(&log_path);
    if let Ok(mut p) = log_file::PATH.lock() {
        *p = Some(log_path);
    }
    log(&format!("wex-media {} starting: {raw:?}", env!("CARGO_PKG_VERSION")));
    wex_win::crash::install("wex-media", if args.selftest.is_some() { "selftest" } else { "app" }, log);
    if let Some(how) = &args.crash_test {
        wex_win::crash::crash_test(how);
        std::process::exit(3);
    }
    match ff::version_string() {
        Some(v) => log(&format!("FFmpeg {v}")),
        None => log(&format!("FFmpeg not loaded: {}", ff::load_error().unwrap_or_default())),
    }
    unsafe {
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE);
        timeBeginPeriod(1);
    }
    let files: Vec<std::path::PathBuf> = args.files.iter().map(|f| std::path::absolute(f).unwrap_or_else(|_| f.clone())).collect();
    // One window: a second start hands its files to the first.
    if args.selftest.is_none() && args.peek.is_none() && args.soak.is_none() {
        if let Some(h) = app::existing(app::CLASS) {
            log("already open: handing the files over");
            app::send_paths(h, app::COPY_OPEN, &files);
            unsafe {
                if IsIconic(h).as_bool() {
                    let _ = ShowWindow(h, SW_RESTORE);
                }
                let _ = SetForegroundWindow(h);
            }
            return;
        }
    }
    let config = args.config.clone().or_else(|| args.selftest.as_ref().map(|d| d.join("config.toml")));
    if let Some(dir) = &args.selftest {
        // The self-test's own config, so saving settings touches nothing else.
        let _ = std::fs::write(dir.join("config.toml"), "[theme]\nmode = \"light\"\n");
    }
    let opts = app::Options {
        files: if args.selftest.is_some() { Vec::new() } else { files },
        peek: args.peek.clone().map(|p| (std::path::absolute(&p).unwrap_or(p), HWND(args.owner as *mut _))),
        config,
        selftest: args.selftest.clone(),
        music_dir: args.music_dir.clone(),
    };
    let hwnd = match app::App::create(&opts) {
        Ok(h) => h,
        Err(e) => {
            log(&format!("couldn't open the window: {e}"));
            std::process::exit(2);
        }
    };
    if let Some(dir) = args.selftest {
        let ok = selftest::run(hwnd, &dir, args.samples.as_deref());
        quit(if ok { 0 } else { 1 });
    }
    if let Some(m) = args.soak {
        selftest::soak(m, args.samples.as_deref());
        quit(0);
    }
    run_loop();
    log("closed");
    quit(0);
}

/// Pumps messages until the window closes, giving the app a turn after
/// each batch: frames are shown on time without a timer's coarse steps.
#[cfg(windows)]
pub fn run_loop() {
    use windows::Win32::UI::WindowsAndMessaging::*;
    loop {
        unsafe {
            let mut msg = MSG::default();
            while PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE).as_bool() {
                if msg.message == WM_QUIT {
                    return;
                }
                let _ = TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
        }
        let wait = app::with(|a| a.tick()).unwrap_or(250);
        unsafe {
            MsgWaitForMultipleObjectsEx(None, wait, QS_ALLINPUT, MWMO_INPUTAVAILABLE);
        }
    }
}

/// Whatever closing waits on, the process ends within two seconds of this.
#[cfg(windows)]
pub fn exit_soon(code: u32) {
    static ONCE: std::sync::Once = std::sync::Once::new();
    ONCE.call_once(|| {
        std::thread::spawn(move || {
            std::thread::sleep(std::time::Duration::from_secs(2));
            log("closing took too long: ending now");
            unsafe {
                let _ = windows::Win32::System::Threading::TerminateProcess(windows::Win32::System::Threading::GetCurrentProcess(), code);
            }
        });
    });
}

/// Let the window's graphics and the player go while everything they use
/// is still there, then end the process at once: what Windows would tear
/// down at exit (thread-local COM and Direct2D objects) has nothing to say.
#[cfg(windows)]
fn quit(code: u32) -> ! {
    exit_soon(code);
    let app = app::APP.with(|a| a.borrow_mut().take());
    drop(app);
    log(&format!("exit {code}"));
    unsafe {
        let _ = windows::Win32::System::Threading::TerminateProcess(windows::Win32::System::Threading::GetCurrentProcess(), code);
    }
    std::process::exit(code as i32)
}

#[cfg(not(windows))]
fn main() {
    eprintln!("wex-media runs on Windows.");
}
