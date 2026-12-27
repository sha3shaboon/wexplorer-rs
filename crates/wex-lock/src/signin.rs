//! Handing what was typed to Windows (M28d): through wexplorer's
//! credential provider, which Windows' sign-in screen has loaded, over a
//! pipe only LocalSystem may open. On a worker thread: the answer comes
//! back to the window as [`WM_WEX_ANSWER`].

use windows::core::PCWSTR;
use windows::Win32::Foundation::{CloseHandle, ERROR_FILE_NOT_FOUND, ERROR_PIPE_BUSY, GENERIC_READ, GENERIC_WRITE, HWND, LPARAM, WPARAM};
use windows::Win32::Storage::FileSystem::{CreateFileW, ReadFile, WriteFile, FILE_FLAGS_AND_ATTRIBUTES, FILE_SHARE_NONE, OPEN_EXISTING};
use windows::Win32::System::Pipes::WaitNamedPipeW;
use windows::Win32::UI::WindowsAndMessaging::{PostMessageW, WM_APP};

use wex_core::lock::{self, Submit};

/// Windows answered: wParam its NTSTATUS, lParam its sub-status; or
/// [`NO_PROVIDER`] in wParam when nothing could be handed over.
pub const WM_WEX_ANSWER: u32 = WM_APP + 41;

/// Nothing listened, or the pipe broke: Windows' own sign-in takes over.
pub const NO_PROVIDER: usize = usize::MAX;

/// Send `submit` to the credential provider of `session`; post the
/// answer to `hwnd`. `submit` (and its password) is wiped when done.
pub fn hand_over(hwnd: HWND, session: u32, submit: Submit) {
    let raw = hwnd.0 as isize;
    let spawned = std::thread::Builder::new().name("sign-in".into()).spawn(move || {
        let answer = exchange(session, &submit);
        drop(submit);
        let hwnd = HWND(raw as *mut _);
        let (wp, lp) = match answer {
            Some((status, sub)) => (status as u32 as usize, sub as isize),
            None => (NO_PROVIDER, 0),
        };
        unsafe {
            let _ = PostMessageW(Some(hwnd), WM_WEX_ANSWER, WPARAM(wp), LPARAM(lp));
        }
    });
    if spawned.is_err() {
        unsafe {
            let _ = PostMessageW(Some(hwnd), WM_WEX_ANSWER, WPARAM(NO_PROVIDER), LPARAM(0));
        }
    }
}

pub fn exchange(session: u32, submit: &Submit) -> Option<(i32, i32)> {
    let name: Vec<u16> = lock::pipe_name(session).encode_utf16().chain([0]).collect();
    // Windows' sign-in loads the provider as the session locks, the curtain
    // starts at the same time, and the provider makes one pipe instance at
    // a time: so the pipe may not be there yet, or busy. WaitNamedPipe
    // waits only for a busy one; a missing one is tried again until the
    // deadline.
    let deadline = std::time::Instant::now() + std::time::Duration::from_millis(3000);
    let h = loop {
        let left = deadline.saturating_duration_since(std::time::Instant::now()).as_millis() as u32;
        unsafe {
            let _ = WaitNamedPipeW(PCWSTR(name.as_ptr()), left.max(1));
        }
        let opened = unsafe {
            CreateFileW(
                PCWSTR(name.as_ptr()),
                (GENERIC_READ | GENERIC_WRITE).0,
                FILE_SHARE_NONE,
                None,
                OPEN_EXISTING,
                FILE_FLAGS_AND_ATTRIBUTES(0),
                None,
            )
        };
        match opened {
            Ok(h) => break h,
            Err(e) => {
                let again = e.code() == ERROR_FILE_NOT_FOUND.to_hresult() || e.code() == ERROR_PIPE_BUSY.to_hresult();
                if !again || std::time::Instant::now() >= deadline {
                    crate::log(&format!(
                        "wexplorer's credential provider isn't listening ({}); Windows' own sign-in takes over",
                        e.message()
                    ));
                    return None;
                }
                std::thread::sleep(std::time::Duration::from_millis(50));
            }
        }
    };
    let mut msg = submit.encode();
    let mut framed = (msg.len() as u32).to_le_bytes().to_vec();
    framed.extend_from_slice(&msg);
    lock::wipe_bytes(&mut msg);
    let mut sent = 0u32;
    let wrote = unsafe { WriteFile(h, Some(&framed), Some(&mut sent), None) }.is_ok() && sent as usize == framed.len();
    lock::wipe_bytes(&mut framed);
    let mut answer = [0u8; 12];
    let mut got = 0u32;
    let mut read = 0usize;
    while wrote && read < answer.len() {
        if unsafe { ReadFile(h, Some(&mut answer[read..]), Some(&mut got), None) }.is_err() || got == 0 {
            break;
        }
        read += got as usize;
    }
    unsafe {
        let _ = CloseHandle(h);
    }
    if !wrote {
        crate::log("couldn't hand the sign-in over; Windows' own sign-in takes over");
        return None;
    }
    let a = lock::decode_answer(&answer[..read]);
    if a.is_none() {
        crate::log("no answer from wexplorer's credential provider; Windows' own sign-in takes over");
    }
    a
}

/// Whether anyone on this PC set up a Windows Hello PIN (its keys live
/// under LocalService's profile, where only LocalSystem may look).
pub fn pin_set_up() -> bool {
    let root = std::env::var_os("SystemRoot").map(std::path::PathBuf::from).unwrap_or_else(|| r"C:\Windows".into());
    std::fs::read_dir(root.join(r"ServiceProfiles\LocalService\AppData\Local\Microsoft\Ngc"))
        .map(|mut d| d.next().is_some())
        .unwrap_or(false)
}
