//! Opening folders from outside the shell process:
//!
//! - `wexplorer --open PATH` hands PATH to the running shell (WM_COPYDATA to
//!   its controller window), which opens a folder window. With no shell
//!   running it falls back to explorer.exe.
//! - `wexplorer --register-folders` makes "open" on folders, directories
//!   and drives run `wexplorer --open "%1"` for the current user (so other
//!   apps' "show in folder" land here too); `--unregister-folders` undoes it.
//!   Only keys under HKCU are written: removing them restores Windows' own
//!   behaviour.

use windows::core::PCWSTR;
use windows::Win32::Foundation::{LPARAM, WPARAM};
use windows::Win32::System::DataExchange::COPYDATASTRUCT;
use windows::Win32::System::Registry::{RegDeleteTreeW, HKEY_CURRENT_USER, KEY_READ};
use windows::Win32::UI::Shell::{SHChangeNotify, SHCNE_ASSOCCHANGED, SHCNF_IDLIST};
use windows::Win32::UI::WindowsAndMessaging::{
    AllowSetForegroundWindow, FindWindowW, SendMessageTimeoutW, ASFW_ANY, SMTO_ABORTIFHUNG, WM_COPYDATA,
};

use wex_win::util::wide;

use super::launch::{self, Origin};
use super::shell::{Shell, CLASS_CONTROLLER};
use super::{log, reg};

/// WM_COPYDATA `dwData`: UTF-16 location to open in a folder window.
pub const COPYDATA_OPEN: usize = 0x5745_0F01;
/// WM_COPYDATA `dwData`: UTF-16 Settings page to open ("" for home).
pub const COPYDATA_SETTINGS: usize = 0x5745_0F02;
/// WM_COPYDATA `dwData`: UTF-16 path of a theme file to install and apply.
pub const COPYDATA_THEME: usize = 0x5745_0F03;

/// The classes whose "open" verb we take over.
const CLASSES: [&str; 3] = ["Folder", "Directory", "Drive"];
/// Marks keys we wrote, so unregistering never removes someone else's.
const MARKER: &str = "wexplorer";

/// Hand `text` to the running shell's controller as WM_COPYDATA `kind`.
/// Returns whether there is a shell and it took it.
fn hand_to_shell(kind: usize, text: &str) -> bool {
    let class = wide(CLASS_CONTROLLER);
    let controller = unsafe { FindWindowW(PCWSTR(class.as_ptr()), PCWSTR::null()) }.ok().filter(|h| !h.is_invalid());
    let Some(hwnd) = controller else { return false };
    // The shell may bring its window to the front: we were just started by the user.
    unsafe {
        let _ = AllowSetForegroundWindow(ASFW_ANY);
    }
    let data: Vec<u16> = text.encode_utf16().collect();
    let cds = COPYDATASTRUCT { dwData: kind, cbData: (data.len() * 2) as u32, lpData: data.as_ptr() as *mut _ };
    // The shell is briefly busy now and then: try a few times.
    for _ in 0..5 {
        let mut result = 0usize;
        let ok = unsafe {
            SendMessageTimeoutW(hwnd, WM_COPYDATA, WPARAM(0), LPARAM(&cds as *const _ as isize), SMTO_ABORTIFHUNG, 5000, Some(&mut result))
        };
        if ok.0 != 0 && result == 1 {
            return true;
        }
        std::thread::sleep(std::time::Duration::from_millis(150));
    }
    false
}

/// `--settings [PAGE]`: returns the exit code.
pub fn forward_settings(page: &str) -> u32 {
    if hand_to_shell(COPYDATA_SETTINGS, page) {
        log::info(&format!("--settings {page:?}: handed to the shell"));
        return 0;
    }
    // No shell of ours: Windows' own Settings.
    log::warn(&format!("--settings {page:?}: no shell took it, opening Windows' Settings"));
    match launch::execute(launch::request("ms-settings:", "", Origin::Menu)).error {
        None => 0,
        Some(e) => {
            log::error(&format!("--settings: {e}"));
            1
        }
    }
}

/// `--theme FILE`: returns the exit code.
pub fn forward_theme(file: &str) -> u32 {
    let target = absolute(&clean_arg(file));
    if hand_to_shell(COPYDATA_THEME, &target) {
        log::info(&format!("--theme {target:?}: handed to the shell"));
        0
    } else {
        log::warn(&format!("--theme {target:?}: no shell took it"));
        1
    }
}

/// `--open PATH`: returns the exit code.
pub fn forward_open(path: &str) -> u32 {
    let path = clean_arg(path);
    let target = absolute(&path);
    if hand_to_shell(COPYDATA_OPEN, &target) {
        log::info(&format!("--open {target:?}: handed to the shell"));
        return 0;
    }
    log::warn(&format!("--open {target:?}: no shell took it"));
    // No shell of ours: Windows' own file manager.
    let req = launch::request("explorer.exe", &format!("\"{target}\""), Origin::Menu);
    let out = launch::execute(req);
    match out.error {
        None => 0,
        Some(e) => {
            log::error(&format!("--open {target:?}: {e}"));
            1
        }
    }
}

