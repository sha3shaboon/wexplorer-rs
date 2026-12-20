//! The search pipe: one thread per connected client, one line of JSON in,
//! one line out.
//!
//! Every result is looked at as the asking user before it is sent: the
//! service impersonates the client and asks for the file's attributes, which
//! works only if that user may list the folder it is in or read the file's
//! attributes itself. What the user cannot see is left out without a trace:
//! not counted, not mentioned. A file that is gone by now is left out too.

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

use windows::core::PCWSTR;
use windows::Win32::Foundation::*;
use windows::Win32::Security::Authorization::{ConvertStringSecurityDescriptorToSecurityDescriptorW, SDDL_REVISION_1};
use windows::Win32::Security::{RevertToSelf, PSECURITY_DESCRIPTOR, SECURITY_ATTRIBUTES};
use windows::Win32::Storage::FileSystem::*;
use windows::Win32::System::Pipes::*;
use windows::Win32::System::Threading::*;
use windows::Win32::System::IO::*;

use wex_core::findex::proto::{self, HitOut, Request, Response};
use wex_core::findex::query;
use wex_win::search::{read_line, write_all};
use wex_win::util::wide;

use crate::shared::{log, Shared, Stop};

/// Clients served at once; more wait for a free one.
const MAX_CLIENTS: usize = 16;
/// Results looked at for one answer, at most.
const MAX_CHECKS: usize = 2000;

static ACTIVE: AtomicUsize = AtomicUsize::new(0);

/// Run the pipe until `stop`. `sddl` says who may connect.
pub fn serve(name: &str, sddl: &str, shared: Arc<Shared>, stop: Arc<Stop>) -> Result<(), String> {
    let n = wide(name);
    let s = wide(sddl);
    let mut sd = PSECURITY_DESCRIPTOR::default();
    unsafe { ConvertStringSecurityDescriptorToSecurityDescriptorW(PCWSTR(s.as_ptr()), SDDL_REVISION_1, &mut sd, None) }
        .map_err(|e| format!("pipe security: {}", e.message()))?;
    let sa = SECURITY_ATTRIBUTES {
        nLength: std::mem::size_of::<SECURITY_ATTRIBUTES>() as u32,
        lpSecurityDescriptor: sd.0,
        bInheritHandle: false.into(),
    };
    let mut first = true;
    let result = loop {
        if stop.is_set() {
            break Ok(());
        }
        let mut flags = PIPE_ACCESS_DUPLEX | FILE_FLAG_OVERLAPPED;
        if first {
            // Nobody else may have made this pipe before us.
            flags |= FILE_FLAG_FIRST_PIPE_INSTANCE;
        }
        let h = unsafe {
            CreateNamedPipeW(
                PCWSTR(n.as_ptr()),
                flags,
                PIPE_TYPE_BYTE | PIPE_READMODE_BYTE | PIPE_WAIT | PIPE_REJECT_REMOTE_CLIENTS,
                PIPE_UNLIMITED_INSTANCES,
                64 * 1024,
                64 * 1024,
                0,
                Some(&sa),
            )
        };
        if h.is_invalid() {
            let e = windows::core::Error::from_thread();
            if first {
                break Err(format!("cannot make {name}: {}", e.message()));
            }
            log(&format!("cannot make another {name}: {}", e.message()));
            stop.wait(Duration::from_millis(500));
            continue;
        }
        first = false;
        if !accept(h, &stop) {
            unsafe {
                let _ = CloseHandle(h);
            }
            continue;
        }
        // At most MAX_CLIENTS at once: the next waits for a free one.
        while ACTIVE.load(Ordering::Acquire) >= MAX_CLIENTS {
            if stop.wait(Duration::from_millis(50)) {
                break;
            }
        }
        ACTIVE.fetch_add(1, Ordering::AcqRel);
        let (shared, raw) = (shared.clone(), h.0 as isize);
        let spawned = std::thread::Builder::new().name("client".into()).spawn(move || {
            let h = HANDLE(raw as *mut _);
            client(h, &shared);
            unsafe {
                let _ = FlushFileBuffers(h);
                let _ = DisconnectNamedPipe(h);
                let _ = CloseHandle(h);
            }
            ACTIVE.fetch_sub(1, Ordering::AcqRel);
        });
        if spawned.is_err() {
            ACTIVE.fetch_sub(1, Ordering::AcqRel);
            unsafe {
                let _ = CloseHandle(h);
            }
        }
    };
    unsafe {
        let _ = LocalFree(Some(HLOCAL(sd.0)));
    }
    result
}

