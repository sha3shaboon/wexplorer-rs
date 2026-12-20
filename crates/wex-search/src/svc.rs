//! Running as a Windows service: the Service Control Manager starts
//! `wex-search --service`, which hands this thread to it; it calls
//! [`service_main`] on another, and [`control`] to stop.

use std::sync::{Arc, OnceLock};
use std::time::Duration;

use windows::core::{PCWSTR, PWSTR};
use windows::Win32::Foundation::{ERROR_CALL_NOT_IMPLEMENTED, NO_ERROR};
use windows::Win32::System::Services::*;

use wex_core::findex::proto;
use wex_win::util::wide;

use crate::shared::{data_dir, log, set_log, Shared, Stop};

/// The privileges the service keeps of LocalSystem's: seeing changes,
/// acting as the asking user to check what they may see, and reading the
/// volumes' file tables and journals.
pub const PRIVILEGES: &[&str] = &["SeChangeNotifyPrivilege", "SeImpersonatePrivilege", "SeManageVolumePrivilege"];

/// Who may connect to the service's pipe: LocalSystem and administrators
/// fully; signed-in users to read and write (not to make pipe instances).
const SDDL: &str = "D:P(A;;GA;;;SY)(A;;GA;;;BA)(A;;0x12019b;;;AU)";

static STATUS: OnceLock<isize> = OnceLock::new();
static STOP: OnceLock<Arc<Stop>> = OnceLock::new();

pub fn dispatch() -> Result<(), String> {
    let mut name = wide(proto::SERVICE_NAME);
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
        dwControlsAccepted: if state == SERVICE_RUNNING { SERVICE_ACCEPT_STOP | SERVICE_ACCEPT_SHUTDOWN } else { 0 },
        dwWin32ExitCode: exit,
        dwServiceSpecificExitCode: 0,
        dwCheckPoint: 0,
        dwWaitHint: if state == SERVICE_RUNNING || state == SERVICE_STOPPED { 0 } else { 30_000 },
    };
    unsafe {
        let _ = SetServiceStatus(SERVICE_STATUS_HANDLE(h as *mut _), &st);
    }
}

unsafe extern "system" fn control(code: u32, _event: u32, _data: *mut core::ffi::c_void, _ctx: *mut core::ffi::c_void) -> u32 {
    match code {
        SERVICE_CONTROL_STOP | SERVICE_CONTROL_SHUTDOWN => {
            report(SERVICE_STOP_PENDING, 0);
            if let Some(s) = STOP.get() {
                s.set();
            }
            NO_ERROR.0
        }
        SERVICE_CONTROL_INTERROGATE => NO_ERROR.0,
        _ => ERROR_CALL_NOT_IMPLEMENTED.0,
    }
}

unsafe extern "system" fn service_main(_argc: u32, _argv: *mut PWSTR) {
    let name = wide(proto::SERVICE_NAME);
    let Ok(h) = (unsafe { RegisterServiceCtrlHandlerExW(PCWSTR(name.as_ptr()), Some(control), None) }) else { return };
    let _ = STATUS.set(h.0 as isize);
    report(SERVICE_START_PENDING, 0);
    set_log(data_dir().join("search.log"));
    log(&format!("service starting, version {}", env!("CARGO_PKG_VERSION")));
    let stop = Arc::new(Stop::new());
    let _ = STOP.set(stop.clone());
    let shared = Arc::new(Shared::new("service", true));
    let indexer = {
        let (shared, stop) = (shared.clone(), stop.clone());
        std::thread::Builder::new().name("indexer".into()).spawn(move || crate::volumes::run(shared, stop))
    };
    let server = {
        let (shared, stop) = (shared.clone(), stop.clone());
        std::thread::Builder::new().name("pipe".into()).spawn(move || crate::server::serve(proto::SERVICE_PIPE, SDDL, shared, stop))
    };
    report(SERVICE_RUNNING, 0);
    log("service running");
    let mut exit = 0;
    if let Ok(t) = server {
        if let Ok(Err(e)) = t.join() {
            log(&format!("pipe: {e}"));
            exit = 1;
            stop.set();
        }
    }
    stop.set();
    report(SERVICE_STOP_PENDING, 0);
    if let Ok(t) = indexer {
        let _ = t.join();
    }
    log("service stopped");
    // Leave a moment for the log, then tell Windows.
    std::thread::sleep(Duration::from_millis(50));
    report(SERVICE_STOPPED, exit);
}
