//! `wex-lock --provider-check DIR` (M28f): wexplorer's credential provider
//! end to end, without locking anything. Run as LocalSystem (CI starts it
//! from a scheduled task), it does what Windows' sign-in screen does with
//! `wex_credprov.dll` beside it: loads it for the unlock scenario, and
//! listens to it. It hands it a sign-in over the pipe with the curtain's
//! own code, then checks that the provider offers one tile that signs in
//! at once, that the unlock request it builds for Windows holds that
//! account, and that a "wrong password" answer goes back to the curtain's
//! side. The password is a fixed test one, never a real account's.
//! `report.json` and the log go in DIR.

use std::path::Path;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

use windows::core::{implement, Interface, Result, BOOL, GUID, PWSTR};
use windows::Win32::Foundation::{FreeLibrary, NTSTATUS};
use windows::Win32::System::Com::{CoTaskMemFree, IClassFactory};
use windows::Win32::System::LibraryLoader::{GetProcAddress, LoadLibraryW};
use windows::Win32::System::RemoteDesktop::ProcessIdToSessionId;
use windows::Win32::System::Threading::GetCurrentProcessId;
use windows::Win32::UI::Shell::*;

use wex_core::lock::{self, Failure, Secret, Submit};

const CLSID: GUID = GUID::from_u128(0x53c1c353_3f8c_489f_a088_8837d2e5ec80);
const DOMAIN: &str = "WEXCHECK";
const USER: &str = "wex-check";
const PASSWORD: &str = "not a real password";
const STATUS_LOGON_FAILURE: i32 = 0xC000_006Du32 as i32;

#[implement(ICredentialProviderEvents)]
struct Sink {
    changed: Arc<AtomicU32>,
}

impl ICredentialProviderEvents_Impl for Sink_Impl {
    fn CredentialsChanged(&self, _context: usize) -> Result<()> {
        self.changed.fetch_add(1, Ordering::SeqCst);
        Ok(())
    }
}

struct Report {
    checks: Vec<(String, bool, String)>,
}

impl Report {
    fn check(&mut self, name: &str, ok: bool, detail: impl Into<String>) -> bool {
        let detail = detail.into();
        crate::log(&format!("check {name}: {} {detail}", if ok { "OK" } else { "FAILED" }));
        self.checks.push((name.into(), ok, detail));
        ok
    }
}

/// Windows' number for its Negotiate package, as LSA gives it.
fn negotiate() -> Option<u32> {
    use windows::core::PSTR;
    use windows::Win32::Foundation::HANDLE;
    use windows::Win32::Security::Authentication::Identity::{
        LsaConnectUntrusted, LsaDeregisterLogonProcess, LsaLookupAuthenticationPackage, LSA_STRING,
    };
    let mut h = HANDLE::default();
    if unsafe { LsaConnectUntrusted(&mut h) }.is_err() {
        return None;
    }
    let mut name = *b"Negotiate\0";
    let lsa = LSA_STRING { Length: 9, MaximumLength: 10, Buffer: PSTR(name.as_mut_ptr()) };
    let mut pkg = 0u32;
    let ok = unsafe { LsaLookupAuthenticationPackage(h, &lsa, &mut pkg) }.is_ok();
    unsafe {
        let _ = LsaDeregisterLogonProcess(h);
    }
    ok.then_some(pkg)
}

type GetClassObject = unsafe extern "system" fn(*const GUID, *const GUID, *mut *mut core::ffi::c_void) -> windows::core::HRESULT;

