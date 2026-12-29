//! Archives as folders: list what a zip, 7z, tar (plain, .gz, .xz, .bz2)
//! or single compressed file (.gz, .xz, .bz2) holds, take items out of it,
//! and make zip and 7z archives. All in Rust, no system codecs.
//!
//! Paths inside an archive are `/`-separated with no leading slash
//! ("docs/readme.txt"). Every name read from an archive is checked before
//! anything is written: no absolute paths, drive letters or `..`, so an
//! archive can never write outside the folder it is taken out to.

use std::fs::File;
use std::io::{self, BufReader, Read, Seek, Write};
use std::path::{Component, Path, PathBuf};

/// How a tar or a single file is compressed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Comp {
    None,
    Gz,
    Xz,
    Bz2,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Format {
    Zip,
    SevenZ,
    Tar(Comp),
    /// One compressed file (`notes.txt.gz` holds `notes.txt`).
    Single(Comp),
}

impl Format {
    /// "ZIP archive", for the Type column.
    pub fn kind(self) -> &'static str {
        match self {
            Format::Zip => "ZIP archive",
            Format::SevenZ => "7z archive",
            Format::Tar(Comp::None) => "TAR archive",
            Format::Tar(_) => "Compressed TAR archive",
            Format::Single(_) => "Compressed file",
        }
    }
}

/// The archive format a file name says, by its extension.
pub fn format_of(name: &str) -> Option<Format> {
    let n = name.to_ascii_lowercase();
    let ends = |e: &str| n.len() > e.len() && n.ends_with(e);
    Some(if ends(".zip") {
        Format::Zip
    } else if ends(".7z") {
        Format::SevenZ
    } else if ends(".tar") {
        Format::Tar(Comp::None)
    } else if ends(".tar.gz") || ends(".tgz") {
        Format::Tar(Comp::Gz)
    } else if ends(".tar.xz") || ends(".txz") {
        Format::Tar(Comp::Xz)
    } else if ends(".tar.bz2") || ends(".tbz2") || ends(".tbz") {
        Format::Tar(Comp::Bz2)
    } else if ends(".gz") {
        Format::Single(Comp::Gz)
    } else if ends(".xz") {
        Format::Single(Comp::Xz)
    } else if ends(".bz2") {
        Format::Single(Comp::Bz2)
    } else {
        return None;
    })
}

/// A location inside an archive, `C:\a\b.zip\docs\x`, as the archive
/// (`C:\a\b.zip`) and the path inside it (`docs/x`). `is_file` says
/// whether a path is a file on disk; the first file that is an archive
/// splits the location.
pub fn split_path(loc: &str, is_file: impl Fn(&str) -> bool) -> Option<(String, String)> {
    let loc = loc.trim_end_matches(['\\', '/']);
    let mut end = 0;
    for (i, c) in loc.char_indices().chain(std::iter::once((loc.len(), '\\'))) {
        if c != '\\' && c != '/' {
            continue;
        }
        let head = &loc[..i];
        let name = &head[end..];
        end = i + 1;
        if format_of(name).is_some() && is_file(head) {
            let inner = loc.get(i + 1..).unwrap_or("").replace('\\', "/");
            return Some((head.to_owned(), inner.trim_matches('/').to_owned()));
        }
    }
    None
}

/// One item in an archive.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Item {
    pub path: String,
    pub dir: bool,
    pub size: u64,
    /// Size in the archive (0 when it is not known per item).
    pub packed: u64,
    /// FILETIME, UTC (0 if unknown).
    pub modified: u64,
    pub encrypted: bool,
}

impl Item {
    pub fn name(&self) -> &str {
        self.path.rsplit('/').next().unwrap_or(&self.path)
    }
}

/// What an archive holds: every item, folders that are only implied by
/// their contents included.
#[derive(Debug, Clone, PartialEq)]
pub struct Listing {
    pub format: Format,
    pub items: Vec<Item>,
}

fn parent_of(p: &str) -> &str {
    p.rfind('/').map(|i| &p[..i]).unwrap_or("")
}

impl Listing {
    fn new(format: Format, mut items: Vec<Item>) -> Listing {
        // Folders only named by what is in them.
        let mut have: std::collections::HashSet<String> = items.iter().filter(|i| i.dir).map(|i| i.path.clone()).collect();
        let mut implied = Vec::new();
        for it in &items {
            let mut p = parent_of(&it.path);
            while !p.is_empty() && have.insert(p.to_owned()) {
                implied.push(Item { path: p.to_owned(), dir: true, ..Default::default() });
                p = parent_of(p);
            }
        }
        items.extend(implied);
        // Later entries with the same name replace earlier ones (as tar does).
        let mut seen = std::collections::HashSet::new();
        let mut out: Vec<Item> = items.into_iter().rev().filter(|i| seen.insert((i.path.clone(), i.dir))).collect();
        out.reverse();
        Listing { format, items: out }
    }

