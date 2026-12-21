//! The per-user indexer, for when the service is not installed: it runs as
//! the user, so it lists only what the user can list, and answers on a pipe
//! only that user (and LocalSystem) can open.
//!
//! It walks the user's profile (not AppData) and any folders given with
//! `--roots`, then follows each with `ReadDirectoryChangesW`. A folder that is
//! added or renamed is walked again; one that is removed goes with everything
//! below it. When the notifications overflow, the folder is walked afresh.

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

use windows::core::PCWSTR;
use windows::Win32::Foundation::*;
use windows::Win32::Storage::FileSystem::*;
use windows::Win32::System::Threading::{
    CreateEventW, GetCurrentThread, SetThreadPriority, WaitForMultipleObjects, INFINITE, THREAD_MODE_BACKGROUND_BEGIN,
};
use windows::Win32::System::IO::{CancelIoEx, GetOverlappedResult, OVERLAPPED};

use wex_core::findex::proto;
use wex_core::findex::records::{self, action};
use wex_win::search::Owned;
use wex_win::util::{from_wide, wide};

use crate::shared::{data_dir, log, set_log, Shared, Stop};

const ROOT_KEY: u64 = 1;

/// Keys for new names, shared by every root.
static NEXT_KEY: AtomicU64 = AtomicU64::new(2);

fn next_key() -> u64 {
    NEXT_KEY.fetch_add(1, Ordering::Relaxed)
}

struct Root {
    path: String,
    vol: u16,
    /// Folders below it that are left out (lowercase, full paths).
    exclude: Vec<String>,
}

impl Root {
    fn excluded(&self, path: &str) -> bool {
        let p = path.to_lowercase();
        self.exclude.iter().any(|e| p == *e || (p.starts_with(e.as_str()) && p.as_bytes().get(e.len()) == Some(&b'\\')))
    }
}

/// Walk `dir` (known as `key`) and everything below it into the index.
fn walk(shared: &Shared, root: &Root, dir: &str, key: u64, stop: &Stop) -> usize {
    let mut stack = vec![(dir.to_owned(), key)];
    let mut count = 0;
    while let Some((dir, key)) = stack.pop() {
        if stop.is_set() {
            break;
        }
        let pattern = wide(&format!("{}\\*", dir.trim_end_matches('\\')));
        let mut data = WIN32_FIND_DATAW::default();
        let Ok(h) = (unsafe {
            FindFirstFileExW(
                PCWSTR(pattern.as_ptr()),
                FindExInfoBasic,
                &mut data as *mut _ as *mut _,
                FindExSearchNameMatch,
                None,
                FIND_FIRST_EX_LARGE_FETCH,
            )
        }) else {
            continue;
        };
        let mut found = Vec::new();
        loop {
            let name = from_wide(&data.cFileName);
            if name != "." && name != ".." {
                let is_dir = data.dwFileAttributes & FILE_ATTRIBUTE_DIRECTORY.0 != 0;
                // Junctions ("My Documents" and the like) would lead round in circles.
                let reparse = data.dwFileAttributes & FILE_ATTRIBUTE_REPARSE_POINT.0 != 0;
                found.push((name, is_dir, reparse));
            }
            if unsafe { FindNextFileW(h, &mut data) }.is_err() {
                break;
            }
        }
        unsafe {
            let _ = FindClose(h);
        }
        let mut ix = shared.index.write().unwrap_or_else(|e| e.into_inner());
        for (name, is_dir, reparse) in found {
            let k = next_key();
            let full = format!("{}\\{name}", dir.trim_end_matches('\\'));
            if is_dir && root.excluded(&full) {
                continue;
            }
            ix.upsert(root.vol, k, key, &name, is_dir);
            count += 1;
            if is_dir && !reparse {
                stack.push((full, k));
            }
        }
    }
    count
}

/// Apply one notification.
fn apply(shared: &Shared, root: &Root, n: &records::Notify, stop: &Stop) {
    let full = format!("{}\\{}", root.path.trim_end_matches('\\'), n.name);
    if root.excluded(&full) {
        return;
    }
    match n.action {
        action::ADDED | action::RENAMED_NEW => {
            let (parent, name) = match full.rfind('\\') {
                Some(i) => (&full[..i], &full[i + 1..]),
                None => return,
            };
            let attrs = unsafe { GetFileAttributesW(PCWSTR(wide(&full).as_ptr())) };
            if attrs == INVALID_FILE_ATTRIBUTES {
                return;
            }
            let is_dir = attrs & FILE_ATTRIBUTE_DIRECTORY.0 != 0;
            let reparse = attrs & FILE_ATTRIBUTE_REPARSE_POINT.0 != 0;
            let key = {
                let mut ix = shared.index.write().unwrap_or_else(|e| e.into_inner());
                if ix.resolve(&full).is_some() {
                    return;
                }
                let Some(parent_key) = ix.resolve(parent).and_then(|id| ix.key(id)) else { return };
                let key = next_key();
                ix.upsert(root.vol, key, parent_key, name, is_dir);
                key
            };
            if is_dir && !reparse {
                // Moved in with everything inside it.
                walk(shared, root, &full, key, stop);
            }
        }
        action::REMOVED | action::RENAMED_OLD => {
            let mut ix = shared.index.write().unwrap_or_else(|e| e.into_inner());
            if let Some(key) = ix.resolve(&full).and_then(|id| ix.key(id)).filter(|&k| k != ROOT_KEY) {
                ix.remove_tree(root.vol, key);
            }
            ix.maybe_compact();
        }
        _ => {}
    }
}