/// Run the check; true if every part passed.
pub fn run(dir: &Path) -> bool {
    let started = Instant::now();
    let mut r = Report { checks: Vec::new() };
    let dll = crate::service::provider_dll();
    unsafe {
        let wide: Vec<u16> = dll.as_os_str().to_string_lossy().encode_utf16().chain([0]).collect();
        match LoadLibraryW(windows::core::PCWSTR(wide.as_ptr())) {
            Ok(module) => {
                if let Err(e) = check_provider(module, &mut r) {
                    r.check("no COM errors", false, e.message());
                }
                let _ = FreeLibrary(module);
            }
            Err(e) => {
                r.check("provider DLL loads", false, format!("{}: {}", dll.display(), e.message()));
            }
        }
    }
    let passed = !r.checks.is_empty() && r.checks.iter().all(|c| c.1);
    let rows: Vec<String> =
        r.checks.iter().map(|(n, ok, d)| format!("    {{\"name\": {}, \"ok\": {ok}, \"detail\": {}}}", json(n), json(d))).collect();
    let report = format!(
        "{{\n  \"passed\": {passed},\n  \"seconds\": {:.1},\n  \"checks\": [\n{}\n  ]\n}}\n",
        started.elapsed().as_secs_f64(),
        rows.join(",\n")
    );
    let _ = std::fs::write(dir.join("report.json"), report);
    crate::log(&format!("provider check: {}/{} passed", r.checks.iter().filter(|c| c.1).count(), r.checks.len()));
    passed
}

unsafe fn check_provider(module: windows::Win32::Foundation::HMODULE, r: &mut Report) -> Result<()> {
    let Some(proc) = (unsafe { GetProcAddress(module, windows::core::s!("DllGetClassObject")) }) else {
        r.check("DllGetClassObject exported", false, "");
        return Ok(());
    };
    let get: GetClassObject = unsafe { std::mem::transmute(proc) };
    let mut raw = std::ptr::null_mut();
    unsafe { get(&CLSID, &IClassFactory::IID, &mut raw) }.ok()?;
    let factory = unsafe { IClassFactory::from_raw(raw) };
    let make = || -> Result<ICredentialProvider> { unsafe { factory.CreateInstance(None) } };

    // Every other scenario stays Windows' own.
    let logon = make()?;
    r.check("only unlock", unsafe { logon.SetUsageScenario(CPUS_LOGON, 0) }.is_err(), "the sign-in at start is Windows' own");
    drop(logon);

    let provider = make()?;
    unsafe { provider.SetUsageScenario(CPUS_UNLOCK_WORKSTATION, 0) }?;
    let changed = Arc::new(AtomicU32::new(0));
    let sink: ICredentialProviderEvents = Sink { changed: changed.clone() }.into();
    unsafe { provider.Advise(&sink, 7) }?;
    let (n, default, auto) = count(&provider)?;
    r.check("no tile of its own", n == 0 && !auto, format!("{n} tiles, default {default}, autologon {auto}"));

    // The curtain's side, as it hands over a sign-in.
    let mut session = 0u32;
    unsafe {
        let _ = ProcessIdToSessionId(GetCurrentProcessId(), &mut session);
    }
    let curtain = std::thread::spawn(move || {
        let submit = Submit { domain: DOMAIN.into(), user: USER.into(), password: Secret::of(PASSWORD) };
        crate::signin::exchange(session, &submit)
    });
    let offered = wait(&changed, 1, 8000);
    r.check("told Windows a sign-in is waiting", offered, format!("{} change(s)", changed.load(Ordering::SeqCst)));
    let (n, default, auto) = count(&provider)?;
    r.check("one tile that signs in at once", n == 1 && default == 0 && auto, format!("{n} tiles, default {default}, autologon {auto}"));
    if n == 1 {
        let tile = unsafe { provider.GetCredentialAt(0) }?;
        let auto_on_select = unsafe { tile.SetSelected() }?;
        r.check("selecting it signs in", auto_on_select.as_bool(), "");
        let mut response = CREDENTIAL_PROVIDER_GET_SERIALIZATION_RESPONSE::default();
        let mut cs = CREDENTIAL_PROVIDER_CREDENTIAL_SERIALIZATION::default();
        let mut text = PWSTR::null();
        let mut icon = CREDENTIAL_PROVIDER_STATUS_ICON::default();
        unsafe { tile.GetSerialization(&mut response, &mut cs, &mut text, &mut icon) }?;
        r.check("hands Windows a credential", response == CPGSR_RETURN_CREDENTIAL_FINISHED, format!("response {}", response.0));
        // Negotiate's number is whatever this Windows gave it (often 0):
        // ask for it the same way and compare.
        let want = negotiate();
        r.check(
            "for wexplorer's provider and Windows' Negotiate package",
            cs.clsidCredentialProvider == CLSID && want == Some(cs.ulAuthenticationPackage),
            format!("package {}, Negotiate is {want:?}", cs.ulAuthenticationPackage),
        );
        if !cs.rgbSerialization.is_null() {
            let bytes = unsafe { std::slice::from_raw_parts_mut(cs.rgbSerialization, cs.cbSerialization as usize) };
            let unlock = read_unlock(bytes);
            r.check(
                "an unlock of this account",
                unlock.as_ref().map(|u| u.0 == 7 && u.1 == DOMAIN && u.2 == USER && u.3 == PASSWORD).unwrap_or(false),
                match &unlock {
                    Some(u) => format!("message type {}, account {}\\{}, password {} characters", u.0, u.1, u.2, u.3.chars().count()),
                    None => "the request doesn't read".into(),
                },
            );
            lock::wipe_bytes(bytes);
            unsafe { CoTaskMemFree(Some(cs.rgbSerialization as *const _)) };
        }
        // Windows says the password is wrong: that goes back to the curtain.
        unsafe { tile.ReportResult(NTSTATUS(STATUS_LOGON_FAILURE), NTSTATUS(0), &mut text, &mut icon) }?;
    }
    let answer = curtain.join().ok().flatten();
    r.check(
        "the curtain hears Windows' answer",
        answer.map(|(s, sub)| lock::failure_of(s, sub)) == Some(Some(Failure::Wrong)),
        format!("{answer:?}"),
    );
    let back = wait(&changed, 2, 4000);
    let (n, _, _) = count(&provider)?;
    r.check("and the tile goes", back && n == 0, format!("{n} tiles"));
    unsafe { provider.UnAdvise() }?;
    Ok(())
}

