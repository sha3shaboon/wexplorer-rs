//! Archives as folders in Files: `C:\a\b.zip\docs` is listed from the
//! archive (wex-archive), read-only. Opening a file in one takes it out
//! to a temporary folder first; Copy takes the selection out and puts
//! those files on the clipboard; Extract all and Compress run as file
//! operations with the progress card.

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use wex_archive::{Listing, NewFormat};
use wex_core::files::entry::{attr, Entry};
use wex_core::i18n::tr;

/// The archive and the path inside it, if `loc` is in one.
pub fn split(loc: &str) -> Option<(String, String)> {
    if loc.starts_with("::") || loc.starts_with(r"\\?") || loc.to_ascii_lowercase().starts_with("shell:") {
        return None;
    }
    wex_archive::split_path(loc, |p| Path::new(p).is_file())
}

/// Whether a file name is one Files opens as a folder.
pub fn is_archive_name(name: &str) -> bool {
    wex_archive::format_of(name).is_some()
}

type Cached = (PathBuf, u64, std::time::SystemTime, Arc<Listing>);

/// The last few archives read, kept while they are unchanged on disk
/// (moving between folders of one archive reads it once).
static CACHE: Mutex<Vec<Cached>> = Mutex::new(Vec::new());

pub fn listing(archive: &Path) -> std::io::Result<Arc<Listing>> {
    let m = std::fs::metadata(archive)?;
    let (len, modified) = (m.len(), m.modified().unwrap_or(std::time::UNIX_EPOCH));
    {
        let c = CACHE.lock().unwrap_or_else(|e| e.into_inner());
        if let Some((_, _, _, l)) = c.iter().find(|(p, n, t, _)| p == archive && *n == len && *t == modified) {
            return Ok(l.clone());
        }
    }
    let l = Arc::new(wex_archive::list(archive, utc_offset_min())?);
    let mut c = CACHE.lock().unwrap_or_else(|e| e.into_inner());
    c.retain(|(p, ..)| p != archive);
    c.push((archive.to_path_buf(), len, modified, l.clone()));
    if c.len() > 4 {
        c.remove(0);
    }
    Ok(l)
}

pub use super::fm::utc_offset_min;

/// The entries directly in `inner` of `archive`, keyed under `loc`.
pub fn entries(loc: &str, archive: &str, inner: &str, hide_ext: bool) -> Result<Vec<Entry>, String> {
    let l = listing(Path::new(archive)).map_err(|e| format!("{archive}: {e}"))?;
    if !l.has_dir(inner) {
        return Err(format!("{inner} isn't in {archive}"));
    }
    let base = loc.trim_end_matches(['\\', '/']);
    Ok(l.children(inner)
        .into_iter()
        .map(|i| {
            let name = i.name().to_owned();
            Entry {
                name: super::folder::shown_name(&name, i.dir, hide_ext),
                key: format!("{base}\\{name}"),
                file_name: name,
                folder: i.dir,
                size: i.size,
                modified: i.modified,
                created: 0,
                attrs: if i.dir { attr::DIRECTORY } else { attr::ARCHIVE },
                kind: String::new(),
            }
        })
        .collect())
}

/// For entries in an archive: the archive and their paths inside it.
pub fn inner_paths(keys: &[String]) -> Option<(String, Vec<String>)> {
    let mut archive = None;
    let mut inner = Vec::new();
    for k in keys {
        let (a, i) = split(k)?;
        if archive.as_ref().is_some_and(|x| *x != a) {
            return None;
        }
        archive = Some(a);
        inner.push(i);
    }
    Some((archive?, inner))
}

fn temp_root() -> PathBuf {
    std::env::temp_dir().join("wexplorer-archives")
}

/// A new empty folder to take items out to (for opening or copying).
pub fn fresh_temp() -> PathBuf {
    static N: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
    let n = N.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let d = temp_root().join(format!("{}-{n}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    let _ = std::fs::create_dir_all(&d);
    d
}

/// Temporary folders of earlier runs (not this one's, which may be open).
pub fn clean_old_temp() {
    let me = format!("{}-", std::process::id());
    if let Ok(rd) = std::fs::read_dir(temp_root()) {
        for e in rd.flatten() {
            let n = e.file_name().to_string_lossy().into_owned();
            if n != "types" && !n.starts_with(&me) {
                let _ = std::fs::remove_dir_all(e.path());
            }
        }
    }
}

/// An empty file of this type, for asking Windows the type's icon.
pub fn type_probe(ext: &str) -> String {
    let dir = temp_root().join("types");
    let ext: String = ext.chars().filter(|c| c.is_ascii_alphanumeric()).take(16).collect();
    let p = dir.join(if ext.is_empty() { "file".to_owned() } else { format!("file.{ext}") });
    if !p.exists() {
        let _ = std::fs::create_dir_all(&dir);
        let _ = std::fs::write(&p, b"");
    }
    p.to_string_lossy().into_owned()
}

/// An empty folder, for asking Windows the plain folder icon.
pub fn type_folder() -> String {
    let d = temp_root().join("types").join("folder");
    let _ = std::fs::create_dir_all(&d);
    d.to_string_lossy().into_owned()
}

/// "Archive" for "C:\x\Archive.zip" — the folder Extract all makes,
/// beside the archive.
pub fn extract_all_dest(archive: &str) -> PathBuf {
    let p = Path::new(archive);
    let parent = p.parent().map(Path::to_path_buf).unwrap_or_default();
    let name = p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    let lower = name.to_ascii_lowercase();
    let stem = [".tar.gz", ".tar.xz", ".tar.bz2"]
        .iter()
        .find(|e| lower.ends_with(*e))
        .map(|e| &name[..name.len() - e.len()])
        .unwrap_or_else(|| name.rfind('.').filter(|i| *i > 0).map(|i| &name[..i]).unwrap_or(&name));
    let base = parent.join(stem);
    let mut d = base.clone();
    let mut n = 2;
    while d.exists() {
        d = parent.join(format!("{stem} ({n})"));
        n += 1;
    }
    d
}

/// Where a new archive of `keys` goes: named after the one item, else
/// after the folder, beside them.
pub fn compress_dest(keys: &[String], format: NewFormat) -> Option<PathBuf> {
    let first = Path::new(keys.first()?);
    let dir = first.parent()?.to_path_buf();
    let stem = if keys.len() == 1 {
        first.file_name()?.to_string_lossy().into_owned()
    } else {
        dir.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| tr("Archive").into())
    };
    let ext = format.ext();
    let mut p = dir.join(format!("{stem}.{ext}"));
    let mut n = 2;
    while p.exists() {
        p = dir.join(format!("{stem} ({n}).{ext}"));
        n += 1;
    }
    Some(p)
}
