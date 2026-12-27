//! The COM objects Windows' sign-in screen asks for: the class factory,
//! the provider (no tile until wexplorer's lock screen sends a password),
//! and the one tile it then offers, which signs in at once.

use std::ffi::c_void;
use std::sync::atomic::{AtomicI32, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use windows::core::{implement, IUnknown, Interface, Ref, Result, BOOL, GUID, HRESULT, PCWSTR, PSTR, PWSTR};
use windows::Win32::Foundation::{
    CLASS_E_CLASSNOTAVAILABLE, CLASS_E_NOAGGREGATION, E_INVALIDARG, E_NOTIMPL, E_POINTER, HANDLE, NTSTATUS, S_FALSE, S_OK, WAIT_OBJECT_0,
};
use windows::Win32::Graphics::Gdi::HBITMAP;
use windows::Win32::Security::Authentication::Identity::{
    LsaConnectUntrusted, LsaDeregisterLogonProcess, LsaLookupAuthenticationPackage, LSA_STRING,
};
use windows::Win32::System::Com::{CoTaskMemAlloc, IClassFactory, IClassFactory_Impl};
use windows::Win32::System::RemoteDesktop::ProcessIdToSessionId;
use windows::Win32::System::Threading::{CreateEventW, GetCurrentProcessId, ResetEvent, SetEvent, WaitForMultipleObjects};
use windows::Win32::UI::Shell::*;

use wex_core::lock::{self, Secret, Submit};

use crate::pipe::{Conn, Listener, Owned};

/// The class LogonUI creates: [`wex_core::lock::CREDPROV_CLSID`].
pub const CLSID: GUID = GUID::from_u128(0x53c1c353_3f8c_489f_a088_8837d2e5ec80);

/// Objects alive, and LockServer counts: the DLL stays while any is.
static LIVE: AtomicI32 = AtomicI32::new(0);

/// A line in `%ProgramData%\wexplorer\wex-credprov.log`. Never a name or
/// a password: only what happened.
pub fn log(line: &str) {
    use std::io::Write;
    let dir = std::env::var_os("ProgramData").map(std::path::PathBuf::from).unwrap_or_else(|| r"C:\ProgramData".into());
    let path = dir.join("wexplorer").join("wex-credprov.log");
    if std::fs::metadata(&path).map(|m| m.len() > 256 * 1024).unwrap_or(false) {
        let _ = std::fs::remove_file(&path);
    }
    if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(&path) {
        let secs = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0);
        let _ = writeln!(f, "[{secs}] {line}");
    }
}

/// # Safety
/// Called by COM with valid pointers or null.
#[no_mangle]
pub unsafe extern "system" fn DllGetClassObject(clsid: *const GUID, iid: *const GUID, out: *mut *mut c_void) -> HRESULT {
    if out.is_null() || clsid.is_null() || iid.is_null() {
        return E_POINTER;
    }
    unsafe { *out = std::ptr::null_mut() };
    if unsafe { *clsid } != CLSID {
        return CLASS_E_CLASSNOTAVAILABLE;
    }
    let factory: IClassFactory = Factory.into();
    unsafe { factory.query(iid, out) }
}

#[no_mangle]
pub extern "system" fn DllCanUnloadNow() -> HRESULT {
    if LIVE.load(Ordering::Acquire) <= 0 {
        S_OK
    } else {
        S_FALSE
    }
}

#[implement(IClassFactory)]
struct Factory;

impl IClassFactory_Impl for Factory_Impl {
    fn CreateInstance(&self, outer: Ref<IUnknown>, iid: *const GUID, out: *mut *mut c_void) -> Result<()> {
        if out.is_null() || iid.is_null() {
            return Err(E_POINTER.into());
        }
        unsafe { *out = std::ptr::null_mut() };
        if outer.is_some() {
            return Err(CLASS_E_NOAGGREGATION.into());
        }
        let p: ICredentialProvider = Provider::new().into();
        unsafe { p.query(iid, out) }.ok()
    }

