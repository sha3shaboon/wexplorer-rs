//! Signed-in users (Remote Desktop sessions): who, in what state, and
//! disconnecting or signing them out.

use windows::core::PWSTR;
use windows::Win32::System::RemoteDesktop::*;
use windows::Win32::System::Threading::GetCurrentProcessId;

/// (session id, user name, state) for each session with someone signed in.
pub fn sessions() -> Vec<(u32, String, String)> {
    let mut out = Vec::new();
    unsafe {
        let mut info: *mut WTS_SESSION_INFOW = std::ptr::null_mut();
        let mut count = 0u32;
        if WTSEnumerateSessionsW(None, 0, 1, &mut info, &mut count).is_err() || info.is_null() {
            return out;
        }
        for s in std::slice::from_raw_parts(info, count as usize) {
            let mut buf = PWSTR::null();
            let mut len = 0u32;
            let name = if WTSQuerySessionInformationW(None, s.SessionId, WTSUserName, &mut buf, &mut len).is_ok() && !buf.is_null() {
                let n = buf.to_string().unwrap_or_default();
                WTSFreeMemory(buf.0 as *mut _);
                n
            } else {
                String::new()
            };
            let state = match s.State.0 {
                0 => "Active",
                1 => "Connected",
                4 => "Disconnected",
                _ => "",
            };
            out.push((s.SessionId, name, state.to_string()));
        }
        WTSFreeMemory(info as *mut _);
    }
    out
}

/// This process's session.
pub fn own_session() -> u32 {
    let mut s = 0u32;
    unsafe {
        let _ = ProcessIdToSessionId(GetCurrentProcessId(), &mut s);
    }
    s
}

pub fn disconnect(session: u32) -> windows::core::Result<()> {
    unsafe { WTSDisconnectSession(None, session, false) }
}

pub fn sign_out(session: u32) -> windows::core::Result<()> {
    unsafe { WTSLogoffSession(None, session, false) }
}
