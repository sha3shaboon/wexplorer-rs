//! Starting programs, documents and URLs via `ShellExecuteExW`, on a worker
//! thread so a slow network path or a COM handler can never freeze the shell.

use windows::core::PCWSTR;
use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::Storage::FileSystem::{GetFileAttributesW, INVALID_FILE_ATTRIBUTES};
use windows::Win32::System::Com::{CoInitializeEx, CoUninitialize, COINIT_APARTMENTTHREADED, COINIT_DISABLE_OLE1DDE};
use windows::Win32::UI::Shell::*;
use windows::Win32::UI::WindowsAndMessaging::{PostMessageW, SW_SHOWNORMAL, WM_APP};

use wex_core::cmdline::candidate_splits;
use wex_win::util::{expand_env, wide};

use super::log;

pub const WM_WEX_LAUNCHED: u32 = WM_APP + 3;

/// Who asked for a launch, so the result can be routed back.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Origin {
    RunBox,
    Pinned,
    Menu,
    Start,
    SelfTest,
}

#[derive(Debug)]
pub struct Request {
    /// What the user typed or configured, kept for error reporting.
    pub display: String,
    pub file: String,
    pub params: String,
    pub elevate: bool,
    pub origin: Origin,
    /// Working folder (the user's profile when not given).
    pub dir: Option<String>,
}

#[derive(Debug)]
pub struct Outcome {
    pub request: Request,
    pub error: Option<String>,
    pub pid: Option<u32>,
}

fn exists(path: &str) -> bool {
    let p = wide(path);
    unsafe { GetFileAttributesW(PCWSTR(p.as_ptr())) != INVALID_FILE_ATTRIBUTES }
}

/// Turn a typed command line into a request: expand `%VARS%`, then pick the
/// longest prefix that exists on disk as the file (so unquoted paths with
/// spaces work); otherwise let ShellExecute resolve the first word.
pub fn parse(command: &str, origin: Origin, elevate: bool) -> Option<Request> {
    let expanded = expand_env(command.trim());
    let candidates = candidate_splits(&expanded);
    let (file, params) = candidates.iter().find(|(f, _)| exists(f)).or(candidates.last()).cloned()?;
    Some(Request { display: command.trim().to_owned(), file, params, elevate, origin, dir: None })
}

/// Windows Terminal when installed, otherwise the console host.
pub fn terminal() -> String {
    let local = std::env::var("LOCALAPPDATA").unwrap_or_default();
    let wt = format!("{local}\\Microsoft\\WindowsApps\\wt.exe");
    if !local.is_empty() && exists(&wt) {
        "wt.exe".into()
    } else {
        "cmd.exe".into()
    }
}

pub fn request(file: &str, params: &str, origin: Origin) -> Request {
    Request { display: file.to_owned(), file: expand_env(file), params: params.to_owned(), elevate: false, origin, dir: None }
}

/// Launch on a worker thread; the outcome is posted to `notify` as
/// `WM_WEX_LAUNCHED` with a `Box<Outcome>` in `lParam`.
pub fn spawn(req: Request, notify: HWND) {
    let notify_raw = notify.0 as isize;
    log::spawn("launch", move || {
        let outcome = execute(req);
        match &outcome.error {
            None => log::info(&format!("launched {:?} {:?} pid {:?}", outcome.request.file, outcome.request.params, outcome.pid)),
            Some(e) => log::warn(&format!("launch of {:?} failed: {e}", outcome.request.display)),
        }
        let ptr = Box::into_raw(Box::new(outcome));
        unsafe {
            if PostMessageW(Some(HWND(notify_raw as *mut _)), WM_WEX_LAUNCHED, WPARAM(0), LPARAM(ptr as isize)).is_err() {
                drop(Box::from_raw(ptr));
            }
        }
    });
}

pub fn execute(req: Request) -> Outcome {
    unsafe {
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE);
    }
    let file = wide(&req.file);
    let params = wide(&req.params);
    let dir = wide(&req.dir.clone().unwrap_or_else(|| super::paths::user_profile().display().to_string()));
    let verb = wide(if req.elevate { "runas" } else { "" });
    let mut sei = SHELLEXECUTEINFOW {
        cbSize: std::mem::size_of::<SHELLEXECUTEINFOW>() as u32,
        fMask: SEE_MASK_NOASYNC | SEE_MASK_FLAG_NO_UI | SEE_MASK_NOCLOSEPROCESS,
        lpVerb: if req.elevate { PCWSTR(verb.as_ptr()) } else { PCWSTR::null() },
        lpFile: PCWSTR(file.as_ptr()),
        lpParameters: if req.params.is_empty() { PCWSTR::null() } else { PCWSTR(params.as_ptr()) },
        lpDirectory: PCWSTR(dir.as_ptr()),
        nShow: SW_SHOWNORMAL.0,
        ..Default::default()
    };
    let result = unsafe { ShellExecuteExW(&mut sei) };
    let pid = (!sei.hProcess.is_invalid()).then(|| unsafe {
        let pid = windows::Win32::System::Threading::GetProcessId(sei.hProcess);
        let _ = windows::Win32::Foundation::CloseHandle(sei.hProcess);
        pid
    });
    unsafe { CoUninitialize() };
    let error = result.err().map(|e| {
        let msg = e.message();
        if msg.trim().is_empty() {
            format!("error 0x{:08X}", e.code().0)
        } else {
            msg.trim().to_owned()
        }
    });
    Outcome { request: req, error, pid }
}

/// Open a file, folder or URI with the shell, blocking until it started.
pub fn shell_open(target: &str) -> bool {
    execute(request(target, "", Origin::Menu)).error.is_none()
}
