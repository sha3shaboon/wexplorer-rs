//! Notifications without package identity.
//!
//! `UserNotificationListener` is denied to unpackaged apps (CI probe), and
//! with explorer.exe gone Windows shows no toasts. So the shell reads
//! Windows' own notification store (`wpndatabase.db`, SQLite), which holds
//! every app's toasts with their XML, through the SQLite that ships with
//! Windows (`winsqlite3.dll`), and draws the notification center and the
//! pop-ups itself. A folder watch tells it when the store changes.
//!
//! The store is copied before reading (with its WAL), so the notification
//! service's locks are never touched.

use std::collections::HashSet;
use std::ffi::{c_char, c_int, c_void, CString};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{channel, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use windows::core::{HSTRING, PCWSTR};
use windows::Win32::Foundation::{HMODULE, HWND, LPARAM, WPARAM};
use windows::Win32::System::Com::{CoCreateInstance, CLSCTX_ALL, CLSCTX_LOCAL_SERVER};
use windows::Win32::System::LibraryLoader::{GetProcAddress, LoadLibraryW};
use windows::Win32::System::Registry::{HKEY_CLASSES_ROOT, HKEY_CURRENT_USER, KEY_READ};
use windows::Win32::UI::Notifications::{INotificationActivationCallback, NOTIFICATION_USER_INPUT_DATA};
use windows::Win32::UI::Shell::{ApplicationActivationManager, IApplicationActivationManager, SHLoadIndirectString, AO_NONE};
use windows::Win32::UI::WindowsAndMessaging::PostMessageW;

use wex_core::toast::{parse_toast, Activation, Notification};
use wex_win::util::wide;

use super::quickhost::{CHANGED_NOTIFY, WM_WEX_QUICK};
use super::{log, reg};

type OpenV2 = unsafe extern "system" fn(*const c_char, *mut *mut c_void, c_int, *const c_char) -> c_int;
type PrepareV2 = unsafe extern "system" fn(*mut c_void, *const c_char, c_int, *mut *mut c_void, *mut *const c_char) -> c_int;
type Step = unsafe extern "system" fn(*mut c_void) -> c_int;
type ColInt64 = unsafe extern "system" fn(*mut c_void, c_int) -> i64;
type ColBlob = unsafe extern "system" fn(*mut c_void, c_int) -> *const c_void;
type ColBytes = unsafe extern "system" fn(*mut c_void, c_int) -> c_int;
type Finalize = unsafe extern "system" fn(*mut c_void) -> c_int;
type Close = unsafe extern "system" fn(*mut c_void) -> c_int;

const SQLITE_OK: c_int = 0;
const SQLITE_ROW: c_int = 100;
const SQLITE_OPEN_READWRITE: c_int = 2;

/// The few functions of Windows' own SQLite we need.
struct Sqlite {
    open: OpenV2,
    prepare: PrepareV2,
    step: Step,
    int64: ColInt64,
    blob: ColBlob,
    bytes: ColBytes,
    finalize: Finalize,
    close: Close,
}

impl Sqlite {
    fn load() -> Option<Sqlite> {
        unsafe {
            let lib: HMODULE = LoadLibraryW(windows::core::w!("winsqlite3.dll")).ok()?;
            macro_rules! f {
                ($name:literal, $t:ty) => {
                    std::mem::transmute::<unsafe extern "system" fn() -> isize, $t>(GetProcAddress(
                        lib,
                        windows::core::PCSTR(concat!($name, "\0").as_ptr()),
                    )?)
                };
            }
            Some(Sqlite {
                open: f!("sqlite3_open_v2", OpenV2),
                prepare: f!("sqlite3_prepare_v2", PrepareV2),
                step: f!("sqlite3_step", Step),
                int64: f!("sqlite3_column_int64", ColInt64),
                blob: f!("sqlite3_column_blob", ColBlob),
                bytes: f!("sqlite3_column_bytes", ColBytes),
                finalize: f!("sqlite3_finalize", Finalize),
                close: f!("sqlite3_close", Close),
            })
        }
    }

    fn column_bytes(&self, stmt: *mut c_void, i: c_int) -> Vec<u8> {
        unsafe {
            let p = (self.blob)(stmt, i) as *const u8;
            let n = (self.bytes)(stmt, i).max(0) as usize;
            if p.is_null() {
                Vec::new()
            } else {
                std::slice::from_raw_parts(p, n).to_vec()
            }
        }
    }

    /// Rows of `sql` (columns read as bytes or integers by `row`).
    fn query<T>(&self, db_path: &Path, sql: &str, mut row: impl FnMut(&Sqlite, *mut c_void) -> Option<T>) -> Result<Vec<T>, String> {
        let path = CString::new(db_path.to_string_lossy().as_bytes()).map_err(|e| e.to_string())?;
        let sql = CString::new(sql).map_err(|e| e.to_string())?;
        let mut db = std::ptr::null_mut();
        unsafe {
            let rc = (self.open)(path.as_ptr(), &mut db, SQLITE_OPEN_READWRITE, std::ptr::null());
            if rc != SQLITE_OK {
                if !db.is_null() {
                    (self.close)(db);
                }
                return Err(format!("open: {rc}"));
            }
            let mut stmt = std::ptr::null_mut();
            let rc = (self.prepare)(db, sql.as_ptr(), -1, &mut stmt, std::ptr::null_mut());
            if rc != SQLITE_OK {
                (self.close)(db);
                return Err(format!("prepare: {rc}"));
            }
            let mut out = Vec::new();
            while (self.step)(stmt) == SQLITE_ROW {
                if let Some(t) = row(self, stmt) {
                    out.push(t);
                }
            }
            (self.finalize)(stmt);
            (self.close)(db);
            Ok(out)
        }
    }
}

fn text(bytes: &[u8]) -> String {
    if bytes.len() >= 2 && bytes[0] == 0xFF && bytes[1] == 0xFE {
        let units: Vec<u16> = bytes[2..].chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).collect();
        return String::from_utf16_lossy(&units);
    }
    String::from_utf8_lossy(bytes).trim_end_matches('\0').to_owned()
}

