//! The lock screen service (M28c): `wex-lock --service`, run by Windows
//! as LocalSystem. When a session locks, and wexplorer's lock screen is
//! on for it (`[lock] enabled = true` in that account's own config, or in
//! the machine's for everyone), it starts `wex-lock --secure` in that
//! session on Windows' secure desktop (`winsta0\winlogon`), where only
//! Windows' own sign-in screens run, with the account's own config (its
//! look, and what its lock screen shows). When the session unlocks or
//! signs out, it ends it.
//!
//! Nothing here can keep anyone out: the curtain only ever covers
//! Windows' own lock screen, and if it stops, crashes or is never
//! started, Windows' own is there underneath. A curtain that stops on its
//! own is started again at most twice per lock.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Mutex, OnceLock};
use std::time::Duration;

use windows::core::{PCWSTR, PWSTR};
use windows::Win32::Foundation::{CloseHandle, ERROR_CALL_NOT_IMPLEMENTED, HANDLE, NO_ERROR, WAIT_OBJECT_0};
use windows::Win32::Security::{
    DuplicateTokenEx, SecurityImpersonation, SetTokenInformation, TokenPrimary, TokenSessionId, TOKEN_ACCESS_MASK, TOKEN_ADJUST_DEFAULT,
    TOKEN_ADJUST_SESSIONID, TOKEN_ASSIGN_PRIMARY, TOKEN_DUPLICATE, TOKEN_QUERY,
};
use windows::Win32::System::Com::CoTaskMemFree;
use windows::Win32::System::Registry::{
    RegCloseKey, RegCreateKeyExW, RegDeleteKeyValueW, RegDeleteTreeW, RegGetValueW, RegSetValueExW, HKEY, HKEY_LOCAL_MACHINE, KEY_WRITE,
    REG_DWORD, REG_OPTION_NON_VOLATILE, REG_SZ, REG_VALUE_TYPE, RRF_RT_REG_DWORD,
};
use windows::Win32::System::RemoteDesktop::{
    WTSActive, WTSDisconnected, WTSDomainName, WTSEnumerateSessionsW, WTSFreeMemory, WTSQuerySessionInformationW, WTSQueryUserToken,
    WTSUserName, WTSSESSION_NOTIFICATION, WTS_CURRENT_SERVER_HANDLE, WTS_INFO_CLASS, WTS_SESSION_INFOW,
};
use windows::Win32::System::Services::*;
use windows::Win32::System::Threading::{
    CreateProcessAsUserW, GetCurrentProcess, OpenProcessToken, TerminateProcess, WaitForSingleObject, CREATE_UNICODE_ENVIRONMENT,
    PROCESS_INFORMATION, STARTUPINFOW,
};
use windows::Win32::UI::Shell::{FOLDERID_RoamingAppData, SHGetKnownFolderPath, KF_FLAG_DONT_VERIFY};
use windows::Win32::UI::WindowsAndMessaging::{WTS_SESSION_LOCK, WTS_SESSION_LOGOFF, WTS_SESSION_UNLOCK};

use wex_core::lock::LockConfig;
use wex_win::util::{from_wide, wide};

pub const SERVICE_NAME: &str = "WexLock";
pub const SERVICE_DISPLAY: &str = "wexplorer lock screen";
pub const SERVICE_DESCRIPTION: &str =
    "Shows wexplorer's lock screen over Windows' own when a session locks. Windows' own sign-in always stays underneath.";

/// What it keeps of LocalSystem's privileges: starting a process with a
/// token of its own in another session.
pub const PRIVILEGES: &[&str] = &["SeChangeNotifyPrivilege", "SeTcbPrivilege", "SeAssignPrimaryTokenPrivilege", "SeIncreaseQuotaPrivilege"];

/// Restarts of a curtain that stopped on its own, per lock.
const RESTARTS: u32 = 2;

static STATUS: OnceLock<isize> = OnceLock::new();

struct Curtain {
    process: isize,
    restarts: u32,
}

static CURTAINS: Mutex<Option<HashMap<u32, Curtain>>> = Mutex::new(None);
static QUIT: Mutex<bool> = Mutex::new(false);

/// `%ProgramData%\wexplorer`: the machine's config, and the service's log.
pub fn machine_dir() -> PathBuf {
    std::env::var_os("ProgramData").map(PathBuf::from).unwrap_or_else(|| PathBuf::from(r"C:\ProgramData")).join("wexplorer")
}

fn read_lock(path: &std::path::Path) -> Option<LockConfig> {
    let text = std::fs::read_to_string(path).ok()?;
    wex_core::config::Config::from_toml(&text).ok().map(|c| c.lock.sanitized())
}

