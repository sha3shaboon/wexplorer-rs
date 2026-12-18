//! Writing and removing the install folder while wexplorer may be running
//! from it: a file in use is renamed out of the way (Windows allows renaming a
//! running exe) and deleted later.

use std::fs;
use std::path::{Path, PathBuf};

use windows::core::PCWSTR;
use windows::Win32::Storage::FileSystem::{MoveFileExW, MOVEFILE_DELAY_UNTIL_REBOOT};

use super::wide;
use crate::plan;

/// Write `data` to `path`, moving a file that is in use aside first.
pub fn put(path: &Path, data: &[u8]) -> Result<(), String> {
    if let Some(dir) = path.parent() {
        fs::create_dir_all(dir).map_err(|e| format!("cannot create {}: {e}", dir.display()))?;
    }
    if fs::read(path).map(|old| old == data).unwrap_or(false) {
        return Ok(());
    }
    let tmp = path.with_extension("new");
    fs::write(&tmp, data).map_err(|e| format!("cannot write {}: {e}", tmp.display()))?;
    if path.exists() && fs::remove_file(path).is_err() {
        set_aside(path)?;
    }
    fs::rename(&tmp, path).map_err(|e| format!("cannot put {} in place: {e}", path.display()))
}

/// Rename a file in use to a free `.old` name and have it deleted later.
pub fn set_aside(path: &Path) -> Result<PathBuf, String> {
    let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    let dir = path.parent().unwrap_or(Path::new("."));
    let aside = dir.join(plan::aside_name(&name, |n| dir.join(n).exists()));
    fs::rename(path, &aside).map_err(|e| format!("{} is in use and cannot be replaced: {e}", path.display()))?;
    delete_at_restart(&aside);
    Ok(aside)
}

/// Ask Windows to delete a file (or an empty folder) at the next restart.
/// Needs administrator rights; without them it is left for `sweep`.
pub fn delete_at_restart(path: &Path) -> bool {
    let p = wide(&path.display().to_string());
    unsafe { MoveFileExW(PCWSTR(p.as_ptr()), PCWSTR::null(), MOVEFILE_DELAY_UNTIL_REBOOT).is_ok() }
}

/// Delete what earlier updates set aside, where it is no longer in use.
pub fn sweep(dir: &Path) {
    if let Ok(entries) = fs::read_dir(dir) {
        for e in entries.flatten() {
            if plan::is_aside(&e.file_name().to_string_lossy()) {
                let _ = fs::remove_file(e.path());
            }
        }
    }
}

/// Remove a folder and everything in it. What is in use is set aside and
/// deleted at the next restart. Returns whether anything is left.
pub fn remove_dir(dir: &Path) -> bool {
    if !dir.exists() {
        return false;
    }
    let mut left = false;
    let mut files = Vec::new();
    collect(dir, &mut files);
    for f in &files {
        if fs::remove_file(f).is_err() {
            left = true;
            if !delete_at_restart(f) {
                let _ = set_aside(f);
            }
        }
    }
    let mut dirs = Vec::new();
    collect_dirs(dir, &mut dirs);
    dirs.push(dir.to_path_buf());
    for d in dirs {
        if fs::remove_dir(&d).is_err() {
            left = true;
            delete_at_restart(&d);
        }
    }
    left
}

fn collect(dir: &Path, out: &mut Vec<PathBuf>) {
    if let Ok(entries) = fs::read_dir(dir) {
        for e in entries.flatten() {
            let p = e.path();
            if p.is_dir() {
                collect(&p, out);
            } else {
                out.push(p);
            }
        }
    }
}

fn collect_dirs(dir: &Path, out: &mut Vec<PathBuf>) {
    if let Ok(entries) = fs::read_dir(dir) {
        for e in entries.flatten() {
            let p = e.path();
            if p.is_dir() {
                collect_dirs(&p, out);
                out.push(p);
            }
        }
    }
}

pub fn size_kb(dir: &Path) -> u32 {
    let mut files = Vec::new();
    collect(dir, &mut files);
    let bytes: u64 = files.iter().filter_map(|f| fs::metadata(f).ok()).map(|m| m.len()).sum();
    (bytes / 1024).min(u32::MAX as u64) as u32
}
