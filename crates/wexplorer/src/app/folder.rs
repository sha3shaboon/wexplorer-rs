//! Listing folders for the file manager, and their icons.
//!
//! Plain folders are read with `FindFirstFileExW` (basic info, large
//! fetch): no shell objects per file, so 100,000 files list in well under a
//! second. Shell locations (This PC, the Recycle Bin, libraries...) go
//! through the shell namespace. Either way the listing runs on a worker
//! thread and arrives in batches, the first one small so that the window
//! shows something at once.
//!
//! Icons come from a small pool of worker threads that only ever works on
//! what the window asked for last (the visible items), newest first. Plain
//! files share one icon per extension; programs, shortcuts and icon files
//! get their own; pictures get thumbnails in the large views.

use std::collections::{HashMap, VecDeque};
use std::sync::{Arc, Condvar, Mutex};
use std::time::Instant;

use windows::core::PCWSTR;
use windows::Win32::Foundation::PROPERTYKEY;
use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::Graphics::Imaging::{CLSID_WICImagingFactory, IWICImagingFactory};
use windows::Win32::Storage::FileSystem::{
    FindClose, FindExInfoBasic, FindExSearchNameMatch, FindFirstFileExW, FindNextFileW, FILE_ATTRIBUTE_NORMAL, FIND_FIRST_EX_LARGE_FETCH,
    WIN32_FIND_DATAW,
};
use windows::Win32::System::Com::{
    CoCreateInstance, CoInitializeEx, CoUninitialize, CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED, COINIT_DISABLE_OLE1DDE,
};
use windows::Win32::System::Registry::{HKEY_CURRENT_USER, KEY_READ};
use windows::Win32::System::SystemServices::*;
use windows::Win32::UI::Shell::*;
use windows::Win32::UI::WindowsAndMessaging::{PostMessageW, WM_APP};

use wex_core::files::entry::{attr, extension, Entry};
use wex_core::i18n::{tr, tr_fmt};
use wex_win::util::{from_wide, wide};

use super::shellitem::{display_name, icon_pixels, item_from_parsing_name};
use super::{log, reg};

/// A `Box<FolderMsg>` in lParam.
pub const WM_WEX_FOLDER: u32 = WM_APP + 18;

pub enum FolderMsg {
    /// Part of a listing; `done` on the last one.
    Entries { generation: u64, entries: Vec<Entry>, done: bool, ms: f64, error: Option<String> },
    /// Icons by cache key (see `icon_key`), `px` x `px` premultiplied BGRA.
    Icons { px: u32, icons: Vec<(String, Vec<u8>)> },
    /// Type names by extension for entries already sent without one: the
    /// first items are not kept waiting for Windows to name their types.
    Kinds { generation: u64, kinds: Vec<(String, String)> },
}

fn post(target: isize, msg: FolderMsg) {
    let ptr = Box::into_raw(Box::new(msg));
    unsafe {
        if PostMessageW(Some(HWND(target as *mut _)), WM_WEX_FOLDER, WPARAM(0), LPARAM(ptr as isize)).is_err() {
            drop(Box::from_raw(ptr));
        }
    }
}

/// Explorer's own view settings, which we follow.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Prefs {
    pub hide_extensions: bool,
    pub show_hidden: bool,
    pub show_protected: bool,
}

pub fn explorer_prefs() -> Prefs {
    let key = reg::open(HKEY_CURRENT_USER, r"Software\Microsoft\Windows\CurrentVersion\Explorer\Advanced", KEY_READ);
    let dword =
        |name: &str| key.as_ref().and_then(|k| k.get(name)).filter(|b| b.len() >= 4).map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]));
    Prefs {
        hide_extensions: dword("HideFileExt").unwrap_or(1) != 0,
        show_hidden: dword("Hidden") == Some(1),
        show_protected: dword("ShowSuperHidden") == Some(1),
    }
}

