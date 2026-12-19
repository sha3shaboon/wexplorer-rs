//! Every process with its numbers, in one system call, and what can be
//! learned about each (its path, description, publisher, user, windows).

use std::collections::HashMap;

use windows::core::{PCWSTR, PWSTR};
use windows::Win32::Foundation::{CloseHandle, HANDLE, HWND, LPARAM};
use windows::Win32::Security::{GetTokenInformation, LookupAccountSidW, TokenUser, SID_NAME_USE, TOKEN_QUERY, TOKEN_USER};
use windows::Win32::Storage::FileSystem::{GetFileVersionInfoSizeW, GetFileVersionInfoW, VerQueryValueW};
use windows::Win32::System::SystemInformation::IMAGE_FILE_MACHINE;
use windows::Win32::System::Threading::*;
use windows::Win32::UI::WindowsAndMessaging::*;

use wex_core::taskmgr::ProcSample;

use super::wide;

#[link(name = "ntdll")]
unsafe extern "system" {
    fn NtQuerySystemInformation(class: u32, info: *mut core::ffi::c_void, len: u32, ret: *mut u32) -> i32;
}

const SYSTEM_PROCESS_INFORMATION_CLASS: u32 = 5;
const SYSTEM_PROCESSOR_PERFORMANCE_INFORMATION_CLASS: u32 = 8;
const STATUS_INFO_LENGTH_MISMATCH: i32 = 0xC000_0004_u32 as i32;

#[repr(C)]
struct UnicodeString {
    length: u16,
    max: u16,
    buffer: *const u16,
}

/// The full `SYSTEM_PROCESS_INFORMATION` (winternl.h hides most of it).
#[repr(C)]
struct SysProc {
    next: u32,
    threads: u32,
    private_ws: i64,
    hard_faults: u32,
    threads_high: u32,
    cycles: u64,
    create_time: i64,
    user_time: i64,
    kernel_time: i64,
    image: UnicodeString,
    base_priority: i32,
    pid: usize,
    ppid: usize,
    handles: u32,
    session: u32,
    key: usize,
    peak_virtual: usize,
    virtual_size: usize,
    page_faults: u32,
    peak_ws: usize,
    ws: usize,
    peak_paged: usize,
    paged: usize,
    peak_nonpaged: usize,
    nonpaged: usize,
    pagefile: usize,
    peak_pagefile: usize,
    private_pages: usize,
    read_ops: i64,
    write_ops: i64,
    other_ops: i64,
    read_bytes: i64,
    write_bytes: i64,
    other_bytes: i64,
}

#[repr(C)]
struct SysThread {
    kernel_time: i64,
    user_time: i64,
    create_time: i64,
    wait_time: u32,
    start: usize,
    client_pid: usize,
    client_tid: usize,
    priority: i32,
    base_priority: i32,
    switches: u32,
    state: u32,
    wait_reason: u32,
}

const THREAD_WAITING: u32 = 5;
const WAIT_SUSPENDED: u32 = 5;

/// Ask the kernel for a variable-size table, growing the buffer until it fits.
fn query(class: u32, start: usize) -> Vec<u64> {
    let mut buf: Vec<u64> = vec![0; start / 8];
    for _ in 0..8 {
        let mut ret = 0u32;
        let st = unsafe { NtQuerySystemInformation(class, buf.as_mut_ptr() as *mut _, (buf.len() * 8) as u32, &mut ret) };
        if st == STATUS_INFO_LENGTH_MISMATCH {
            let want = (ret as usize).max(buf.len() * 8) * 5 / 4;
            buf = vec![0; want / 8 + 1];
            continue;
        }
        if st < 0 {
            buf.clear();
        }
        return buf;
    }
    Vec::new()
}

/// Every process now.
pub fn snapshot() -> Vec<ProcSample> {
    let buf = query(SYSTEM_PROCESS_INFORMATION_CLASS, 512 * 1024);
    let mut out = Vec::with_capacity(400);
    if buf.is_empty() {
        return out;
    }
    let base = buf.as_ptr() as *const u8;
    let mut off = 0usize;
    loop {
        let p = unsafe { &*(base.add(off) as *const SysProc) };
        let name = if p.pid == 0 {
            "System Idle Process".to_string()
        } else if p.image.buffer.is_null() {
            String::new()
        } else {
            let s = unsafe { std::slice::from_raw_parts(p.image.buffer, p.image.length as usize / 2) };
            String::from_utf16_lossy(s)
        };
        let threads =
            unsafe { std::slice::from_raw_parts(base.add(off + std::mem::size_of::<SysProc>()) as *const SysThread, p.threads as usize) };
        let suspended = !threads.is_empty() && threads.iter().all(|t| t.state == THREAD_WAITING && t.wait_reason == WAIT_SUSPENDED);
        if p.pid != 0 {
            out.push(ProcSample {
                pid: p.pid as u32,
                ppid: p.ppid as u32,
                name,
                session: p.session,
                threads: p.threads,
                handles: p.handles,
                cpu_time: (p.kernel_time + p.user_time).max(0) as u64,
                private_ws: p.private_ws.max(0) as u64,
                working_set: p.ws as u64,
                commit: p.private_pages as u64,
                io_bytes: (p.read_bytes + p.write_bytes + p.other_bytes).max(0) as u64,
                created: p.create_time.max(0) as u64,
                suspended,
            });
        }
        if p.next == 0 {
            break;
        }
        off += p.next as usize;
        if off >= buf.len() * 8 {
            break;
        }
    }
    out
}

