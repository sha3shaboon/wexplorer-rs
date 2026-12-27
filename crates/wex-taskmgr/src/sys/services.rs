//! Windows services: listing them, and starting, stopping and restarting.

use std::collections::HashMap;
use wex_core::i18n::tx;

use windows::core::PCWSTR;
use windows::Win32::Foundation::ERROR_ACCESS_DENIED;
use windows::Win32::System::Services::*;

use super::wide;

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Service {
    pub name: String,
    pub display: String,
    /// "Running", "Stopped", "Starting"...
    pub state: &'static str,
    pub running: bool,
    pub pid: u32,
    /// The svchost group ("netsvcs"), if it shares a process.
    pub group: String,
    /// "Automatic", "Manual", "Disabled".
    pub start: &'static str,
}

struct Handle(SC_HANDLE);

impl Drop for Handle {
    fn drop(&mut self) {
        unsafe {
            let _ = CloseServiceHandle(self.0);
        }
    }
}

fn manager(access: u32) -> windows::core::Result<Handle> {
    unsafe { OpenSCManagerW(PCWSTR::null(), PCWSTR::null(), access).map(Handle) }
}

fn state_label(s: SERVICE_STATUS_CURRENT_STATE) -> &'static str {
    match s.0 {
        1 => tx("Stopped"),
        2 => tx("Starting"),
        3 => tx("Stopping"),
        4 => tx("Running"),
        5 => tx("Resuming"),
        6 => tx("Pausing"),
        7 => tx("Paused"),
        _ => "",
    }
}

/// What changes rarely: each service's group and start type (by name).
#[derive(Default)]
pub struct ConfigCache {
    configs: HashMap<String, (String, &'static str)>,
}

impl ConfigCache {
    fn get(&mut self, scm: &Handle, name: &str) -> (String, &'static str) {
        if let Some(c) = self.configs.get(name) {
            return c.clone();
        }
        let c = read_config(scm, name).unwrap_or_default();
        self.configs.insert(name.to_string(), c.clone());
        c
    }
}

fn read_config(scm: &Handle, name: &str) -> Option<(String, &'static str)> {
    let w = wide(name);
    unsafe {
        let s = Handle(OpenServiceW(scm.0, PCWSTR(w.as_ptr()), SERVICE_QUERY_CONFIG).ok()?);
        let mut need = 0u32;
        let _ = QueryServiceConfigW(s.0, None, 0, &mut need);
        if need == 0 {
            return None;
        }
        let mut buf = vec![0u64; need as usize / 8 + 1];
        QueryServiceConfigW(s.0, Some(buf.as_mut_ptr() as *mut QUERY_SERVICE_CONFIGW), (buf.len() * 8) as u32, &mut need).ok()?;
        let c = &*(buf.as_ptr() as *const QUERY_SERVICE_CONFIGW);
        let path = c.lpBinaryPathName.to_string().unwrap_or_default();
        let group = path.split_once(" -k ").map(|(_, g)| g.split_whitespace().next().unwrap_or("").to_string()).unwrap_or_default();
        let start = match c.dwStartType {
            SERVICE_AUTO_START => tx("Automatic"),
            SERVICE_DEMAND_START => tx("Manual"),
            SERVICE_DISABLED => tx("Disabled"),
            _ => "",
        };
        Some((group, start))
    }
}

/// Every Win32 service.
pub fn list(cache: &mut ConfigCache) -> Vec<Service> {
    let Ok(scm) = manager(SC_MANAGER_CONNECT | SC_MANAGER_ENUMERATE_SERVICE) else { return Vec::new() };
    let mut out = Vec::new();
    unsafe {
        let (mut need, mut count, mut resume) = (0u32, 0u32, 0u32);
        let _ = EnumServicesStatusExW(
            scm.0,
            SC_ENUM_PROCESS_INFO,
            SERVICE_WIN32,
            SERVICE_STATE_ALL,
            None,
            &mut need,
            &mut count,
            Some(&mut resume),
            PCWSTR::null(),
        );
        let mut buf = vec![0u8; need as usize + 4096];
        resume = 0;
        if EnumServicesStatusExW(
            scm.0,
            SC_ENUM_PROCESS_INFO,
            SERVICE_WIN32,
            SERVICE_STATE_ALL,
            Some(&mut buf),
            &mut need,
            &mut count,
            Some(&mut resume),
            PCWSTR::null(),
        )
        .is_err()
        {
            return out;
        }
        let items = std::slice::from_raw_parts(buf.as_ptr() as *const ENUM_SERVICE_STATUS_PROCESSW, count as usize);
        for i in items {
            let name = i.lpServiceName.to_string().unwrap_or_default();
            let st = i.ServiceStatusProcess;
            let (group, start) = cache.get(&scm, &name);
            out.push(Service {
                display: i.lpDisplayName.to_string().unwrap_or_default(),
                state: state_label(st.dwCurrentState),
                running: st.dwCurrentState == SERVICE_RUNNING,
                pid: st.dwProcessId,
                group,
                start,
                name,
            });
        }
    }
    out
}

/// Why a service action failed.
#[derive(Debug, Clone, PartialEq)]
pub enum Refused {
    /// Only an administrator may (offer to run as one).
    NeedsAdmin,
    Other(String),
}

fn open(name: &str, access: u32) -> Result<Handle, Refused> {
    let scm = manager(SC_MANAGER_CONNECT).map_err(|e| Refused::Other(e.message()))?;
    let w = wide(name);
    unsafe { OpenServiceW(scm.0, PCWSTR(w.as_ptr()), access) }.map(Handle).map_err(|e| {
        if e.code() == ERROR_ACCESS_DENIED.to_hresult() {
            Refused::NeedsAdmin
        } else {
            Refused::Other(e.message())
        }
    })
}

fn refused(e: windows::core::Error) -> Refused {
    if e.code() == ERROR_ACCESS_DENIED.to_hresult() {
        Refused::NeedsAdmin
    } else {
        Refused::Other(e.message())
    }
}

pub fn start(name: &str) -> Result<(), Refused> {
    let s = open(name, SERVICE_START)?;
    unsafe { StartServiceW(s.0, None) }.map_err(refused)
}

pub fn stop(name: &str) -> Result<(), Refused> {
    let s = open(name, SERVICE_STOP)?;
    let mut st = SERVICE_STATUS::default();
    unsafe { ControlService(s.0, SERVICE_CONTROL_STOP, &mut st) }.map_err(refused)
}

/// Stop, wait for it to stop (up to 15 seconds), then start again.
pub fn restart(name: &str) -> Result<(), Refused> {
    stop(name)?;
    let s = open(name, SERVICE_QUERY_STATUS)?;
    for _ in 0..150 {
        let mut buf = [0u8; std::mem::size_of::<SERVICE_STATUS_PROCESS>()];
        let mut need = 0u32;
        if unsafe { QueryServiceStatusEx(s.0, SC_STATUS_PROCESS_INFO, Some(&mut buf), &mut need) }.is_ok() {
            let st = unsafe { &*(buf.as_ptr() as *const SERVICE_STATUS_PROCESS) };
            if st.dwCurrentState == SERVICE_STOPPED {
                break;
            }
        }
        std::thread::sleep(std::time::Duration::from_millis(100));
    }
    start(name)
}