/// Wait for a client on `h`, or for `stop`.
fn accept(h: HANDLE, stop: &Stop) -> bool {
    let Ok(ev) = (unsafe { CreateEventW(None, true, false, PCWSTR::null()) }) else { return false };
    let ev = wex_win::search::Owned(ev);
    let mut ov = OVERLAPPED { hEvent: ev.0, ..Default::default() };
    match unsafe { ConnectNamedPipe(h, Some(&mut ov)) } {
        Ok(()) => true,
        Err(e) if e.code() == ERROR_PIPE_CONNECTED.to_hresult() => true,
        Err(e) if e.code() == ERROR_IO_PENDING.to_hresult() => {
            let w = unsafe { WaitForMultipleObjects(&[ev.0, stop.event], false, INFINITE) };
            if w == WAIT_OBJECT_0 {
                let mut n = 0;
                unsafe { GetOverlappedResult(h, &ov, &mut n, false) }.is_ok()
            } else {
                unsafe {
                    let _ = CancelIoEx(h, Some(&ov));
                    let mut n = 0;
                    let _ = GetOverlappedResult(h, &ov, &mut n, true);
                }
                false
            }
        }
        Err(_) => false,
    }
}

fn client(h: HANDLE, shared: &Shared) {
    for _ in 0..10_000 {
        let Ok(line) = read_line(h, proto::MAX_REQUEST, Duration::from_secs(60)) else { return };
        let answer = match Request::from_line(&line) {
            Some(req) => answer(h, &req, shared),
            None => Response { error: Some("not a request".into()), mode: shared.mode.into(), ..Default::default() },
        };
        if write_all(h, answer.to_line().as_bytes(), Duration::from_secs(10)).is_err() {
            return;
        }
    }
}

/// Acting as the pipe's client until dropped.
struct AsClient;

impl AsClient {
    fn new(h: HANDLE) -> Option<AsClient> {
        unsafe { ImpersonateNamedPipeClient(h) }.ok().map(|_| AsClient)
    }
}

impl Drop for AsClient {
    fn drop(&mut self) {
        if unsafe { RevertToSelf() }.is_err() {
            // Never go on as someone else.
            log("cannot stop impersonating; exiting");
            std::process::exit(1);
        }
    }
}

/// `\\?\` in front of a long path.
fn long(path: &str) -> Vec<u16> {
    if path.len() >= 240 && !path.starts_with(r"\\") {
        wide(&format!(r"\\?\{path}"))
    } else {
        wide(path)
    }
}

enum Look {
    Seen {
        dir: bool,
        size: u64,
        modified: u64,
    },
    /// Not there any more, or not the asking user's to see: the same to them.
    Not,
}

fn look(path: &str) -> Look {
    let p = long(path);
    let mut data = WIN32_FILE_ATTRIBUTE_DATA::default();
    match unsafe { GetFileAttributesExW(PCWSTR(p.as_ptr()), GetFileExInfoStandard, &mut data as *mut _ as *mut _) } {
        Ok(()) => Look::Seen {
            dir: data.dwFileAttributes & FILE_ATTRIBUTE_DIRECTORY.0 != 0,
            size: (data.nFileSizeHigh as u64) << 32 | data.nFileSizeLow as u64,
            modified: (data.ftLastWriteTime.dwHighDateTime as u64) << 32 | data.ftLastWriteTime.dwLowDateTime as u64,
        },
        Err(_) => Look::Not,
    }
}

fn answer(h: HANDLE, req: &Request, shared: &Shared) -> Response {
    let t0 = Instant::now();
    let q = query::parse(&req.q);
    let mut out = Response { mode: shared.mode.into(), ready: shared.is_ready(), ..Default::default() };
    let candidates: Vec<String> = {
        let ix = shared.index.read().unwrap_or_else(|e| e.into_inner());
        out.entries = ix.len();
        out.covers =
            ix.volumes().iter().map(|v| if v.prefix.ends_with(':') { format!("{}\\", v.prefix) } else { v.prefix.clone() }).collect();
        if q.is_empty() {
            return out;
        }
        let scope = match &req.scope {
            Some(s) => match ix.resolve(s) {
                Some(id) => Some(id),
                // Not in the index: nothing to say about it.
                None => return out,
            },
            None => None,
        };
        let found = ix.search(&q, scope, (req.limit * 4).clamp(200, MAX_CHECKS));
        out.more = found.total > found.hits.len();
        found.hits.iter().filter_map(|hit| ix.path(hit.id)).collect()
    };
    let _as = if shared.impersonate {
        match AsClient::new(h) {
            Some(a) => Some(a),
            None => {
                out.error = Some("cannot act as the asking user".into());
                out.more = false;
                return out;
            }
        }
    } else {
        None
    };
    for path in candidates {
        if let Look::Seen { dir, size, modified } = look(&path) {
            if out.hits.len() >= req.limit {
                // One more that would be shown: say there are more, and stop.
                out.more = true;
                break;
            }
            out.total += 1;
            out.hits.push(HitOut { path, dir, size: if dir { 0 } else { size }, modified });
        }
    }
    out.ms = t0.elapsed().as_secs_f64() * 1000.0;
    out
}
