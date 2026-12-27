//! The engine's HTTP over WinHTTP: the system's proxy and certificates,
//! redirects followed, a body read as it comes.

use windows::core::{HSTRING, PCWSTR};
use windows::Win32::Networking::WinHttp::*;

use crate::engine::{Body, Head, Req, Transport};

struct Handle(*mut core::ffi::c_void);

// WinHTTP handles may be used from any thread (one at a time).
unsafe impl Send for Handle {}
unsafe impl Sync for Handle {}

impl Drop for Handle {
    fn drop(&mut self) {
        if !self.0.is_null() {
            unsafe {
                let _ = WinHttpCloseHandle(self.0);
            }
        }
    }
}

pub struct WinHttp {
    session: Handle,
}

impl WinHttp {
    pub fn new() -> Result<Self, String> {
        unsafe {
            let s =
                Handle(WinHttpOpen(&HSTRING::from("wexplorer"), WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY, PCWSTR::null(), PCWSTR::null(), 0));
            if s.0.is_null() {
                return Err(format!("WinHttpOpen: {}", windows::core::Error::from_thread()));
            }
            // Resolve, connect, send, and a long wait for each piece of the
            // answer (a slow server mid-file).
            let _ = WinHttpSetTimeouts(s.0, 15_000, 15_000, 30_000, 60_000);
            Ok(WinHttp { session: s })
        }
    }
}

/// Split an address into (https, host, port, path and query).
fn split(url: &str) -> Option<(bool, String, u16, String)> {
    let (scheme, rest) = url.split_once("://")?;
    let secure = match scheme.to_ascii_lowercase().as_str() {
        "https" => true,
        "http" => false,
        _ => return None,
    };
    let end = rest.find(['/', '?', '#']).unwrap_or(rest.len());
    let (auth, tail) = rest.split_at(end);
    let auth = auth.rsplit('@').next().unwrap_or(auth);
    let (host, port) = if let Some(h) = auth.strip_prefix('[') {
        let (h, after) = h.split_once(']')?;
        (h.to_owned(), after.strip_prefix(':').and_then(|p| p.parse().ok()))
    } else {
        match auth.rsplit_once(':') {
            Some((h, p)) if p.bytes().all(|b| b.is_ascii_digit()) && !p.is_empty() => (h.to_owned(), p.parse().ok()),
            _ => (auth.to_owned(), None),
        }
    };
    if host.is_empty() {
        return None;
    }
    let path = tail.split('#').next().unwrap_or("");
    let path = if path.is_empty() || path.starts_with('?') { format!("/{path}") } else { path.to_owned() };
    Some((secure, host, port.unwrap_or(if secure { 443 } else { 80 }), path))
}

fn header(req: *mut core::ffi::c_void, what: u32) -> Option<String> {
    unsafe {
        let mut size = 0u32;
        let _ = WinHttpQueryHeaders(req, what, PCWSTR::null(), None, &mut size, std::ptr::null_mut());
        if size == 0 {
            return None;
        }
        let mut buf = vec![0u16; (size as usize).div_ceil(2) + 1];
        WinHttpQueryHeaders(req, what, PCWSTR::null(), Some(buf.as_mut_ptr() as *mut _), &mut size, std::ptr::null_mut()).ok()?;
        let n = (size as usize / 2).min(buf.len());
        Some(String::from_utf16_lossy(&buf[..n]).trim().to_owned())
    }
}

fn final_url(req: *mut core::ffi::c_void) -> String {
    unsafe {
        let mut size = 0u32;
        let _ = WinHttpQueryOption(req, WINHTTP_OPTION_URL, None, &mut size);
        if size == 0 {
            return String::new();
        }
        let mut buf = vec![0u16; (size as usize).div_ceil(2) + 1];
        if WinHttpQueryOption(req, WINHTTP_OPTION_URL, Some(buf.as_mut_ptr() as *mut _), &mut size).is_err() {
            return String::new();
        }
        let n = (size as usize / 2).min(buf.len());
        String::from_utf16_lossy(&buf[..n]).trim_end_matches('\0').to_owned()
    }
}

struct WinBody {
    // The request goes before the connection it was made on.
    req: Handle,
    _conn: Handle,
}