    /// The items directly in `inner` ("" for the top).
    pub fn children(&self, inner: &str) -> Vec<&Item> {
        let inner = inner.trim_matches('/');
        self.items.iter().filter(|i| parent_of(&i.path) == inner && !i.path.is_empty()).collect()
    }

    /// Whether `inner` is a folder in the archive ("" always is).
    pub fn has_dir(&self, inner: &str) -> bool {
        let inner = inner.trim_matches('/');
        inner.is_empty() || self.items.iter().any(|i| i.dir && i.path == inner)
    }

    pub fn find(&self, inner: &str) -> Option<&Item> {
        let inner = inner.trim_matches('/');
        self.items.iter().find(|i| i.path == inner)
    }

    /// Bytes `select` would take out (everything if it is empty).
    pub fn size_of(&self, select: &[String]) -> u64 {
        self.items.iter().filter(|i| !i.dir && chosen(&i.path, select).is_some()).map(|i| i.size).sum()
    }

    pub fn encrypted(&self) -> bool {
        self.items.iter().any(|i| i.encrypted)
    }
}

/// A name from an archive made safe to write under a folder: `/` and `\`
/// both separate, and absolute paths, drive letters, `..` and names
/// Windows cannot hold are refused.
pub fn safe_rel(name: &str) -> Option<PathBuf> {
    let mut out = PathBuf::new();
    for part in name.split(['/', '\\']) {
        match part {
            "" | "." => continue,
            ".." => return None,
            p if p.contains(':') || p.chars().any(|c| (c as u32) < 32 || "<>\"|?*".contains(c)) => return None,
            p => {
                // "con", "nul.txt": devices, not files.
                let stem = p.split('.').next().unwrap_or("").trim_end().to_ascii_lowercase();
                let device = matches!(stem.as_str(), "con" | "prn" | "aux" | "nul")
                    || (stem.len() == 4 && (stem.starts_with("com") || stem.starts_with("lpt")) && stem.as_bytes()[3].is_ascii_digit());
                if device {
                    return None;
                }
                let p = p.trim_end_matches([' ', '.']);
                if p.is_empty() {
                    return None;
                }
                out.push(p);
            }
        }
    }
    let plain = out.components().all(|c| matches!(c, Component::Normal(_)));
    (plain && !out.as_os_str().is_empty()).then_some(out)
}

/// Where an archive path goes when `select` is taken out: relative to the
/// chosen item's parent, so a chosen folder arrives with its name.
fn chosen(path: &str, select: &[String]) -> Option<String> {
    if select.is_empty() {
        return Some(path.to_owned());
    }
    for s in select {
        let s = s.trim_matches('/');
        if path == s || path.strip_prefix(s).is_some_and(|r| r.starts_with('/')) {
            let base = parent_of(s);
            let rel = if base.is_empty() { path } else { &path[base.len() + 1..] };
            return Some(rel.to_owned());
        }
    }
    None
}

// ---------------------------------------------------------------- times

const TICKS: u64 = 10_000_000;
/// Seconds from 1601-01-01 to 1970-01-01.
const EPOCH_GAP: u64 = 11_644_473_600;

