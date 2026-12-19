//! Reading the system, and acting on it. A sampling thread reads every
//! process and device each tick and hands the window a [`Tick`].

pub mod perf;
pub mod procs;
pub mod services;
pub mod startup;
pub mod users;

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Instant;

use windows::core::PCWSTR;
use windows::Win32::Foundation::{CloseHandle, HANDLE, HWND, LPARAM, WPARAM};
use windows::Win32::Security::{GetTokenInformation, TokenElevation, TOKEN_ELEVATION, TOKEN_QUERY};
use windows::Win32::System::Registry::*;
use windows::Win32::System::Threading::*;
use windows::Win32::UI::Shell::{
    SHObjectProperties, ShellExecuteExW, ShellExecuteW, SEE_MASK_NOCLOSEPROCESS, SHELLEXECUTEINFOW, SHOP_FILEPATH,
};
use windows::Win32::UI::WindowsAndMessaging::{PostMessageW, SW_SHOWNORMAL, WM_APP};

use wex_core::taskmgr::{ProcSample, ProcStat, Sample};

pub fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

pub fn from_wide(buf: &[u16]) -> String {
    let end = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
    String::from_utf16_lossy(&buf[..end])
}

pub fn expand_env(s: &str) -> String {
    wex_win::util::expand_env(s)
}

pub fn logical_processors() -> usize {
    (unsafe { GetActiveProcessorCount(0xFFFF) } as usize).max(1)
}

fn reg_raw(root: HKEY, path: &str, name: &str, flags: REG_ROUTINE_FLAGS) -> Option<(REG_VALUE_TYPE, Vec<u8>)> {
    let (p, n) = (wide(path), wide(name));
    unsafe {
        let mut len = 0u32;
        let mut ty = REG_VALUE_TYPE::default();
        if RegGetValueW(root, PCWSTR(p.as_ptr()), PCWSTR(n.as_ptr()), flags, Some(&mut ty), None, Some(&mut len)).is_err() {
            return None;
        }
        let mut buf = vec![0u8; len as usize + 2];
        len = buf.len() as u32;
        RegGetValueW(root, PCWSTR(p.as_ptr()), PCWSTR(n.as_ptr()), flags, Some(&mut ty), Some(buf.as_mut_ptr() as *mut _), Some(&mut len))
            .ok()
            .ok()?;
        buf.truncate(len as usize);
        Some((ty, buf))
    }
}

pub fn reg_string(root: HKEY, path: &str, name: &str) -> Option<String> {
    let (_, b) = reg_raw(root, path, name, RRF_RT_REG_SZ | RRF_RT_REG_EXPAND_SZ | RRF_NOEXPAND)?;
    let w: Vec<u16> = b.chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).collect();
    Some(from_wide(&w))
}

pub fn reg_u32(root: HKEY, path: &str, name: &str) -> Option<u32> {
    let (_, b) = reg_raw(root, path, name, RRF_RT_REG_DWORD)?;
    (b.len() >= 4).then(|| u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
}

pub fn reg_binary(root: HKEY, path: &str, name: &str) -> Option<Vec<u8>> {
    reg_raw(root, path, name, RRF_RT_REG_BINARY | RRF_SUBKEY_WOW6464KEY).map(|(_, b)| b)
}

/// A key's string values, (name, value), in order.
pub fn reg_values(root: HKEY, path: &str, view: REG_SAM_FLAGS) -> Vec<(String, String)> {
    let p = wide(path);
    let mut out = Vec::new();
    unsafe {
        let mut key = HKEY::default();
        if RegOpenKeyExW(root, PCWSTR(p.as_ptr()), None, KEY_READ | view, &mut key).is_err() {
            return out;
        }
        for i in 0.. {
            let mut name = [0u16; 512];
            let mut nl = name.len() as u32;
            let mut ty = 0u32;
            let mut data = vec![0u8; 8192];
            let mut dl = data.len() as u32;
            let r = RegEnumValueW(
                key,
                i,
                Some(windows::core::PWSTR(name.as_mut_ptr())),
                &mut nl,
                None,
                Some(&mut ty),
                Some(data.as_mut_ptr()),
                Some(&mut dl),
            );
            if r.is_err() {
                break;
            }
            if ty != REG_SZ.0 && ty != REG_EXPAND_SZ.0 {
                continue;
            }
            let w: Vec<u16> = data[..dl as usize].chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).collect();
            out.push((String::from_utf16_lossy(&name[..nl as usize]), from_wide(&w)));
        }
        let _ = RegCloseKey(key);
    }
    out
}