    fn LockServer(&self, lock: BOOL) -> Result<()> {
        if lock.as_bool() {
            LIVE.fetch_add(1, Ordering::AcqRel);
        } else {
            LIVE.fetch_sub(1, Ordering::AcqRel);
        }
        Ok(())
    }
}

/// A password waiting for Windows, and the connection to answer on.
struct Pending {
    submit: Submit,
    conn: Conn,
}

/// What the provider, its tile and its pipe thread share.
struct Shared {
    pending: Mutex<Option<Pending>>,
    /// LogonUI's events object (a raw pointer, kept alive by the
    /// provider) and its context, while advised.
    events: Mutex<Option<(usize, usize)>>,
    /// Set when the provider is let go: the pipe thread ends.
    stop: Owned,
    /// Set when Windows has answered (or the wait ran out).
    answered: Owned,
}

// SAFETY: the raw events pointer is only used while the provider keeps it
// alive (between Advise and UnAdvise), as LogonUI's samples do.
unsafe impl Send for Shared {}
unsafe impl Sync for Shared {}

impl Shared {
    fn credentials_changed(&self) {
        let Ok(ev) = self.events.lock() else { return };
        if let Some((raw, ctx)) = *ev {
            let raw = raw as *mut c_void;
            if let Some(events) = unsafe { ICredentialProviderEvents::from_raw_borrowed(&raw) } {
                let _ = unsafe { events.CredentialsChanged(ctx) };
            }
        }
    }

    /// Send Windows' answer to the lock screen and forget the password.
    fn answer(&self, status: i32, sub: i32) {
        let taken = self.pending.lock().ok().and_then(|mut p| p.take());
        if let Some(p) = taken {
            let _ = p.conn.write_all(&lock::encode_answer(status, sub), Duration::from_secs(5), self.stop.0);
            log(&format!("Windows answered {:#010x} / {:#010x}", status as u32, sub as u32));
        }
        unsafe {
            let _ = SetEvent(self.answered.0);
        }
    }
}