/// Extensions Windows never shows (shortcuts).
const NEVER_SHOW_EXT: &[&str] = &["lnk", "url", "pif", "appref-ms"];

/// The name shown for a file: without its extension when they are hidden.
pub fn shown_name(file_name: &str, folder: bool, hide_ext: bool) -> String {
    if folder {
        return file_name.to_owned();
    }
    let ext = extension(file_name);
    if ext.is_empty() || !(hide_ext || NEVER_SHOW_EXT.iter().any(|e| e.eq_ignore_ascii_case(ext))) {
        return file_name.to_owned();
    }
    file_name[..file_name.len() - ext.len() - 1].to_owned()
}

fn filetime(lo: u32, hi: u32) -> u64 {
    (hi as u64) << 32 | lo as u64
}

/// List `loc` on a worker thread; batches go to `target` as `WM_WEX_FOLDER`.
pub fn spawn_list(target: HWND, generation: u64, loc: String, hide_ext: bool) {
    let target = target.0 as isize;
    log::spawn("folder", move || unsafe {
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE);
        let t0 = Instant::now();
        if let Some((scope, query)) = wex_core::files::nav::parse_search(&loc) {
            list_search(target, generation, scope, query, hide_ext, t0);
            CoUninitialize();
            return;
        }
        if let Some((archive, inner)) = super::archives::split(&loc) {
            let (entries, error) = match super::archives::entries(&loc, &archive, &inner, hide_ext) {
                Ok(mut entries) => {
                    let mut types = TypeNames::default();
                    for e in &mut entries {
                        e.kind = if e.folder { tr("File folder").into() } else { types.get(&e.ext()) };
                    }
                    (entries, None)
                }
                Err(e) => {
                    log::warn(&format!("cannot list {loc}: {e}"));
                    (Vec::new(), Some(e))
                }
            };
            post(target, FolderMsg::Entries { generation, entries, done: true, ms: ms(t0), error });
            CoUninitialize();
            return;
        }
        let shell = loc.starts_with("::") || loc.to_ascii_lowercase().starts_with("shell:");
        let result = if shell { list_shell(target, generation, &loc, t0) } else { list_path(target, generation, &loc, hide_ext, t0) };
        if let Err(e) = result {
            // A path the fast way cannot read may still be a shell location (a zip file, a phone).
            let fallback = if shell { Err(e.clone()) } else { list_shell(target, generation, &loc, t0) };
            if let Err(e2) = fallback {
                log::warn(&format!("cannot list {loc}: {e}; {e2}"));
                post(target, FolderMsg::Entries { generation, entries: Vec::new(), done: true, ms: ms(t0), error: Some(e.message()) });
            }
        }
        CoUninitialize();
    });
}

fn ms(t: Instant) -> f64 {
    t.elapsed().as_secs_f64() * 1000.0
}

/// Whether a listing should send what it has so far. The first few
/// entries go at once; after that a batch goes when it is big or has waited
/// a while, so a huge folder is sorted a few times rather than once per
/// few thousand entries, and a slow drive still shows what it has read.
fn batch_due(sent: usize, len: usize, since_post: std::time::Duration) -> bool {
    if len == 0 {
        return false;
    }
    let wait = std::time::Duration::from_millis(if sent == 0 { 100 } else { 250 });
    len >= if sent == 0 { 256 } else { 65_536 } || since_post >= wait
}

/// Type names by extension ("Text Document"), asked once each.
#[derive(Default)]
struct TypeNames(HashMap<String, String>);

impl TypeNames {
    /// The name if it is known already, without asking Windows.
    fn known(&self, ext: &str) -> Option<String> {
        if ext.is_empty() {
            return Some(String::new());
        }
        self.0.get(ext).cloned()
    }