pub fn is_elevated() -> bool {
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

/// The system folder's parent ("C:\Windows").
pub fn system_root() -> String {
    std::env::var("SystemRoot").unwrap_or_else(|_| r"C:\Windows".into())
}

// ---- Actions ----

/// Why something could not be done to a process.
pub fn describe(e: &windows::core::Error) -> String {
    let m = e.message();
    if m.trim().is_empty() {
        format!("{:?}", e.code())
    } else {
        m.trim().to_string()
    }
}

pub fn access_denied(e: &windows::core::Error) -> bool {
    e.code() == windows::Win32::Foundation::ERROR_ACCESS_DENIED.to_hresult()
}

pub fn end_process(pid: u32) -> windows::core::Result<()> {
    let h = procs::open(pid, PROCESS_TERMINATE)?;
    unsafe { TerminateProcess(h.0, 1) }
}

/// End `pid` and everything it started (children first).
pub fn end_tree(pid: u32, all: &[ProcSample]) -> windows::core::Result<()> {
    let mut order = Vec::new();
    collect_tree(pid, all, &mut order, 0);
    let mut first_err = None;
    for p in order.into_iter().rev() {
        if let Err(e) = end_process(p) {
            if p == pid {
                first_err = Some(e);
            }
        }
    }
    first_err.map_or(Ok(()), Err)
}

fn collect_tree(pid: u32, all: &[ProcSample], out: &mut Vec<u32>, depth: usize) {
    if depth > 32 || out.contains(&pid) {
        return;
    }
    out.push(pid);
    let created = all.iter().find(|p| p.pid == pid).map(|p| p.created).unwrap_or(0);
    for c in all.iter().filter(|c| c.ppid == pid && c.pid != pid && c.created >= created) {
        collect_tree(c.pid, all, out, depth + 1);
    }
}

pub fn set_priority(pid: u32, class: PROCESS_CREATION_FLAGS) -> windows::core::Result<()> {
    let h = procs::open(pid, PROCESS_SET_INFORMATION)?;
    unsafe { SetPriorityClass(h.0, class) }
}

/// (the process's mask, the system's).
pub fn affinity(pid: u32) -> Option<(usize, usize)> {
    let h = procs::open(pid, PROCESS_QUERY_LIMITED_INFORMATION).ok()?;
    let (mut p, mut s) = (0usize, 0usize);
    unsafe { GetProcessAffinityMask(h.0, &mut p, &mut s).ok()? };
    Some((p, s))
}

pub fn set_affinity(pid: u32, mask: usize) -> windows::core::Result<()> {
    let h = procs::open(pid, PROCESS_SET_INFORMATION)?;
    unsafe { SetProcessAffinityMask(h.0, mask) }
}

/// Show a file in its folder.
pub fn open_location(path: &str) {
    let dir = std::path::Path::new(path).parent().map(|p| p.display().to_string()).unwrap_or_default();
    if dir.is_empty() {
        return;
    }
    let (op, d) = (wide("open"), wide(&dir));
    unsafe {
        ShellExecuteW(None, PCWSTR(op.as_ptr()), PCWSTR(d.as_ptr()), PCWSTR::null(), PCWSTR::null(), SW_SHOWNORMAL);
    }
}

pub fn properties(hwnd: HWND, path: &str) {
    let p = wide(path);
    unsafe {
        let _ = SHObjectProperties(Some(hwnd), SHOP_FILEPATH, PCWSTR(p.as_ptr()), PCWSTR::null());
    }
}

/// Start a program, a document or a URL (as an administrator with `admin`).
pub fn run(hwnd: HWND, what: &str, admin: bool) -> Result<(), String> {
    let what = what.trim();
    if what.is_empty() {
        return Err("Type the name of a program, folder, document or website.".into());
    }
    let (file, args) = split_command(what);
    let verb = wide(if admin { "runas" } else { "open" });
    let f = wide(&file);
    let a = wide(&args);
    let mut info = SHELLEXECUTEINFOW {
        cbSize: std::mem::size_of::<SHELLEXECUTEINFOW>() as u32,
        fMask: SEE_MASK_NOCLOSEPROCESS,
        hwnd,
        lpVerb: PCWSTR(verb.as_ptr()),
        lpFile: PCWSTR(f.as_ptr()),
        lpParameters: if args.is_empty() { PCWSTR::null() } else { PCWSTR(a.as_ptr()) },
        nShow: SW_SHOWNORMAL.0,
        ..Default::default()
    };
    unsafe {
        ShellExecuteExW(&mut info).map_err(|e| describe(&e))?;
        if !info.hProcess.is_invalid() {
            let _ = CloseHandle(info.hProcess);
        }
    }
    Ok(())
}

/// "program args" from a typed command, keeping a quoted program whole.
pub fn split_command(s: &str) -> (String, String) {
    let s = s.trim();
    if let Some(rest) = s.strip_prefix('"') {
        if let Some((prog, args)) = rest.split_once('"') {
            return (prog.to_string(), args.trim().to_string());
        }
    }
    // A path with spaces that exists as typed is a program on its own.
    if std::path::Path::new(s).exists() {
        return (s.to_string(), String::new());
    }
    match s.split_once(char::is_whitespace) {
        Some((p, a)) => (p.to_string(), a.trim().to_string()),
        None => (s.to_string(), String::new()),
    }
}

/// Start this program again as an administrator (on `page`); true when it
/// did (the caller then closes).
pub fn restart_elevated(hwnd: HWND, page: &str) -> bool {
    let Ok(exe) = std::env::current_exe() else { return false };
    let (verb, file, args) = (wide("runas"), wide(&exe.display().to_string()), wide(&format!("--page {page} --elevated-restart")));
    let mut info = SHELLEXECUTEINFOW {
        cbSize: std::mem::size_of::<SHELLEXECUTEINFOW>() as u32,
        hwnd,
        lpVerb: PCWSTR(verb.as_ptr()),
        lpFile: PCWSTR(file.as_ptr()),
        lpParameters: PCWSTR(args.as_ptr()),
        nShow: SW_SHOWNORMAL.0,
        ..Default::default()
    };
    unsafe { ShellExecuteExW(&mut info).is_ok() }
}

/// Restart wexplorer: its supervisor starts the shell again when the shell
/// process ends; without one, start it again here.
pub fn restart_shell(all: &[ProcSample]) -> Result<(), String> {
    let is_wex = |p: &ProcSample| p.name.eq_ignore_ascii_case("wexplorer.exe");
    let shells: Vec<&ProcSample> =
        all.iter().filter(|p| is_wex(p) && all.iter().all(|q| !(q.pid == p.ppid && is_wex(q) && q.created <= p.created))).collect();
    // The supervised shell is a wexplorer started by a wexplorer.
    let children: Vec<&ProcSample> =
        all.iter().filter(|p| is_wex(p) && all.iter().any(|q| q.pid == p.ppid && is_wex(q) && q.created <= p.created)).collect();
    if let Some(c) = children.first() {
        return end_process(c.pid).map_err(|e| describe(&e));
    }
    let Some(s) = shells.first() else { return Err("wexplorer is not running.".into()) };
    let path = procs::image_path(s.pid);
    end_process(s.pid).map_err(|e| describe(&e))?;
    if let Some(p) = path {
        std::thread::sleep(std::time::Duration::from_millis(400));
        std::process::Command::new(p).spawn().map_err(|e| e.to_string())?;
    }
    Ok(())
}

// ---- Sampling ----

/// What the window learns about a process (read once per process).
#[derive(Debug, Clone, Default)]
pub struct ProcInfo {
    pub path: String,
    pub description: String,
    pub company: String,
    pub user: String,
    pub arch: String,
}

/// A window an app shows, as plain data (windows are not Send).
#[derive(Debug, Clone, Default)]
pub struct AppWin {
    pub hwnd: isize,
    pub title: String,
    pub hung: bool,
}

/// Everything read in one tick.
#[derive(Debug, Clone, Default)]
pub struct Tick {
    pub sample: Sample,
    pub stats: Vec<ProcStat>,
    pub info: HashMap<(u32, u64), ProcInfo>,
    pub windows: HashMap<u32, AppWin>,
    pub cpu: f32,
    pub cores: Vec<f32>,
    /// The processor's speed now (MHz).
    pub mhz: u32,
    pub mem: perf::MemInfo,
    pub disks: Vec<perf::DiskInfo>,
    pub nets: Vec<perf::NetInfo>,
    pub gpus: Vec<perf::GpuInfo>,
    pub services: Vec<services::Service>,
    pub sessions: Vec<(u32, String, String)>,
    pub uptime: u64,
    /// How long reading took (milliseconds).
    pub cost_ms: f64,
}

/// Posted to the window when a tick is ready.
pub const WM_TICK: u32 = WM_APP + 1;

/// The sampling thread's controls.
pub struct Sampler {
    pub latest: Arc<Mutex<Option<Tick>>>,
    pub interval_ms: Arc<AtomicU32>,
    pub stop: Arc<AtomicBool>,
    /// Read now, whatever the interval (after an action).
    pub kick: Arc<AtomicBool>,
}

impl Sampler {
    pub fn start(hwnd: HWND, interval_ms: Option<u32>) -> Sampler {
        let s = Sampler {
            latest: Arc::new(Mutex::new(None)),
            interval_ms: Arc::new(AtomicU32::new(interval_ms.unwrap_or(0))),
            stop: Arc::new(AtomicBool::new(false)),
            kick: Arc::new(AtomicBool::new(true)),
        };
        let (latest, interval, stop, kick) = (s.latest.clone(), s.interval_ms.clone(), s.stop.clone(), s.kick.clone());
        let target = hwnd.0 as isize;
        std::thread::spawn(move || {
            let _com = unsafe { windows::Win32::System::Com::CoInitializeEx(None, windows::Win32::System::Com::COINIT_MULTITHREADED) };
            let started = Instant::now();
            let mut counters = perf::Counters::new();
            let mut cache = services::ConfigCache::default();
            let mut info: HashMap<(u32, u64), ProcInfo> = HashMap::new();
            let mut prev: Option<Sample> = None;
            let mut prev_cores: Vec<(u64, u64, u64)> = Vec::new();
            let mut prev_total: Option<(u64, u64, u64)> = None;
            let base_mhz = perf::cpu_info().base_mhz;
            let mut last = Instant::now() - std::time::Duration::from_secs(60);
            while !stop.load(Ordering::Relaxed) {
                let every = interval.load(Ordering::Relaxed);
                let due = (every > 0 && last.elapsed().as_millis() as u32 >= every) || kick.swap(false, Ordering::Relaxed);
                if !due {
                    std::thread::sleep(std::time::Duration::from_millis(25));
                    continue;
                }
                last = Instant::now();
                let t0 = Instant::now();
                counters.collect();
                let procs_now = procs::snapshot();
                let cores_now = procs::processor_times();
                let sample = Sample { at: started.elapsed().as_secs_f64(), procs: procs_now, cpus: logical_processors() };
                let mut stats = wex_core::taskmgr::rates(prev.as_ref(), &sample);
                let (gpus, gpu_by_pid) = counters.gpus();
                for s in &mut stats {
                    s.gpu = gpu_by_pid.get(&s.p.pid).copied().unwrap_or(0.0);
                }
                let total = cores_now.iter().fold((0, 0, 0), |a, c| (a.0 + c.0, a.1 + c.1, a.2 + c.2));
                let cpu = prev_total.map(|p| wex_core::taskmgr::cpu_busy(p, total)).unwrap_or(0.0);
                let cores: Vec<f32> = cores_now
                    .iter()
                    .enumerate()
                    .map(|(i, c)| prev_cores.get(i).map(|p| wex_core::taskmgr::cpu_busy(*p, *c)).unwrap_or(0.0))
                    .collect();
                prev_total = Some(total);
                prev_cores = cores_now;
                // What is new since last time.
                let live: std::collections::HashSet<(u32, u64)> = sample.procs.iter().map(|p| (p.pid, p.created)).collect();
                info.retain(|k, _| live.contains(k));
                for p in &sample.procs {
                    info.entry((p.pid, p.created)).or_insert_with(|| {
                        let path = procs::image_path(p.pid).unwrap_or_default();
                        let (description, company) = if path.is_empty() { Default::default() } else { procs::version_strings(&path) };
                        ProcInfo {
                            user: procs::user_of(p.pid).unwrap_or_default(),
                            arch: procs::arch_of(p.pid),
                            path,
                            description,
                            company,
                        }
                    });
                }
                let windows = procs::app_windows()
                    .into_iter()
                    .map(|(pid, w)| (pid, AppWin { hwnd: w.hwnd.0 as isize, title: w.title, hung: w.hung }))
                    .collect();
                let mhz = counters.cpu_speed().map(|k| (k * base_mhz as f64) as u32).unwrap_or(base_mhz);
                let tick = Tick {
                    stats,
                    info: info.clone(),
                    windows,
                    cpu,
                    cores,
                    mhz,
                    mem: perf::memory(),
                    disks: counters.disks(),
                    nets: counters.nets(),
                    gpus,
                    services: services::list(&mut cache),
                    sessions: users::sessions(),
                    uptime: perf::uptime_secs(),
                    cost_ms: t0.elapsed().as_secs_f64() * 1000.0,
                    sample: sample.clone(),
                };
                prev = Some(sample);
                if let Ok(mut l) = latest.lock() {
                    *l = Some(tick);
                }
                unsafe {
                    let _ = PostMessageW(Some(HWND(target as *mut _)), WM_TICK, WPARAM(0), LPARAM(0));
                }
            }
        });
        s
    }

    pub fn set_interval(&self, ms: Option<u32>) {
        self.interval_ms.store(ms.unwrap_or(0), Ordering::Relaxed);
    }

    pub fn now(&self) {
        self.kick.store(true, Ordering::Relaxed);
    }

    pub fn take(&self) -> Option<Tick> {
        self.latest.lock().ok()?.take()
    }
}

impl Drop for Sampler {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
    }
}
