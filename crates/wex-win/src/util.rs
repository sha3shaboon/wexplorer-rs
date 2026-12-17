//! Small helpers for talking to Win32.

use windows::Win32::Foundation::{LPARAM, WPARAM};

/// NUL-terminated UTF-16 copy of `s`.
pub fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

/// String from a UTF-16 buffer, stopping at the first NUL.
pub fn from_wide(buf: &[u16]) -> String {
    let end = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
    String::from_utf16_lossy(&buf[..end])
}

/// Signed x coordinate packed in an `LPARAM` (`GET_X_LPARAM`).
pub fn x_of(lp: LPARAM) -> i32 {
    (lp.0 & 0xffff) as u16 as i16 as i32
}

/// Signed y coordinate packed in an `LPARAM` (`GET_Y_LPARAM`).
pub fn y_of(lp: LPARAM) -> i32 {
    ((lp.0 >> 16) & 0xffff) as u16 as i16 as i32
}

pub fn loword(wp: WPARAM) -> u32 {
    (wp.0 & 0xffff) as u32
}

pub fn hiword(wp: WPARAM) -> u32 {
    ((wp.0 >> 16) & 0xffff) as u32
}

/// Expand `%VAR%` references.
pub fn expand_env(s: &str) -> String {
    use windows::core::PCWSTR;
    use windows::Win32::System::Environment::ExpandEnvironmentStringsW;
    if !s.contains('%') {
        return s.to_owned();
    }
    let src = wide(s);
    let mut buf = vec![0u16; 32 * 1024];
    let n = unsafe { ExpandEnvironmentStringsW(PCWSTR(src.as_ptr()), Some(&mut buf)) } as usize;
    if n == 0 || n > buf.len() {
        return s.to_owned();
    }
    from_wide(&buf)
}

/// `WM_MOUSEHOVER` (TrackMouseEvent with `TME_HOVER`).
pub const WM_MOUSEHOVER: u32 = 0x02A1;

/// `WM_MOUSELEAVE` (declared in the Controls headers, needed everywhere).
pub const WM_MOUSELEAVE: u32 = 0x02A3;
