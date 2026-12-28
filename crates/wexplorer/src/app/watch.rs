//! Watches the config file's folder and tells the controller when it
//! changes. The thread blocks in the kernel until something happens, so it
//! costs nothing while idle.

use std::path::{Path, PathBuf};

use windows::core::PCWSTR;
use windows::Win32::Foundation::{CloseHandle, HANDLE, HWND, LPARAM, WAIT_OBJECT_0, WPARAM};
use windows::Win32::Storage::FileSystem::{
    FindCloseChangeNotification, FindFirstChangeNotificationW, FindNextChangeNotification, FILE_NOTIFY_CHANGE_DIR_NAME,
    FILE_NOTIFY_CHANGE_FILE_NAME, FILE_NOTIFY_CHANGE_LAST_WRITE, FILE_NOTIFY_CHANGE_SIZE,
};
use windows::Win32::System::Threading::{CreateEventW, SetEvent, WaitForMultipleObjects, INFINITE};
use windows::Win32::UI::WindowsAndMessaging::{PostMessageW, WM_APP};

use wex_win::util::wide;

use super::log;

pub const WM_WEX_CONFIG: u32 = WM_APP + 2;

pub struct Watcher {
    stop_event: isize,
}

impl Drop for Watcher {
    fn drop(&mut self) {
        unsafe {
            let _ = SetEvent(HANDLE(self.stop_event as *mut _));
        }
    }
}

pub fn start(config_file: &Path, notify: HWND) -> Option<Watcher> {
    let dir = config_file.parent()?.to_owned();
    let _ = std::fs::create_dir_all(&dir);
    start_dirs(vec![dir], notify, WM_WEX_CONFIG, false)
}

/// Post `msg` to `notify` whenever a file in one of `dirs` is added,
/// removed, renamed or written (with `subtree`, in subfolders too).
pub fn start_dirs(dirs: Vec<PathBuf>, notify: HWND, msg: u32, subtree: bool) -> Option<Watcher> {
    let stop = unsafe { CreateEventW(None, true, false, PCWSTR::null()) }.ok()?;
    let stop_raw = stop.0 as isize;
    let target = notify.0 as isize;
    log::spawn("watch", move || {
        let stop = HANDLE(stop_raw as *mut _);
        let filter = FILE_NOTIFY_CHANGE_LAST_WRITE | FILE_NOTIFY_CHANGE_SIZE | FILE_NOTIFY_CHANGE_FILE_NAME | FILE_NOTIFY_CHANGE_DIR_NAME;
        let mut handles = Vec::new();
        for dir in &dirs {
            let d = wide(&dir.display().to_string());
            match unsafe { FindFirstChangeNotificationW(PCWSTR(d.as_ptr()), subtree, filter) } {
                Ok(h) => handles.push(h),
                Err(e) => log::warn(&format!("cannot watch {}: {e}", dir.display())),
            }
        }
        let mut wait: Vec<HANDLE> = handles.clone();
        wait.push(stop);
        if !handles.is_empty() {
            loop {
                let r = unsafe { WaitForMultipleObjects(&wait, false, INFINITE) };
                let i = r.0.wrapping_sub(WAIT_OBJECT_0.0) as usize;
                if i >= handles.len() {
                    break; // stop requested or wait failed
                }
                unsafe {
                    let _ = PostMessageW(Some(HWND(target as *mut _)), msg, WPARAM(0), LPARAM(0));
                    if FindNextChangeNotification(handles[i]).is_err() {
                        break;
                    }
                }
            }
        }
        unsafe {
            for h in handles {
                let _ = FindCloseChangeNotification(h);
            }
            let _ = CloseHandle(stop);
        }
    });
    Some(Watcher { stop_event: stop_raw })
}
