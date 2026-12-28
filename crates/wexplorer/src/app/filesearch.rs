//! Asking the file search index from the shell, off the UI thread, and
//! starting this user's own indexer when there is no search service.
//!
//! One worker answers the latest question only: typing faster than the
//! index answers skips the questions in between.

use std::os::windows::process::CommandExt;
use std::sync::{Arc, Condvar, Mutex, OnceLock};
use std::time::{Duration, Instant};

use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::UI::WindowsAndMessaging::{PostMessageW, WM_APP};

use wex_core::findex::proto::{HitOut, Request};

use super::log;

/// A `Box<FileHits>` in lParam.
pub const WM_WEX_FILEHITS: u32 = WM_APP + 30;

pub struct FileHits {
    pub query: String,
    pub hits: Vec<HitOut>,
    pub error: Option<String>,
    pub ms: f64,
}

struct Job {
    target: isize,
    query: String,
    limit: usize,
}

type Slot = Arc<(Mutex<Option<Job>>, Condvar)>;

static SLOT: OnceLock<Slot> = OnceLock::new();

fn worker(slot: Slot) {
    loop {
        let job = {
            let (m, cv) = &*slot;
            let mut g = m.lock().unwrap_or_else(|e| e.into_inner());
            while g.is_none() {
                g = cv.wait(g).unwrap_or_else(|e| e.into_inner());
            }
            g.take()
        };
        let Some(job) = job else { continue };
        let t0 = Instant::now();
        let req = Request::new(&job.query, None, job.limit);
        let (hits, error) = match wex_win::search::query(&req, Duration::from_secs(3)) {
            Ok(r) => (r.hits, r.error),
            Err(e) => (Vec::new(), Some(e)),
        };
        let ms = t0.elapsed().as_secs_f64() * 1000.0;
        let msg = Box::into_raw(Box::new(FileHits { query: job.query, hits, error, ms }));
        unsafe {
            if PostMessageW(Some(HWND(job.target as *mut _)), WM_WEX_FILEHITS, WPARAM(0), LPARAM(msg as isize)).is_err() {
                drop(Box::from_raw(msg));
            }
        }
    }
}

/// Ask for files named like `query`; the answer comes to `target` as
/// [`WM_WEX_FILEHITS`]. A question not yet asked is replaced.
pub fn ask(target: HWND, query: &str, limit: usize) {
    let slot = SLOT.get_or_init(|| {
        let slot: Slot = Arc::new((Mutex::new(None), Condvar::new()));
        let s = slot.clone();
        let _ = std::thread::Builder::new().name("filesearch".into()).spawn(move || worker(s));
        slot
    });
    let (m, cv) = &**slot;
    *m.lock().unwrap_or_else(|e| e.into_inner()) = Some(Job { target: target.0 as isize, query: query.to_owned(), limit });
    cv.notify_one();
}

/// Without the search service, start this user's own indexer (once per
/// sign-in; a second one leaves the first to it).
pub fn ensure_indexer(wanted: bool) {
    if !wanted {
        return;
    }
    log::spawn("filesearch", || {
        if let Some(source) = wex_win::search::available() {
            log::info(&format!("file search: {source:?} index answers"));
            return;
        }
        let Some(exe) = std::env::current_exe().ok().map(|p| p.with_file_name("wex-search.exe")).filter(|p| p.exists()) else {
            log::info("file search: no wex-search.exe beside wexplorer.exe");
            return;
        };
        // No window, below normal priority.
        match std::process::Command::new(&exe).arg("--user").creation_flags(0x0800_0000 | 0x0000_4000).spawn() {
            Ok(c) => log::info(&format!("file search: started this account's indexer (pid {})", c.id())),
            Err(e) => log::warn(&format!("file search: cannot start {}: {e}", exe.display())),
        }
    });
}
