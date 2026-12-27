//! The network side of the online pages: HTTP through WinHTTP (the system's
//! proxy and certificates), the accounts file (encrypted for the Windows
//! user with DPAPI), and signing in through the browser (OAuth with PKCE,
//! the answer caught on a loopback port).

use std::io::{Read, Write};
use std::net::TcpListener;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use wex_core::i18n::{tr, tr_fmt};

use windows::core::{HSTRING, PCWSTR};
use windows::Win32::Foundation::{LocalFree, HLOCAL};
use windows::Win32::Networking::WinHttp::*;
use windows::Win32::Security::Cryptography::{
    BCryptGenRandom, CryptProtectData, CryptUnprotectData, BCRYPT_USE_SYSTEM_PREFERRED_RNG, CRYPT_INTEGER_BLOB,
};
use windows::Win32::UI::Shell::ShellExecuteW;
use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;

use wex_core::media::oauth::{self, Account, Accounts, Callback, Provider, Tokens};

/// What the server answered.
pub struct Response {
    pub status: u32,
    pub body: Vec<u8>,
}

impl Response {
    pub fn text(&self) -> String {
        String::from_utf8_lossy(&self.body).into_owned()
    }
    pub fn ok(&self) -> bool {
        (200..300).contains(&self.status)
    }
}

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

/// Where a body goes: kept in memory, or written to a file as it comes
/// (with `progress(done, total)`; total is 0 when unknown).
pub enum Sink<'a> {
    Memory,
    File(&'a Path, &'a dyn Fn(u64, u64)),
}

/// One HTTP request. Redirects are followed.
pub fn request(method: &str, url: &str, headers: &[(&str, String)], body: &[u8], sink: Sink) -> Result<Response, String> {
    let (secure, host, port, path) = oauth::split_url(url).ok_or_else(|| format!("not a web address: {url}"))?;
    unsafe {
        let session =
            Handle(WinHttpOpen(&HSTRING::from("wexplorer"), WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY, PCWSTR::null(), PCWSTR::null(), 0));
        if session.0.is_null() {
            return Err(format!("WinHttpOpen: {}", windows::core::Error::from_thread()));
        }
        let _ = WinHttpSetTimeouts(session.0, 10000, 10000, 20000, 30000);
        let conn = Handle(WinHttpConnect(session.0, &HSTRING::from(host.as_str()), port, 0));
        if conn.0.is_null() {
            return Err(format!("connect to {host}: {}", windows::core::Error::from_thread()));
        }
        let req = Handle(WinHttpOpenRequest(
            conn.0,
            &HSTRING::from(method),
            &HSTRING::from(path.as_str()),
            PCWSTR::null(),
            PCWSTR::null(),
            std::ptr::null(),
            if secure { WINHTTP_FLAG_SECURE } else { WINHTTP_OPEN_REQUEST_FLAGS(0) },
        ));
        if req.0.is_null() {
            return Err(format!("request: {}", windows::core::Error::from_thread()));
        }
        let mut head = String::new();
        for (k, v) in headers {
            head.push_str(&format!("{k}: {v}\r\n"));
        }
        let head: Vec<u16> = head.encode_utf16().collect();
        let opt = (!body.is_empty()).then_some(body.as_ptr() as *const core::ffi::c_void);
        WinHttpSendRequest(req.0, (!head.is_empty()).then_some(&head[..]), opt, body.len() as u32, body.len() as u32, 0)
            .map_err(|e| format!("send to {host}: {e}"))?;
        WinHttpReceiveResponse(req.0, std::ptr::null_mut()).map_err(|e| format!("answer from {host}: {e}"))?;
        let number = |what: u32| -> u64 {
            let mut v: u32 = 0;
            let mut size = std::mem::size_of::<u32>() as u32;
            let ok = WinHttpQueryHeaders(
                req.0,
                what | WINHTTP_QUERY_FLAG_NUMBER,
                PCWSTR::null(),
                Some(&mut v as *mut u32 as *mut _),
                &mut size,
                std::ptr::null_mut(),
            );
            if ok.is_ok() {
                v as u64
            } else {
                0
            }
        };
        let status = number(WINHTTP_QUERY_STATUS_CODE) as u32;
        let total = number(WINHTTP_QUERY_CONTENT_LENGTH);
        let mut file = match &sink {
            Sink::File(p, _) if (200..300).contains(&status) => {
                Some(std::fs::File::create(p).map_err(|e| format!("{}: {e}", p.display()))?)
            }
            _ => None,
        };
        let mut body = Vec::new();
        let mut done = 0u64;
        let mut buf = vec![0u8; 64 * 1024];
        loop {
            let mut read = 0u32;
            WinHttpReadData(req.0, buf.as_mut_ptr() as *mut _, buf.len() as u32, &mut read).map_err(|e| format!("read: {e}"))?;
            if read == 0 {
                break;
            }
            done += read as u64;
            match (&mut file, &sink) {
                (Some(f), Sink::File(_, progress)) => {
                    f.write_all(&buf[..read as usize]).map_err(|e| e.to_string())?;
                    progress(done, total);
                }
                _ => {
                    body.extend_from_slice(&buf[..read as usize]);
                    if body.len() > 32 << 20 {
                        return Err("answer too large".into());
                    }
                }
            }
        }
        Ok(Response { status, body })
    }
}