/// Windows' notification store.
pub fn store_dir() -> Option<PathBuf> {
    std::env::var_os("LOCALAPPDATA").map(|d| PathBuf::from(d).join(r"Microsoft\Windows\Notifications"))
}

const QUERY: &str = "SELECT n.Id, h.PrimaryId, n.Payload, n.Tag, n.\"Group\", n.ArrivalTime, n.ExpiryTime \
FROM Notification n JOIN NotificationHandler h ON n.HandlerId = h.RecordId \
WHERE n.Type = 'toast' ORDER BY n.ArrivalTime DESC LIMIT 300";

/// FILETIME now.
pub fn now_filetime() -> i64 {
    let ft = unsafe { windows::Win32::System::SystemInformation::GetSystemTimeAsFileTime() };
    ((ft.dwHighDateTime as i64) << 32) | ft.dwLowDateTime as i64
}

/// The values an app gave a toast's bindings (`{progressValue}`) when it
/// showed or last updated it. The store keeps the payload with its
/// bindings, not the values, so they are asked of Windows' toast history,
/// by the sender's id, tag and group. None when Windows does not answer
/// (the history can be closed to other apps) or the toast is not there.
pub fn bound_data(app: &str, tag: &str, group: &str) -> Option<wex_core::toast::Data> {
    use windows::UI::Notifications::ToastNotificationManager;
    if tag.is_empty() {
        return None;
    }
    let history = ToastNotificationManager::History().ok()?;
    let list = history.GetHistoryWithId(&HSTRING::from(app)).ok()?;
    for i in 0..list.Size().ok()? {
        let Ok(t) = list.GetAt(i) else { continue };
        let same = t.Tag().is_ok_and(|v| v.to_string_lossy() == tag) && t.Group().is_ok_and(|v| v.to_string_lossy() == group);
        if !same {
            continue;
        }
        let values = t.Data().ok()?.Values().ok()?;
        let mut out = wex_core::toast::Data::new();
        let it = values.First().ok()?;
        while it.HasCurrent().unwrap_or(false) {
            if let Ok(kv) = it.Current() {
                if let (Ok(k), Ok(v)) = (kv.Key(), kv.Value()) {
                    out.insert(k.to_string_lossy(), v.to_string_lossy());
                }
            }
            if !it.MoveNext().unwrap_or(false) {
                break;
            }
        }
        return Some(out);
    }
    None
}

/// The toasts with bindings re-read with their current values. Returns
/// whether any changed.
fn fill_bound(list: &mut [Notification], raw: &BoundXml) -> bool {
    let mut changed = false;
    for (id, xml) in raw {
        let Some(n) = list.iter_mut().find(|n| n.id == *id) else { continue };
        let Some(data) = bound_data(&n.app, &n.tag, &n.group) else { continue };
        if let Some(t) = wex_core::toast::parse_toast_with(xml, &data) {
            if t != n.toast {
                n.toast = t;
                changed = true;
            }
        }
    }
    changed
}