/// The machine's `[lock]` settings: on here turns it on for everyone.
fn lock_config() -> LockConfig {
    read_lock(&machine_dir().join("config.toml")).unwrap_or_default()
}

/// `%APPDATA%\wexplorer\config.toml` of the account signed in to `session`.
fn user_config(session: u32) -> Option<PathBuf> {
    unsafe {
        let mut token = HANDLE::default();
        WTSQueryUserToken(session, &mut token).ok()?;
        let dir = SHGetKnownFolderPath(&FOLDERID_RoamingAppData, KF_FLAG_DONT_VERIFY, Some(token));
        let _ = CloseHandle(token);
        let dir = dir.ok()?;
        let path = PathBuf::from(from_wide(dir.as_wide()));
        CoTaskMemFree(Some(dir.0 as *const _));
        Some(path.join("wexplorer").join("config.toml"))
    }
}

/// Whether wexplorer's lock screen is on for `session`, and the config the
/// curtain is to use (the account's own, else the machine's). Read at
/// each lock, so switching it needs no restart.
fn session_config(session: u32) -> (bool, PathBuf) {
    let machine = machine_dir().join("config.toml");
    let everyone = lock_config().enabled;
    match user_config(session).and_then(|p| read_lock(&p).map(|c| (c, p))) {
        Some((c, p)) => (everyone || c.enabled, p),
        None => (everyone, machine),
    }
}

/// Whether any signed-in account (or the machine) has it on: then Windows'
/// sign-in is kept ready for it.
fn wanted() -> bool {
    lock_config().enabled || sessions().into_iter().any(|s| session_config(s).0)
}

fn sessions() -> Vec<u32> {
    let mut out = Vec::new();
    unsafe {
        let mut list: *mut WTS_SESSION_INFOW = std::ptr::null_mut();
        let mut n = 0u32;
        if WTSEnumerateSessionsW(Some(WTS_CURRENT_SERVER_HANDLE), 0, 1, &mut list, &mut n).is_ok() && !list.is_null() {
            for info in std::slice::from_raw_parts(list, n as usize) {
                if info.SessionId != 0 && (info.State == WTSActive || info.State == WTSDisconnected) {
                    out.push(info.SessionId);
                }
            }
            WTSFreeMemory(list as *mut _);
        }
    }
    out
}

pub fn dispatch() -> Result<(), String> {
    let mut name = wide(SERVICE_NAME);
    let table = [
        SERVICE_TABLE_ENTRYW { lpServiceName: PWSTR(name.as_mut_ptr()), lpServiceProc: Some(service_main) },
        SERVICE_TABLE_ENTRYW::default(),
    ];
    unsafe { StartServiceCtrlDispatcherW(table.as_ptr()) }.map_err(|e| e.message())
}

fn report(state: SERVICE_STATUS_CURRENT_STATE, exit: u32) {
    let Some(&h) = STATUS.get() else { return };
    let st = SERVICE_STATUS {
        dwServiceType: SERVICE_WIN32_OWN_PROCESS,
        dwCurrentState: state,
        dwControlsAccepted: if state == SERVICE_RUNNING {
            SERVICE_ACCEPT_STOP | SERVICE_ACCEPT_SHUTDOWN | SERVICE_ACCEPT_SESSIONCHANGE
        } else {
            0
        },
        dwWin32ExitCode: exit,
        dwServiceSpecificExitCode: 0,
        dwCheckPoint: 0,
        dwWaitHint: if state == SERVICE_RUNNING || state == SERVICE_STOPPED { 0 } else { 10_000 },
    };
    unsafe {
        let _ = SetServiceStatus(SERVICE_STATUS_HANDLE(h as *mut _), &st);
    }
}

unsafe extern "system" fn control(code: u32, event: u32, data: *mut core::ffi::c_void, _ctx: *mut core::ffi::c_void) -> u32 {
    match code {
        SERVICE_CONTROL_STOP | SERVICE_CONTROL_SHUTDOWN => {
            report(SERVICE_STOP_PENDING, 0);
            if let Ok(mut q) = QUIT.lock() {
                *q = true;
            }
            NO_ERROR.0
        }
        SERVICE_CONTROL_SESSIONCHANGE => {
            let session = if data.is_null() { u32::MAX } else { unsafe { (*(data as *const WTSSESSION_NOTIFICATION)).dwSessionId } };
            match event {
                WTS_SESSION_LOCK => on_lock(session),
                WTS_SESSION_UNLOCK | WTS_SESSION_LOGOFF => end(session, "unlocked or signed out"),
                _ => {}
            }
            NO_ERROR.0
        }
        SERVICE_CONTROL_INTERROGATE => NO_ERROR.0,
        _ => ERROR_CALL_NOT_IMPLEMENTED.0,
    }
}

