//! Rebuild the shell's environment from the registry after
//! `WM_SETTINGCHANGE("Environment")`, so apps started afterwards see
//! variables changed in Settings or with `setx`.

use windows::core::PCWSTR;
use windows::Win32::Foundation::{CloseHandle, HANDLE};
use windows::Win32::Security::{TOKEN_DUPLICATE, TOKEN_IMPERSONATE, TOKEN_QUERY};
use windows::Win32::System::Environment::{
    CreateEnvironmentBlock, DestroyEnvironmentBlock, FreeEnvironmentStringsW, GetEnvironmentStringsW, SetEnvironmentVariableW,
};
use windows::Win32::System::Threading::{GetCurrentProcess, OpenProcessToken};

use wex_core::envblock::{diff, parse_block};
use wex_win::util::wide;

use super::log;

/// Read a double-NUL-terminated block.
unsafe fn block_units<'a>(p: *const u16) -> &'a [u16] {
    let mut n = 0usize;
    unsafe {
        while !(*p.add(n) == 0 && *p.add(n + 1) == 0) {
            n += 1;
        }
        std::slice::from_raw_parts(p, n + 2)
    }
}

fn current() -> Vec<(String, String)> {
    unsafe {
        let p = GetEnvironmentStringsW();
        if p.is_null() {
            return Vec::new();
        }
        let v = parse_block(block_units(p.0));
        let _ = FreeEnvironmentStringsW(PCWSTR(p.0));
        v
    }
}

fn fresh() -> Option<Vec<(String, String)>> {
    unsafe {
        let mut token = HANDLE::default();
        OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY | TOKEN_IMPERSONATE | TOKEN_DUPLICATE, &mut token).ok()?;
        let mut block = std::ptr::null_mut();
        let r = CreateEnvironmentBlock(&mut block, Some(token), false);
        let _ = CloseHandle(token);
        r.ok()?;
        let v = parse_block(block_units(block as *const u16));
        let _ = DestroyEnvironmentBlock(block);
        Some(v)
    }
}

/// Apply the registry's current environment to this process. Our own
/// `WEXPLORER_*` variables are kept. Returns (set, removed) counts.
pub fn refresh() -> (usize, usize) {
    let Some(fresh) = fresh() else {
        log::warn("CreateEnvironmentBlock failed; environment not refreshed");
        return (0, 0);
    };
    let (set, remove) = diff(&current(), &fresh, |n| n.to_ascii_uppercase().starts_with("WEXPLORER_"));
    unsafe {
        for (name, value) in &set {
            let (n, v) = (wide(name), wide(value));
            let _ = SetEnvironmentVariableW(PCWSTR(n.as_ptr()), PCWSTR(v.as_ptr()));
        }
        for name in &remove {
            let n = wide(name);
            let _ = SetEnvironmentVariableW(PCWSTR(n.as_ptr()), PCWSTR::null());
        }
    }
    log::info(&format!("environment refreshed: {} set, {} removed", set.len(), remove.len()));
    (set.len(), remove.len())
}