    fn get(&mut self, ext: &str) -> String {
        if ext.is_empty() {
            return String::new();
        }
        if let Some(t) = self.0.get(ext) {
            return t.clone();
        }
        let probe = wide(&format!("x.{ext}"));
        let mut info = SHFILEINFOW::default();
        let ok = unsafe {
            SHGetFileInfoW(
                PCWSTR(probe.as_ptr()),
                FILE_ATTRIBUTE_NORMAL,
                Some(&mut info),
                std::mem::size_of::<SHFILEINFOW>() as u32,
                SHGFI_TYPENAME | SHGFI_USEFILEATTRIBUTES,
            )
        } != 0;
        let name = if ok { from_wide(&info.szTypeName) } else { String::new() };
        self.0.insert(ext.to_owned(), name.clone());
        name
    }
}

fn list_path(target: isize, generation: u64, dir: &str, hide_ext: bool, t0: Instant) -> windows::core::Result<()> {
    let base = dir.trim_end_matches('\\');
    let pattern = wide(&format!("{base}\\*"));
    let mut data = WIN32_FIND_DATAW::default();
    let h = unsafe {
        FindFirstFileExW(
            PCWSTR(pattern.as_ptr()),
            FindExInfoBasic,
            &mut data as *mut _ as *mut _,
            FindExSearchNameMatch,
            None,
            FIND_FIRST_EX_LARGE_FETCH,
        )
    };
    let found_ms = ms(t0);
    let h = match h {
        Ok(h) => h,
        // An empty drive root or folder has no entries at all.
        Err(e) if e.code() == windows::Win32::Foundation::ERROR_FILE_NOT_FOUND.to_hresult() => {
            post(target, FolderMsg::Entries { generation, entries: Vec::new(), done: true, ms: ms(t0), error: None });
            return Ok(());
        }
        Err(e) => return Err(e),
    };
    let mut types = TypeNames::default();
    // Until the first items are sent, types Windows has not named yet are
    // named after (a slow type handler would hold the first items back).
    let mut unnamed: Vec<String> = Vec::new();
    let name_types = |types: &mut TypeNames, unnamed: &mut Vec<String>| {
        if unnamed.is_empty() {
            return;
        }
        let kinds = std::mem::take(unnamed)
            .into_iter()
            .map(|e| {
                let k = types.get(&e);
                (e, k)
            })
            .collect();
        post(target, FolderMsg::Kinds { generation, kinds });
    };
    let mut batch = Vec::with_capacity(256);
    let mut sent = 0;
    let mut posted = t0;
    loop {
        let file_name = from_wide(&data.cFileName);
        if file_name != "." && file_name != ".." {
            let folder = data.dwFileAttributes & attr::DIRECTORY != 0;
            let ext = if folder { String::new() } else { extension(&file_name).to_lowercase() };
            batch.push(Entry {
                name: shown_name(&file_name, folder, hide_ext),
                key: format!("{base}\\{file_name}"),
                folder,
                size: if folder { 0 } else { filetime(data.nFileSizeLow, data.nFileSizeHigh) },
                modified: filetime(data.ftLastWriteTime.dwLowDateTime, data.ftLastWriteTime.dwHighDateTime),
                created: filetime(data.ftCreationTime.dwLowDateTime, data.ftCreationTime.dwHighDateTime),
                attrs: data.dwFileAttributes,
                kind: if folder {
                    tr("File folder").into()
                } else if sent == 0 {
                    types.known(&ext).unwrap_or_else(|| {
                        if !unnamed.contains(&ext) {
                            unnamed.push(ext.clone());
                        }
                        String::new()
                    })
                } else {
                    types.get(&ext)
                },
                file_name,
            });
            if batch_due(sent, batch.len(), posted.elapsed()) {
                if sent == 0 {
                    log::info(&format!("{base}: first items after {:.1} ms (the first file found after {found_ms:.1} ms)", ms(t0)));
                }
                sent += batch.len();
                posted = Instant::now();
                post(target, FolderMsg::Entries { generation, entries: std::mem::take(&mut batch), done: false, ms: ms(t0), error: None });
                name_types(&mut types, &mut unnamed);
            }
        }
        if unsafe { FindNextFileW(h, &mut data) }.is_err() {
            break;
        }
    }
    unsafe {
        let _ = FindClose(h);
    }
    if !unnamed.is_empty() {
        // All of it in one batch: shown first, its types named after.
        post(target, FolderMsg::Entries { generation, entries: std::mem::take(&mut batch), done: false, ms: ms(t0), error: None });
        name_types(&mut types, &mut unnamed);
    }
    post(target, FolderMsg::Entries { generation, entries: batch, done: true, ms: ms(t0), error: None });
    Ok(())
}