/// GET, with a bearer token when there is one.
pub fn get(url: &str, token: Option<&str>) -> Result<Response, String> {
    let h: Vec<(&str, String)> = token.map(|t| vec![("Authorization", format!("Bearer {t}"))]).unwrap_or_default();
    request("GET", url, &h, &[], Sink::Memory)
}

/// Downloads `url` into `to` (through a temporary file beside it).
pub fn download(url: &str, to: &Path, progress: &dyn Fn(u64, u64)) -> Result<(), String> {
    let part = to.with_extension("part");
    if let Some(d) = to.parent() {
        std::fs::create_dir_all(d).map_err(|e| e.to_string())?;
    }
    let r = request("GET", url, &[], &[], Sink::File(&part, progress))?;
    if !r.ok() {
        let _ = std::fs::remove_file(&part);
        return Err(format!("the server answered {}", r.status));
    }
    let _ = std::fs::remove_file(to);
    std::fs::rename(&part, to).map_err(|e| e.to_string())
}

pub fn unix_now() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0)
}

pub fn random32() -> [u8; 32] {
    let mut b = [0u8; 32];
    unsafe {
        let _ = BCryptGenRandom(None, &mut b, BCRYPT_USE_SYSTEM_PREFERRED_RNG);
    }
    b
}

pub fn open_browser(url: &str) {
    unsafe {
        ShellExecuteW(None, &HSTRING::from("open"), &HSTRING::from(url), PCWSTR::null(), PCWSTR::null(), SW_SHOWNORMAL);
    }
}

// ---- The accounts file ----

/// Where the accounts are kept (a self-test keeps its own).
pub fn accounts_file(selftest: Option<&Path>) -> PathBuf {
    match selftest {
        Some(d) => d.join("accounts.dat"),
        None => crate::library::data_dir().join("media-accounts.dat"),
    }
}

fn blob(data: &[u8]) -> CRYPT_INTEGER_BLOB {
    CRYPT_INTEGER_BLOB { cbData: data.len() as u32, pbData: data.as_ptr() as *mut u8 }
}

/// Encrypts for this Windows user (DPAPI).
pub fn protect(data: &[u8]) -> Option<Vec<u8>> {
    unsafe {
        let mut out = CRYPT_INTEGER_BLOB::default();
        CryptProtectData(&blob(data), &HSTRING::from("wexplorer Media"), None, None, None, 0, &mut out).ok()?;
        let v = std::slice::from_raw_parts(out.pbData, out.cbData as usize).to_vec();
        let _ = LocalFree(Some(HLOCAL(out.pbData as *mut _)));
        Some(v)
    }
}

pub fn unprotect(data: &[u8]) -> Option<Vec<u8>> {
    unsafe {
        let mut out = CRYPT_INTEGER_BLOB::default();
        CryptUnprotectData(&blob(data), None, None, None, None, 0, &mut out).ok()?;
        let v = std::slice::from_raw_parts(out.pbData, out.cbData as usize).to_vec();
        let _ = LocalFree(Some(HLOCAL(out.pbData as *mut _)));
        Some(v)
    }
}

pub fn load_accounts(file: &Path) -> Accounts {
    std::fs::read(file).ok().and_then(|b| unprotect(&b)).map(|b| Accounts::from_json(&String::from_utf8_lossy(&b))).unwrap_or_default()
}

