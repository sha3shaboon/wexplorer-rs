//! The Windows side of setup.

mod files;
mod install;
mod reg;
mod shortcut;
mod ui;

use std::io::Write;

use windows::core::{HRESULT, PCWSTR};
use windows::Win32::Foundation::{CloseHandle, HANDLE};
use windows::Win32::Security::{GetTokenInformation, TokenElevation, TOKEN_ELEVATION, TOKEN_QUERY};
use windows::Win32::Storage::FileSystem::{GetFileType, FILE_TYPE_CHAR, FILE_TYPE_DISK, FILE_TYPE_PIPE};
use windows::Win32::System::Console::{AttachConsole, GetStdHandle, ATTACH_PARENT_PROCESS, STD_OUTPUT_HANDLE};
use windows::Win32::System::Shutdown::{ExitWindowsEx, EWX_LOGOFF, SHUTDOWN_REASON};
use windows::Win32::System::Threading::{GetCurrentProcess, GetExitCodeProcess, OpenProcessToken, WaitForSingleObject, INFINITE};
use windows::Win32::UI::Shell::{ShellExecuteExW, SEE_MASK_NOASYNC, SEE_MASK_NOCLOSEPROCESS, SHELLEXECUTEINFOW};
use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;

use crate::plan::{self, Command};

pub fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

/// Exit code when the user says no to elevation (ERROR_CANCELLED).
pub const EXIT_DECLINED: u32 = 1223;

/// What setup did, for the console, the result dialog and the report file.
pub struct Out {
    lines: Vec<String>,
    warnings: usize,
    console: Option<Box<dyn Write>>,
}

impl Out {
    fn new(console: bool) -> Self {
        Out { lines: Vec::new(), warnings: 0, console: if console { open_console() } else { None } }
    }

    pub fn note(&mut self, line: impl Into<String>) {
        let line = line.into();
        if let Some(c) = &mut self.console {
            let _ = writeln!(c, "{line}");
            let _ = c.flush();
        }
        self.lines.push(line);
    }

    pub fn warn(&mut self, line: impl Into<String>) {
        self.warnings += 1;
        self.note(format!("Warning: {}", line.into()));
    }

    pub fn text(&self) -> String {
        self.lines.join("\n")
    }
}

/// Where to print: the pipe or file a script redirected output to, else the
/// console setup was started from, if any.
fn open_console() -> Option<Box<dyn Write>> {
    let redirected = unsafe {
        GetStdHandle(STD_OUTPUT_HANDLE)
            .ok()
            .filter(|h| !h.is_invalid() && !h.0.is_null())
            .map(|h| matches!(GetFileType(h), FILE_TYPE_PIPE | FILE_TYPE_DISK | FILE_TYPE_CHAR))
            .unwrap_or(false)
    };
    if redirected {
        return Some(Box::new(std::io::stdout()));
    }
    if unsafe { AttachConsole(ATTACH_PARENT_PROCESS) }.is_ok() {
        if let Ok(f) = std::fs::OpenOptions::new().write(true).open("CONOUT$") {
            let mut f: Box<dyn Write> = Box::new(f);
            let _ = writeln!(f);
            return Some(f);
        }
    }
    None
}

pub fn is_elevated() -> bool {
    unsafe {
        let mut token = HANDLE::default();
        if OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token).is_err() {
            return false;
        }
        let mut e = TOKEN_ELEVATION::default();
        let mut len = 0u32;
        let ok = GetTokenInformation(
            token,
            TokenElevation,
            Some(&mut e as *mut _ as *mut _),
            std::mem::size_of::<TOKEN_ELEVATION>() as u32,
            &mut len,
        )
        .is_ok();
        let _ = CloseHandle(token);
        ok && e.TokenIsElevated != 0
    }
}

