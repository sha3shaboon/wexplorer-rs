//! The pipe wexplorer's lock screen sends the password through: one
//! connection at a time, LocalSystem only, overlapped so that it stops
//! as soon as Windows lets the provider go.

use std::time::{Duration, Instant};

use windows::core::PCWSTR;
use windows::Win32::Foundation::{
    CloseHandle, LocalFree, ERROR_IO_PENDING, ERROR_PIPE_CONNECTED, HANDLE, HLOCAL, WAIT_OBJECT_0, WAIT_TIMEOUT,
};
use windows::Win32::Security::Authorization::{ConvertStringSecurityDescriptorToSecurityDescriptorW, SDDL_REVISION_1};
use windows::Win32::Security::{PSECURITY_DESCRIPTOR, SECURITY_ATTRIBUTES};
use windows::Win32::Storage::FileSystem::{
    FlushFileBuffers, ReadFile, WriteFile, FILE_FLAG_FIRST_PIPE_INSTANCE, FILE_FLAG_OVERLAPPED, PIPE_ACCESS_DUPLEX,
};
use windows::Win32::System::Pipes::{
    ConnectNamedPipe, CreateNamedPipeW, DisconnectNamedPipe, PIPE_READMODE_BYTE, PIPE_REJECT_REMOTE_CLIENTS, PIPE_TYPE_BYTE, PIPE_WAIT,
};
use windows::Win32::System::Threading::{CreateEventW, WaitForMultipleObjects, WaitForSingleObject, INFINITE};
use windows::Win32::System::IO::{CancelIoEx, GetOverlappedResult, OVERLAPPED};

/// Only LocalSystem may open it (and the protection is not inherited).
const SDDL: &str = "D:P(A;;GA;;;SY)";

/// The longest message accepted.
pub const MESSAGE_MAX: usize = 16 * 1024;

pub fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

/// A handle closed when it goes.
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

// SAFETY: a kernel handle may be used from any thread.
unsafe impl Send for Owned {}
unsafe impl Sync for Owned {}

/// One end of a connected pipe.
pub struct Conn(pub Owned);

impl Conn {
    /// Read exactly `buf.len()` bytes, within `timeout`, unless `stop` is set.
    pub fn read_exact(&self, buf: &mut [u8], timeout: Duration, stop: HANDLE) -> bool {
        let end = Instant::now() + timeout;
        let mut got = 0;
        while got < buf.len() {
            let left = end.saturating_duration_since(Instant::now());
            match self.io(&mut buf[got..], false, left, stop) {
                Some(n) if n > 0 => got += n,
                _ => return false,
            }
        }
        true
    }

    pub fn write_all(&self, buf: &[u8], timeout: Duration, stop: HANDLE) -> bool {
        let mut copy = buf.to_vec();
        let end = Instant::now() + timeout;
        let mut sent = 0;
        let ok = loop {
            if sent >= copy.len() {
                break true;
            }
            let left = end.saturating_duration_since(Instant::now());
            match self.io(&mut copy[sent..], true, left, stop) {
                Some(n) if n > 0 => sent += n,
                _ => break false,
            }
        };
        wex_core::lock::wipe_bytes(&mut copy);
        ok
    }

    fn io(&self, buf: &mut [u8], write: bool, timeout: Duration, stop: HANDLE) -> Option<usize> {
        let ev = Owned(unsafe { CreateEventW(None, true, false, PCWSTR::null()) }.ok()?);
        let mut ov = OVERLAPPED { hEvent: ev.0, ..Default::default() };
        let h = (self.0).0;
        let r = unsafe {
            if write {
                WriteFile(h, Some(buf), None, Some(&mut ov))
            } else {
                ReadFile(h, Some(buf), None, Some(&mut ov))
            }
        };
        match r {
            Ok(()) => {}
            Err(e) if e.code() == ERROR_IO_PENDING.to_hresult() => {
                let ms = timeout.as_millis().min(u32::MAX as u128) as u32;
                let w = unsafe { WaitForMultipleObjects(&[ev.0, stop], false, ms) };
                if w != WAIT_OBJECT_0 {
                    unsafe {
                        let _ = CancelIoEx(h, Some(&ov));
                        let mut n = 0;
                        let _ = GetOverlappedResult(h, &ov, &mut n, true);
                    }
                    return None;
                }
            }
            Err(_) => return None,
        }
        let mut n = 0;
        unsafe { GetOverlappedResult(h, &ov, &mut n, false) }.ok()?;
        Some(n as usize)
    }