fn count(p: &ICredentialProvider) -> Result<(u32, u32, bool)> {
    let (mut n, mut default, mut auto) = (0u32, 0u32, BOOL(0));
    unsafe { p.GetCredentialCount(&mut n, &mut default, &mut auto) }?;
    Ok((n, default, auto.as_bool()))
}

fn wait(changed: &AtomicU32, at_least: u32, ms: u64) -> bool {
    let end = Instant::now() + Duration::from_millis(ms);
    while changed.load(Ordering::SeqCst) < at_least {
        if Instant::now() >= end {
            return false;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    true
}

/// A packed KERB_INTERACTIVE_UNLOCK_LOGON: its message type, domain,
/// user and password (offsets relative to its start).
fn read_unlock(b: &[u8]) -> Option<(u32, String, String, String)> {
    let u32_at = |at: usize| b.get(at..at + 4).map(|s| u32::from_le_bytes(s.try_into().unwrap()));
    let field = |i: usize| -> Option<String> {
        let at = 8 + i * 16;
        let len = u16::from_le_bytes(b.get(at..at + 2)?.try_into().ok()?) as usize;
        let off = u64::from_le_bytes(b.get(at + 8..at + 16)?.try_into().ok()?) as usize;
        let units: Vec<u16> = b.get(off..off + len)?.chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).collect();
        String::from_utf16(&units).ok()
    };
    Some((u32_at(0)?, field(0)?, field(1)?, field(2)?))
}

fn json(s: &str) -> String {
    let mut out = String::from("\"");
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            c if (c as u32) < 0x20 => out.push_str(&format!("\\u{:04x}", c as u32)),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}