/// Toast payloads with bindings, by notification id.
type BoundXml = Vec<(i64, String)>;

fn read_store(sql: &Sqlite, dir: &Path, tmp: &Path) -> Result<(Vec<Notification>, BoundXml), String> {
    let _ = std::fs::create_dir_all(tmp);
    let db = tmp.join("wpn.db");
    for (from, to) in [("wpndatabase.db", "wpn.db"), ("wpndatabase.db-wal", "wpn.db-wal")] {
        let _ = std::fs::remove_file(tmp.join(to));
        if let Err(e) = std::fs::copy(dir.join(from), tmp.join(to)) {
            if from.ends_with(".db") {
                return Err(format!("copy {from}: {e}"));
            }
        }
    }
    let _ = std::fs::remove_file(tmp.join("wpn.db-shm"));
    let now = now_filetime();
    let rows = sql.query(&db, QUERY, |s, st| unsafe {
        let expiry = (s.int64)(st, 6);
        if expiry > 0 && expiry < now {
            return None;
        }
        let xml = text(&s.column_bytes(st, 2));
        let toast = parse_toast(&xml)?;
        let n = Notification {
            id: (s.int64)(st, 0),
            app: text(&s.column_bytes(st, 1)),
            tag: text(&s.column_bytes(st, 3)),
            group: text(&s.column_bytes(st, 4)),
            arrival: (s.int64)(st, 5),
            toast,
        };
        let raw = n.toast.bound.then_some(xml);
        Some((n, raw))
    })?;
    let raw = rows.iter().filter_map(|(n, x)| x.clone().map(|x| (n.id, x))).collect();
    Ok((rows.into_iter().map(|(n, _)| n).collect(), raw))
}

/// What changes when the store is written: the WAL index header (the
/// `-shm` file's first 96 bytes) and the sizes of the database and its WAL,
/// read through open handles, which see the current values.
fn store_signature(dir: &Path) -> Option<Vec<u8>> {
    use std::io::Read;
    let mut out = Vec::with_capacity(112);
    if let Ok(mut f) = std::fs::File::open(dir.join("wpndatabase.db-shm")) {
        let mut buf = [0u8; 96];
        if f.read_exact(&mut buf).is_ok() {
            out.extend_from_slice(&buf);
        }
    }
    for name in ["wpndatabase.db-wal", "wpndatabase.db"] {
        let len = std::fs::File::open(dir.join(name)).and_then(|f| f.metadata()).map(|m| m.len()).unwrap_or(0);
        out.extend_from_slice(&len.to_le_bytes());
    }
    Some(out)
}

#[derive(Debug, Clone, Default)]
pub struct NotifySnapshot {
    pub list: Vec<Notification>,
    /// Why there is no list (store unreadable).
    pub error: Option<String>,
    pub ready: bool,
    /// How long the last read took.
    pub read_ms: f64,
}

enum Cmd {
    Changed,
}

pub struct Notifications {
    _tx: Sender<Cmd>,
    state: Arc<Mutex<NotifySnapshot>>,
    dismissed: HashSet<i64>,
    dismissed_file: Option<PathBuf>,
    _watch: Option<super::watch::Watcher>,
}

/// The message the store's folder watch posts (on the controller); the
/// controller hands it to [`Notifications::store_changed`].
pub const WM_WEX_WPN: u32 = windows::Win32::UI::WindowsAndMessaging::WM_APP + 25;

