//! What the indexer and the pipe server share, the stop signal and the log.

use std::io::Write;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, RwLock};
use std::time::Duration;

use windows::core::PCWSTR;
use windows::Win32::Foundation::{CloseHandle, HANDLE, WAIT_OBJECT_0};
use windows::Win32::System::Threading::{CreateEventW, SetEvent, WaitForSingleObject};
use windows::Win32::UI::Shell::{FOLDERID_LocalAppData, SHGetKnownFolderPath, KF_FLAG_DEFAULT};

use wex_core::findex::index::Index;

pub struct Shared {
    pub index: RwLock<Index>,
    /// Everything listed once; changes are being followed.
    pub ready: AtomicBool,
    /// "service" or "user".
    pub mode: &'static str,
    /// Look at each result as the asking user (the service), or not (the
    /// per-user indexer, which is that user).
    pub impersonate: bool,
}

impl Shared {
    pub fn new(mode: &'static str, impersonate: bool) -> Shared {
        Shared { index: RwLock::new(Index::new()), ready: AtomicBool::new(false), mode, impersonate }
    }

    pub fn is_ready(&self) -> bool {
        self.ready.load(Ordering::Acquire)
    }
}

/// A manual-reset event: set once, to stop every thread.
pub struct Stop {
    pub event: HANDLE,
    flag: AtomicBool,
}

// The event handle is used from every thread, which is what it is for.
unsafe impl Send for Stop {}
unsafe impl Sync for Stop {}

impl Stop {
    pub fn new() -> Stop {
        let event = unsafe { CreateEventW(None, true, false, PCWSTR::null()) }.unwrap_or_default();
        Stop { event, flag: AtomicBool::new(false) }
    }

    pub fn set(&self) {
        self.flag.store(true, Ordering::Release);
        unsafe {
            let _ = SetEvent(self.event);
        }
    }

    pub fn is_set(&self) -> bool {
        self.flag.load(Ordering::Acquire)
    }

    /// Sleep up to `d`; true if stopped meanwhile.
    pub fn wait(&self, d: Duration) -> bool {
        if self.event.is_invalid() {
            std::thread::sleep(d);
            return self.is_set();
        }
        unsafe { WaitForSingleObject(self.event, d.as_millis().min(u32::MAX as u128) as u32) == WAIT_OBJECT_0 }
    }
}

impl Drop for Stop {
    fn drop(&mut self) {
        if !self.event.is_invalid() {
            unsafe {
                let _ = CloseHandle(self.event);
            }
        }
    }
}

/// `%LOCALAPPDATA%\wexplorer\search` of whoever runs this (for the service,
/// LocalSystem's own profile, which other users cannot open).
pub fn data_dir() -> PathBuf {
    let base = unsafe { SHGetKnownFolderPath(&FOLDERID_LocalAppData, KF_FLAG_DEFAULT, None) }
        .ok()
        .map(|p| {
            let s = unsafe { p.to_string() }.unwrap_or_default();
            unsafe { windows::Win32::System::Com::CoTaskMemFree(Some(p.0 as *const _)) };
            PathBuf::from(s)
        })
        .filter(|p| !p.as_os_str().is_empty())
        .or_else(|| std::env::var_os("LOCALAPPDATA").map(PathBuf::from))
        .unwrap_or_else(std::env::temp_dir);
    let dir = base.join("wexplorer").join("search");
    let _ = std::fs::create_dir_all(&dir);
    dir
}

static LOG: Mutex<Option<PathBuf>> = Mutex::new(None);

pub fn set_log(path: PathBuf) {
    // Start a fresh log past 1 MB.
    if std::fs::metadata(&path).is_ok_and(|m| m.len() > 1 << 20) {
        let _ = std::fs::rename(&path, path.with_extension("old.log"));
    }
    if let Ok(mut l) = LOG.lock() {
        *l = Some(path);
    }
}

pub fn log(line: &str) {
    let Ok(l) = LOG.lock() else { return };
    let Some(p) = l.as_ref() else { return };
    if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(p) {
        let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0);
        let _ = writeln!(f, "[{}] {line}", wex_core::crash::civil(now));
    }
}