/// `"C:\"` reaches us as `C:"` (the backslash escapes the quote): undo that.
fn clean_arg(a: &str) -> String {
    let a = a.trim();
    match a.strip_suffix('"') {
        Some(s) => format!("{s}\\"),
        None => a.to_owned(),
    }
}

fn absolute(p: &str) -> String {
    if p.starts_with("::") || p.to_ascii_lowercase().starts_with("shell:") {
        return p.to_owned();
    }
    match std::path::absolute(p) {
        Ok(a) => a.display().to_string(),
        Err(_) => p.to_owned(),
    }
}

/// `--register-folders` / `--unregister-folders`: returns the exit code.
pub fn register_folders(on: bool) -> u32 {
    let ok = if on { register() } else { unregister() };
    unsafe { SHChangeNotify(SHCNE_ASSOCCHANGED, SHCNF_IDLIST, None, None) };
    if ok {
        0
    } else {
        1
    }
}

fn register() -> bool {
    let Ok(exe) = std::env::current_exe() else { return false };
    let command = format!("\"{}\" --open \"%1\"", exe.display());
    let mut ok = true;
    for class in CLASSES {
        let verb = format!(r"Software\Classes\{class}\shell\open");
        let Some((key, _)) = reg::create(HKEY_CURRENT_USER, &verb, false) else {
            ok = false;
            continue;
        };
        key.set_string(MARKER, "1");
        let Some((cmd, _)) = reg::create(HKEY_CURRENT_USER, &format!(r"{verb}\command"), false) else {
            ok = false;
            continue;
        };
        // An empty DelegateExecute hides the system's COM handler for this verb.
        ok &= cmd.set_string("", &command) && cmd.set_string("DelegateExecute", "");
    }
    log::info(&format!("folder handler registered: {command} ({})", if ok { "ok" } else { "incomplete" }));
    ok
}

fn unregister() -> bool {
    let mut ok = true;
    for class in CLASSES {
        let verb = format!(r"Software\Classes\{class}\shell\open");
        let ours = reg::open(HKEY_CURRENT_USER, &verb, KEY_READ).and_then(|k| k.get(MARKER)).is_some();
        if !ours {
            continue;
        }
        let w = wide(&verb);
        let r = unsafe { RegDeleteTreeW(HKEY_CURRENT_USER, PCWSTR(w.as_ptr())) };
        ok &= r.is_ok();
    }
    log::info(&format!("folder handler unregistered ({})", if ok { "ok" } else { "incomplete" }));
    ok
}

/// Whether "open" on folders currently comes to us.
pub fn registered() -> bool {
    reg::open(HKEY_CURRENT_USER, r"Software\Classes\Folder\shell\open", KEY_READ).and_then(|k| k.get(MARKER)).is_some()
}

impl Shell {
    /// WM_COPYDATA to the controller. Returns whether it was ours and handled.
    pub fn open_copydata(&mut self, cds: &COPYDATASTRUCT) -> bool {
        if ![COPYDATA_OPEN, COPYDATA_SETTINGS, COPYDATA_THEME].contains(&cds.dwData) {
            return false;
        }
        let bytes = super::trayhost::copydata_bytes(cds);
        let units: Vec<u16> = bytes.chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).collect();
        let loc = String::from_utf16_lossy(&units);
        if cds.dwData == COPYDATA_THEME {
            log::info(&format!("asked to install the theme {loc:?}"));
            // Settings on its Themes card, where the outcome shows.
            self.open_settings(Some(wex_core::settings::PageId::Personalization));
            self.import_theme_file(std::path::PathBuf::from(loc));
            return true;
        }
        if cds.dwData == COPYDATA_SETTINGS {
            log::info(&format!("asked to open settings {loc:?}"));
            return self.open_settings(wex_core::settings::PageId::from_slug(&loc)).is_some();
        }
        log::info(&format!("asked to open {loc:?}"));
        // "select:PATH": its folder, with it selected (the download manager's
        // Show in folder).
        if let Some(path) = loc.strip_prefix("select:") {
            let dir = std::path::Path::new(path).parent().map(|d| d.to_string_lossy().into_owned()).unwrap_or_default();
            return self.open_folder_window_selecting(&dir, Some(path.to_owned())).is_some();
        }
        // Always our own window here, whatever `open_folders` says: whoever
        // asked chose wexplorer, and explorer.exe might send it right back.
        let req = launch::request("explorer.exe", &format!("\"{loc}\""), Origin::Menu);
        match super::fm::folder_for(&req) {
            Some((l, select)) => self.open_folder_window_selecting(&l, select).is_some(),
            None if std::path::Path::new(&loc).is_file() => {
                self.launch(launch::request(&loc, "", Origin::Menu));
                true
            }
            None => self.open_folder_window(&loc).is_some(),
        }
    }
}