    /// Read one message: its length (4 bytes), then that many bytes.
    pub fn read_message(&self, timeout: Duration, stop: HANDLE) -> Option<Vec<u8>> {
        let mut len = [0u8; 4];
        if !self.read_exact(&mut len, timeout, stop) {
            return None;
        }
        let n = u32::from_le_bytes(len) as usize;
        if n == 0 || n > MESSAGE_MAX {
            return None;
        }
        let mut buf = vec![0u8; n];
        if self.read_exact(&mut buf, timeout, stop) {
            Some(buf)
        } else {
            wex_core::lock::wipe_bytes(&mut buf);
            None
        }
    }
}

impl Drop for Conn {
    fn drop(&mut self) {
        unsafe {
            let _ = FlushFileBuffers((self.0).0);
            let _ = DisconnectNamedPipe((self.0).0);
        }
    }
}

/// The listening end of the pipe.
pub struct Listener {
    name: Vec<u16>,
    sd: PSECURITY_DESCRIPTOR,
    first: bool,
}

// SAFETY: the security descriptor is only read, by this listener's thread.
unsafe impl Send for Listener {}

impl Listener {
    pub fn new(name: &str) -> Option<Listener> {
        let s = wide(SDDL);
        let mut sd = PSECURITY_DESCRIPTOR::default();
        unsafe { ConvertStringSecurityDescriptorToSecurityDescriptorW(PCWSTR(s.as_ptr()), SDDL_REVISION_1, &mut sd, None) }.ok()?;
        Some(Listener { name: wide(name), sd, first: true })
    }

    /// Wait for the next connection, or for `stop` (None). Errors wait a
    /// moment first, so a pipe someone else holds is not spun on.
    pub fn accept(&mut self, stop: HANDLE) -> Option<Conn> {
        let sa = SECURITY_ATTRIBUTES {
            nLength: std::mem::size_of::<SECURITY_ATTRIBUTES>() as u32,
            lpSecurityDescriptor: self.sd.0,
            bInheritHandle: false.into(),
        };
        loop {
            let mut flags = PIPE_ACCESS_DUPLEX | FILE_FLAG_OVERLAPPED;
            if self.first {
                // Nobody else may have made this pipe before us.
                flags |= FILE_FLAG_FIRST_PIPE_INSTANCE;
            }
            let h = unsafe {
                CreateNamedPipeW(
                    PCWSTR(self.name.as_ptr()),
                    flags,
                    PIPE_TYPE_BYTE | PIPE_READMODE_BYTE | PIPE_WAIT | PIPE_REJECT_REMOTE_CLIENTS,
                    1,
                    4096,
                    4096,
                    0,
                    Some(&sa),
                )
            };
            if h.is_invalid() {
                crate::provider::log("the pipe is not available yet");
                if unsafe { WaitForSingleObject(stop, 1000) } != WAIT_TIMEOUT {
                    return None;
                }
                continue;
            }
            self.first = false;
            let h = Owned(h);
            let Ok(ev) = (unsafe { CreateEventW(None, true, false, PCWSTR::null()) }) else { return None };
            let ev = Owned(ev);
            let mut ov = OVERLAPPED { hEvent: ev.0, ..Default::default() };
            let connected = match unsafe { ConnectNamedPipe(h.0, Some(&mut ov)) } {
                Ok(()) => true,
                Err(e) if e.code() == ERROR_PIPE_CONNECTED.to_hresult() => true,
                Err(e) if e.code() == ERROR_IO_PENDING.to_hresult() => {
                    let w = unsafe { WaitForMultipleObjects(&[ev.0, stop], false, INFINITE) };
                    if w == WAIT_OBJECT_0 {
                        let mut n = 0;
                        unsafe { GetOverlappedResult(h.0, &ov, &mut n, false) }.is_ok()
                    } else {
                        unsafe {
                            let _ = CancelIoEx(h.0, Some(&ov));
                            let mut n = 0;
                            let _ = GetOverlappedResult(h.0, &ov, &mut n, true);
                        }
                        return None;
                    }
                }
                Err(_) => false,
            };
            if connected {
                return Some(Conn(h));
            }
        }
    }
}

impl Drop for Listener {
    fn drop(&mut self) {
        unsafe {
            let _ = LocalFree(Some(HLOCAL(self.sd.0)));
        }
    }
}
