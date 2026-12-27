//! Crash dumps for every wexplorer program. `install` sets a panic hook
//! (release builds abort on panic, which skips Windows' exception
//! handling, so the hook writes the dump itself) and an unhandled
//! exception filter; either writes a minidump and a JSON report
//! (`wex_core::crash::Report`) to the crash folder and keeps the newest
//! ten. Settings > Shell lists them.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::OnceLock;

use wex_core::crash::{self, Kind, Report};
use windows::core::PCWSTR;
use windows::Win32::Foundation::{HANDLE, HMODULE};
use windows::Win32::System::Diagnostics::Debug::{
    MiniDumpWithIndirectlyReferencedMemory, MiniDumpWithThreadInfo, MiniDumpWithUnloadedModules, MiniDumpWriteDump, RaiseException,
    SetUnhandledExceptionFilter, EXCEPTION_EXECUTE_HANDLER, EXCEPTION_POINTERS, MINIDUMP_EXCEPTION_INFORMATION,
};
use windows::Win32::System::LibraryLoader::{
    GetModuleFileNameW, GetModuleHandleExW, GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS, GET_MODULE_HANDLE_EX_FLAG_UNCHANGED_REFCOUNT,
};
use windows::Win32::System::Threading::{GetCurrentProcess, GetCurrentProcessId, GetCurrentThreadId};

struct Setup {
    app: &'static str,
    role: String,
    dir: PathBuf,
    log: fn(&str),
}

static SETUP: OnceLock<Setup> = OnceLock::new();
/// Set while a crash is being written: a second one (from inside the
/// handler, or another thread at the same moment) leaves it be.
static BUSY: AtomicBool = AtomicBool::new(false);

/// Where crashes go: `%LOCALAPPDATA%\wexplorer\crashes`, or `WEX_CRASH_DIR`.
pub fn crash_dir() -> PathBuf {
    if let Some(d) = std::env::var_os("WEX_CRASH_DIR").filter(|d| !d.is_empty()) {
        return PathBuf::from(d);
    }
    let base = std::env::var_os("LOCALAPPDATA").map(PathBuf::from).unwrap_or_else(std::env::temp_dir);
    base.join("wexplorer").join("crashes")
}

/// Catches this program's crashes from now on. `app` names the program in
/// the report, `role` what it is doing, and `log` is told where the report
/// went.
pub fn install(app: &'static str, role: &str, log: fn(&str)) {
    let _ = SETUP.set(Setup { app, role: role.to_string(), dir: crash_dir(), log });
    std::panic::set_hook(Box::new(|info| {
        let (message, location) = crash::split_panic(&info.to_string());
        let bt = std::backtrace::Backtrace::force_capture().to_string();
        let thread = std::thread::current().name().unwrap_or("unnamed").to_string();
        if let Some(s) = SETUP.get() {
            (s.log)(&format!("PANIC in thread {thread}: {message} at {location}\n{bt}"));
        }
        write(Kind::Panic, message, location, thread, crash::trim_backtrace(&bt, 40), None);
    }));
    unsafe {
        SetUnhandledExceptionFilter(Some(filter));
    }
}

unsafe extern "system" fn filter(info: *const EXCEPTION_POINTERS) -> i32 {
    let rec = if info.is_null() { None } else { unsafe { (*info).ExceptionRecord.as_ref() } };
    let (code, address) = rec.map(|r| (r.ExceptionCode.0 as u32, r.ExceptionAddress as u64)).unwrap_or((0, 0));
    let location = module_at(address);
    let message = crash::exception_name(code).to_string();
    if let Some(s) = SETUP.get() {
        (s.log)(&format!("EXCEPTION {code:#010x} ({message}) at {address:#x} {location}"));
    }
    let thread = std::thread::current().name().unwrap_or("unnamed").to_string();
    write(Kind::Exception { code, address }, message, location, thread, String::new(), Some(info));
    // The process ends here with the exception's code (the supervisor
    // counts it as a crash), without Windows' "stopped working" box.
    EXCEPTION_EXECUTE_HANDLER
}

/// "avcodec-61.dll+0x1a2b3" for an address in a loaded module.
fn module_at(address: u64) -> String {
    if address == 0 {
        return String::new();
    }
    unsafe {
        let mut m = HMODULE::default();
        let flags = GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS | GET_MODULE_HANDLE_EX_FLAG_UNCHANGED_REFCOUNT;
        if GetModuleHandleExW(flags, PCWSTR(address as usize as *const u16), &mut m).is_err() {
            return format!("{address:#x}");
        }
        let mut buf = [0u16; 260];
        let n = GetModuleFileNameW(Some(m), &mut buf) as usize;
        let path = String::from_utf16_lossy(&buf[..n]);
        let name = path.rsplit('\\').next().unwrap_or(&path).to_string();
        format!("{name}+{:#x}", address.saturating_sub(m.0 as u64))
    }
}

fn write(kind: Kind, message: String, location: String, thread: String, backtrace: String, info: Option<*const EXCEPTION_POINTERS>) {
    let Some(s) = SETUP.get() else { return };
    if BUSY.swap(true, Ordering::SeqCst) {
        return;
    }
    let _ = std::fs::create_dir_all(&s.dir);
    let when = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0);
    let pid = unsafe { GetCurrentProcessId() };
    let stem = crash::file_stem(s.app, when, pid);
    let dump_name = format!("{stem}.dmp");
    let dump = if write_dump(&s.dir.join(&dump_name), info) { dump_name } else { String::new() };
    let report = Report {
        app: s.app.to_string(),
        version: env!("CARGO_PKG_VERSION").to_string(),
        role: s.role.clone(),
        when,
        kind,
        message,
        location,
        thread,
        backtrace,
        dump,
    };
    let path = s.dir.join(format!("{stem}.json"));
    let ok = std::fs::write(&path, report.to_json()).is_ok();
    prune(&s.dir, crash::KEEP);
    (s.log)(&if ok {
        format!("crash report: {}", path.display())
    } else {
        format!("crash report could not be written to {}", s.dir.display())
    });
}

