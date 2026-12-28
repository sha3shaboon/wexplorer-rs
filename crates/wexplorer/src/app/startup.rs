//! Startup apps (Run/RunOnce keys and Startup folders), started once per
//! sign-in on a background thread after the shell is on screen, after
//! Active Setup.

use windows::core::{PCWSTR, PWSTR};
use windows::Win32::Foundation::WAIT_OBJECT_0;
use windows::Win32::Foundation::{CloseHandle, HANDLE};
use windows::Win32::Security::{GetTokenInformation, TokenElevation, TOKEN_ELEVATION, TOKEN_QUERY};
use windows::Win32::System::Com::{CoInitializeEx, CoTaskMemFree, COINIT_APARTMENTTHREADED, COINIT_DISABLE_OLE1DDE};
use windows::Win32::System::Registry::{
    HKEY, HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE, KEY_READ, KEY_WOW64_32KEY, KEY_WOW64_64KEY, KEY_WRITE,
};
use windows::Win32::System::Threading::{
    CreateProcessW, GetCurrentProcess, GetExitCodeProcess, OpenProcessToken, WaitForSingleObject, CREATE_DEFAULT_ERROR_MODE,
    CREATE_UNICODE_ENVIRONMENT, PROCESS_INFORMATION, STARTUPINFOW,
};
use windows::Win32::UI::Shell::{
    FOLDERID_CommonStartup, FOLDERID_Startup, SHGetKnownFolderPath, ShellExecuteExW, KF_FLAG_DEFAULT, SEE_MASK_FLAG_NO_UI,
    SEE_MASK_NOASYNC, SHELLEXECUTEINFOW,
};
use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;

use wex_core::startup::{is_launchable_file, plan, Delete, Entry, Launch, Source};
use wex_win::util::{expand_env, wide};

use super::{log, paths, reg};

const RUN: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
const RUN_ONCE: &str = r"Software\Microsoft\Windows\CurrentVersion\RunOnce";
const APPROVED: &str = r"Software\Microsoft\Windows\CurrentVersion\Explorer\StartupApproved";

/// True the first time it is called in a sign-in session: a volatile key
/// disappears at sign-out, so shell restarts do not start the apps again.
pub fn first_run_this_session() -> bool {
    match reg::create(HKEY_CURRENT_USER, r"Software\wexplorer\Session\StartupDone", true) {
        Some((_, created)) => created,
        None => true,
    }
}

/// Run Active Setup (if `active_setup`), then start the apps (if `apps`), on
/// a worker thread, as explorer does at sign-in. `name_filter` limits the
/// run to entries whose name has that prefix (used by the self-test).
pub fn spawn(name_filter: Option<String>, active_setup: bool, apps: bool) {
    log::spawn("startup", move || {
        unsafe {
            let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE);
        }
        if active_setup {
            super::activesetup::run(name_filter.as_deref());
        }
        if !apps {
            return;
        }
        let entries = read_entries();
        let launches = plan(entries, is_elevated(), name_filter.as_deref());
        log::info(&format!("startup apps: {} to start", launches.len()));
        for l in &launches {
            run(l);
        }
    });
}

fn is_elevated() -> bool {
    unsafe {
        let mut token = HANDLE::default();
        if OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token).is_err() {
            return false;
        }
        let mut e = TOKEN_ELEVATION::default();
        let mut len = 0u32;
        let ok = GetTokenInformation(
            token,
            TokenElevation,
            Some(&mut e as *mut _ as *mut _),
            std::mem::size_of::<TOKEN_ELEVATION>() as u32,
            &mut len,
        )
        .is_ok();
        let _ = CloseHandle(token);
        ok && e.TokenIsElevated != 0
    }
}

fn approval(root: HKEY, sub: &str, name: &str) -> Option<Vec<u8>> {
    reg::open(root, &format!(r"{APPROVED}\{sub}"), KEY_READ | KEY_WOW64_64KEY)?.get(name)
}

/// The `StartupApproved` value that applies: a "disabled" mark in either hive wins.
fn approved(sub: &str, name: &str) -> Option<Vec<u8>> {
    let user = approval(HKEY_CURRENT_USER, sub, name);
    let machine = approval(HKEY_LOCAL_MACHINE, sub, name);
    match (&user, &machine) {
        (Some(u), _) if wex_core::startup::is_disabled(Some(u)) => user,
        (_, Some(m)) if wex_core::startup::is_disabled(Some(m)) => machine,
        _ => user.or(machine),
    }
}

fn registry_entries(
    root: HKEY,
    path: &str,
    view: windows::Win32::System::Registry::REG_SAM_FLAGS,
    source: Source,
    approved_sub: &str,
) -> Vec<Entry> {
    let Some(key) = reg::open(root, path, KEY_READ | view) else { return Vec::new() };
    key.values()
        .into_iter()
        .filter_map(|v| {
            let command = expand_env(&v.string()?);
            Some(Entry { source, approved: approved(approved_sub, &v.name), name: v.name, command })
        })
        .collect()
}

