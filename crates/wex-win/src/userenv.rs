//! The environment of the account this process runs as.
//!
//! A program started for another account (`runas`, PowerShell's
//! `Start-Process -Credential`, some remote tools) can be handed the
//! starter's environment: `%APPDATA%`, `%LOCALAPPDATA%`, `%USERPROFILE%`
//! and `%TEMP%` then name someone else's folders. A shell in that state
//! would keep its settings in the wrong profile and pass the wrong folders
//! to every program it starts, so it puts its own account's environment
//! back first.

use std::ffi::OsString;
use std::os::windows::ffi::OsStringExt;
use std::path::PathBuf;
use windows::Win32::Foundation::{CloseHandle, HANDLE};
use windows::Win32::Security::TOKEN_QUERY;
use windows::Win32::System::Com::CoTaskMemFree;
use windows::Win32::System::Environment::{CreateEnvironmentBlock, DestroyEnvironmentBlock};
use windows::Win32::System::Threading::{GetCurrentProcess, OpenProcessToken};
use windows::Win32::UI::Shell::{FOLDERID_Profile, SHGetKnownFolderPath, KF_FLAG_DEFAULT};

/// This account's profile folder, from its token (not the environment).
pub fn profile_dir() -> Option<PathBuf> {
    unsafe {
        let p = SHGetKnownFolderPath(&FOLDERID_Profile, KF_FLAG_DEFAULT, None).ok()?;
        let s = p.to_string().ok();
        CoTaskMemFree(Some(p.0 as *const _));
        s.map(PathBuf::from)
    }
}

/// Whether the environment names this account's profile.
pub fn is_own() -> bool {
    match (profile_dir(), std::env::var_os("USERPROFILE")) {
        (Some(real), Some(env)) => same_path(&real, &PathBuf::from(env)),
        // Nothing to compare: leave it.
        (None, _) => true,
        (Some(_), None) => false,
    }
}

fn same_path(a: &std::path::Path, b: &std::path::Path) -> bool {
    let norm = |p: &std::path::Path| p.to_string_lossy().trim_end_matches('\\').to_lowercase();
    norm(a) == norm(b)
}

/// The account's own environment, as Windows makes it at logon (system
/// variables, then the account's), as name and value pairs.
pub fn own_environment() -> Option<Vec<(OsString, OsString)>> {
    unsafe {
        let mut token = HANDLE::default();
        OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token).ok()?;
        let mut block = std::ptr::null_mut();
        let made = CreateEnvironmentBlock(&mut block, Some(token), false);
        let _ = CloseHandle(token);
        made.ok()?;
        let mut vars = Vec::new();
        let mut p = block as *const u16;
        loop {
            let mut len = 0;
            while *p.add(len) != 0 {
                len += 1;
            }
            if len == 0 {
                break;
            }
            let entry = std::slice::from_raw_parts(p, len);
            // Names may start with '=' (per-drive current directories): skip those.
            if entry[0] != b'=' as u16 {
                if let Some(eq) = entry.iter().position(|&c| c == b'=' as u16) {
                    vars.push((OsString::from_wide(&entry[..eq]), OsString::from_wide(&entry[eq + 1..])));
                }
            }
            p = p.add(len + 1);
        }
        let _ = DestroyEnvironmentBlock(block);
        Some(vars)
    }
}

/// If the environment is another account's, replace its variables with
/// this account's own. Call it first thing, before any thread starts.
/// Returns the profile the environment named, when it was replaced.
pub fn make_own() -> Option<String> {
    if is_own() {
        return None;
    }
    let was = std::env::var("USERPROFILE").unwrap_or_default();
    let vars = own_environment()?;
    for (k, v) in vars {
        std::env::set_var(k, v);
    }
    Some(was)
}