impl Notifications {
    pub fn start(notify: HWND, state_dir: Option<&Path>) -> Notifications {
        let (tx, rx) = channel::<Cmd>();
        let state = Arc::new(Mutex::new(NotifySnapshot::default()));
        let shared = state.clone();
        let target = notify.0 as isize;
        let tmp = std::env::temp_dir().join("wexplorer-notifications");
        let dir = store_dir();
        let watch = dir.clone().and_then(|d| super::watch::start_dirs(vec![d], notify, WM_WEX_WPN, false));
        log::spawn("notify", move || {
            let post = || unsafe {
                let _ = PostMessageW(Some(HWND(target as *mut _)), WM_WEX_QUICK, WPARAM(CHANGED_NOTIFY), LPARAM(0));
            };
            let sql = Sqlite::load();
            // The history (bound values) is WinRT: this thread joins the MTA.
            unsafe {
                let _ = windows::Win32::System::Com::CoInitializeEx(None, windows::Win32::System::Com::COINIT_MULTITHREADED);
            }
            loop {
                let t0 = std::time::Instant::now();
                let mut raw = Vec::new();
                let snap = match (&sql, &dir) {
                    (None, _) => NotifySnapshot { error: Some("winsqlite3.dll is missing".into()), ready: true, ..Default::default() },
                    (_, None) => NotifySnapshot { error: Some("no LOCALAPPDATA".into()), ready: true, ..Default::default() },
                    (Some(s), Some(d)) => match read_store(s, d, &tmp) {
                        Ok((mut list, bound)) => {
                            fill_bound(&mut list, &bound);
                            raw = bound;
                            NotifySnapshot { list, error: None, ready: true, read_ms: t0.elapsed().as_secs_f64() * 1000.0 }
                        }
                        Err(e) => NotifySnapshot { error: Some(e), ready: true, ..Default::default() },
                    },
                };
                if let Some(e) = &snap.error {
                    log::warn(&format!("notifications: {e}"));
                }
                *shared.lock().unwrap_or_else(|e| e.into_inner()) = snap;
                post();
                // Wait for a change. The folder watch only sees a write once
                // NTFS updates the directory entry, which for a database kept
                // open can be much later, so the SQLite shared-memory header
                // (whose change counter moves on every commit) and the WAL's
                // size are also checked every two seconds: one small read.
                let mut sig = dir.as_deref().and_then(store_signature);
                // Toasts with bindings (a progress bar an app keeps
                // updating) are re-read twice a second from the history,
                // which does not touch the store.
                let tick = if raw.is_empty() { Duration::from_secs(2) } else { Duration::from_millis(500) };
                let mut since_sig = std::time::Instant::now();
                loop {
                    match rx.recv_timeout(tick) {
                        Ok(_) => break,
                        Err(RecvTimeoutError::Timeout) => {
                            if !raw.is_empty() {
                                let mut snap = shared.lock().unwrap_or_else(|e| e.into_inner()).clone();
                                if fill_bound(&mut snap.list, &raw) {
                                    *shared.lock().unwrap_or_else(|e| e.into_inner()) = snap;
                                    post();
                                }
                                if since_sig.elapsed() < Duration::from_secs(2) {
                                    continue;
                                }
                                since_sig = std::time::Instant::now();
                            }
                            let now = dir.as_deref().and_then(store_signature);
                            if now != sig {
                                break;
                            }
                            sig = now;
                        }
                        Err(RecvTimeoutError::Disconnected) => return,
                    }
                }
                loop {
                    match rx.recv_timeout(Duration::from_millis(150)) {
                        Ok(_) => continue,
                        Err(RecvTimeoutError::Timeout) => break,
                        Err(RecvTimeoutError::Disconnected) => return,
                    }
                }
            }
        });
        let dismissed_file = state_dir.map(|d| d.join("dismissed-notifications.txt"));
        let dismissed = dismissed_file
            .as_ref()
            .and_then(|f| std::fs::read_to_string(f).ok())
            .map(|s| s.lines().filter_map(|l| l.trim().parse().ok()).collect())
            .unwrap_or_default();
        Notifications { _tx: tx, state, dismissed, dismissed_file, _watch: watch }
    }

    /// The store's folder changed.
    pub fn store_changed(&self) {
        let _ = self._tx.send(Cmd::Changed);
    }

    pub fn snapshot(&self) -> NotifySnapshot {
        self.state.lock().unwrap_or_else(|e| e.into_inner()).clone()
    }

    /// The notifications to show (dismissed ones left out), newest first.
    pub fn visible(&self) -> Vec<Notification> {
        let s = self.state.lock().unwrap_or_else(|e| e.into_inner());
        s.list.iter().filter(|n| !self.dismissed.contains(&n.id)).cloned().collect()
    }

    fn save_dismissed(&mut self) {
        // Keep only ids still in the store, so the file stays small.
        let live: HashSet<i64> = self.state.lock().map(|s| s.list.iter().map(|n| n.id).collect()).unwrap_or_default();
        self.dismissed.retain(|id| live.contains(id));
        if let Some(f) = &self.dismissed_file {
            let text: String = self.dismissed.iter().map(|id| format!("{id}\n")).collect();
            let _ = std::fs::write(f, text);
        }
    }

