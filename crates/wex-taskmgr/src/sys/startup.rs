//! Startup apps as Task Manager shows them: the Run keys and Startup
//! folders, each on or off through the `StartupApproved` keys (which
//! Windows, Explorer and wexplorer's shell all honour).

use windows::core::PCWSTR;
use windows::Win32::Foundation::FILETIME;
use windows::Win32::System::Com::CoTaskMemFree;
use windows::Win32::System::Registry::*;
use windows::Win32::System::SystemInformation::GetSystemTimeAsFileTime;
use windows::Win32::UI::Shell::{FOLDERID_CommonStartup, FOLDERID_Startup, SHGetKnownFolderPath, KF_FLAG_DEFAULT};

use wex_core::startup::{is_disabled, is_launchable_file, Source};

use super::{expand_env, reg_values, wide};

const RUN: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
const APPROVED: &str = r"Software\Microsoft\Windows\CurrentVersion\Explorer\StartupApproved";

#[derive(Debug, Clone, Default, PartialEq)]
pub struct StartupApp {
    pub source: Option<Source>,
    /// The registry value or file name.
    pub name: String,
    pub command: String,
    /// The program it starts (for its icon and publisher).
    pub program: String,
    pub publisher: String,
    /// A friendlier name from the program's description.
    pub title: String,
    pub enabled: bool,
}

/// Where an entry's on/off mark lives: (hive, subkey under StartupApproved).
fn approval_key(s: Source) -> (HKEY, &'static str) {
    match s {
        Source::MachineRun | Source::MachineRunOnce => (HKEY_LOCAL_MACHINE, "Run"),
        Source::MachineRun32 => (HKEY_LOCAL_MACHINE, "Run32"),
        Source::UserRun | Source::UserRunOnce => (HKEY_CURRENT_USER, "Run"),
        Source::CommonStartupFolder => (HKEY_LOCAL_MACHINE, "StartupFolder"),
        Source::UserStartupFolder => (HKEY_CURRENT_USER, "StartupFolder"),
    }
}

fn mark(root: HKEY, sub: &str, name: &str) -> Option<Vec<u8>> {
    super::reg_binary(root, &format!(r"{APPROVED}\{sub}"), name)
}

fn enabled(s: Source, name: &str) -> bool {
    let (root, sub) = approval_key(s);
    let own = mark(root, sub, name);
    // A user's own "off" for a machine entry counts too (wexplorer's shell honours it).
    let user = if root == HKEY_LOCAL_MACHINE { mark(HKEY_CURRENT_USER, sub, name) } else { None };
    !is_disabled(own.as_deref()) && !is_disabled(user.as_deref())
}

fn known_folder(id: &windows::core::GUID) -> Option<String> {
    unsafe {
        let p = SHGetKnownFolderPath(id, KF_FLAG_DEFAULT, None).ok()?;
        let s = p.to_string().unwrap_or_default();
        CoTaskMemFree(Some(p.0 as *const _));
        Some(s)
    }
}

/// Every startup app (Run keys and Startup folders; not RunOnce, which
/// runs once and is gone).
pub fn list() -> Vec<StartupApp> {
    let mut out = Vec::new();
    let mut reg = |root: HKEY, view: REG_SAM_FLAGS, source: Source| {
        for (name, value) in reg_values(root, RUN, view) {
            let command = expand_env(&value);
            out.push(StartupApp {
                source: Some(source),
                enabled: enabled(source, &name),
                program: wex_core::taskmgr::program_of(&command),
                name,
                command,
                ..Default::default()
            });
        }
    };
    reg(HKEY_LOCAL_MACHINE, KEY_WOW64_64KEY, Source::MachineRun);
    if cfg!(target_pointer_width = "64") {
        reg(HKEY_LOCAL_MACHINE, KEY_WOW64_32KEY, Source::MachineRun32);
    }
    reg(HKEY_CURRENT_USER, KEY_WOW64_64KEY, Source::UserRun);
    for (id, source) in [(&FOLDERID_CommonStartup, Source::CommonStartupFolder), (&FOLDERID_Startup, Source::UserStartupFolder)] {
        let Some(dir) = known_folder(id) else { continue };
        let Ok(rd) = std::fs::read_dir(&dir) else { continue };
        for e in rd.flatten() {
            let name = e.file_name().to_string_lossy().into_owned();
            if !e.file_type().map(|t| t.is_file()).unwrap_or(false) || !is_launchable_file(&name) {
                continue;
            }
            let path = e.path().display().to_string();
            out.push(StartupApp {
                source: Some(source),
                enabled: enabled(source, &name),
                program: path.clone(),
                command: path,
                name,
                ..Default::default()
            });
        }
    }
    for a in &mut out {
        let program = resolve(&a.program);
        let (desc, company) = super::procs::version_strings(&program);
        a.program = program;
        a.publisher = company;
        let stem = a
            .name
            .rsplit_once('.')
            .filter(|(_, ext)| ext.eq_ignore_ascii_case("lnk"))
            .map(|(s, _)| s.to_string())
            .unwrap_or_else(|| a.name.clone());
        a.title = if desc.is_empty() { stem } else { desc };
    }
    out
}

/// A program named without a folder ("rundll32") found on the path.
fn resolve(program: &str) -> String {
    if program.contains('\\') {
        return program.to_string();
    }
    wex_win::icons::resolve_program(program).unwrap_or_else(|| program.to_string())
}

/// Turn an entry on or off. Machine-wide entries need an administrator.
pub fn set_enabled(app: &StartupApp, on: bool) -> Result<(), super::services::Refused> {
    let Some(source) = app.source else { return Ok(()) };
    let (root, sub) = approval_key(source);
    let ft: FILETIME = unsafe { GetSystemTimeAsFileTime() };
    let when = (ft.dwHighDateTime as u64) << 32 | ft.dwLowDateTime as u64;
    let value = wex_core::taskmgr::approved_value(on, when);
    let path = wide(&format!(r"{APPROVED}\{sub}"));
    let name = wide(&app.name);
    unsafe {
        let mut key = HKEY::default();
        let r = RegCreateKeyExW(
            root,
            PCWSTR(path.as_ptr()),
            None,
            PCWSTR::null(),
            REG_OPTION_NON_VOLATILE,
            KEY_SET_VALUE | KEY_WOW64_64KEY,
            None,
            &mut key,
            None,
        );
        if r.is_err() {
            return Err(if r.0 == 5 {
                super::services::Refused::NeedsAdmin
            } else {
                super::services::Refused::Other(format!("error {}", r.0))
            });
        }
        let w = RegSetValueExW(key, PCWSTR(name.as_ptr()), None, REG_BINARY, Some(&value));
        let _ = RegCloseKey(key);
        if w.is_err() {
            return Err(if w.0 == 5 {
                super::services::Refused::NeedsAdmin
            } else {
                super::services::Refused::Other(format!("error {}", w.0))
            });
        }
        // Turning a machine entry on also clears the user's own "off".
        if on && root == HKEY_LOCAL_MACHINE && is_disabled(mark(HKEY_CURRENT_USER, sub, &app.name).as_deref()) {
            let mut k = HKEY::default();
            if RegOpenKeyExW(HKEY_CURRENT_USER, PCWSTR(path.as_ptr()), None, KEY_SET_VALUE, &mut k).is_ok() {
                let _ = RegDeleteValueW(k, PCWSTR(name.as_ptr()));
                let _ = RegCloseKey(k);
            }
        }
    }
    Ok(())
}
