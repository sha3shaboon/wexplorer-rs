//! HTTPS GETs through WinHTTP (the system's proxy settings), for the
//! weather and the update check. The user agent is the plain program
//! name: nothing about the user or the PC goes with a request.

use windows::core::{HSTRING, PCWSTR};
use windows::Win32::Networking::WinHttp::*;

struct Handle(*mut core::ffi::c_void);

impl Drop for Handle {
    fn drop(&mut self) {
        if !self.0.is_null() {
            unsafe {
                let _ = WinHttpCloseHandle(self.0);
            }
        }
    }
}

/// GET https://host/path with `headers` ("Name: value" lines), giving the
/// body to `sink` as it arrives. Returns the HTTP status; a body over
/// `max` bytes fails. Redirects (to another https host) are followed.
pub fn get_with(
    host: &str,
    path: &str,
    headers: &str,
    max: u64,
    timeout_ms: i32,
    sink: &mut dyn FnMut(&[u8]) -> Result<(), String>,
) -> Result<u32, String> {
    unsafe {
        let session = WinHttpOpen(&HSTRING::from("wexplorer"), WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY, PCWSTR::null(), PCWSTR::null(), 0);
        if session.is_null() {
            return Err(format!("WinHttpOpen: {}", windows::core::Error::from_thread()));
        }
        let session = Handle(session);
        let _ = WinHttpSetTimeouts(session.0, timeout_ms, timeout_ms, timeout_ms, timeout_ms.max(10_000));
        let conn = Handle(WinHttpConnect(session.0, &HSTRING::from(host), INTERNET_DEFAULT_HTTPS_PORT, 0));
        if conn.0.is_null() {
            return Err(format!("connect to {host}: {}", windows::core::Error::from_thread()));
        }
        let req = Handle(WinHttpOpenRequest(
            conn.0,
            &HSTRING::from("GET"),
            &HSTRING::from(path),
            PCWSTR::null(),
            PCWSTR::null(),
            std::ptr::null(),
            WINHTTP_FLAG_SECURE,
        ));
        if req.0.is_null() {
            return Err(format!("request: {}", windows::core::Error::from_thread()));
        }
        let h: Vec<u16> = headers.encode_utf16().collect();
        let extra = (!h.is_empty()).then_some(h.as_slice());
        WinHttpSendRequest(req.0, extra, None, 0, 0, 0).map_err(|e| format!("send to {host}: {e}"))?;
        WinHttpReceiveResponse(req.0, std::ptr::null_mut()).map_err(|e| format!("answer from {host}: {e}"))?;
        let mut status: u32 = 0;
        let mut size = std::mem::size_of::<u32>() as u32;
        let _ = WinHttpQueryHeaders(
            req.0,
            WINHTTP_QUERY_STATUS_CODE | WINHTTP_QUERY_FLAG_NUMBER,
            PCWSTR::null(),
            Some(&mut status as *mut u32 as *mut _),
            &mut size,
            std::ptr::null_mut(),
        );
        let mut got: u64 = 0;
        let mut buf = vec![0u8; 64 * 1024];
        loop {
            let mut avail = 0u32;
            WinHttpQueryDataAvailable(req.0, &mut avail).map_err(|e| format!("read: {e}"))?;
            if avail == 0 {
                break;
            }
            let want = (avail as usize).min(buf.len());
            let mut read = 0u32;
            WinHttpReadData(req.0, buf.as_mut_ptr() as *mut _, want as u32, &mut read).map_err(|e| format!("read: {e}"))?;
            got += read as u64;
            if got > max {
                return Err("answer too large".into());
            }
            sink(&buf[..read as usize])?;
        }
        Ok(status)
    }
}

/// GET https://host/path; the body as text (status 200 only).
pub fn get(host: &str, path: &str, headers: &str) -> Result<String, String> {
    let mut body = Vec::new();
    let status = get_with(host, path, headers, 4 << 20, 8000, &mut |b| {
        body.extend_from_slice(b);
        Ok(())
    })?;
    if status != 200 {
        return Err(format!("{host} answered {status}"));
    }
    Ok(String::from_utf8_lossy(&body).into_owned())
}