    /// Take notifications out of the center (and out of Windows' history
    /// where Windows lets us).
    pub fn dismiss(&mut self, list: &[Notification]) {
        for n in list {
            self.dismissed.insert(n.id);
            remove_from_history(n);
        }
        self.save_dismissed();
    }
}

fn remove_from_history(n: &Notification) {
    use windows::UI::Notifications::ToastNotificationManager;
    let r = ToastNotificationManager::History().and_then(|h| {
        if n.tag.is_empty() {
            Ok(())
        } else {
            h.RemoveGroupedTagWithId(&HSTRING::from(&n.tag), &HSTRING::from(&n.group), &HSTRING::from(&n.app))
        }
    });
    if let Err(e) = r {
        log::info(&format!("notification {} stays in Windows' history: {e}", n.id));
    }
}

/// A name for an app's notifications: the Start catalog's (by the caller),
/// else the `AppUserModelId` registration's display name, else one made
/// from the id.
pub fn registered_name(aumid: &str) -> Option<String> {
    for root in [HKEY_CURRENT_USER, HKEY_CLASSES_ROOT] {
        let path = if root == HKEY_CURRENT_USER {
            format!(r"Software\Classes\AppUserModelId\{aumid}")
        } else {
            format!(r"AppUserModelId\{aumid}")
        };
        let Some(k) = reg::open(root, &path, KEY_READ) else { continue };
        let Some(raw) = k.values().into_iter().find(|v| v.name.eq_ignore_ascii_case("DisplayName")).and_then(|v| v.string()) else {
            continue;
        };
        if raw.starts_with('@') {
            let src = wide(&raw);
            let mut buf = vec![0u16; 512];
            if unsafe { SHLoadIndirectString(PCWSTR(src.as_ptr()), &mut buf, None) }.is_ok() {
                let s = String::from_utf16_lossy(&buf[..buf.iter().position(|&c| c == 0).unwrap_or(buf.len())]);
                if !s.is_empty() {
                    return Some(s);
                }
            }
            continue;
        }
        if !raw.is_empty() {
            return Some(raw);
        }
    }
    None
}

thread_local! {
    static NAMES: std::cell::RefCell<std::collections::HashMap<String, String>> = Default::default();
}

/// The name to show for an app's notifications or media: the Start
/// catalog's, else the `AppUserModelId` registration's, else one made from
/// the id.
pub fn app_display_name(aumid: &str, catalog: &[wex_core::catalog::App]) -> String {
    if aumid.is_empty() {
        return "Media".into();
    }
    if let Some(a) = catalog.iter().find(|a| a.id.eq_ignore_ascii_case(aumid)) {
        return a.name.clone();
    }
    NAMES.with(|c| {
        c.borrow_mut()
            .entry(aumid.to_owned())
            .or_insert_with(|| registered_name(aumid).unwrap_or_else(|| wex_core::toast::fallback_app_name(aumid)))
            .clone()
    })
}

