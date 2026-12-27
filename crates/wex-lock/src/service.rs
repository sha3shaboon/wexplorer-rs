//! The lock screen service (M28c): `wex-lock --service`, run by Windows
//! as LocalSystem. When a session locks, and the machine's config turns
//! wexplorer's lock screen on, it starts `wex-lock --secure` in that
//! session on Windows' secure desktop (`winsta0\winlogon`), where only
//! Windows' own sign-in screens run. When the session unlocks or signs
//! out, it ends it.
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
use windows::Win32::System::Registry::{
    RegCloseKey, RegCreateKeyExW, RegDeleteTreeW, RegSetValueExW, HKEY, HKEY_LOCAL_MACHINE, KEY_WRITE, REG_OPTION_NON_VOLATILE, REG_SZ,
};
use windows::Win32::System::RemoteDesktop::{
    WTSDomainName, WTSFreeMemory, WTSQuerySessionInformationW, WTSUserName, WTSSESSION_NOTIFICATION, WTS_CURRENT_SERVER_HANDLE,
    WTS_INFO_CLASS,
};
use windows::Win32::System::Services::*;
use windows::Win32::System::Threading::{
    CreateProcessAsUserW, GetCurrentProcess, OpenProcessToken, TerminateProcess, WaitForSingleObject, CREATE_UNICODE_ENVIRONMENT,
    PROCESS_INFORMATION, STARTUPINFOW,
};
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

/// The machine's `[lock]` settings, read at each lock (so turning it on
/// or off needs no restart).
fn lock_config() -> LockConfig {
    let text = std::fs::read_to_string(machine_dir().join("config.toml")).unwrap_or_default();
    wex_core::config::Config::from_toml(&text).map(|c| c.lock).unwrap_or_default().sanitized()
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
    report(SERVICE_RUNNING, 0);
    // Watch the curtains: one that stopped on its own while its session is
    // still locked is started again, a couple of times at most.
    loop {
        if QUIT.lock().map(|q| *q).unwrap_or(true) {
            break;
        }
        std::thread::sleep(Duration::from_millis(500));
        watch();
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
    let cfg = lock_config();
    if !cfg.enabled {
        crate::log(&format!("session {session} locked; wexplorer's lock screen is off ([lock] enabled = false)"));
        return;
    }
    crate::log(&format!("session {session} locked"));
    match start(session) {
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
        if let Ok(p) = start(session) {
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
fn start(session: u32) -> windows::core::Result<HANDLE> {
    let exe = std::env::current_exe().map(|p| p.display().to_string()).unwrap_or_default();
    let user = session_info(session, WTSUserName);
    let domain = session_info(session, WTSDomainName);
    let mut cmd = wide(&format!("\"{exe}\" --secure --session {session} --user {} --domain {}", quote(&user), quote(&domain)));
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
    register_provider()
}

pub fn uninstall() -> Result<(), String> {
    unregister_provider();
    wex_win::service::uninstall(SERVICE_NAME).map_err(|e| e.message())
}

/// wexplorer's credential provider, next to this program.
pub fn provider_dll() -> PathBuf {
    std::env::current_exe().ok().and_then(|p| p.parent().map(|d| d.join("wex_credprov.dll"))).unwrap_or_default()
}

const PROVIDERS: &str = r"SOFTWARE\Microsoft\Windows\CurrentVersion\Authentication\Credential Providers";

/// Tell Windows' sign-in screen about the credential provider. It shows
/// no tile of its own unless wexplorer's lock screen hands it a password.
fn register_provider() -> Result<(), String> {
    let dll = provider_dll();
    if !dll.exists() {
        return Err(format!("{} is missing", dll.display()));
    }
    let clsid = wex_core::lock::CREDPROV_CLSID;
    reg_set(&format!(r"SOFTWARE\Classes\CLSID\{clsid}"), "", "wexplorer lock screen")?;
    reg_set(&format!(r"SOFTWARE\Classes\CLSID\{clsid}\InprocServer32"), "", &dll.display().to_string())?;
    reg_set(&format!(r"SOFTWARE\Classes\CLSID\{clsid}\InprocServer32"), "ThreadingModel", "Apartment")?;
    reg_set(&format!(r"{PROVIDERS}\{clsid}"), "", "wexplorer lock screen")?;
    crate::log("credential provider registered");
    Ok(())
}

fn unregister_provider() {
    let clsid = wex_core::lock::CREDPROV_CLSID;
    for key in [format!(r"{PROVIDERS}\{clsid}"), format!(r"SOFTWARE\Classes\CLSID\{clsid}")] {
        let k = wide(&key);
        unsafe {
            let _ = RegDeleteTreeW(HKEY_LOCAL_MACHINE, PCWSTR(k.as_ptr()));
        }
    }
}

fn reg_set(path: &str, name: &str, value: &str) -> Result<(), String> {
    let p = wide(path);
    let n = wide(name);
    let v = wide(value);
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
        let bytes = std::slice::from_raw_parts(v.as_ptr() as *const u8, v.len() * 2);
        let r = RegSetValueExW(key, PCWSTR(n.as_ptr()), None, REG_SZ, Some(bytes));
        let _ = RegCloseKey(key);
        if r.is_err() {
            return Err(fail(r));
        }
    }
    Ok(())
}