unsafe extern "system" fn service_main(_argc: u32, _argv: *mut PWSTR) {
    let name = wide(SERVICE_NAME);
    let Ok(h) = (unsafe { RegisterServiceCtrlHandlerExW(PCWSTR(name.as_ptr()), Some(control), None) }) else { return };
    let _ = STATUS.set(h.0 as isize);
    report(SERVICE_START_PENDING, 0);
    crate::log(&format!("service running, version {}", env!("CARGO_PKG_VERSION")));
    let mut on = wanted();
    sync_windows_side(on);
    report(SERVICE_RUNNING, 0);
    // Watch the curtains: one that stopped on its own while its session is
    // still locked is started again, a couple of times at most. And follow
    // [lock] enabled, so Windows' sign-in is set up for the next lock.
    let mut tick = 0u32;
    loop {
        if QUIT.lock().map(|q| *q).unwrap_or(true) {
            break;
        }
        std::thread::sleep(Duration::from_millis(500));
        watch();
        tick += 1;
        if tick % 6 == 0 {
            let now = wanted();
            if now != on {
                on = now;
                crate::log(if on { "wexplorer's lock screen switched on" } else { "wexplorer's lock screen switched off" });
                sync_windows_side(on);
            }
        }
    }
    let sessions: Vec<u32> = CURTAINS.lock().ok().and_then(|c| c.as_ref().map(|m| m.keys().copied().collect())).unwrap_or_default();
    for s in sessions {
        end(s, "service stopping");
    }
    crate::log("service stopped");
    std::thread::sleep(Duration::from_millis(50));
    report(SERVICE_STOPPED, 0);
}

fn on_lock(session: u32) {
    let (on, config) = session_config(session);
    if !on {
        crate::log(&format!("session {session} locked; wexplorer's lock screen is off for it ([lock] enabled = false)"));
        return;
    }
    crate::log(&format!("session {session} locked"));
    match start(session, &config) {
        Ok(p) => {
            if let Ok(mut c) = CURTAINS.lock() {
                let map = c.get_or_insert_with(HashMap::new);
                if let Some(old) = map.insert(session, Curtain { process: p.0 as isize, restarts: 0 }) {
                    stop_process(HANDLE(old.process as *mut _));
                }
            }
        }
        Err(e) => crate::log(&format!("session {session}: couldn't start the lock screen: {e}; Windows' own shows")),
    }
}

fn end(session: u32, why: &str) {
    let gone = CURTAINS.lock().ok().and_then(|mut c| c.as_mut().and_then(|m| m.remove(&session)));
    if let Some(c) = gone {
        stop_process(HANDLE(c.process as *mut _));
        crate::log(&format!("session {session}: lock screen ended ({why})"));
    }
}

fn stop_process(h: HANDLE) {
    unsafe {
        if WaitForSingleObject(h, 0) != WAIT_OBJECT_0 {
            let _ = TerminateProcess(h, 0);
        }
        let _ = CloseHandle(h);
    }
}

fn watch() {
    let Ok(mut c) = CURTAINS.lock() else { return };
    let Some(map) = c.as_mut() else { return };
    let mut restart = Vec::new();
    map.retain(|&session, cur| {
        let h = HANDLE(cur.process as *mut _);
        if unsafe { WaitForSingleObject(h, 0) } != WAIT_OBJECT_0 {
            return true;
        }
        unsafe {
            let _ = CloseHandle(h);
        }
        if cur.restarts < RESTARTS {
            restart.push((session, cur.restarts + 1));
        } else {
            crate::log(&format!("session {session}: the lock screen stopped {} times; Windows' own shows", cur.restarts + 1));
        }
        false
    });
    for (session, n) in restart {
        crate::log(&format!("session {session}: the lock screen stopped; starting it again ({n} of {RESTARTS})"));
        if let Ok(p) = start(session, &session_config(session).1) {
            map.insert(session, Curtain { process: p.0 as isize, restarts: n });
        }
    }
}

/// What Windows says about the account signed in to `session`: its name
/// ([`WTSUserName`]) or its domain ([`WTSDomainName`], the PC's name for
/// a local account).
fn session_info(session: u32, what: WTS_INFO_CLASS) -> String {
    let mut buf = PWSTR::null();
    let mut len = 0u32;
    unsafe {
        if WTSQuerySessionInformationW(Some(WTS_CURRENT_SERVER_HANDLE), session, what, &mut buf, &mut len).is_err() || buf.is_null() {
            return String::new();
        }
        let n = (len as usize / 2).saturating_sub(1);
        let s = from_wide(std::slice::from_raw_parts(buf.0, n));
        WTSFreeMemory(buf.0 as *mut _);
        s
    }
}