/// Each logical processor's (idle, kernel, user) times, kernel counting idle.
pub fn processor_times() -> Vec<(u64, u64, u64)> {
    let buf = query(SYSTEM_PROCESSOR_PERFORMANCE_INFORMATION_CLASS, 48 * 256);
    // 48 bytes each: idle, kernel, user, dpc, interrupt (i64), count (u32), pad.
    let n = super::logical_processors().min(buf.len() * 8 / 48);
    (0..n)
        .map(|i| {
            let w = &buf[i * 6..i * 6 + 3];
            (w[0], w[1], w[2])
        })
        .collect()
}

/// A process handle that closes itself.
pub struct Proc(pub HANDLE);

impl Drop for Proc {
    fn drop(&mut self) {
        unsafe {
            let _ = CloseHandle(self.0);
        }
    }
}

pub fn open(pid: u32, access: PROCESS_ACCESS_RIGHTS) -> windows::core::Result<Proc> {
    unsafe { OpenProcess(access, false, pid).map(Proc) }
}

/// The full path of a process's program.
pub fn image_path(pid: u32) -> Option<String> {
    let h = open(pid, PROCESS_QUERY_LIMITED_INFORMATION).ok()?;
    let mut buf = [0u16; 1024];
    let mut n = buf.len() as u32;
    unsafe { QueryFullProcessImageNameW(h.0, PROCESS_NAME_WIN32, PWSTR(buf.as_mut_ptr()), &mut n).ok()? };
    Some(String::from_utf16_lossy(&buf[..n as usize]))
}

/// A program's description and company, from its version resource.
pub fn version_strings(path: &str) -> (String, String) {
    let w = wide(path);
    unsafe {
        let size = GetFileVersionInfoSizeW(PCWSTR(w.as_ptr()), None);
        if size == 0 {
            return Default::default();
        }
        let mut data = vec![0u8; size as usize];
        if GetFileVersionInfoW(PCWSTR(w.as_ptr()), None, size, data.as_mut_ptr() as *mut _).is_err() {
            return Default::default();
        }
        let mut langs = Vec::new();
        let mut p: *mut core::ffi::c_void = std::ptr::null_mut();
        let mut len = 0u32;
        let tr = wide(r"\VarFileInfo\Translation");
        if VerQueryValueW(data.as_ptr() as *const _, PCWSTR(tr.as_ptr()), &mut p, &mut len).as_bool() && len >= 4 {
            let pairs = std::slice::from_raw_parts(p as *const u16, len as usize / 2);
            for c in pairs.chunks(2) {
                langs.push(format!("{:04x}{:04x}", c[0], c[1]));
            }
        }
        langs.extend(["040904b0".to_string(), "040904e4".to_string(), "04090000".to_string()]);
        let get = |name: &str| -> String {
            for l in &langs {
                let key = wide(&format!(r"\StringFileInfo\{l}\{name}"));
                let mut p: *mut core::ffi::c_void = std::ptr::null_mut();
                let mut len = 0u32;
                if VerQueryValueW(data.as_ptr() as *const _, PCWSTR(key.as_ptr()), &mut p, &mut len).as_bool() && len > 1 {
                    let s = std::slice::from_raw_parts(p as *const u16, len as usize);
                    let end = s.iter().position(|&c| c == 0).unwrap_or(s.len());
                    let v = String::from_utf16_lossy(&s[..end]).trim().to_string();
                    if !v.is_empty() {
                        return v;
                    }
                }
            }
            String::new()
        };
        (get("FileDescription"), get("CompanyName"))
    }
}

/// The account a process runs as ("SYSTEM", "LOCAL SERVICE", the user).
pub fn user_of(pid: u32) -> Option<String> {
    let h = open(pid, PROCESS_QUERY_LIMITED_INFORMATION).ok()?;
    unsafe {
        let mut token = HANDLE::default();
        OpenProcessToken(h.0, TOKEN_QUERY, &mut token).ok()?;
        let token = Proc(token);
        let mut buf = [0u8; 256];
        let mut len = 0u32;
        GetTokenInformation(token.0, TokenUser, Some(buf.as_mut_ptr() as *mut _), buf.len() as u32, &mut len).ok()?;
        let tu = &*(buf.as_ptr() as *const TOKEN_USER);
        let mut name = [0u16; 128];
        let mut domain = [0u16; 128];
        let (mut nl, mut dl) = (name.len() as u32, domain.len() as u32);
        let mut use_ = SID_NAME_USE::default();
        LookupAccountSidW(
            PCWSTR::null(),
            tu.User.Sid,
            Some(PWSTR(name.as_mut_ptr())),
            &mut nl,
            Some(PWSTR(domain.as_mut_ptr())),
            &mut dl,
            &mut use_,
        )
        .ok()?;
        Some(String::from_utf16_lossy(&name[..nl as usize]))
    }
}