/// Search results for `query` in `scope` and below, from the file search index.
fn list_search(target: isize, generation: u64, scope: &str, query: &str, hide_ext: bool, t0: Instant) {
    let req = wex_core::findex::proto::Request::new(query, Some(scope), SEARCH_LIMIT);
    match wex_win::search::query(&req, std::time::Duration::from_secs(5)) {
        Ok(r) => {
            let mut types = TypeNames::default();
            let entries = r
                .hits
                .iter()
                .map(|h| {
                    let file_name = h.name().to_owned();
                    let ext = if h.dir { String::new() } else { extension(&file_name).to_lowercase() };
                    let kind = if h.dir { tr("File folder").to_owned() } else { types.get(&ext) };
                    Entry {
                        name: shown_name(&file_name, h.dir, hide_ext),
                        key: h.path.clone(),
                        folder: h.dir,
                        size: h.size,
                        modified: h.modified,
                        created: 0,
                        attrs: if h.dir { attr::DIRECTORY } else { attr::ARCHIVE },
                        // Where it is, since results come from many folders.
                        kind: format!("{kind} \u{b7} {}", h.folder()),
                        file_name,
                    }
                })
                .collect();
            let error = r.error.clone().or_else(|| (r.hits.is_empty() && !r.ready).then(|| tr("Search is still indexing").to_owned()));
            post(target, FolderMsg::Entries { generation, entries, done: true, ms: ms(t0), error });
        }
        Err(e) => {
            log::warn(&format!("file search: {e}"));
            post(
                target,
                FolderMsg::Entries {
                    generation,
                    entries: Vec::new(),
                    done: true,
                    ms: ms(t0),
                    error: Some(tr_fmt("Search is not available: {error}", &[("error", &e)])),
                },
            );
        }
    }
}

/// Results a folder window shows for a search.
pub const SEARCH_LIMIT: usize = 500;

fn prop_u64(item: &IShellItem2, key: &PROPERTYKEY) -> u64 {
    unsafe { item.GetUInt64(key) }.unwrap_or(0)
}

fn prop_time(item: &IShellItem2, key: &PROPERTYKEY) -> u64 {
    unsafe { item.GetFileTime(key) }.map(|t| filetime(t.dwLowDateTime, t.dwHighDateTime)).unwrap_or(0)
}

fn prop_string(item: &IShellItem2, key: &PROPERTYKEY) -> String {
    unsafe { item.GetString(key) }.map(|p| unsafe { super::shellitem::take_string(p) }).unwrap_or_default()
}