/// LogonUI's events object, held between Advise and UnAdvise.
struct Held(#[allow(dead_code)] ICredentialProviderEvents);

// SAFETY: only kept alive here; it is used through the raw pointer in
// [`Shared`], as LogonUI's own samples do from their worker threads.
unsafe impl Send for Held {}
unsafe impl Sync for Held {}

#[implement(ICredentialProvider)]
struct Provider {
    shared: Arc<Shared>,
    /// LogonUI's events object, kept alive while advised.
    events: Mutex<Option<Held>>,
    thread: Mutex<Option<std::thread::JoinHandle<()>>>,
}

impl Provider {
    fn new() -> Provider {
        LIVE.fetch_add(1, Ordering::AcqRel);
        let event = || Owned(unsafe { CreateEventW(None, true, false, PCWSTR::null()) }.unwrap_or_default());
        Provider {
            shared: Arc::new(Shared { pending: Mutex::new(None), events: Mutex::new(None), stop: event(), answered: event() }),
            events: Mutex::new(None),
            thread: Mutex::new(None),
        }
    }

    fn stop_thread(&self) {
        unsafe {
            let _ = SetEvent(self.shared.stop.0);
        }
        if let Some(t) = self.thread.lock().ok().and_then(|mut t| t.take()) {
            let _ = t.join();
        }
        if let Ok(mut e) = self.shared.events.lock() {
            *e = None;
        }
        if let Ok(mut e) = self.events.lock() {
            *e = None;
        }
    }
}

impl Drop for Provider {
    fn drop(&mut self) {
        self.stop_thread();
        if let Some(p) = self.shared.pending.lock().ok().and_then(|mut p| p.take()) {
            let _ = p.conn.write_all(&lock::encode_answer(STATUS_CANCELLED, 0), Duration::from_secs(1), HANDLE::default());
        }
        LIVE.fetch_sub(1, Ordering::AcqRel);
    }
}

const STATUS_CANCELLED: i32 = 0xC000_0120u32 as i32;
const STATUS_TIMEOUT: i32 = 0x0000_0102;

/// Listen for the lock screen; hand each password to LogonUI by asking it
/// to look at this provider's tiles again.
fn listen(shared: Arc<Shared>, session: u32) {
    let name = lock::pipe_name(session);
    let Some(mut listener) = Listener::new(&name) else {
        log("couldn't set the pipe's protection; wexplorer's lock screen will hand over to Windows' own sign-in");
        return;
    };
    log(&format!("listening for wexplorer's lock screen in session {session}"));
    while let Some(conn) = listener.accept(shared.stop.0) {
        let Some(mut msg) = conn.read_message(Duration::from_secs(5), shared.stop.0) else { continue };
        let submit = Submit::decode(&msg);
        lock::wipe_bytes(&mut msg);
        let Some(submit) = submit else {
            log("a message that wasn't a sign-in; ignored");
            continue;
        };
        unsafe {
            let _ = ResetEvent(shared.answered.0);
        }
        match shared.pending.lock() {
            Ok(mut p) => *p = Some(Pending { submit, conn }),
            Err(_) => return,
        }
        log("a sign-in from wexplorer's lock screen");
        shared.credentials_changed();
        // Windows answers through ReportResult; if it never does, say so.
        let w = unsafe { WaitForMultipleObjects(&[shared.answered.0, shared.stop.0], false, 30_000) };
        if w != WAIT_OBJECT_0 {
            shared.answer(STATUS_TIMEOUT, 0);
            log("Windows didn't answer in time");
        }
        // The tile goes again.
        shared.credentials_changed();
    }
    log("stopped listening");
}

impl ICredentialProvider_Impl for Provider_Impl {
    fn SetUsageScenario(&self, cpus: CREDENTIAL_PROVIDER_USAGE_SCENARIO, _flags: u32) -> Result<()> {
        // Only unlocking a locked session: everything else is Windows' own.
        if cpus == CPUS_UNLOCK_WORKSTATION {
            Ok(())
        } else {
            Err(E_NOTIMPL.into())
        }
    }

    fn SetSerialization(&self, _cs: *const CREDENTIAL_PROVIDER_CREDENTIAL_SERIALIZATION) -> Result<()> {
        Err(E_NOTIMPL.into())
    }

    fn Advise(&self, events: Ref<ICredentialProviderEvents>, context: usize) -> Result<()> {
        let events = events.ok()?.clone();
        self.stop_thread();
        unsafe {
            let _ = ResetEvent(self.shared.stop.0);
        }
        if let Ok(mut e) = self.shared.events.lock() {
            *e = Some((events.as_raw() as usize, context));
        }
        if let Ok(mut e) = self.events.lock() {
            *e = Some(Held(events));
        }
        let mut session = 0u32;
        unsafe {
            let _ = ProcessIdToSessionId(GetCurrentProcessId(), &mut session);
        }
        let shared = self.shared.clone();
        let t = std::thread::Builder::new().name("wex-credprov".into()).spawn(move || listen(shared, session)).ok();
        if let Ok(mut slot) = self.thread.lock() {
            *slot = t;
        }
        Ok(())
    }

    fn UnAdvise(&self) -> Result<()> {
        self.stop_thread();
        Ok(())
    }

    fn GetFieldDescriptorCount(&self) -> Result<u32> {
        Ok(1)
    }

    fn GetFieldDescriptorAt(&self, index: u32) -> Result<*mut CREDENTIAL_PROVIDER_FIELD_DESCRIPTOR> {
        if index != 0 {
            return Err(E_INVALIDARG.into());
        }
        let d = unsafe { CoTaskMemAlloc(std::mem::size_of::<CREDENTIAL_PROVIDER_FIELD_DESCRIPTOR>()) }
            as *mut CREDENTIAL_PROVIDER_FIELD_DESCRIPTOR;
        if d.is_null() {
            return Err(E_POINTER.into());
        }
        unsafe {
            d.write(CREDENTIAL_PROVIDER_FIELD_DESCRIPTOR {
                dwFieldID: 0,
                cpft: CPFT_LARGE_TEXT,
                pszLabel: co_string(TILE),
                guidFieldType: GUID::zeroed(),
            });
        }
        Ok(d)
    }

    fn GetCredentialCount(&self, count: *mut u32, default: *mut u32, auto: *mut BOOL) -> Result<()> {
        if count.is_null() || default.is_null() || auto.is_null() {
            return Err(E_POINTER.into());
        }
        let waiting = self.shared.pending.lock().map(|p| p.is_some()).unwrap_or(false);
        unsafe {
            if waiting {
                // One tile, chosen and signed in with at once.
                *count = 1;
                *default = 0;
                *auto = true.into();
            } else {
                *count = 0;
                *default = CREDENTIAL_PROVIDER_NO_DEFAULT;
                *auto = false.into();
            }
        }
        Ok(())
    }

    fn GetCredentialAt(&self, index: u32) -> Result<ICredentialProviderCredential> {
        if index != 0 {
            return Err(E_INVALIDARG.into());
        }
        Ok(Tile { shared: self.shared.clone() }.into())
    }
}

const TILE: &str = "wexplorer";

/// `s` in memory COM frees.
fn co_string(s: &str) -> PWSTR {
    let w = crate::pipe::wide(s);
    let p = unsafe { CoTaskMemAlloc(w.len() * 2) } as *mut u16;
    if !p.is_null() {
        unsafe { std::ptr::copy_nonoverlapping(w.as_ptr(), p, w.len()) };
    }
    PWSTR(p)
}

/// Windows' Negotiate package, which unlocks local and domain accounts.
fn negotiate() -> Result<u32> {
    let mut h = HANDLE::default();
    let s = unsafe { LsaConnectUntrusted(&mut h) };
    if s.is_err() {
        return Err(s.to_hresult().into());
    }
    let mut name = *b"Negotiate\0";
    let lsa = LSA_STRING { Length: 9, MaximumLength: 10, Buffer: PSTR(name.as_mut_ptr()) };
    let mut pkg = 0u32;
    let s = unsafe { LsaLookupAuthenticationPackage(h, &lsa, &mut pkg) };
    unsafe {
        let _ = LsaDeregisterLogonProcess(h);
    }
    if s.is_err() {
        return Err(s.to_hresult().into());
    }
    Ok(pkg)
}

#[implement(ICredentialProviderCredential)]
struct Tile {
    shared: Arc<Shared>,
}

impl ICredentialProviderCredential_Impl for Tile_Impl {
    fn Advise(&self, _events: Ref<ICredentialProviderCredentialEvents>) -> Result<()> {
        Ok(())
    }

    fn UnAdvise(&self) -> Result<()> {
        Ok(())
    }

    fn SetSelected(&self) -> Result<BOOL> {
        // Selected: sign in at once.
        Ok(true.into())
    }

    fn SetDeselected(&self) -> Result<()> {
        Ok(())
    }

    fn GetFieldState(
        &self,
        field: u32,
        state: *mut CREDENTIAL_PROVIDER_FIELD_STATE,
        interactive: *mut CREDENTIAL_PROVIDER_FIELD_INTERACTIVE_STATE,
    ) -> Result<()> {
        if field != 0 || state.is_null() || interactive.is_null() {
            return Err(E_INVALIDARG.into());
        }
        unsafe {
            *state = CPFS_DISPLAY_IN_BOTH;
            *interactive = CPFIS_NONE;
        }
        Ok(())
    }

    fn GetStringValue(&self, field: u32) -> Result<PWSTR> {
        if field != 0 {
            return Err(E_INVALIDARG.into());
        }
        Ok(co_string(TILE))
    }

    fn GetBitmapValue(&self, _field: u32) -> Result<HBITMAP> {
        Err(E_NOTIMPL.into())
    }

    fn GetCheckboxValue(&self, _field: u32, _checked: *mut BOOL, _label: *mut PWSTR) -> Result<()> {
        Err(E_NOTIMPL.into())
    }

    fn GetSubmitButtonValue(&self, _field: u32) -> Result<u32> {
        Err(E_NOTIMPL.into())
    }

    fn GetComboBoxValueCount(&self, _field: u32, _items: *mut u32, _selected: *mut u32) -> Result<()> {
        Err(E_NOTIMPL.into())
    }

    fn GetComboBoxValueAt(&self, _field: u32, _item: u32) -> Result<PWSTR> {
        Err(E_NOTIMPL.into())
    }

    fn SetStringValue(&self, _field: u32, _value: &PCWSTR) -> Result<()> {
        Err(E_NOTIMPL.into())
    }

    fn SetCheckboxValue(&self, _field: u32, _checked: BOOL) -> Result<()> {
        Err(E_NOTIMPL.into())
    }

    fn SetComboBoxSelectedValue(&self, _field: u32, _item: u32) -> Result<()> {
        Err(E_NOTIMPL.into())
    }

    fn CommandLinkClicked(&self, _field: u32) -> Result<()> {
        Err(E_NOTIMPL.into())
    }

    fn GetSerialization(
        &self,
        response: *mut CREDENTIAL_PROVIDER_GET_SERIALIZATION_RESPONSE,
        cs: *mut CREDENTIAL_PROVIDER_CREDENTIAL_SERIALIZATION,
        _status: *mut PWSTR,
        _icon: *mut CREDENTIAL_PROVIDER_STATUS_ICON,
    ) -> Result<()> {
        if response.is_null() || cs.is_null() {
            return Err(E_POINTER.into());
        }
        unsafe { *response = CPGSR_NO_CREDENTIAL_NOT_FINISHED };
        let mut pending = self.shared.pending.lock().map_err(|_| windows::core::Error::from(E_POINTER))?;
        let Some(p) = pending.as_mut() else { return Ok(()) };
        let pkg = match negotiate() {
            Ok(pkg) => pkg,
            Err(e) => {
                drop(pending);
                log("Windows' Negotiate package isn't there");
                self.shared.answer(e.code().0, 0);
                return Err(e);
            }
        };
        let mut packed = lock::kerb_unlock_packed(&p.submit.domain, &p.submit.user, p.submit.password.units());
        // The password is in `packed` now; this copy goes (wiped).
        p.submit.password = Secret::default();
        let buf = unsafe { CoTaskMemAlloc(packed.len()) } as *mut u8;
        if buf.is_null() {
            lock::wipe_bytes(&mut packed);
            return Err(E_POINTER.into());
        }
        unsafe {
            std::ptr::copy_nonoverlapping(packed.as_ptr(), buf, packed.len());
            *cs = CREDENTIAL_PROVIDER_CREDENTIAL_SERIALIZATION {
                ulAuthenticationPackage: pkg,
                clsidCredentialProvider: CLSID,
                cbSerialization: packed.len() as u32,
                rgbSerialization: buf,
            };
            *response = CPGSR_RETURN_CREDENTIAL_FINISHED;
        }
        lock::wipe_bytes(&mut packed);
        log("handed to Windows");
        Ok(())
    }

    fn ReportResult(&self, status: NTSTATUS, sub: NTSTATUS, _text: *mut PWSTR, _icon: *mut CREDENTIAL_PROVIDER_STATUS_ICON) -> Result<()> {
        self.shared.answer(status.0, sub.0);
        Ok(())
    }
}