pub fn save_accounts(file: &Path, a: &Accounts) {
    if let Some(enc) = protect(a.to_json().as_bytes()) {
        if let Some(d) = file.parent() {
            let _ = std::fs::create_dir_all(d);
        }
        let _ = std::fs::write(file, enc);
    }
}

// ---- Signing in ----

const DONE_PAGE: &str = "<!doctype html><meta charset=utf-8><title>wexplorer Media</title>\
<body style=\"font-family:sans-serif;display:grid;place-items:center;height:90vh\">\
<div><h2>MESSAGE</h2><p>You can close this tab and go back to wexplorer Media.</p></div>";

/// Waits on the loopback port for the browser to come back with a code.
pub fn wait_for_code(listener: &TcpListener, state: &str, deadline: Instant) -> Result<String, String> {
    listener.set_nonblocking(true).map_err(|e| e.to_string())?;
    loop {
        if Instant::now() > deadline {
            return Err(tr("Signing in took too long.").into());
        }
        let (mut sock, _) = match listener.accept() {
            Ok(s) => s,
            Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                std::thread::sleep(Duration::from_millis(100));
                continue;
            }
            Err(e) => return Err(e.to_string()),
        };
        let _ = sock.set_nonblocking(false);
        let _ = sock.set_read_timeout(Some(Duration::from_secs(5)));
        let mut buf = [0u8; 4096];
        let n = sock.read(&mut buf).unwrap_or(0);
        let req = String::from_utf8_lossy(&buf[..n]);
        let line = req.lines().next().unwrap_or("");
        let (result, msg) = match oauth::callback(line, state) {
            Callback::Code(c) => (Some(Ok(c)), "Signed in"),
            Callback::Denied(e) => (Some(Err(tr_fmt("Signing in was cancelled ({error}).", &[("error", &e)]))), "Signing in was cancelled"),
            // The browser asking for a favicon, or a stale tab.
            Callback::Other => (None, "Nothing to do here"),
        };
        let page = DONE_PAGE.replace("MESSAGE", msg);
        let _ = write!(
            sock,
            "HTTP/1.1 200 OK\r\nContent-Type: text/html; charset=utf-8\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{page}",
            page.len()
        );
        if let Some(r) = result {
            return r;
        }
    }
}

/// The whole sign-in: opens the browser, waits for the code, trades it
/// for tokens. Runs on a worker thread.
pub fn sign_in(p: &Provider, client_id: &str, secret: &str) -> Result<Tokens, String> {
    if client_id.trim().is_empty() {
        return Err(tr_fmt("Enter your {service} client ID first.", &[("service", &p.name)]));
    }
    let listener = TcpListener::bind(("127.0.0.1", p.port)).map_err(|e| format!("the sign-in port {}: {e}", p.port))?;
    let port = listener.local_addr().map_err(|e| e.to_string())?.port();
    let redirect = oauth::redirect_uri(port);
    let (verifier, challenge) = oauth::pkce(&random32());
    let state = oauth::base64url(&random32()[..12]);
    open_browser(&oauth::auth_url(p, client_id.trim(), &redirect, &challenge, &state));
    let code = wait_for_code(&listener, &state, Instant::now() + Duration::from_secs(300))?;
    let body = oauth::code_body(client_id.trim(), secret.trim(), &code, &redirect, &verifier);
    let r = request("POST", p.token_url, &[("Content-Type", "application/x-www-form-urlencoded".into())], body.as_bytes(), Sink::Memory)?;
    Tokens::from_response(&r.text(), unix_now(), None)
}

/// A fresh access token for `account` (refreshing it when it is about to
/// run out). `changed` says the account must be saved again.
pub fn fresh_token(p: &Provider, client_id: &str, secret: &str, account: &mut Account) -> Result<(String, bool), String> {
    if !account.tokens.stale(unix_now()) {
        return Ok((account.tokens.access.clone(), false));
    }
    if account.tokens.refresh.is_empty() {
        return Err(tr_fmt("Sign in to {service} again.", &[("service", &p.name)]));
    }
    let body = oauth::refresh_body(client_id.trim(), secret.trim(), &account.tokens.refresh);
    let r = request("POST", p.token_url, &[("Content-Type", "application/x-www-form-urlencoded".into())], body.as_bytes(), Sink::Memory)?;
    account.tokens = Tokens::from_response(&r.text(), unix_now(), Some(&account.tokens))?;
    Ok((account.tokens.access.clone(), true))
}