/// Walk `root` afresh.
fn rewalk(shared: &Shared, root: &Root, stop: &Stop) {
    let t0 = Instant::now();
    shared.index.write().unwrap_or_else(|e| e.into_inner()).clear_volume(root.vol);
    let n = walk(shared, root, &root.path, ROOT_KEY, stop);
    shared.index.write().unwrap_or_else(|e| e.into_inner()).maybe_compact();
    log(&format!("{}: {n} names in {:.1} s", root.path, t0.elapsed().as_secs_f64()));
}

/// Follow changes under `root` until `stop`.
fn watch(shared: &Shared, root: &Root, stop: &Stop, ready: &std::sync::Barrier) {
    // Background priority for processor and disk: walking and catching up
    // never take time from what is on screen.
    unsafe {
        let _ = SetThreadPriority(GetCurrentThread(), THREAD_MODE_BACKGROUND_BEGIN);
    }
    let p = wide(&root.path);
    let h = unsafe {
        CreateFileW(
            PCWSTR(p.as_ptr()),
            FILE_LIST_DIRECTORY.0,
            FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE,
            None,
            OPEN_EXISTING,
            FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OVERLAPPED,
            None,
        )
    };
    let (Ok(h), Ok(ev)) = (h, unsafe { CreateEventW(None, true, false, PCWSTR::null()) }) else {
        log(&format!("{}: cannot follow changes", root.path));
        ready.wait();
        return;
    };
    let (h, ev) = (Owned(h), Owned(ev));
    let mut buf = vec![0u64; 8 * 1024];
    let mut first = true;
    loop {
        let mut ov = OVERLAPPED { hEvent: ev.0, ..Default::default() };
        let started = unsafe {
            ReadDirectoryChangesW(
                h.0,
                buf.as_mut_ptr() as *mut _,
                (buf.len() * 8) as u32,
                true,
                FILE_NOTIFY_CHANGE_FILE_NAME | FILE_NOTIFY_CHANGE_DIR_NAME,
                None,
                Some(&mut ov),
                None,
            )
        };
        if first {
            // Following from now: walk what is there.
            first = false;
            rewalk(shared, root, stop);
            ready.wait();
        }
        if started.is_err() {
            log(&format!("{}: cannot follow changes", root.path));
            return;
        }
        let w = unsafe { WaitForMultipleObjects(&[ev.0, stop.event], false, INFINITE) };
        if w != WAIT_OBJECT_0 {
            unsafe {
                let _ = CancelIoEx(h.0, Some(&ov));
            }
            return;
        }
        let mut n = 0u32;
        if unsafe { GetOverlappedResult(h.0, &ov, &mut n, false) }.is_err() {
            return;
        }
        if n == 0 {
            // Too many changes at once to report: look again.
            rewalk(shared, root, stop);
            continue;
        }
        let bytes = unsafe { std::slice::from_raw_parts(buf.as_ptr() as *const u8, n as usize) };
        for note in records::parse_notify(bytes) {
            apply(shared, root, &note, stop);
        }
    }
}

/// The user's profile, without AppData.
fn default_roots() -> Vec<(String, Vec<String>)> {
    let Ok(profile) = std::env::var("USERPROFILE") else { return Vec::new() };
    let appdata = format!("{}\\appdata", profile.trim_end_matches('\\')).to_lowercase();
    vec![(profile, vec![appdata])]
}

pub fn run_user(roots: Vec<String>) -> i32 {
    set_log(data_dir().join("user.log"));
    let Some(me) = wex_win::search::user_sid() else {
        log("no user");
        return 1;
    };
    let roots: Vec<(String, Vec<String>)> =
        if roots.is_empty() { default_roots() } else { roots.into_iter().map(|r| (r, Vec::new())).collect() };
    let shared = Arc::new(Shared::new("user", false));
    let stop = Arc::new(Stop::new());
    let pipe = proto::user_pipe(&me);
    let sddl = format!("D:P(A;;GA;;;{me})(A;;GA;;;SY)");
    let server = {
        let (shared, stop) = (shared.clone(), stop.clone());
        std::thread::Builder::new().name("pipe".into()).spawn(move || {
            let r = crate::server::serve(&pipe, &sddl, shared, stop.clone());
            stop.set();
            r
        })
    };
    // Another indexer of this user already has the pipe: leave it to that one.
    if stop.wait(Duration::from_millis(300)) {
        let e = server.ok().and_then(|t| t.join().ok()).and_then(|r| r.err()).unwrap_or_default();
        log(&format!("not starting: {e}"));
        return 0;
    }
    log(&format!("indexing {} folders for {me}", roots.len()));
    let mut list = Vec::new();
    {
        let mut ix = shared.index.write().unwrap_or_else(|e| e.into_inner());
        for (path, exclude) in &roots {
            let path = path.trim_end_matches('\\').to_owned();
            let vol = ix.add_volume(&path, ROOT_KEY);
            list.push(Arc::new(Root { path, vol, exclude: exclude.clone() }));
        }
    }
    let barrier = Arc::new(std::sync::Barrier::new(list.len() + 1));
    let mut threads = Vec::new();
    for root in list {
        let (shared, stop, barrier) = (shared.clone(), stop.clone(), barrier.clone());
        threads.push(std::thread::spawn(move || watch(&shared, &root, &stop, &barrier)));
    }
    barrier.wait();
    shared.ready.store(true, Ordering::Release);
    log(&format!("ready: {} names", shared.index.read().unwrap_or_else(|e| e.into_inner()).len()));
    if let Ok(t) = server {
        let _ = t.join();
    }
    stop.set();
    for t in threads {
        let _ = t.join();
    }
    0
}