fn folder_entries(folder: &windows::core::GUID, source: Source) -> Vec<Entry> {
    let dir = unsafe {
        match SHGetKnownFolderPath(folder, KF_FLAG_DEFAULT, None) {
            Ok(p) => {
                let s = p.to_string().unwrap_or_default();
                CoTaskMemFree(Some(p.0 as *const _));
                s
            }
            Err(_) => return Vec::new(),
        }
    };
    let Ok(rd) = std::fs::read_dir(&dir) else { return Vec::new() };
    let mut files: Vec<_> = rd.flatten().filter(|e| e.file_type().map(|t| t.is_file()).unwrap_or(false)).collect();
    files.sort_by_key(|e| e.file_name());
    files
        .into_iter()
        .filter_map(|e| {
            let name = e.file_name().to_string_lossy().into_owned();
            is_launchable_file(&name).then(|| Entry {
                source,
                approved: approved("StartupFolder", &name),
                command: e.path().display().to_string(),
                name,
            })
        })
        .collect()
}

pub fn read_entries() -> Vec<Entry> {
    let mut v = Vec::new();
    v.extend(registry_entries(HKEY_LOCAL_MACHINE, RUN_ONCE, KEY_WOW64_64KEY, Source::MachineRunOnce, "Run"));
    v.extend(registry_entries(HKEY_LOCAL_MACHINE, RUN, KEY_WOW64_64KEY, Source::MachineRun, "Run"));
    if cfg!(target_pointer_width = "64") {
        v.extend(registry_entries(HKEY_LOCAL_MACHINE, RUN, KEY_WOW64_32KEY, Source::MachineRun32, "Run32"));
    }
    v.extend(registry_entries(HKEY_CURRENT_USER, RUN, KEY_WOW64_64KEY, Source::UserRun, "Run"));
    v.extend(folder_entries(&FOLDERID_CommonStartup, Source::CommonStartupFolder));
    v.extend(folder_entries(&FOLDERID_Startup, Source::UserStartupFolder));
    v.extend(registry_entries(HKEY_CURRENT_USER, RUN_ONCE, KEY_WOW64_64KEY, Source::UserRunOnce, "Run"));
    v
}

fn delete_run_once(l: &Launch) {
    let root = if l.source == Source::MachineRunOnce { HKEY_LOCAL_MACHINE } else { HKEY_CURRENT_USER };
    if let Some(k) = reg::open(root, RUN_ONCE, KEY_WRITE | KEY_WOW64_64KEY) {
        if !k.delete(&l.name) {
            log::warn(&format!("could not delete RunOnce value {:?}", l.name));
        }
    }
}

fn run(l: &Launch) {
    if l.delete == Delete::BeforeRun {
        delete_run_once(l);
    }
    let ok = if l.source.is_folder() { open_file(&l.command) } else { create_process(&l.command, None).map(|_| ()) };
    match &ok {
        Ok(()) => log::info(&format!("startup: started {:?} ({:?})", l.name, l.source)),
        Err(e) => log::warn(&format!("startup: {:?} ({:?}) failed: {e}", l.name, l.source)),
    }
    if l.delete == Delete::AfterRun && ok.is_ok() {
        delete_run_once(l);
    }
}

/// Run a registry command line as-is, like Explorer: CreateProcess handles
/// unquoted paths with spaces by trying each split. With `wait_ms`, wait for
/// it to end (Some(exit code)), up to that long (None: still running).
pub(super) fn create_process(cmdline: &str, wait_ms: Option<u32>) -> Result<Option<u32>, String> {
    let mut cmd = wide(cmdline);
    let dir = wide(&paths::user_profile().display().to_string());
    let si = STARTUPINFOW { cb: std::mem::size_of::<STARTUPINFOW>() as u32, ..Default::default() };
    let mut pi = PROCESS_INFORMATION::default();
    unsafe {
        CreateProcessW(
            PCWSTR::null(),
            Some(PWSTR(cmd.as_mut_ptr())),
            None,
            None,
            false,
            CREATE_DEFAULT_ERROR_MODE | CREATE_UNICODE_ENVIRONMENT,
            None,
            PCWSTR(dir.as_ptr()),
            &si,
            &mut pi,
        )
        .map_err(|e| e.message())?;
        let _ = CloseHandle(pi.hThread);
        let mut code = None;
        if let Some(ms) = wait_ms {
            if WaitForSingleObject(pi.hProcess, ms) == WAIT_OBJECT_0 {
                let mut c = 0u32;
                if GetExitCodeProcess(pi.hProcess, &mut c).is_ok() {
                    code = Some(c);
                }
            }
        }
        let _ = CloseHandle(pi.hProcess);
        Ok(code)
    }
}

fn open_file(path: &str) -> Result<(), String> {
    let file = wide(path);
    let mut sei = SHELLEXECUTEINFOW {
        cbSize: std::mem::size_of::<SHELLEXECUTEINFOW>() as u32,
        fMask: SEE_MASK_NOASYNC | SEE_MASK_FLAG_NO_UI,
        lpFile: PCWSTR(file.as_ptr()),
        nShow: SW_SHOWNORMAL.0,
        ..Default::default()
    };
    unsafe { ShellExecuteExW(&mut sei) }.map_err(|e| e.message())
}