fn days_from_civil(y: i64, m: i64, d: i64) -> i64 {
    // Howard Hinnant's algorithm: days since 1970-01-01.
    let y = if m <= 2 { y - 1 } else { y };
    let era = if y >= 0 { y } else { y - 399 } / 400;
    let yoe = y - era * 400;
    let doy = (153 * (m + if m > 2 { -3 } else { 9 }) + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

fn civil_from_days(z: i64) -> (i64, i64, i64) {
    let z = z + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    (if m <= 2 { y + 1 } else { y }, m, d)
}

/// A local date and time (as zip stores it) as a UTC FILETIME, for a
/// time zone `offset_min` minutes ahead of UTC.
pub fn local_to_filetime(y: u16, mo: u8, d: u8, h: u8, mi: u8, s: u8, offset_min: i64) -> u64 {
    let days = days_from_civil(y as i64, mo as i64, d as i64);
    let secs = days * 86_400 + h as i64 * 3600 + mi as i64 * 60 + s as i64 - offset_min * 60;
    (secs + EPOCH_GAP as i64).max(0) as u64 * TICKS
}

/// A UTC FILETIME as local (year, month, day, hour, minute, second).
pub fn filetime_to_local(ft: u64, offset_min: i64) -> (u16, u8, u8, u8, u8, u8) {
    let secs = (ft / TICKS) as i64 - EPOCH_GAP as i64 + offset_min * 60;
    let (days, rest) = (secs.div_euclid(86_400), secs.rem_euclid(86_400));
    let (y, m, d) = civil_from_days(days);
    (y as u16, m as u8, d as u8, (rest / 3600) as u8, (rest / 60 % 60) as u8, (rest % 60) as u8)
}

fn system_to_filetime(t: std::time::SystemTime) -> u64 {
    match t.duration_since(std::time::UNIX_EPOCH) {
        Ok(d) => (d.as_secs() + EPOCH_GAP) * TICKS + d.subsec_nanos() as u64 / 100,
        Err(_) => 0,
    }
}

// ---------------------------------------------------------------- reading

fn other(e: impl std::fmt::Display) -> io::Error {
    io::Error::other(e.to_string())
}

fn decompressor<'a, R: Read + 'a>(r: R, c: Comp) -> Box<dyn Read + 'a> {
    match c {
        Comp::None => Box::new(r),
        Comp::Gz => Box::new(flate2::read::MultiGzDecoder::new(r)),
        Comp::Xz => Box::new(lzma_rust2::XzReader::new(r, true)),
        Comp::Bz2 => Box::new(bzip2::read::MultiBzDecoder::new(r)),
    }
}

/// The name of the file inside `x.gz`: "x".
fn single_name(archive: &Path) -> String {
    let name = archive.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    match name.rfind('.') {
        Some(i) if i > 0 => name[..i].to_owned(),
        _ => format!("{name}.out"),
    }
}

/// What `path` holds. `offset_min` is the local time zone (zip keeps
/// local times).
pub fn list(path: &Path, offset_min: i64) -> io::Result<Listing> {
    let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    let format = format_of(&name).ok_or_else(|| other("not an archive"))?;
    list_as(path, format, offset_min)
}

/// What `path` holds, read as `format` whatever its name (a `.wextheme`
/// is a zip).
pub fn list_as(path: &Path, format: Format, offset_min: i64) -> io::Result<Listing> {
    let mut items = Vec::new();
    match format {
        Format::Zip => {
            let mut z = zip::ZipArchive::new(BufReader::new(File::open(path)?)).map_err(other)?;
            for i in 0..z.len() {
                let f = z.by_index_raw(i).map_err(other)?;
                let Ok(n) = f.name() else { continue };
                let n = n.replace('\\', "/").trim_matches('/').to_owned();
                if n.is_empty() {
                    continue;
                }
                let modified = f
                    .last_modified()
                    .map(|t| local_to_filetime(t.year(), t.month(), t.day(), t.hour(), t.minute(), t.second(), offset_min))
                    .unwrap_or(0);
                items.push(Item {
                    path: n,
                    dir: f.is_dir(),
                    size: f.size(),
                    packed: f.compressed_size(),
                    modified,
                    encrypted: f.encrypted(),
                });
            }
        }
        Format::SevenZ => {
            let a = sevenz_rust2::Archive::open(path).map_err(|e| match e {
                sevenz_rust2::Error::PasswordRequired => other("this 7z archive is encrypted"),
                e => other(e),
            })?;
            for f in &a.files {
                let n = f.name.replace('\\', "/").trim_matches('/').to_owned();
                if n.is_empty() || f.is_anti_item {
                    continue;
                }
                let modified = if f.has_last_modified_date { u64::from(f.last_modified_date) } else { 0 };
                items.push(Item { path: n, dir: f.is_directory, size: f.size, packed: f.compressed_size, modified, encrypted: false });
            }
        }
        Format::Tar(c) => {
            let mut t = tar::Archive::new(decompressor(BufReader::new(File::open(path)?), c));
            for e in t.entries()? {
                let e = e?;
                let h = e.header();
                let kind = h.entry_type();
                if !(kind.is_file() || kind.is_dir()) {
                    continue;
                }
                let n = String::from_utf8_lossy(&e.path_bytes()).replace('\\', "/").trim_matches('/').trim_start_matches("./").to_owned();
                if n.is_empty() || n == "." {
                    continue;
                }
                let modified = h.mtime().map(|s| (s + EPOCH_GAP) * TICKS).unwrap_or(0);
                items.push(Item { path: n, dir: kind.is_dir(), size: h.size().unwrap_or(0), packed: 0, modified, encrypted: false });
            }
        }
        Format::Single(c) => {
            let meta = std::fs::metadata(path)?;
            // gzip keeps the size (modulo 4 GiB) at its end; others need reading.
            let size = if c == Comp::Gz && meta.len() >= 18 {
                let mut f = File::open(path)?;
                f.seek(io::SeekFrom::End(-4))?;
                let mut b = [0u8; 4];
                f.read_exact(&mut b)?;
                u32::from_le_bytes(b) as u64
            } else {
                0
            };
            let modified = meta.modified().map(system_to_filetime).unwrap_or(0);
            items.push(Item { path: single_name(path), dir: false, size, packed: meta.len(), modified, encrypted: false });
        }
    }
    Ok(Listing::new(format, items))
}

// ---------------------------------------------------------------- extracting

/// Progress: bytes done of the total; returning false cancels.
pub type Progress<'a> = &'a mut dyn FnMut(u64, u64) -> bool;

fn cancelled() -> io::Error {
    io::Error::new(io::ErrorKind::Interrupted, "cancelled")
}

/// Copies `r` to `w`, reporting progress.
fn pump(r: &mut dyn Read, w: &mut dyn Write, done: &mut u64, total: u64, progress: &mut dyn FnMut(u64, u64) -> bool) -> io::Result<()> {
    let mut buf = vec![0u8; 256 * 1024];
    loop {
        let n = match r.read(&mut buf) {
            Ok(0) => return Ok(()),
            Ok(n) => n,
            Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
            Err(e) => return Err(e),
        };
        w.write_all(&buf[..n])?;
        *done += n as u64;
        if !progress(*done, total.max(*done)) {
            return Err(cancelled());
        }
    }
}

/// Where items land under `dest`: the top-level names chosen are made
/// unique against what is already there ("report (2).pdf").
struct Placer {
    dest: PathBuf,
    tops: std::collections::HashMap<String, PathBuf>,
}

impl Placer {
    fn new(dest: &Path) -> Placer {
        Placer { dest: dest.to_path_buf(), tops: Default::default() }
    }

    fn place(&mut self, rel: &str) -> Option<PathBuf> {
        let safe = safe_rel(rel)?;
        let mut parts = safe.components();
        let top = parts.next()?.as_os_str().to_string_lossy().into_owned();
        let rest: PathBuf = parts.collect();
        let dest = &self.dest;
        let top_path = self
            .tops
            .entry(top.to_lowercase())
            .or_insert_with(|| {
                let mut n = 1;
                loop {
                    let name = if n == 1 {
                        top.clone()
                    } else {
                        match top.rfind('.') {
                            Some(i) if i > 0 && rest.as_os_str().is_empty() => format!("{} ({n}){}", &top[..i], &top[i..]),
                            _ => format!("{top} ({n})"),
                        }
                    };
                    let p = dest.join(&name);
                    if !p.exists() {
                        return p;
                    }
                    n += 1;
                }
            })
            .clone();
        Some(if rest.as_os_str().is_empty() { top_path } else { top_path.join(rest) })
    }

    fn tops(&self) -> Vec<PathBuf> {
        let mut v: Vec<PathBuf> = self.tops.values().cloned().collect();
        v.sort();
        v
    }
}

fn write_file(to: &Path, r: &mut dyn Read, done: &mut u64, total: u64, progress: &mut dyn FnMut(u64, u64) -> bool) -> io::Result<()> {
    if let Some(p) = to.parent() {
        std::fs::create_dir_all(p)?;
    }
    let mut out = io::BufWriter::new(File::create(to)?);
    let r = pump(r, &mut out, done, total, progress).and_then(|_| out.flush());
    if r.is_err() {
        drop(out);
        let _ = std::fs::remove_file(to);
    }
    r
}

fn set_modified(to: &Path, ft: u64) {
    if ft > EPOCH_GAP * TICKS {
        let t = std::time::UNIX_EPOCH + std::time::Duration::from_nanos((ft - EPOCH_GAP * TICKS) * 100);
        if let Ok(f) = File::options().write(true).open(to) {
            let _ = f.set_modified(t);
        }
    }
}

/// Take `select` (archive paths; a folder brings what is in it; empty
/// for everything) out of `archive` into `dest`. Returns the top-level
/// items written there.
pub fn extract(archive: &Path, select: &[String], dest: &Path, offset_min: i64, progress: Progress) -> io::Result<Vec<PathBuf>> {
    let listing = list(archive, offset_min)?;
    extract_listed(archive, listing, select, dest, offset_min, progress)
}

/// [`extract`], reading `archive` as `format` whatever its name.
pub fn extract_as(
    archive: &Path,
    format: Format,
    select: &[String],
    dest: &Path,
    offset_min: i64,
    progress: Progress,
) -> io::Result<Vec<PathBuf>> {
    let listing = list_as(archive, format, offset_min)?;
    extract_listed(archive, listing, select, dest, offset_min, progress)
}

fn extract_listed(
    archive: &Path,
    listing: Listing,
    select: &[String],
    dest: &Path,
    offset_min: i64,
    progress: Progress,
) -> io::Result<Vec<PathBuf>> {
    let total = listing.size_of(select);
    std::fs::create_dir_all(dest)?;
    let mut place = Placer::new(dest);
    let mut done = 0u64;
    // Folders first, so empty ones are made too.
    for it in listing.items.iter().filter(|i| i.dir) {
        if let Some(to) = chosen(&it.path, select).and_then(|rel| place.place(&rel)) {
            std::fs::create_dir_all(&to)?;
        }
    }
    let mut skipped = 0usize;
    match listing.format {
        Format::Zip => {
            let mut z = zip::ZipArchive::new(BufReader::new(File::open(archive)?)).map_err(other)?;
            for i in 0..z.len() {
                let mut f = z.by_index(i).map_err(|e| match e {
                    zip::result::ZipError::UnsupportedArchive(m) if m.contains("assword") => other("this zip archive is encrypted"),
                    e => other(e),
                })?;
                if f.is_dir() {
                    continue;
                }
                let Ok(n) = f.name().map(|n| n.replace('\\', "/").trim_matches('/').to_owned()) else { continue };
                let Some(rel) = chosen(&n, select) else { continue };
                let Some(to) = place.place(&rel) else {
                    skipped += 1;
                    continue;
                };
                let modified = f
                    .last_modified()
                    .map(|t| local_to_filetime(t.year(), t.month(), t.day(), t.hour(), t.minute(), t.second(), offset_min))
                    .unwrap_or(0);
                write_file(&to, &mut f, &mut done, total, progress)?;
                set_modified(&to, modified);
            }
        }
        Format::SevenZ => {
            let mut r = sevenz_rust2::ArchiveReader::open(archive, sevenz_rust2::Password::empty()).map_err(other)?;
            let mut err: Option<io::Error> = None;
            let res = r.for_each_entries(|e, rd| {
                if e.is_directory {
                    return Ok(true);
                }
                let n = e.name.replace('\\', "/").trim_matches('/').to_owned();
                let Some(rel) = chosen(&n, select) else { return Ok(true) };
                let Some(to) = place.place(&rel) else {
                    skipped += 1;
                    return Ok(true);
                };
                if let Err(x) = write_file(&to, rd, &mut done, total, progress) {
                    err = Some(x);
                    return Ok(false);
                }
                if e.has_last_modified_date {
                    set_modified(&to, u64::from(e.last_modified_date));
                }
                Ok(true)
            });
            if let Some(e) = err {
                return Err(e);
            }
            res.map_err(other)?;
        }
        Format::Tar(c) => {
            let mut t = tar::Archive::new(decompressor(BufReader::new(File::open(archive)?), c));
            for e in t.entries()? {
                let mut e = e?;
                if !e.header().entry_type().is_file() {
                    continue;
                }
                let n = String::from_utf8_lossy(&e.path_bytes()).replace('\\', "/").trim_matches('/').trim_start_matches("./").to_owned();
                let Some(rel) = chosen(&n, select) else { continue };
                let Some(to) = place.place(&rel) else {
                    skipped += 1;
                    continue;
                };
                let modified = e.header().mtime().map(|s| (s + EPOCH_GAP) * TICKS).unwrap_or(0);
                write_file(&to, &mut e, &mut done, total, progress)?;
                set_modified(&to, modified);
            }
        }
        Format::Single(c) => {
            let item = &listing.items[0];
            if chosen(&item.path, select).is_some() {
                if let Some(to) = place.place(&item.path) {
                    let mut r = decompressor(BufReader::new(File::open(archive)?), c);
                    write_file(&to, &mut r, &mut done, total, progress)?;
                    set_modified(&to, item.modified);
                }
            }
        }
    }
    if skipped > 0 && place.tops.is_empty() {
        return Err(other(format!("{skipped} item(s) have names that cannot be written safely")));
    }
    Ok(place.tops())
}

// ---------------------------------------------------------------- creating

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NewFormat {
    Zip,
    SevenZ,
}

impl NewFormat {
    pub fn ext(self) -> &'static str {
        match self {
            NewFormat::Zip => "zip",
            NewFormat::SevenZ => "7z",
        }
    }
}

