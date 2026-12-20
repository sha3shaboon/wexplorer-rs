//! Work done off the window's thread: reading the Music folder into the
//! library, and decoding album covers. Results come back through an inbox
//! the window empties when it is told something arrived.

use std::path::{Path, PathBuf};
use std::sync::mpsc::{channel, Sender};
use std::sync::Mutex;

use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::UI::WindowsAndMessaging::{PostMessageW, WM_APP};

use wex_core::media::library::{cover_file, Library, Track};
use wex_core::media::{kind, Kind};

use crate::image::{self, Photo};

/// Posted to the window when the inbox has something.
pub const WM_INBOX: u32 = WM_APP + 1;

pub enum Event {
    /// Reading the folder: files read so far, of how many.
    Progress(usize, usize),
    Scanned(Library),
    /// An album cover (by album key), None when there is none.
    Art(String, Option<Photo>),
    /// The pages of a PDF or the text of a file (Quick Look).
    Pages(Vec<Photo>),
    Text(String),
    /// Something an online page asked for.
    Online(Box<crate::online::Reply>),
}

static INBOX: Mutex<Vec<Event>> = Mutex::new(Vec::new());

pub fn post(hwnd: isize, e: Event) {
    if let Ok(mut v) = INBOX.lock() {
        v.push(e);
    }
    unsafe {
        let _ = PostMessageW(Some(HWND(hwnd as *mut _)), WM_INBOX, WPARAM(0), LPARAM(0));
    }
}

pub fn take() -> Vec<Event> {
    INBOX.lock().map(|mut v| std::mem::take(&mut *v)).unwrap_or_default()
}

/// Where the library is kept between runs.
pub fn library_file(selftest: Option<&Path>) -> PathBuf {
    if let Some(d) = selftest {
        return d.join("music.json");
    }
    data_dir().join("music.json")
}

/// `%LOCALAPPDATA%\wexplorer`
pub fn data_dir() -> PathBuf {
    std::env::var_os("LOCALAPPDATA").map(PathBuf::from).unwrap_or_else(std::env::temp_dir).join("wexplorer")
}

pub fn load_library(file: &Path) -> Library {
    std::fs::read_to_string(file).map(|s| Library::from_json(&s)).unwrap_or_default()
}

pub fn save_library(file: &Path, lib: &Library) {
    if let Some(d) = file.parent() {
        let _ = std::fs::create_dir_all(d);
    }
    let tmp = file.with_extension("json.tmp");
    if std::fs::write(&tmp, lib.to_json()).is_ok() {
        let _ = std::fs::rename(&tmp, file);
    }
}

/// The folder music is read from: the configured one, else the Music folder.
pub fn music_dir(configured: &str) -> PathBuf {
    if !configured.trim().is_empty() {
        return PathBuf::from(wex_win::util::expand_env(configured.trim()));
    }
    unsafe {
        use windows::Win32::UI::Shell::{FOLDERID_Music, SHGetKnownFolderPath, KF_FLAG_DEFAULT};
        if let Ok(p) = SHGetKnownFolderPath(&FOLDERID_Music, KF_FLAG_DEFAULT, None) {
            let s = p.to_string().unwrap_or_default();
            windows::Win32::System::Com::CoTaskMemFree(Some(p.0 as *const _));
            if !s.is_empty() {
                return PathBuf::from(s);
            }
        }
    }
    std::env::var_os("USERPROFILE").map(PathBuf::from).unwrap_or_default().join("Music")
}

fn walk(dir: &Path, out: &mut Vec<(String, u64, u64)>, depth: usize) {
    if depth > 12 {
        return;
    }
    let Ok(rd) = std::fs::read_dir(dir) else { return };
    for e in rd.flatten() {
        let Ok(md) = e.metadata() else { continue };
        let p = e.path();
        if md.is_dir() {
            walk(&p, out, depth + 1);
        } else if kind(&p) == Kind::Audio {
            let mtime = md.modified().ok().and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok()).map(|d| d.as_secs()).unwrap_or(0);
            out.push((p.to_string_lossy().into_owned(), md.len(), mtime));
        }
    }
}

/// Reads `dir` into `lib` on a thread: only new and changed files are read.
pub fn scan(hwnd: isize, dir: PathBuf, mut lib: Library, file: PathBuf) {
    std::thread::spawn(move || {
        let mut found = Vec::new();
        walk(&dir, &mut found, 0);
        let plan = lib.plan(&found);
        let total = plan.read.len();
        let mut read = Vec::new();
        for (i, path) in plan.read.iter().enumerate() {
            let (size, mtime) = found.iter().find(|f| &f.0 == path).map(|f| (f.1, f.2)).unwrap_or((0, 0));
            let track = match crate::ff::probe(Path::new(path), false) {
                Ok(info) => Track::from_tags(path, &info.tags, info.duration, size, mtime),
                Err(_) => Track::from_tags(path, &[], 0.0, size, mtime),
            };
            read.push(track);
            if i % 25 == 0 {
                post(hwnd, Event::Progress(i, total));
            }
        }
        let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0);
        lib.apply(&plan.gone, read, now);
        save_library(&file, &lib);
        crate::log(&format!("library: {} songs ({} read, {} gone) from {}", lib.tracks.len(), total, plan.gone.len(), dir.display()));
        post(hwnd, Event::Scanned(lib));
    });
}

/// Decodes album covers one at a time, in the order asked.
pub struct ArtLoader {
    tx: Sender<(String, String)>,
}

impl ArtLoader {
    pub fn start(hwnd: isize) -> ArtLoader {
        let (tx, rx) = channel::<(String, String)>();
        std::thread::spawn(move || {
            unsafe {
                let _ = windows::Win32::System::Com::CoInitializeEx(None, windows::Win32::System::Com::COINIT_MULTITHREADED);
            }
            while let Ok((key, path)) = rx.recv() {
                post(hwnd, Event::Art(key, cover(Path::new(&path), 320)));
            }
        });
        ArtLoader { tx }
    }

    /// Asks for the cover of the album `key`, found from one of its songs.
    pub fn request(&self, key: &str, track: &str) {
        let _ = self.tx.send((key.to_string(), track.to_string()));
    }
}

/// A song's cover: the embedded picture, else a picture file in its folder.
pub fn cover(track: &Path, max: u32) -> Option<Photo> {
    if let Ok(info) = crate::ff::probe(track, false) {
        if let Some(bytes) = info.cover {
            if let Some(p) = image::load_bytes(&bytes, max) {
                return Some(p);
            }
        }
    }
    let dir = track.parent()?;
    let names: Vec<String> = std::fs::read_dir(dir).ok()?.flatten().map(|e| e.file_name().to_string_lossy().into_owned()).collect();
    let f = cover_file(&names)?;
    image::load(&dir.join(f), max).ok()
}