/// Start `wex-lock --secure` in `session`, on its secure desktop, as
/// LocalSystem (this service's own token, moved to that session).
fn start(session: u32, config: &std::path::Path) -> windows::core::Result<HANDLE> {
    let exe = std::env::current_exe().map(|p| p.display().to_string()).unwrap_or_default();
    let user = session_info(session, WTSUserName);
    let domain = session_info(session, WTSDomainName);
    let mut cmd = wide(&format!(
        "\"{exe}\" --secure --session {session} --user {} --domain {} --config {}",
        quote(&user),
        quote(&domain),
        quote(&config.display().to_string())
    ));
    let mut desktop = wide("winsta0\\winlogon");
    unsafe {
        let mut own = HANDLE::default();
        OpenProcessToken(GetCurrentProcess(), TOKEN_DUPLICATE | TOKEN_QUERY, &mut own)?;
        let mut token = HANDLE::default();
        let access = TOKEN_ACCESS_MASK(
            TOKEN_ASSIGN_PRIMARY.0 | TOKEN_DUPLICATE.0 | TOKEN_QUERY.0 | TOKEN_ADJUST_DEFAULT.0 | TOKEN_ADJUST_SESSIONID.0,
        );
        let dup = DuplicateTokenEx(own, access, None, SecurityImpersonation, TokenPrimary, &mut token);
        let _ = CloseHandle(own);
        dup?;
        let id = session;
        SetTokenInformation(token, TokenSessionId, &id as *const u32 as *const _, 4)?;
        let si =
            STARTUPINFOW { cb: std::mem::size_of::<STARTUPINFOW>() as u32, lpDesktop: PWSTR(desktop.as_mut_ptr()), ..Default::default() };
        let mut pi = PROCESS_INFORMATION::default();
        let r = CreateProcessAsUserW(
            Some(token),
            PCWSTR::null(),
            Some(PWSTR(cmd.as_mut_ptr())),
            None,
            None,
            false,
            CREATE_UNICODE_ENVIRONMENT,
            None,
            PCWSTR::null(),
            &si,
            &mut pi,
        );
        let _ = CloseHandle(token);
        r?;
        let _ = CloseHandle(pi.hThread);
        crate::log(&format!("session {session}: lock screen started (pid {})", pi.dwProcessId));
        Ok(pi.hProcess)
    }
}

fn quote(s: &str) -> String {
    format!("\"{}\"", s.replace('"', ""))
}

pub fn install() -> Result<(), String> {
    let exe = std::env::current_exe().map(|p| p.display().to_string()).map_err(|e| e.to_string())?;
    let command = format!("\"{exe}\" --service");
    let spec = wex_win::service::Spec {
        name: SERVICE_NAME,
        display: SERVICE_DISPLAY,
        description: SERVICE_DESCRIPTION,
        command: &command,
        privileges: PRIVILEGES,
    };
    let _ = wex_win::service::stop(SERVICE_NAME, Duration::from_secs(10));
    wex_win::service::install(&spec)
        .and_then(|_| wex_win::service::start(SERVICE_NAME, Duration::from_secs(15)))
        .map_err(|e| e.message())?;
    register_class()
}

pub fn uninstall() -> Result<(), String> {
    let _ = wex_win::service::stop(SERVICE_NAME, Duration::from_secs(10));
    sync_windows_side(false);
    unregister_class();
    reg_delete_tree(OURS);
    wex_win::service::uninstall(SERVICE_NAME).map_err(|e| e.message())
}

/// wexplorer's credential provider, next to this program.
pub fn provider_dll() -> PathBuf {
    std::env::current_exe().ok().and_then(|p| p.parent().map(|d| d.join("wex_credprov.dll"))).unwrap_or_default()
}

const PROVIDERS: &str = r"SOFTWARE\Microsoft\Windows\CurrentVersion\Authentication\Credential Providers";

/// Make the credential provider known to COM. Windows' sign-in screen
/// loads it only while it is also listed there (see [`sync_windows_side`]).
fn register_class() -> Result<(), String> {
    let dll = provider_dll();
    if !dll.exists() {
        return Err(format!("{} is missing", dll.display()));
    }
    let clsid = wex_core::lock::CREDPROV_CLSID;
    reg_set(&format!(r"SOFTWARE\Classes\CLSID\{clsid}"), "", "wexplorer lock screen")?;
    reg_set(&format!(r"SOFTWARE\Classes\CLSID\{clsid}\InprocServer32"), "", &dll.display().to_string())?;
    reg_set(&format!(r"SOFTWARE\Classes\CLSID\{clsid}\InprocServer32"), "ThreadingModel", "Apartment")
}

