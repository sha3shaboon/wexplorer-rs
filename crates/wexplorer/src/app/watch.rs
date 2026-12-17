//! Watches the config file's folder and tells the controller when it
//! changes. The thread blocks in the kernel until something happens, so it
//! costs nothing while idle.

use std::path::Path;

use windows::core::PCWSTR;
use windows::Win32::Foundation::{CloseHandle, HANDLE, HWND, LPARAM, WAIT_OBJECT_0, WPARAM};
use windows::Win32::Storage::FileSystem::{
    FindCloseChangeNotification, FindFirstChangeNotificationW, FindNextChangeNotification, FILE_NOTIFY_CHANGE_FILE_NAME,
    FILE_NOTIFY_CHANGE_LAST_WRITE,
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
    let stop = unsafe { CreateEventW(None, true, false, PCWSTR::null()) }.ok()?;
    let stop_raw = stop.0 as isize;
    let target = notify.0 as isize;
    std::thread::spawn(move || {
        let stop = HANDLE(stop_raw as *mut _);
        let d = wide(&dir.display().to_string());
        let change = match unsafe {
            FindFirstChangeNotificationW(PCWSTR(d.as_ptr()), false, FILE_NOTIFY_CHANGE_LAST_WRITE | FILE_NOTIFY_CHANGE_FILE_NAME)
        } {
            Ok(h) => h,
            Err(e) => {
                log::warn(&format!("cannot watch {}: {e}", dir.display()));
                return;
            }
        };
        loop {
            let r = unsafe { WaitForMultipleObjects(&[change, stop], false, INFINITE) };
            if r != WAIT_OBJECT_0 {
                break; // stop requested or wait failed
            }
            unsafe {
                let _ = PostMessageW(Some(HWND(target as *mut _)), WM_WEX_CONFIG, WPARAM(0), LPARAM(0));
                if FindNextChangeNotification(change).is_err() {
                    break;
                }
            }
        }
        unsafe {
            let _ = FindCloseChangeNotification(change);
            let _ = CloseHandle(stop);
        }
    });
    Some(Watcher { stop_event: stop_raw })
}
