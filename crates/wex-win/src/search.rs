//! Asking the file search index, and the pipe plumbing its server shares.
//!
//! The machine-wide service is asked first; the per-user indexer when there
//! is no service. Before a word is sent, the process at the other end is
//! checked: the service's pipe must be served by the process the Service
//! Control Manager says runs the service, and the per-user pipe by a process
//! of the same user, so nobody else can sit on the name and answer.

use std::time::{Duration, Instant};

use windows::core::{PCWSTR, PWSTR};
use windows::Win32::Foundation::*;
use windows::Win32::Security::Authorization::ConvertSidToStringSidW;
use windows::Win32::Security::{GetTokenInformation, TokenUser, TOKEN_QUERY, TOKEN_USER};
use windows::Win32::Storage::FileSystem::*;
use windows::Win32::System::Pipes::{GetNamedPipeServerProcessId, WaitNamedPipeW};
use windows::Win32::System::Threading::*;
use windows::Win32::System::IO::*;

use wex_core::findex::proto::{self, Request, Response};

use crate::util::wide;

/// A handle closed when dropped.
pub struct Owned(pub HANDLE);

impl Drop for Owned {
    fn drop(&mut self) {
        if !self.0.is_invalid() {
            unsafe {
                let _ = CloseHandle(self.0);
            }
        }
    }
}

fn ms_left(deadline: Instant) -> u32 {
    deadline.saturating_duration_since(Instant::now()).as_millis().min(u32::MAX as u128) as u32
}

/// Wait for an overlapped call on `h` to finish by `deadline`, or cancel it.
fn finish(h: HANDLE, ov: &OVERLAPPED, started: windows::core::Result<()>, deadline: Instant) -> Result<u32, String> {
    if let Err(e) = started {
        if e.code() != ERROR_IO_PENDING.to_hresult() {
            return Err(e.message());
        }
        if unsafe { WaitForSingleObject(ov.hEvent, ms_left(deadline)) } != WAIT_OBJECT_0 {
            unsafe {
                let _ = CancelIoEx(h, Some(ov));
                let mut n = 0;
                let _ = GetOverlappedResult(h, ov, &mut n, true);
            }
            return Err("timed out".into());
        }
    }
    let mut n = 0u32;
    match unsafe { GetOverlappedResult(h, ov, &mut n, false) } {
        Ok(()) => Ok(n),
        Err(e) if e.code() == ERROR_MORE_DATA.to_hresult() => Ok(n),
        Err(e) => Err(e.message()),
    }
}

fn event() -> Result<Owned, String> {
    unsafe { CreateEventW(None, true, false, PCWSTR::null()) }.map(Owned).map_err(|e| e.message())
}

/// Read one line (without its `\n`) from an overlapped pipe handle.
pub fn read_line(h: HANDLE, max: usize, timeout: Duration) -> Result<String, String> {
    let deadline = Instant::now() + timeout;
    let ev = event()?;
    let mut buf = Vec::new();
    let mut chunk = vec![0u8; 64 * 1024];
    loop {
        let mut ov = OVERLAPPED { hEvent: ev.0, ..Default::default() };
        let started = unsafe { ReadFile(h, Some(&mut chunk), None, Some(&mut ov)) };
        let n = finish(h, &ov, started, deadline)? as usize;
        if n == 0 {
            return Err("the other end closed the pipe".into());
        }
        buf.extend_from_slice(&chunk[..n]);
        if let Some(end) = buf.iter().position(|&b| b == b'\n') {
            buf.truncate(end);
            return String::from_utf8(buf).map_err(|_| "not UTF-8".into());
        }
        if buf.len() > max {
            return Err("line too long".into());
        }
    }
}

/// Write all of `bytes` to an overlapped pipe handle.
pub fn write_all(h: HANDLE, bytes: &[u8], timeout: Duration) -> Result<(), String> {
    let deadline = Instant::now() + timeout;
    let ev = event()?;
    let mut at = 0;
    while at < bytes.len() {
        let mut ov = OVERLAPPED { hEvent: ev.0, ..Default::default() };
        let started = unsafe { WriteFile(h, Some(&bytes[at..]), None, Some(&mut ov)) };
        let n = finish(h, &ov, started, deadline)? as usize;
        if n == 0 {
            return Err("nothing written".into());
        }
        at += n;
    }
    Ok(())
}

