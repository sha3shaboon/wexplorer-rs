//! Quick Look: Space in a folder window previews the focused file in
//! wex-media's `--peek` window (photos, video, songs, PDFs, text). Space or
//! Esc there closes it; its arrow keys come back here (a registered
//! message) to move the selection, and the new file is handed over with
//! `WM_COPYDATA`. Media files open in wex-media itself.

use std::path::{Path, PathBuf};

use windows::core::PCWSTR;
use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::System::DataExchange::COPYDATASTRUCT;
use windows::Win32::UI::WindowsAndMessaging::*;

use wex_win::util::wide;

use super::log;

/// wex-media's Quick Look window class and its `WM_COPYDATA` kind.
const PEEK_CLASS: &str = "WexMediaPeek";
const COPY_PEEK: usize = 2;

/// wex-media.exe beside wexplorer.exe.
pub fn media_exe() -> Option<PathBuf> {
    std::env::current_exe().ok().map(|p| p.with_file_name("wex-media.exe")).filter(|p| p.exists())
}

/// The message Quick Look sends its owner for an arrow key (wParam: the key).
pub fn nav_message() -> u32 {
    static MSG: std::sync::OnceLock<u32> = std::sync::OnceLock::new();
    *MSG.get_or_init(|| {
        let n = wide("WexplorerPeekNav");
        unsafe { RegisterWindowMessageW(PCWSTR(n.as_ptr())) }
    })
}

pub fn window() -> Option<HWND> {
    let c = wide(PEEK_CLASS);
    unsafe { FindWindowW(PCWSTR(c.as_ptr()), PCWSTR::null()).ok().filter(|h| !h.is_invalid()) }
}

/// Space: close an open Quick Look, else open one for `path`.
pub fn toggle(owner: HWND, path: &Path) {
    if let Some(w) = window() {
        unsafe {
            let _ = PostMessageW(Some(w), WM_CLOSE, WPARAM(0), LPARAM(0));
        }
        return;
    }
    let Some(exe) = media_exe() else {
        log::warn("Quick Look: wex-media.exe isn't installed beside wexplorer.exe");
        return;
    };
    // Starting a process takes tens of milliseconds (more while a virus
    // scanner looks at it): not on the thread that draws.
    let (path, owner) = (path.to_path_buf(), owner.0 as isize);
    log::spawn("quicklook", move || {
        let r = std::process::Command::new(exe).arg("--peek").arg(path).arg("--owner").arg(owner.to_string()).spawn();
        if let Err(e) = r {
            log::warn(&format!("Quick Look: couldn't start wex-media: {e}"));
        }
    });
}

/// Shows `path` in the open Quick Look window, if there is one.
pub fn show(path: &Path) {
    let Some(w) = window() else { return };
    let mut data: Vec<u16> = path.to_string_lossy().encode_utf16().collect();
    data.extend([0, 0]);
    let cds = COPYDATASTRUCT { dwData: COPY_PEEK, cbData: (data.len() * 2) as u32, lpData: data.as_ptr() as *mut _ };
    unsafe {
        let mut res = 0usize;
        SendMessageTimeoutW(w, WM_COPYDATA, WPARAM(0), LPARAM(&cds as *const _ as isize), SMTO_ABORTIFHUNG, 2000, Some(&mut res));
    }
}

/// Opens media files in wex-media (one window: it queues them). False when
/// wex-media isn't there.
pub fn open_media(paths: &[String]) -> bool {
    let Some(exe) = media_exe() else { return false };
    let paths = paths.to_vec();
    log::spawn("quicklook", move || {
        if let Err(e) = std::process::Command::new(exe).args(paths).spawn() {
            log::warn(&format!("couldn't start wex-media: {e}"));
        }
    });
    true
}
