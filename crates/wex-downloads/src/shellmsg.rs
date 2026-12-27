//! Telling the shell: how downloads are going (its island), that one
//! finished (a notification with Open and Show in folder), and showing a
//! file in a folder window. When wexplorer isn't running, Windows' own
//! folder window shows the file.

use windows::core::PCWSTR;
use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::System::DataExchange::COPYDATASTRUCT;
use windows::Win32::UI::WindowsAndMessaging::{FindWindowW, SendMessageTimeoutW, SMTO_ABORTIFHUNG, WM_COPYDATA};

use wex_core::downloads::{self as dl, Finished, Progress};
use wex_win::util::wide;

/// The shell's controller window (wexplorer, as the shell or beside Explorer).
const CONTROLLER: &str = "WexShellController";
/// Its "open a location" kind; "select:PATH" shows a file in its folder.
const COPYDATA_OPEN: usize = 0x5745_0F01;

fn controller() -> Option<HWND> {
    let c = wide(CONTROLLER);
    unsafe { FindWindowW(PCWSTR(c.as_ptr()), PCWSTR::null()).ok().filter(|h| !h.is_invalid()) }
}

fn send(kind: usize, data: &[u8], wait_ms: u32) -> bool {
    let Some(h) = controller() else { return false };
    let cds = COPYDATASTRUCT { dwData: kind, cbData: data.len() as u32, lpData: data.as_ptr() as *mut _ };
    let mut res = 0usize;
    unsafe {
        SendMessageTimeoutW(h, WM_COPYDATA, WPARAM(0), LPARAM(&cds as *const _ as isize), SMTO_ABORTIFHUNG, wait_ms, Some(&mut res)).0 != 0
            && res == 1
    }
}

pub fn progress(p: &Progress) -> bool {
    send(dl::COPYDATA_PROGRESS, &p.encode(), 300)
}

pub fn finished(f: &Finished) -> bool {
    send(dl::COPYDATA_FINISHED, &f.encode(), 1000)
}

/// Show a file (selected) or a folder.
pub fn show_in_folder(path: &str, is_file: bool) {
    let text = if is_file { format!("select:{path}") } else { path.to_owned() };
    let units: Vec<u8> = text.encode_utf16().flat_map(|u| u.to_le_bytes()).collect();
    unsafe {
        let _ = windows::Win32::UI::WindowsAndMessaging::AllowSetForegroundWindow(windows::Win32::UI::WindowsAndMessaging::ASFW_ANY);
    }
    if send(COPYDATA_OPEN, &units, 3000) {
        return;
    }
    select_in_explorer(path, is_file);
}

fn select_in_explorer(path: &str, is_file: bool) {
    use windows::Win32::UI::Shell::{ILCreateFromPathW, ILFree, SHOpenFolderAndSelectItems};
    let p = wide(path);
    unsafe {
        let pidl = ILCreateFromPathW(PCWSTR(p.as_ptr()));
        if pidl.is_null() {
            return;
        }
        if is_file {
            let _ = SHOpenFolderAndSelectItems(pidl, None, 0);
        } else {
            let verb = wide("open");
            windows::Win32::UI::Shell::ShellExecuteW(
                None,
                PCWSTR(verb.as_ptr()),
                PCWSTR(p.as_ptr()),
                PCWSTR::null(),
                PCWSTR::null(),
                windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL,
            );
        }
        ILFree(Some(pidl));
    }
}