/// A file or folder to put in a new archive, under `name`.
struct Source {
    path: PathBuf,
    name: String,
    dir: bool,
    size: u64,
    modified: std::time::SystemTime,
}

/// Everything under `sources`, each named from its own parent; links are
/// left out (an archive keeps what is there, not where it points).
fn gather(sources: &[PathBuf]) -> io::Result<Vec<Source>> {
    fn walk(path: &Path, name: String, out: &mut Vec<Source>) -> io::Result<()> {
        let m = std::fs::symlink_metadata(path)?;
        if m.file_type().is_symlink() {
            return Ok(());
        }
        let modified = m.modified().unwrap_or(std::time::UNIX_EPOCH);
        if m.is_dir() {
            out.push(Source { path: path.to_path_buf(), name: name.clone(), dir: true, size: 0, modified });
            let mut kids: Vec<_> = std::fs::read_dir(path)?.flatten().collect();
            kids.sort_by_key(|e| e.file_name());
            for k in kids {
                let child = format!("{name}/{}", k.file_name().to_string_lossy());
                walk(&k.path(), child, out)?;
            }
        } else {
            out.push(Source { path: path.to_path_buf(), name, dir: false, size: m.len(), modified });
        }
        Ok(())
    }
    let mut out = Vec::new();
    for s in sources {
        let name = s.file_name().map(|n| n.to_string_lossy().into_owned()).ok_or_else(|| other(format!("{} has no name", s.display())))?;
        walk(s, name, &mut out)?;
    }
    Ok(out)
}