impl Body for WinBody {
    fn read(&mut self, buf: &mut [u8]) -> Result<usize, String> {
        let mut n = 0u32;
        unsafe { WinHttpReadData(self.req.0, buf.as_mut_ptr() as *mut _, buf.len() as u32, &mut n) }.map_err(|e| e.message())?;
        Ok(n as usize)
    }
}

impl Transport for WinHttp {
    fn open(&self, r: &Req) -> Result<(Head, Box<dyn Body>), String> {
        let (secure, host, port, path) = split(&r.url).ok_or_else(|| format!("not a web address: {}", r.url))?;
        unsafe {
            let conn = Handle(WinHttpConnect(self.session.0, &HSTRING::from(host.as_str()), port, 0));
            if conn.0.is_null() {
                return Err(format!("couldn't reach {host}: {}", windows::core::Error::from_thread().message()));
            }
            let req = Handle(WinHttpOpenRequest(
                conn.0,
                &HSTRING::from("GET"),
                &HSTRING::from(path.as_str()),
                PCWSTR::null(),
                PCWSTR::null(),
                std::ptr::null(),
                if secure { WINHTTP_FLAG_SECURE } else { WINHTTP_OPEN_REQUEST_FLAGS(0) },
            ));
            if req.0.is_null() {
                return Err(format!("request: {}", windows::core::Error::from_thread().message()));
            }
            let mut head = String::from("Accept: */*\r\nAccept-Encoding: identity\r\n");
            match r.range {
                Some((a, Some(b))) => head.push_str(&format!("Range: bytes={a}-{b}\r\n")),
                Some((a, None)) => head.push_str(&format!("Range: bytes={a}-\r\n")),
                None => {}
            }
            let clean = |s: &str| s.replace(['\r', '\n'], " ");
            if !r.referrer.is_empty() {
                head.push_str(&format!("Referer: {}\r\n", clean(&r.referrer)));
            }
            if !r.user_agent.is_empty() {
                head.push_str(&format!("User-Agent: {}\r\n", clean(&r.user_agent)));
            }
            if !r.cookies.is_empty() {
                head.push_str(&format!("Cookie: {}\r\n", clean(&r.cookies)));
            }
            let head: Vec<u16> = head.encode_utf16().collect();
            WinHttpSendRequest(req.0, Some(&head[..]), None, 0, 0, 0).map_err(|e| format!("couldn't reach {host}: {}", e.message()))?;
            WinHttpReceiveResponse(req.0, std::ptr::null_mut()).map_err(|e| format!("no answer from {host}: {}", e.message()))?;
            let status = header(req.0, WINHTTP_QUERY_STATUS_CODE).and_then(|s| s.parse().ok()).unwrap_or(0);
            let h = Head {
                status,
                final_url: final_url(req.0),
                // As text: a number header is 32 bits, files can be larger.
                content_length: header(req.0, WINHTTP_QUERY_CONTENT_LENGTH).and_then(|s| s.parse().ok()),
                content_range: header(req.0, WINHTTP_QUERY_CONTENT_RANGE),
                etag: header(req.0, WINHTTP_QUERY_ETAG).unwrap_or_default(),
                last_modified: header(req.0, WINHTTP_QUERY_LAST_MODIFIED).unwrap_or_default(),
                disposition: header(req.0, WINHTTP_QUERY_CONTENT_DISPOSITION),
                mime: header(req.0, WINHTTP_QUERY_CONTENT_TYPE).unwrap_or_default(),
            };
            Ok((h, Box::new(WinBody { req, _conn: conn })))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::split;

    #[test]
    fn addresses() {
        assert_eq!(split("https://example.com"), Some((true, "example.com".into(), 443, "/".into())));
        assert_eq!(split("HTTP://u:p@example.com:8080/a/b?x=1#f"), Some((false, "example.com".into(), 8080, "/a/b?x=1".into())));
        assert_eq!(split("http://[::1]:9000/x"), Some((false, "::1".into(), 9000, "/x".into())));
        assert_eq!(split("https://example.com?q"), Some((true, "example.com".into(), 443, "/?q".into())));
        assert_eq!(split("ftp://example.com/"), None);
    }
}
