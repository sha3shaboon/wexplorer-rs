//! Windows services: install, start, stop, remove, and which process runs one.
//! Used for wexplorer's search service by setup and by `wex-search`.

use std::time::{Duration, Instant};

use windows::core::{PCWSTR, PWSTR};
use windows::Win32::Foundation::{ERROR_SERVICE_ALREADY_RUNNING, ERROR_SERVICE_DOES_NOT_EXIST, ERROR_SERVICE_NOT_ACTIVE};
use windows::Win32::System::Services::*;

use crate::util::wide;

struct Sc(SC_HANDLE);

impl Drop for Sc {
    fn drop(&mut self) {
        unsafe {
            let _ = CloseServiceHandle(self.0);
        }
    }
}

fn manager(access: u32) -> windows::core::Result<Sc> {
    unsafe { OpenSCManagerW(PCWSTR::null(), PCWSTR::null(), access) }.map(Sc)
}

fn open(name: &str, access: u32) -> windows::core::Result<Sc> {
    let scm = manager(SC_MANAGER_CONNECT)?;
    let n = wide(name);
    unsafe { OpenServiceW(scm.0, PCWSTR(n.as_ptr()), access) }.map(Sc)
}

/// How to set a service up.
pub struct Spec<'a> {
    pub name: &'a str,
    pub display: &'a str,
    pub description: &'a str,
    /// The command line, exe quoted.
    pub command: &'a str,
    /// Privileges it keeps; every other one of LocalSystem's is removed.
    pub privileges: &'a [&'a str],
}

/// Install (or update) a LocalSystem service that starts with Windows,
/// a little after logon, and is restarted if it stops on its own.
pub fn install(spec: &Spec) -> windows::core::Result<()> {
    let scm = manager(SC_MANAGER_ALL_ACCESS)?;
    let name = wide(spec.name);
    let display = wide(spec.display);
    let command = wide(spec.command);
    let svc = match unsafe { OpenServiceW(scm.0, PCWSTR(name.as_ptr()), SERVICE_ALL_ACCESS) } {
        Ok(s) => {
            let s = Sc(s);
            unsafe {
                ChangeServiceConfigW(
                    s.0,
                    SERVICE_WIN32_OWN_PROCESS,
                    SERVICE_AUTO_START,
                    SERVICE_ERROR_NORMAL,
                    PCWSTR(command.as_ptr()),
                    PCWSTR::null(),
                    None,
                    PCWSTR::null(),
                    PCWSTR::null(),
                    PCWSTR::null(),
                    PCWSTR(display.as_ptr()),
                )?;
            }
            s
        }
        Err(_) => Sc(unsafe {
            CreateServiceW(
                scm.0,
                PCWSTR(name.as_ptr()),
                PCWSTR(display.as_ptr()),
                SERVICE_ALL_ACCESS,
                SERVICE_WIN32_OWN_PROCESS,
                SERVICE_AUTO_START,
                SERVICE_ERROR_NORMAL,
                PCWSTR(command.as_ptr()),
                PCWSTR::null(),
                None,
                PCWSTR::null(),
                PCWSTR::null(),
                PCWSTR::null(),
            )
        }?),
    };
    let mut desc = wide(spec.description);
    let info = SERVICE_DESCRIPTIONW { lpDescription: PWSTR(desc.as_mut_ptr()) };
    let delayed = SERVICE_DELAYED_AUTO_START_INFO { fDelayedAutostart: true.into() };
    let mut actions = [SC_ACTION { Type: SC_ACTION_RESTART, Delay: 5_000 }, SC_ACTION { Type: SC_ACTION_RESTART, Delay: 30_000 }];
    let failure = SERVICE_FAILURE_ACTIONSW {
        dwResetPeriod: 24 * 3600,
        lpRebootMsg: PWSTR::null(),
        lpCommand: PWSTR::null(),
        cActions: actions.len() as u32,
        lpsaActions: actions.as_mut_ptr(),
    };
    let mut multi: Vec<u16> = spec.privileges.iter().flat_map(|p| p.encode_utf16().chain([0])).collect();
    multi.push(0);
    let privs = SERVICE_REQUIRED_PRIVILEGES_INFOW { pmszRequiredPrivileges: PWSTR(multi.as_mut_ptr()) };
    unsafe {
        ChangeServiceConfig2W(svc.0, SERVICE_CONFIG_DESCRIPTION, Some(&info as *const _ as *const _))?;
        ChangeServiceConfig2W(svc.0, SERVICE_CONFIG_DELAYED_AUTO_START_INFO, Some(&delayed as *const _ as *const _))?;
        ChangeServiceConfig2W(svc.0, SERVICE_CONFIG_FAILURE_ACTIONS, Some(&failure as *const _ as *const _))?;
        if !spec.privileges.is_empty() {
            ChangeServiceConfig2W(svc.0, SERVICE_CONFIG_REQUIRED_PRIVILEGES_INFO, Some(&privs as *const _ as *const _))?;
        }
    }
    Ok(())
}