/// The SID of a token's user ("S-1-5-21-...").
pub fn token_sid(token: HANDLE) -> Option<String> {
    let mut len = 0u32;
    let _ = unsafe { GetTokenInformation(token, TokenUser, None, 0, &mut len) };
    if len == 0 {
        return None;
    }
    let mut buf = vec![0u64; (len as usize).div_ceil(8)];
    unsafe { GetTokenInformation(token, TokenUser, Some(buf.as_mut_ptr() as *mut _), len, &mut len) }.ok()?;
    let user = unsafe { &*(buf.as_ptr() as *const TOKEN_USER) };
    let mut s = PWSTR::null();
    unsafe { ConvertSidToStringSidW(user.User.Sid, &mut s) }.ok()?;
    let out = unsafe { s.to_string() }.ok();
    unsafe {
        let _ = LocalFree(Some(HLOCAL(s.0 as *mut _)));
    }
    out
}

/// The user this process runs as.
pub fn user_sid() -> Option<String> {
    process_sid(unsafe { GetCurrentProcessId() })
}

/// The user a process runs as.
pub fn process_sid(pid: u32) -> Option<String> {
    let p = Owned(unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) }.ok()?);
    let mut token = HANDLE::default();
    unsafe { OpenProcessToken(p.0, TOKEN_QUERY, &mut token) }.ok()?;
    let token = Owned(token);
    token_sid(token.0)
}

fn connect(name: &str) -> Result<Owned, String> {
    let n = wide(name);
    for attempt in 0..3 {
        // Impersonation, so the service can look at files as the asking user.
        let h = unsafe {
            CreateFileW(
                PCWSTR(n.as_ptr()),
                (GENERIC_READ | GENERIC_WRITE).0,
                FILE_SHARE_NONE,
                None,
                OPEN_EXISTING,
                FILE_FLAG_OVERLAPPED | SECURITY_SQOS_PRESENT | SECURITY_IMPERSONATION,
                None,
            )
        };
        match h {
            Ok(h) => return Ok(Owned(h)),
            Err(e) if e.code() == ERROR_PIPE_BUSY.to_hresult() && attempt < 2 => unsafe {
                let _ = WaitNamedPipeW(PCWSTR(n.as_ptr()), 500);
            },
            Err(e) => return Err(e.message()),
        }
    }
    Err("busy".into())
}

fn server_pid(h: &Owned) -> Option<u32> {
    let mut pid = 0;
    unsafe { GetNamedPipeServerProcessId(h.0, &mut pid) }.ok()?;
    Some(pid)
}

/// Where an answer can come from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Source {
    Service,
    User,
}

/// Connect to the service, or else this user's indexer, checking who serves it.
fn open_index() -> Result<(Owned, Source), String> {
    if let Some(pid) = crate::service::process_id(proto::SERVICE_NAME) {
        if let Ok(h) = connect(proto::SERVICE_PIPE) {
            if server_pid(&h) == Some(pid) {
                return Ok((h, Source::Service));
            }
            return Err("the search pipe is not served by the search service".into());
        }
    }
    let me = user_sid().ok_or("no user")?;
    let h = connect(&proto::user_pipe(&me)).map_err(|e| format!("no search index: {e}"))?;
    let pid = server_pid(&h).ok_or("no server process")?;
    if process_sid(pid).as_deref() != Some(me.as_str()) {
        return Err("the search pipe is served by another user".into());
    }
    Ok((h, Source::User))
}

/// Ask the index.
pub fn query(req: &Request, timeout: Duration) -> Result<Response, String> {
    let (h, _) = open_index()?;
    write_all(h.0, req.to_line().as_bytes(), timeout)?;
    let line = read_line(h.0, 16 * 1024 * 1024, timeout)?;
    Response::from_line(&line).ok_or_else(|| "not an answer".into())
}

/// Which index would answer, if any.
pub fn available() -> Option<Source> {
    open_index().ok().map(|(_, s)| s)
}