/// Reads, counting into the progress.
struct Counting<'a, R> {
    inner: R,
    done: &'a mut u64,
    total: u64,
    progress: &'a mut dyn FnMut(u64, u64) -> bool,
}

impl<R: Read> Read for Counting<'_, R> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        let n = self.inner.read(buf)?;
        *self.done += n as u64;
        if !(self.progress)(*self.done, self.total.max(*self.done)) {
            return Err(cancelled());
        }
        Ok(n)
    }
}

/// Make `out` holding `sources`. It is written next to `out` first and
/// put in place when complete, so a cancelled or failed one leaves
/// nothing behind.
pub fn create(out: &Path, format: NewFormat, sources: &[PathBuf], offset_min: i64, progress: Progress) -> io::Result<()> {
    let items = gather(sources)?;
    let total: u64 = items.iter().map(|i| i.size).sum();
    let tmp = out.with_extension(format!("{}.part", format.ext()));
    let result = (|| -> io::Result<()> {
        let mut done = 0u64;
        match format {
            NewFormat::Zip => {
                let mut z = zip::ZipWriter::new(io::BufWriter::new(File::create(&tmp)?));
                for it in &items {
                    let ft = system_to_filetime(it.modified);
                    let (y, mo, d, h, mi, s) = filetime_to_local(ft, offset_min);
                    let when = zip::DateTime::from_date_and_time(y.clamp(1980, 2107), mo, d, h, mi, s).unwrap_or_default();
                    let opts = zip::write::SimpleFileOptions::default()
                        .compression_method(zip::CompressionMethod::Deflated)
                        .last_modified_time(when)
                        .large_file(it.size >= u32::MAX as u64);
                    if it.dir {
                        z.add_directory(format!("{}/", it.name), opts).map_err(other)?;
                    } else {
                        z.start_file(it.name.as_str(), opts).map_err(other)?;
                        let mut f = File::open(&it.path)?;
                        pump(&mut f, &mut z, &mut done, total, progress)?;
                    }
                }
                z.finish().map_err(other)?.flush()?;
            }
            NewFormat::SevenZ => {
                let mut w = sevenz_rust2::ArchiveWriter::create(&tmp).map_err(other)?;
                for it in &items {
                    let mut e = sevenz_rust2::ArchiveEntry::from_path(&it.path, it.name.clone());
                    e.name = it.name.clone();
                    if it.dir {
                        w.push_archive_entry::<File>(e, None).map_err(other)?;
                    } else {
                        let f = File::open(&it.path)?;
                        let r = Counting { inner: f, done: &mut done, total, progress: &mut *progress };
                        w.push_archive_entry(e, Some(r)).map_err(|e| match e {
                            sevenz_rust2::Error::Io(io, _) => io,
                            e => other(e),
                        })?;
                    }
                }
                w.finish()?;
            }
        }
        Ok(())
    })();
    match result {
        Ok(()) => std::fs::rename(&tmp, out),
        Err(e) => {
            let _ = std::fs::remove_file(&tmp);
            Err(e)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tmp(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("wex-archive-test-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    fn sample(root: &Path) -> PathBuf {
        let s = root.join("src");
        std::fs::create_dir_all(s.join("docs/deep")).unwrap();
        std::fs::create_dir_all(s.join("empty")).unwrap();
        std::fs::write(s.join("readme.txt"), b"hello archive").unwrap();
        std::fs::write(s.join("docs/a.txt"), vec![b'a'; 300_000]).unwrap();
        std::fs::write(s.join("docs/deep/b.bin"), (0..50_000u32).flat_map(|i| i.to_le_bytes()).collect::<Vec<u8>>()).unwrap();
        s
    }

    #[test]
    fn formats_by_name() {
        assert_eq!(format_of("a.ZIP"), Some(Format::Zip));
        assert_eq!(format_of("a.tar.gz"), Some(Format::Tar(Comp::Gz)));
        assert_eq!(format_of("a.tgz"), Some(Format::Tar(Comp::Gz)));
        assert_eq!(format_of("a.tar.xz"), Some(Format::Tar(Comp::Xz)));
        assert_eq!(format_of("a.tbz2"), Some(Format::Tar(Comp::Bz2)));
        assert_eq!(format_of("notes.txt.gz"), Some(Format::Single(Comp::Gz)));
        assert_eq!(format_of("a.7z"), Some(Format::SevenZ));
        assert_eq!(format_of(".zip"), None);
        assert_eq!(format_of("a.txt"), None);
        assert_eq!(format_of("a.wextheme"), None);
    }

    #[test]
    fn splits_locations() {
        let files = ["C:\\a\\b.zip", "C:\\x\\c.tar.gz"];
        let is_file = |p: &str| files.contains(&p);
        assert_eq!(split_path("C:\\a\\b.zip", is_file), Some(("C:\\a\\b.zip".into(), "".into())));
        assert_eq!(split_path("C:\\a\\b.zip\\docs\\deep\\", is_file), Some(("C:\\a\\b.zip".into(), "docs/deep".into())));
        assert_eq!(split_path("C:\\x\\c.tar.gz\\y", is_file), Some(("C:\\x\\c.tar.gz".into(), "y".into())));
        // A folder named like an archive is a folder.
        assert_eq!(split_path("C:\\folder.zip\\x", is_file), None);
        assert_eq!(split_path("C:\\a\\plain", is_file), None);
    }

    #[test]
    fn unsafe_names_are_refused() {
        assert_eq!(safe_rel("a/b/c.txt"), Some(PathBuf::from("a").join("b").join("c.txt")));
        assert_eq!(safe_rel("a\\b"), Some(PathBuf::from("a").join("b")));
        assert_eq!(safe_rel("./a//b/"), Some(PathBuf::from("a").join("b")));
        // A leading slash is dropped: it lands under the folder, as with tar.
        assert_eq!(safe_rel("/etc/passwd"), Some(PathBuf::from("etc").join("passwd")));
        for bad in ["../x", "a/../../x", "C:/Windows/x", "c:x", "a/con", "nul.txt", "COM1", "a/b?", "", "/", "a/ . "] {
            assert_eq!(safe_rel(bad), None, "{bad}");
        }
    }

    #[test]
    fn picks_what_was_chosen() {
        let sel = vec!["docs".to_owned()];
        assert_eq!(chosen("docs/a.txt", &sel), Some("docs/a.txt".into()));
        assert_eq!(chosen("docsx/a.txt", &sel), None);
        let sel = vec!["docs/deep".to_owned()];
        assert_eq!(chosen("docs/deep/b.bin", &sel), Some("deep/b.bin".into()));
        assert_eq!(chosen("docs/a.txt", &sel), None);
        assert_eq!(chosen("x", &[]), Some("x".into()));
    }

    #[test]
    fn times_round_trip() {
        let ft = local_to_filetime(2024, 2, 29, 13, 45, 10, 120);
        assert_eq!(filetime_to_local(ft, 120), (2024, 2, 29, 13, 45, 10));
        assert_eq!(filetime_to_local(ft, 0), (2024, 2, 29, 11, 45, 10));
        // 1970-01-01 00:00 UTC
        assert_eq!(local_to_filetime(1970, 1, 1, 0, 0, 0, 0), EPOCH_GAP * TICKS);
    }

    fn round_trip(format: NewFormat) {
        let root = tmp(format.ext());
        let src = sample(&root);
        let out = root.join(format!("pack.{}", format.ext()));
        let mut calls = 0;
        create(&out, format, std::slice::from_ref(&src), 60, &mut |_, _| {
            calls += 1;
            true
        })
        .unwrap();
        assert!(calls > 0);
        assert!(!root.join(format!("pack.{}.part", format.ext())).exists());
        let l = list(&out, 60).unwrap();
        let top: Vec<&str> = l.children("").iter().map(|i| i.path.as_str()).collect();
        assert_eq!(top, vec!["src"]);
        let mut names: Vec<&str> = l.children("src").iter().map(|i| i.name()).collect();
        names.sort();
        assert_eq!(names, vec!["docs", "empty", "readme.txt"]);
        assert_eq!(l.find("src/docs/a.txt").unwrap().size, 300_000);
        assert!(l.has_dir("src/docs/deep"));
        assert_eq!(l.size_of(&["src/docs".to_owned()]), 500_000);
        // All of it.
        let all = root.join("all");
        let tops = extract(&out, &[], &all, 60, &mut |_, _| true).unwrap();
        assert_eq!(tops, vec![all.join("src")]);
        assert_eq!(std::fs::read(all.join("src/readme.txt")).unwrap(), b"hello archive");
        assert_eq!(std::fs::read(all.join("src/docs/deep/b.bin")).unwrap(), std::fs::read(src.join("docs/deep/b.bin")).unwrap());
        assert!(all.join("src/empty").is_dir());
        // A folder from inside, twice: the second is "deep (2)".
        let some = root.join("some");
        let sel = vec!["src/docs/deep".to_owned()];
        assert_eq!(extract(&out, &sel, &some, 60, &mut |_, _| true).unwrap(), vec![some.join("deep")]);
        assert_eq!(extract(&out, &sel, &some, 60, &mut |_, _| true).unwrap(), vec![some.join("deep (2)")]);
        assert!(some.join("deep (2)/b.bin").is_file());
        // Cancelled: stops with Interrupted.
        let e = extract(&out, &[], &root.join("stop"), 60, &mut |_, _| false).unwrap_err();
        assert_eq!(e.kind(), io::ErrorKind::Interrupted);
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn zip_round_trip() {
        round_trip(NewFormat::Zip);
    }

    #[test]
    fn sevenz_round_trip() {
        round_trip(NewFormat::SevenZ);
    }

    fn tar_bytes(src: &Path) -> Vec<u8> {
        let mut b = tar::Builder::new(Vec::new());
        b.append_dir_all("src", src).unwrap();
        b.into_inner().unwrap()
    }

    #[test]
    fn tars_compressed_and_not() {
        let root = tmp("tar");
        let src = sample(&root);
        let raw = tar_bytes(&src);
        let mut gz = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::fast());
        gz.write_all(&raw).unwrap();
        let mut bz = bzip2::write::BzEncoder::new(Vec::new(), bzip2::Compression::fast());
        bz.write_all(&raw).unwrap();
        let mut xz = lzma_rust2::XzWriter::new(Vec::new(), lzma_rust2::XzOptions::default()).unwrap();
        xz.write_all(&raw).unwrap();
        let files = [
            ("p.tar", raw.clone()),
            ("p.tgz", gz.finish().unwrap()),
            ("p.tar.bz2", bz.finish().unwrap()),
            ("p.tar.xz", xz.finish().unwrap()),
        ];
        for (name, bytes) in files {
            let p = root.join(name);
            std::fs::write(&p, bytes).unwrap();
            let l = list(&p, 0).unwrap();
            assert_eq!(l.find("src/docs/a.txt").map(|i| i.size), Some(300_000), "{name}");
            let to = root.join(format!("out-{name}"));
            extract(&p, &["src/docs/a.txt".to_owned()], &to, 0, &mut |_, _| true).unwrap();
            assert_eq!(std::fs::metadata(to.join("a.txt")).unwrap().len(), 300_000, "{name}");
        }
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn single_compressed_files() {
        let root = tmp("single");
        let mut gz = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::fast());
        gz.write_all(b"just one file").unwrap();
        let p = root.join("notes.txt.gz");
        std::fs::write(&p, gz.finish().unwrap()).unwrap();
        let l = list(&p, 0).unwrap();
        assert_eq!(l.children("").iter().map(|i| (i.path.as_str(), i.size)).collect::<Vec<_>>(), vec![("notes.txt", 13)]);
        let tops = extract(&p, &[], &root.join("x"), 0, &mut |_, _| true).unwrap();
        assert_eq!(std::fs::read(&tops[0]).unwrap(), b"just one file");
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn a_hostile_zip_writes_nothing_outside() {
        let root = tmp("hostile");
        let p = root.join("evil.zip");
        let mut z = zip::ZipWriter::new(File::create(&p).unwrap());
        let o = zip::write::SimpleFileOptions::default();
        z.start_file("../../escaped.txt", o).unwrap();
        z.write_all(b"no").unwrap();
        z.start_file("ok/fine.txt", o).unwrap();
        z.write_all(b"yes").unwrap();
        z.finish().unwrap();
        let to = root.join("in");
        let tops = extract(&p, &[], &to, 0, &mut |_, _| true).unwrap();
        assert_eq!(tops, vec![to.join("ok")]);
        assert!(!root.join("escaped.txt").exists() && !std::env::temp_dir().join("escaped.txt").exists());
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn implied_folders_are_listed() {
        let l = Listing::new(
            Format::Zip,
            vec![
                Item { path: "a/b/c.txt".into(), size: 3, ..Default::default() },
                Item { path: "a/b/c.txt".into(), size: 5, ..Default::default() },
            ],
        );
        assert!(l.has_dir("a") && l.has_dir("a/b"));
        assert_eq!(l.children("").len(), 1);
        // The later of two same-named entries wins.
        assert_eq!(l.find("a/b/c.txt").unwrap().size, 5);
        assert_eq!(l.children("a/b").len(), 1);
    }
}