/// "x64", "x86", "ARM64".
pub fn arch_of(pid: u32) -> String {
    let Ok(h) = open(pid, PROCESS_QUERY_LIMITED_INFORMATION) else { return String::new() };
    let mut process = IMAGE_FILE_MACHINE::default();
    let mut native = IMAGE_FILE_MACHINE::default();
    if unsafe { IsWow64Process2(h.0, &mut process, Some(&mut native)) }.is_err() {
        return String::new();
    }
    // A process that is not WOW64 runs as the machine does.
    let m = if process.0 == 0 { native.0 } else { process.0 };
    match m {
        0x014c => "x86",
        0x8664 => "x64",
        0xAA64 => "ARM64",
        0x01c4 => "ARM",
        _ => "",
    }
    .to_string()
}

/// "Realtime", "High", "Above normal", "Normal", "Below normal", "Low".
pub fn priority_of(pid: u32) -> Option<PROCESS_CREATION_FLAGS> {
    let h = open(pid, PROCESS_QUERY_LIMITED_INFORMATION).ok()?;
    let c = unsafe { GetPriorityClass(h.0) };
    (c != 0).then_some(PROCESS_CREATION_FLAGS(c))
}

pub const PRIORITIES: [(PROCESS_CREATION_FLAGS, &str); 6] = [
    (REALTIME_PRIORITY_CLASS, "Realtime"),
    (HIGH_PRIORITY_CLASS, "High"),
    (ABOVE_NORMAL_PRIORITY_CLASS, "Above normal"),
    (NORMAL_PRIORITY_CLASS, "Normal"),
    (BELOW_NORMAL_PRIORITY_CLASS, "Below normal"),
    (IDLE_PRIORITY_CLASS, "Low"),
];

/// A window an app shows on the taskbar.
#[derive(Debug, Clone)]
pub struct AppWindow {
    pub hwnd: HWND,
    pub title: String,
    pub hung: bool,
}

/// The windows on the taskbar, by the process that draws them (a Store
/// app's frame belongs to ApplicationFrameHost, its content to the app).
pub fn app_windows() -> HashMap<u32, AppWindow> {
    let mut found: Vec<HWND> = Vec::new();
    unsafe extern "system" fn each(h: HWND, lp: LPARAM) -> windows::core::BOOL {
        let v = unsafe { &mut *(lp.0 as *mut Vec<HWND>) };
        v.push(h);
        true.into()
    }
    unsafe {
        let _ = EnumWindows(Some(each), LPARAM(&mut found as *mut _ as isize));
    }
    let mut out = HashMap::new();
    for h in found {
        unsafe {
            if !IsWindowVisible(h).as_bool() || GetWindow(h, GW_OWNER).is_ok_and(|o| !o.is_invalid()) {
                continue;
            }
            let ex = GetWindowLongW(h, GWL_EXSTYLE) as u32;
            if ex & WS_EX_TOOLWINDOW.0 != 0 && ex & WS_EX_APPWINDOW.0 == 0 {
                continue;
            }
            if wex_win::backdrop::is_cloaked(h) {
                continue;
            }
            let mut t = [0u16; 256];
            let n = GetWindowTextW(h, &mut t);
            if n <= 0 {
                continue;
            }
            let title = String::from_utf16_lossy(&t[..n as usize]);
            let mut pid = 0u32;
            GetWindowThreadProcessId(h, Some(&mut pid));
            let mut cls = [0u16; 64];
            let cn = GetClassNameW(h, &mut cls);
            let class = String::from_utf16_lossy(&cls[..cn.max(0) as usize]);
            if class == "ApplicationFrameWindow" {
                // The app inside the frame.
                let core = FindWindowExW(Some(h), None, windows::core::w!("Windows.UI.Core.CoreWindow"), PCWSTR::null());
                if let Ok(c) = core {
                    let mut cp = 0u32;
                    GetWindowThreadProcessId(c, Some(&mut cp));
                    if cp != 0 {
                        pid = cp;
                    }
                }
            }
            if class == "Progman" || class == "WorkerW" || class == "Shell_TrayWnd" {
                continue;
            }
            let hung = IsHungAppWindow(h).as_bool();
            out.entry(pid).or_insert(AppWindow { hwnd: h, title, hung });
        }
    }
    out
}

/// Bring a window to the front (restoring it if minimized).
pub fn switch_to(hwnd: HWND) {
    unsafe {
        if IsIconic(hwnd).as_bool() {
            let _ = ShowWindow(hwnd, SW_RESTORE);
        }
        let _ = SetForegroundWindow(hwnd);
    }
}