/// One shell item as an entry.
pub fn shell_entry(item: &IShellItem) -> Option<Entry> {
    use windows::core::Interface;
    use windows::Win32::Storage::EnhancedStorage::{PKEY_DateCreated, PKEY_DateModified, PKEY_ItemTypeText, PKEY_Size};
    let key = display_name(item, SIGDN_DESKTOPABSOLUTEPARSING);
    let name = display_name(item, SIGDN_NORMALDISPLAY);
    if key.is_empty() {
        return None;
    }
    let mask = SFGAO_FOLDER | SFGAO_STREAM | SFGAO_HIDDEN | SFGAO_SYSTEM | SFGAO_READONLY;
    let sf = unsafe { item.GetAttributes(mask) }.unwrap_or(SFGAO_FLAGS(0));
    let has = |f: SFGAO_FLAGS| sf.0 & f.0 != 0;
    let folder = has(SFGAO_FOLDER) && !has(SFGAO_STREAM);
    let mut attrs = 0;
    if folder {
        attrs |= attr::DIRECTORY;
    }
    if has(SFGAO_HIDDEN) {
        attrs |= attr::HIDDEN;
    }
    if has(SFGAO_SYSTEM) {
        attrs |= attr::SYSTEM;
    }
    let file_name = Some(display_name(item, SIGDN_PARENTRELATIVEPARSING)).filter(|s| !s.is_empty()).unwrap_or_else(|| name.clone());
    let mut e = Entry { name: if name.is_empty() { file_name.clone() } else { name }, file_name, key, folder, attrs, ..Default::default() };
    if let Ok(i2) = item.cast::<IShellItem2>() {
        e.size = if folder { 0 } else { prop_u64(&i2, &PKEY_Size) };
        e.modified = prop_time(&i2, &PKEY_DateModified);
        e.created = prop_time(&i2, &PKEY_DateCreated);
        e.kind = prop_string(&i2, &PKEY_ItemTypeText);
    }
    Some(e)
}

fn list_shell(target: isize, generation: u64, loc: &str, t0: Instant) -> windows::core::Result<()> {
    let folder = item_from_parsing_name(loc)?;
    let items: IEnumShellItems = unsafe { folder.BindToHandler(None, &BHID_EnumItems) }?;
    let mut batch = Vec::new();
    let mut sent = 0;
    let mut posted = t0;
    loop {
        let mut one = [None];
        let mut fetched = 0u32;
        if unsafe { items.Next(&mut one, Some(&mut fetched)) }.is_err() || fetched == 0 {
            break;
        }
        if let Some(e) = one[0].as_ref().and_then(shell_entry) {
            batch.push(e);
        }
        if batch_due(sent, batch.len(), posted.elapsed()) {
            sent += batch.len();
            posted = Instant::now();
            post(target, FolderMsg::Entries { generation, entries: std::mem::take(&mut batch), done: false, ms: ms(t0), error: None });
        }
    }
    if loc == wex_core::files::nav::THIS_PC && sent == 0 {
        // Windows 11 hides the user's folders in This PC (listed but
        // flagged hidden, or not listed): show them again, before the drives.
        let is_folder = |e: &Entry| wex_core::files::nav::this_pc_group(&e.key) == 0;
        if !batch.iter().any(|e| is_folder(e) && !e.hidden()) {
            batch.retain(|e| !is_folder(e));
            let mut folders: Vec<Entry> = user_folders()
                .iter()
                .filter_map(|p| item_from_parsing_name(p).ok())
                .filter_map(|i| shell_entry(&i))
                .map(|mut e| {
                    e.attrs &= !attr::HIDDEN;
                    e
                })
                .collect();
            folders.append(&mut batch);
            batch = folders;
        }
    }
    post(target, FolderMsg::Entries { generation, entries: batch, done: true, ms: ms(t0), error: None });
    Ok(())
}

/// Desktop, Documents, Downloads, Music, Pictures and Videos, where they exist.
fn user_folders() -> Vec<String> {
    [&FOLDERID_Desktop, &FOLDERID_Documents, &FOLDERID_Downloads, &FOLDERID_Music, &FOLDERID_Pictures, &FOLDERID_Videos]
        .into_iter()
        .filter_map(super::deskitems::known_folder)
        .collect()
}

// ---------------------------------------------------------------- icons

/// Programs and the like have an icon of their own; other files share
/// their type's icon.
const OWN_ICON: &[&str] = &["exe", "lnk", "ico", "url", "cur", "ani", "msc", "scr", "cpl", "appref-ms", "pif", "website"];