/// Run `part` with administrator rights: here when this process has them,
/// else in a copy of setup started elevated with `args` (Windows asks the user).
pub fn elevated(args: &str, out: &mut Out, part: impl FnOnce(&mut Out) -> Result<(), String>) -> Result<(), String> {
    if is_elevated() {
        return part(out);
    }
    let report = std::env::temp_dir().join(format!("wexplorer-setup-{}.log", std::process::id()));
    let _ = std::fs::remove_file(&report);
    let me = std::env::current_exe().map_err(|e| e.to_string())?;
    let file = wide(&me.display().to_string());
    let params = wide(&format!("{args} \"--report={}\"", report.display()));
    let verb = wide("runas");
    let mut info = SHELLEXECUTEINFOW {
        cbSize: std::mem::size_of::<SHELLEXECUTEINFOW>() as u32,
        fMask: SEE_MASK_NOCLOSEPROCESS | SEE_MASK_NOASYNC,
        lpVerb: PCWSTR(verb.as_ptr()),
        lpFile: PCWSTR(file.as_ptr()),
        lpParameters: PCWSTR(params.as_ptr()),
        nShow: SW_SHOWNORMAL.0,
        ..Default::default()
    };
    if let Err(e) = unsafe { ShellExecuteExW(&mut info) } {
        if e.code() == HRESULT::from_components(1, 7, EXIT_DECLINED) {
            return Err("Administrator rights were declined; nothing was changed for everyone.".to_owned());
        }
        return Err(format!("could not start setup with administrator rights: {e}"));
    }
    let mut code = 1u32;
    unsafe {
        WaitForSingleObject(info.hProcess, INFINITE);
        let _ = GetExitCodeProcess(info.hProcess, &mut code);
        let _ = CloseHandle(info.hProcess);
    }
    let text = std::fs::read_to_string(&report).unwrap_or_default();
    let _ = std::fs::remove_file(&report);
    let mut error = None;
    for line in text.lines() {
        if let Some(e) = line.strip_prefix("Error: ") {
            error = Some(e.to_owned());
        } else if let Some(w) = line.strip_prefix("Warning: ") {
            out.warn(w);
        } else if !line.is_empty() {
            out.note(line);
        }
    }
    match (code, error) {
        (0, _) => Ok(()),
        (_, Some(e)) => Err(e),
        (c, None) => Err(format!("the administrator part of setup failed (exit code {c})")),
    }
}

fn sign_out() {
    unsafe {
        let _ = ExitWindowsEx(EWX_LOGOFF, SHUTDOWN_REASON(0));
    }
}

pub fn main() -> u32 {
    let opts = match plan::parse(std::env::args().skip(1)) {
        Ok(o) => o,
        Err(msg) => {
            let mut out = Out::new(true);
            if out.console.is_some() {
                out.note(msg);
            } else {
                ui::message("wexplorer setup", &msg, true);
            }
            return 2;
        }
    };
    let background = matches!(opts.command, Command::ElevatedInstall { .. } | Command::ElevatedUninstall);
    let mut out = Out::new(!background && opts.command != Command::Ui);
    let result = match &opts.command {
        Command::Ui => return ui::run(),
        Command::Help => {
            if out.console.is_some() {
                out.note(plan::USAGE);
            } else if !opts.quiet {
                ui::message("wexplorer setup", plan::USAGE, false);
            }
            return 0;
        }
        Command::Status => {
            let i = install::installed();
            out.note(format!("wexplorer-setup {}", plan::VERSION));
            out.note(i.describe());
            if out.console.is_none() && !opts.quiet {
                ui::message("wexplorer setup", &out.text(), false);
            }
            return if i.any() { 0 } else { 3 };
        }
        Command::Install(scope) => install::install(*scope, opts.folders, &mut out),
        Command::Uninstall => install::uninstall(&mut out),
        Command::ElevatedInstall { folders } => install::install_machine(*folders, &mut out),
        Command::ElevatedUninstall => install::uninstall_machine(&mut out),
    };
    if let Err(e) = &result {
        out.note(format!("Error: {e}"));
    }
    if background {
        if let Some(path) = &opts.report {
            let _ = std::fs::write(path, out.text());
        }
    } else if out.console.is_none() && !opts.quiet {
        ui::message(if result.is_ok() { "wexplorer setup: done" } else { "wexplorer setup: failed" }, &out.text(), result.is_err());
    }
    if result.is_ok() && opts.sign_out && !background {
        sign_out();
    }
    match result {
        Ok(()) => 0,
        Err(e) if e.contains("declined") => EXIT_DECLINED,
        Err(_) => 1,
    }
}

pub use install::{install, uninstall};
pub use plan::Scope;