/// The COM activator an unpackaged app registered for its toasts.
fn custom_activator(aumid: &str) -> Option<windows::core::GUID> {
    for (root, path) in
        [(HKEY_CURRENT_USER, format!(r"Software\Classes\AppUserModelId\{aumid}")), (HKEY_CLASSES_ROOT, format!(r"AppUserModelId\{aumid}"))]
    {
        let Some(k) = reg::open(root, &path, KEY_READ) else { continue };
        let Some(s) = k.values().into_iter().find(|v| v.name.eq_ignore_ascii_case("CustomActivator")).and_then(|v| v.string()) else {
            continue;
        };
        let w = wide(&s);
        if let Ok(g) = unsafe { windows::Win32::System::Com::CLSIDFromString(PCWSTR(w.as_ptr())) } {
            return Some(g);
        }
    }
    None
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Activated {
    Protocol,
    Packaged,
    Activator,
    Launched,
    Failed,
}

/// Open what a click on the toast (`args` None) or on one of its buttons
/// (that button's arguments and activation type) asks for.
/// `inputs`: what the reply boxes and choice lists hold (id, value); only
/// apps with a COM activator receive them (packaged apps are started with
/// the arguments alone).
pub fn activate(n: &Notification, button: Option<(&str, Activation)>, inputs: &[(String, String)]) -> Activated {
    let (args, kind) = button.unwrap_or((n.toast.launch.as_str(), n.toast.activation));
    if kind == Activation::Protocol && !args.is_empty() {
        let ok = super::launch::shell_open(args);
        return if ok { Activated::Protocol } else { Activated::Failed };
    }
    let aumid = n.app.as_str();
    if aumid.contains('!') {
        let r = unsafe {
            CoCreateInstance::<_, IApplicationActivationManager>(&ApplicationActivationManager, None, CLSCTX_ALL)
                .and_then(|m| m.ActivateApplication(&HSTRING::from(aumid), &HSTRING::from(args), AO_NONE))
        };
        return match r {
            Ok(_) => Activated::Packaged,
            Err(e) => {
                log::warn(&format!("activate {aumid}: {e}"));
                Activated::Failed
            }
        };
    }
    if let Some(clsid) = custom_activator(aumid) {
        let r = unsafe {
            CoCreateInstance::<_, INotificationActivationCallback>(&clsid, None, CLSCTX_LOCAL_SERVER).and_then(|cb| {
                let id = wide(aumid);
                let a = wide(args);
                let held: Vec<(Vec<u16>, Vec<u16>)> = inputs.iter().map(|(k, v)| (wide(k), wide(v))).collect();
                let data: Vec<NOTIFICATION_USER_INPUT_DATA> =
                    held.iter().map(|(k, v)| NOTIFICATION_USER_INPUT_DATA { Key: PCWSTR(k.as_ptr()), Value: PCWSTR(v.as_ptr()) }).collect();
                cb.Activate(PCWSTR(id.as_ptr()), PCWSTR(a.as_ptr()), &data)
            })
        };
        match r {
            Ok(_) => return Activated::Activator,
            Err(e) => log::warn(&format!("toast activator of {aumid}: {e}")),
        }
    }
    if super::launch::shell_open(&format!("shell:AppsFolder\\{aumid}")) {
        Activated::Launched
    } else {
        Activated::Failed
    }
}

/// [`activate`] on a worker thread (launching can block for a while).
pub fn activate_async(n: Notification, button: Option<(String, Activation)>, inputs: Vec<(String, String)>) {
    log::spawn("notify", move || {
        unsafe {
            let _ = windows::Win32::System::Com::CoInitializeEx(None, windows::Win32::System::Com::COINIT_APARTMENTTHREADED);
        }
        if !inputs.is_empty() && n.app.contains('!') {
            log::info(&format!("notification {}: {} input(s) cannot reach the packaged app {}", n.id, inputs.len(), n.app));
        }
        let r = activate(&n, button.as_ref().map(|(a, k)| (a.as_str(), *k)), &inputs);
        log::info(&format!("notification {} from {} opened: {r:?}", n.id, n.app));
    });
}

/// Where a packaged app (`aumid` = family name `!` app id) is installed, and
/// its local data folder: for its `ms-appx:///` and `ms-appdata:///local/`
/// toast images. None for unpackaged apps.
pub fn package_dirs(aumid: &str) -> (Option<String>, Option<String>) {
    use windows::Win32::Foundation::ERROR_INSUFFICIENT_BUFFER;
    use windows::Win32::Storage::Packaging::Appx::{GetPackagePathByFullName, GetPackagesByPackageFamily};
    let Some((family, _)) = aumid.split_once('!') else { return (None, None) };
    let local = std::env::var("LOCALAPPDATA").ok().map(|l| format!(r"{l}\Packages\{family}\LocalState"));
    let fam = wide(family);
    let install = unsafe {
        let (mut count, mut len) = (0u32, 0u32);
        let r = GetPackagesByPackageFamily(PCWSTR(fam.as_ptr()), &mut count, None, &mut len, None);
        if r != ERROR_INSUFFICIENT_BUFFER || count == 0 {
            None
        } else {
            let mut names = vec![windows::core::PWSTR::null(); count as usize];
            let mut buf = vec![0u16; len as usize];
            let r = GetPackagesByPackageFamily(
                PCWSTR(fam.as_ptr()),
                &mut count,
                Some(names.as_mut_ptr()),
                &mut len,
                Some(windows::core::PWSTR(buf.as_mut_ptr())),
            );
            if r.is_err() || count == 0 {
                None
            } else {
                let full = names[0];
                let mut plen = 0u32;
                let _ = GetPackagePathByFullName(PCWSTR(full.0), &mut plen, None);
                let mut path = vec![0u16; plen.max(1) as usize];
                if GetPackagePathByFullName(PCWSTR(full.0), &mut plen, Some(windows::core::PWSTR(path.as_mut_ptr()))).is_ok() {
                    Some(wex_win::util::from_wide(&path))
                } else {
                    None
                }
            }
        }
    };
    (install, local)
}