/// Pictures and videos get a thumbnail in the large views.
const THUMBNAIL: &[&str] = &[
    "jpg", "jpeg", "png", "gif", "bmp", "tif", "tiff", "webp", "heic", "heif", "avif", "jxl", "ico", "mp4", "mkv", "mov", "avi", "wmv",
    "webm", "pdf", "psd", "svg", "raw", "cr2", "nef", "dng", "arw",
];

/// The cache key for an entry's image at `px`: shared by files of one type.
pub fn icon_key(e: &Entry, px: u32, thumbnails: bool) -> String {
    let ext = e.ext();
    if e.key.starts_with("::") || e.key.starts_with(r"\\?") {
        return format!("{px}|{}", e.key.to_lowercase());
    }
    if e.folder {
        // Special folders (with their own icon) are few; plain ones share one.
        return if e.attrs & (attr::READONLY | attr::SYSTEM) != 0 {
            format!("{px}|{}", e.key.to_lowercase())
        } else {
            format!("{px}|<folder>")
        };
    }
    if thumbnails && THUMBNAIL.contains(&ext.as_str()) {
        return format!("{px}|t|{}|{}|{}", e.key.to_lowercase(), e.size, e.modified);
    }
    if ext.is_empty() {
        return format!("{px}|<file>");
    }
    if OWN_ICON.contains(&ext.as_str()) {
        return format!("{px}|{}", e.key.to_lowercase());
    }
    format!("{px}|.{ext}")
}

/// Marks a thumbnail request that got the type's icon instead (the
/// file has no picture): the Cards view then draws its own preview.
pub fn icon_only_key(key: &str) -> String {
    format!("{key}|icon-only")
}

/// What to make an image of.
#[derive(Debug, Clone, PartialEq)]
pub struct IconJob {
    pub key: String,
    /// Parsing name of an item that has this image.
    pub item: String,
    pub px: u32,
    pub thumbnail: bool,
    pub folder: bool,
}

impl IconJob {
    pub fn for_entry(e: &Entry, px: u32, thumbnails: bool) -> IconJob {
        let key = icon_key(e, px, thumbnails);
        let thumbnail = key.contains("|t|");
        IconJob { key, item: e.key.clone(), px, thumbnail, folder: e.folder }
    }
}

struct Queue {
    jobs: VecDeque<IconJob>,
    generation: u64,
    stop: bool,
}

/// A pool of icon threads working through the latest wanted list.
pub struct IconWorker {
    shared: Arc<(Mutex<Queue>, Condvar)>,
}

impl IconWorker {
    pub fn new(target: HWND, threads: usize) -> IconWorker {
        let shared = Arc::new((Mutex::new(Queue { jobs: VecDeque::new(), generation: 0, stop: false }), Condvar::new()));
        let target = target.0 as isize;
        for _ in 0..threads.max(1) {
            let shared = shared.clone();
            log::spawn("folder", move || icon_thread(target, shared));
        }
        IconWorker { shared }
    }

    /// Replace what is waiting with `jobs` (in order: the first is done first).
    pub fn want(&self, generation: u64, jobs: Vec<IconJob>) {
        let (lock, cv) = &*self.shared;
        let mut q = lock.lock().unwrap_or_else(|e| e.into_inner());
        q.generation = generation;
        q.jobs = jobs.into();
        cv.notify_all();
    }
}

impl Drop for IconWorker {
    fn drop(&mut self) {
        let (lock, cv) = &*self.shared;
        if let Ok(mut q) = lock.lock() {
            q.stop = true;
            q.jobs.clear();
        }
        cv.notify_all();
    }
}

/// A stand-in on disk with the type of `job`'s item.
fn type_probe(job: &IconJob) -> Option<String> {
    if job.item.starts_with("::") || job.item.starts_with(r"\\?") || job.item.to_ascii_lowercase().starts_with("shell:") {
        return None;
    }
    Some(if job.folder { super::archives::type_folder() } else { super::archives::type_probe(extension(&job.item)) })
}