fn status(s: &Sc) -> Option<SERVICE_STATUS_PROCESS> {
    let mut buf = [0u8; std::mem::size_of::<SERVICE_STATUS_PROCESS>()];
    let mut needed = 0;
    unsafe { QueryServiceStatusEx(s.0, SC_STATUS_PROCESS_INFO, Some(&mut buf), &mut needed) }.ok()?;
    Some(unsafe { std::ptr::read_unaligned(buf.as_ptr() as *const SERVICE_STATUS_PROCESS) })
}

/// Start it, and wait (up to `wait`) until it runs.
pub fn start(name: &str, wait: Duration) -> windows::core::Result<()> {
    let s = open(name, SERVICE_START | SERVICE_QUERY_STATUS)?;
    if let Err(e) = unsafe { StartServiceW(s.0, None) } {
        if e.code() != ERROR_SERVICE_ALREADY_RUNNING.to_hresult() {
            return Err(e);
        }
    }
    let t0 = Instant::now();
    while t0.elapsed() < wait {
        if status(&s).is_some_and(|st| st.dwCurrentState == SERVICE_RUNNING) {
            break;
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    Ok(())
}

/// Stop it, and wait (up to `wait`) until it has.
pub fn stop(name: &str, wait: Duration) -> windows::core::Result<()> {
    let s = open(name, SERVICE_STOP | SERVICE_QUERY_STATUS)?;
    let mut st = SERVICE_STATUS::default();
    if let Err(e) = unsafe { ControlService(s.0, SERVICE_CONTROL_STOP, &mut st) } {
        if e.code() != ERROR_SERVICE_NOT_ACTIVE.to_hresult() {
            return Err(e);
        }
    }
    let t0 = Instant::now();
    while t0.elapsed() < wait {
        if status(&s).is_none_or(|st| st.dwCurrentState == SERVICE_STOPPED) {
            break;
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    Ok(())
}

/// Stop and remove it. Not there is fine.
pub fn uninstall(name: &str) -> windows::core::Result<()> {
    let s = match open(name, SERVICE_ALL_ACCESS) {
        Ok(s) => s,
        Err(e) if e.code() == ERROR_SERVICE_DOES_NOT_EXIST.to_hresult() => return Ok(()),
        Err(e) => return Err(e),
    };
    let _ = stop(name, Duration::from_secs(15));
    unsafe { DeleteService(s.0) }
}

pub fn installed(name: &str) -> bool {
    open(name, SERVICE_QUERY_STATUS).is_ok()
}

/// The process running it, if it runs.
pub fn process_id(name: &str) -> Option<u32> {
    let s = open(name, SERVICE_QUERY_STATUS).ok()?;
    status(&s).filter(|st| st.dwCurrentState == SERVICE_RUNNING && st.dwProcessId != 0).map(|st| st.dwProcessId)
}