fn write_dump(path: &Path, info: Option<*const EXCEPTION_POINTERS>) -> bool {
    use std::os::windows::io::AsRawHandle;
    let Ok(file) = std::fs::File::create(path) else { return false };
    let ok = unsafe {
        let ex = info.map(|i| MINIDUMP_EXCEPTION_INFORMATION {
            ThreadId: GetCurrentThreadId(),
            ExceptionPointers: i as *mut _,
            ClientPointers: false.into(),
        });
        let kind = MiniDumpWithThreadInfo | MiniDumpWithUnloadedModules | MiniDumpWithIndirectlyReferencedMemory;
        let h = HANDLE(file.as_raw_handle());
        MiniDumpWriteDump(GetCurrentProcess(), GetCurrentProcessId(), h, kind, ex.as_ref().map(|e| e as *const _), None, None).is_ok()
    };
    drop(file);
    if !ok {
        let _ = std::fs::remove_file(path);
    }
    ok
}

/// Report another process that stopped answering (the supervisor's child):
/// a minidump of it, taken before it is ended, and a report of kind
/// [`Kind::Hang`] beside it, as for a crash. Returns the report's path.
pub fn report_hang(app: &str, role: &str, process: HANDLE, pid: u32, secs: u64) -> Option<PathBuf> {
    use std::os::windows::io::AsRawHandle;
    let dir = crash_dir();
    let _ = std::fs::create_dir_all(&dir);
    let when = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0);
    let stem = crash::file_stem(app, when, pid);
    let dump_path = dir.join(format!("{stem}.dmp"));
    let dumped = std::fs::File::create(&dump_path)
        .map(|file| {
            let kind = MiniDumpWithThreadInfo | MiniDumpWithUnloadedModules | MiniDumpWithIndirectlyReferencedMemory;
            let ok = unsafe { MiniDumpWriteDump(process, pid, HANDLE(file.as_raw_handle()), kind, None, None, None).is_ok() };
            drop(file);
            if !ok {
                let _ = std::fs::remove_file(&dump_path);
            }
            ok
        })
        .unwrap_or(false);
    let report = Report {
        app: app.to_string(),
        version: env!("CARGO_PKG_VERSION").to_string(),
        role: role.to_string(),
        when,
        kind: Kind::Hang { secs },
        message: format!("not responding for {secs} s"),
        location: String::new(),
        thread: "UI".into(),
        backtrace: String::new(),
        dump: if dumped { format!("{stem}.dmp") } else { String::new() },
    };
    let path = dir.join(format!("{stem}.json"));
    let ok = std::fs::write(&path, report.to_json()).is_ok();
    prune(&dir, crash::KEEP);
    ok.then_some(path)
}

/// Keeps the newest `keep` crashes in `dir`.
pub fn prune(dir: &Path, keep: usize) {
    let files: Vec<(String, u64)> = std::fs::read_dir(dir)
        .map(|rd| {
            rd.flatten()
                .filter_map(|e| {
                    let t = e.metadata().ok()?.modified().ok()?.duration_since(std::time::UNIX_EPOCH).ok()?.as_secs();
                    Some((e.file_name().to_string_lossy().into_owned(), t))
                })
                .collect()
        })
        .unwrap_or_default();
    for name in crash::to_prune(&files, keep) {
        let _ = std::fs::remove_file(dir.join(name));
    }
}

/// The crashes in `dir`, newest first.
pub fn list(dir: &Path) -> Vec<(PathBuf, Report)> {
    let mut out: Vec<(PathBuf, Report)> = std::fs::read_dir(dir)
        .map(|rd| {
            rd.flatten()
                .filter(|e| e.path().extension().is_some_and(|x| x == "json"))
                .filter_map(|e| {
                    let r = Report::from_json(&std::fs::read_to_string(e.path()).ok()?)?;
                    Some((e.path(), r))
                })
                .collect()
        })
        .unwrap_or_default();
    out.sort_by(|a, b| b.1.when.cmp(&a.1.when).then_with(|| b.0.cmp(&a.0)));
    out
}

/// Removes every crash report and dump in `dir`.
pub fn clear(dir: &Path) {
    if let Ok(rd) = std::fs::read_dir(dir) {
        for e in rd.flatten() {
            if e.path().extension().is_some_and(|x| x == "json" || x == "dmp") {
                let _ = std::fs::remove_file(e.path());
            }
        }
    }
}

/// `--crash-test panic|exception`: crashes on purpose, to check that the
/// crash is caught (only with `WEX_CRASH_TEST=1` set, so a stray argument
/// can't take a program down). Returns if it is not allowed.
pub fn crash_test(how: &str) {
    if std::env::var(crash::TEST_ENV).ok().as_deref() != Some("1") {
        return;
    }
    if how == "panic" {
        panic!("crash test: a panic on purpose");
    }
    // An access violation, raised as Windows would raise it.
    unsafe { RaiseException(0xC000_0005, 0, None) };
}