fn icon_thread(target: isize, shared: Arc<(Mutex<Queue>, Condvar)>) {
    unsafe {
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE);
    }
    let wic: Option<IWICImagingFactory> = unsafe { CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER).ok() };
    if let Some(wic) = wic {
        let (lock, cv) = &*shared;
        let mut done: Vec<(String, Vec<u8>)> = Vec::new();
        let mut done_px = 0;
        loop {
            let job = {
                let mut q = lock.lock().unwrap_or_else(|e| e.into_inner());
                while q.jobs.is_empty() && !q.stop {
                    q = cv.wait(q).unwrap_or_else(|e| e.into_inner());
                }
                if q.stop {
                    break;
                }
                q.jobs.pop_front()
            };
            let Some(job) = job else { continue };
            if done_px != 0 && done_px != job.px && !done.is_empty() {
                post(target, FolderMsg::Icons { px: done_px, icons: std::mem::take(&mut done) });
            }
            let mut icon_only = false;
            // An item in an archive (or one gone since) has no shell item
            // of its own: it gets its type's icon.
            let item = item_from_parsing_name(&job.item).or_else(|e| match type_probe(&job) {
                Some(p) => item_from_parsing_name(&p),
                None => Err(e),
            });
            // The icon pack's picture, if it has one, in place of Windows' icon.
            let pack = |icon_only: &mut bool| {
                let p = super::packicons::pixels_for(&wic, &job.item, job.folder, job.px);
                if p.is_some() && job.thumbnail {
                    *icon_only = true;
                }
                p
            };
            let pixels = item.ok().and_then(|item| unsafe {
                if job.thumbnail {
                    icon_pixels(&item, job.px, true, &wic).or_else(|| {
                        pack(&mut icon_only).or_else(|| {
                            icon_only = true;
                            icon_pixels(&item, job.px, false, &wic)
                        })
                    })
                } else {
                    pack(&mut icon_only).or_else(|| icon_pixels(&item, job.px, false, &wic))
                }
            });
            if icon_only {
                done.push((icon_only_key(&job.key), Vec::new()));
            }
            // An empty image still answers the request (so it is not asked again).
            done.push((job.key, pixels.unwrap_or_default()));
            done_px = job.px;
            // Asked again after the work: another thread may have taken the last job meanwhile.
            let more = lock.lock().map(|q| !q.jobs.is_empty()).unwrap_or(false);
            if done.len() >= 16 || !more {
                post(target, FolderMsg::Icons { px: done_px, icons: std::mem::take(&mut done) });
            }
        }
    }
    unsafe { CoUninitialize() };
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_hide_extensions_when_asked() {
        assert_eq!(shown_name("a.txt", false, true), "a");
        assert_eq!(shown_name("a.txt", false, false), "a.txt");
        assert_eq!(shown_name("Edge.lnk", false, false), "Edge");
        assert_eq!(shown_name("my.folder", true, true), "my.folder");
        assert_eq!(shown_name(".gitignore", false, true), ".gitignore");
    }

    #[test]
    fn icon_keys_are_shared_by_type() {
        let f = |name: &str, folder: bool| Entry { file_name: name.into(), key: format!(r"C:\x\{name}"), folder, ..Default::default() };
        assert_eq!(icon_key(&f("a.txt", false), 16, false), icon_key(&f("b.TXT", false), 16, false));
        assert_ne!(icon_key(&f("a.exe", false), 16, false), icon_key(&f("b.exe", false), 16, false));
        assert_eq!(icon_key(&f("d1", true), 16, false), icon_key(&f("d2", true), 16, false));
        assert!(icon_key(&f("p.jpg", false), 96, true).contains("|t|"));
        assert!(!icon_key(&f("p.jpg", false), 16, false).contains("|t|"));
        assert_ne!(icon_key(&f("a.txt", false), 16, false), icon_key(&f("a.txt", false), 48, false));
    }
}