fn unregister_class() {
    reg_delete_tree(&format!(r"SOFTWARE\Classes\CLSID\{}", wex_core::lock::CREDPROV_CLSID));
}

fn reg_delete_tree(path: &str) {
    let k = wide(path);
    unsafe {
        let _ = RegDeleteTreeW(HKEY_LOCAL_MACHINE, PCWSTR(k.as_ptr()));
    }
}

fn reg_set(path: &str, name: &str, value: &str) -> Result<(), String> {
    let v = wide(value);
    let bytes: Vec<u8> = v.iter().flat_map(|u| u.to_le_bytes()).collect();
    reg_write(path, name, REG_SZ, &bytes)
}

fn reg_write(path: &str, name: &str, kind: REG_VALUE_TYPE, bytes: &[u8]) -> Result<(), String> {
    let p = wide(path);
    let n = wide(name);
    let mut key = HKEY::default();
    let fail =
        |r: windows::Win32::Foundation::WIN32_ERROR| format!(r"HKLM\{path}: {}", windows::core::Error::from(r.to_hresult()).message());
    unsafe {
        let r = RegCreateKeyExW(
            HKEY_LOCAL_MACHINE,
            PCWSTR(p.as_ptr()),
            None,
            PCWSTR::null(),
            REG_OPTION_NON_VOLATILE,
            KEY_WRITE,
            None,
            &mut key,
            None,
        );
        if r.is_err() {
            return Err(fail(r));
        }
        let r = RegSetValueExW(key, PCWSTR(n.as_ptr()), None, kind, Some(bytes));
        let _ = RegCloseKey(key);
        if r.is_err() {
            return Err(fail(r));
        }
    }
    Ok(())
}

/// While wexplorer's lock screen is on, Windows' sign-in screen lists its
/// credential provider (it shows no tile until the curtain hands it a
/// password), and Windows' own curtain is hidden by its policy, so
/// stepping aside lands on Windows' sign-in rather than on a second
/// curtain. While it is off, neither is there. Only a policy this service
/// set is ever undone: one an administrator set stays as it was.
const POLICY: &str = r"SOFTWARE\Policies\Microsoft\Windows\Personalization";
const OURS: &str = r"SOFTWARE\wexplorer\Lock";

pub fn sync_windows_side(ours_on: bool) {
    let listed = format!(r"{PROVIDERS}\{}", wex_core::lock::CREDPROV_CLSID);
    if ours_on && provider_dll().exists() {
        if reg_set(&listed, "", "wexplorer lock screen").is_ok() {
            crate::log("credential provider listed for Windows' sign-in");
        }
    } else {
        reg_delete_tree(&listed);
    }
    let hidden = reg_dword(POLICY, "NoLockScreen") == Some(1);
    let by_us = reg_dword(OURS, "HidWindowsLockScreen") == Some(1);
    if ours_on && !hidden {
        if reg_set_dword(POLICY, "NoLockScreen", 1).is_ok() && reg_set_dword(OURS, "HidWindowsLockScreen", 1).is_ok() {
            crate::log("Windows' own lock screen curtain is hidden while wexplorer's is on");
        }
    } else if !ours_on && by_us {
        reg_delete_value(POLICY, "NoLockScreen");
        reg_delete_value(OURS, "HidWindowsLockScreen");
        crate::log("Windows' own lock screen curtain is back");
    }
}

fn reg_dword(path: &str, name: &str) -> Option<u32> {
    let p = wide(path);
    let n = wide(name);
    let mut v = 0u32;
    let mut size = 4u32;
    let r = unsafe {
        RegGetValueW(
            HKEY_LOCAL_MACHINE,
            PCWSTR(p.as_ptr()),
            PCWSTR(n.as_ptr()),
            RRF_RT_REG_DWORD,
            None,
            Some(&mut v as *mut u32 as *mut _),
            Some(&mut size),
        )
    };
    r.is_ok().then_some(v)
}

fn reg_set_dword(path: &str, name: &str, value: u32) -> Result<(), String> {
    reg_write(path, name, REG_DWORD, &value.to_le_bytes())
}

fn reg_delete_value(path: &str, name: &str) {
    let p = wide(path);
    let n = wide(name);
    unsafe {
        let _ = RegDeleteKeyValueW(HKEY_LOCAL_MACHINE, PCWSTR(p.as_ptr()), PCWSTR(n.as_ptr()));
    }
}
