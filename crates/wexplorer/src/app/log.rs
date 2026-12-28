//! Minimal append-only file log (rotated at 1 MiB). The shell has no
//! console, so this is where crashes and decisions are recorded.

use std::fs::{self, File, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

static LOG: Mutex<Option<(File, &'static str)>> = Mutex::new(None);
static PATH: Mutex<Option<PathBuf>> = Mutex::new(None);

pub fn init(path: &Path, role: &'static str) {
    if let Some(dir) = path.parent() {
        let _ = fs::create_dir_all(dir);
    }
    if fs::metadata(path).map(|m| m.len() > 1 << 20).unwrap_or(false) {
        let _ = fs::rename(path, path.with_extension("log.1"));
    }
    if let Ok(f) = OpenOptions::new().create(true).append(true).open(path) {
        *LOG.lock().unwrap_or_else(|e| e.into_inner()) = Some((f, role));
        *PATH.lock().unwrap_or_else(|e| e.into_inner()) = Some(path.to_owned());
    }
}

fn write(level: &str, msg: &str) {
    let st = unsafe { windows::Win32::System::SystemInformation::GetLocalTime() };
    let pid = std::process::id();
    if let Some((f, role)) = LOG.lock().unwrap_or_else(|e| e.into_inner()).as_mut() {
        let _ = writeln!(
            f,
            "{:04}-{:02}-{:02} {:02}:{:02}:{:02}.{:03} [{pid} {role}] {level} {msg}",
            st.wYear, st.wMonth, st.wDay, st.wHour, st.wMinute, st.wSecond, st.wMilliseconds
        );
    }
}

pub fn info(msg: &str) {
    write("INFO ", msg);
}

pub fn warn(msg: &str) {
    write("WARN ", msg);
}

pub fn error(msg: &str) {
    write("ERROR", msg);
}

/// `std::thread::spawn`, with the thread named (`what`), so a busy one can
/// be told apart (the idle checks name the busiest threads).
pub fn spawn<F, T>(what: &str, f: F) -> std::thread::JoinHandle<T>
where
    F: FnOnce() -> T + Send + 'static,
    T: Send + 'static,
{
    match std::thread::Builder::new().name(what.to_owned()).spawn(f) {
        Ok(h) => h,
        Err(e) => panic!("{what} thread: {e}"),
    }
}
