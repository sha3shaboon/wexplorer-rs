//! Icons for windows and files, converted to Direct2D bitmaps.

use windows::core::{PCWSTR, PWSTR};
use windows::Win32::Foundation::{CloseHandle, HWND, LPARAM, MAX_PATH, WPARAM};
use windows::Win32::Graphics::Direct2D::ID2D1Bitmap1;
use windows::Win32::Storage::FileSystem::{SearchPathW, FILE_ATTRIBUTE_NORMAL, FILE_FLAGS_AND_ATTRIBUTES};
use windows::Win32::System::Threading::{OpenProcess, QueryFullProcessImageNameW, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION};
use windows::Win32::UI::Shell::{
    SHDefExtractIconW, SHGetFileInfoW, SHFILEINFOW, SHGFI_FLAGS, SHGFI_ICON, SHGFI_ICONLOCATION, SHGFI_LARGEICON, SHGFI_USEFILEATTRIBUTES,
};
use windows::Win32::UI::WindowsAndMessaging::*;

use crate::gfx::Gfx;
use crate::util::{from_wide, wide};

/// Convert an icon to a bitmap. The icon is not destroyed.
pub fn bitmap_from_hicon(gfx: &Gfx, icon: HICON) -> Option<ID2D1Bitmap1> {
    unsafe {
        let wic = gfx.wic.CreateBitmapFromHICON(icon).ok()?;
        gfx.bitmap_from_wic(&windows::core::Interface::cast(&wic).ok()?).ok()
    }
}

/// An owned `HICON` that is destroyed on drop.
pub struct OwnedIcon(pub HICON);

impl Drop for OwnedIcon {
    fn drop(&mut self) {
        if !self.0.is_invalid() {
            unsafe {
                let _ = DestroyIcon(self.0);
            }
        }
    }
}

/// The icon a window shows, asking it with a short timeout so a hung app
/// cannot stall the shell. Falls back to its class icon and then to its
/// executable's icon. `size_px` picks the best resolution.
pub fn window_icon(gfx: &Gfx, hwnd: HWND, size_px: u32) -> Option<ID2D1Bitmap1> {
    unsafe {
        let ask = |kind: u32| -> HICON {
            let mut result = 0usize;
            let ok = SendMessageTimeoutW(
                hwnd,
                WM_GETICON,
                WPARAM(kind as usize),
                LPARAM(0),
                SMTO_ABORTIFHUNG | SMTO_BLOCK,
                100,
                Some(&mut result),
            );
            if ok.0 == 0 {
                HICON::default()
            } else {
                HICON(result as *mut _)
            }
        };
        let order: &[u32] = if size_px > 20 { &[ICON_BIG, ICON_SMALL2, ICON_SMALL] } else { &[ICON_SMALL2, ICON_SMALL, ICON_BIG] };
        for &k in order {
            let h = ask(k);
            if !h.is_invalid() {
                if let Some(b) = bitmap_from_hicon(gfx, h) {
                    return Some(b);
                }
            }
        }
        for idx in [GCLP_HICON, GCLP_HICONSM] {
            let h = HICON(GetClassLongPtrW(hwnd, idx) as *mut _);
            if !h.is_invalid() {
                if let Some(b) = bitmap_from_hicon(gfx, h) {
                    return Some(b);
                }
            }
        }
        let exe = window_exe(hwnd)?;
        file_icon(gfx, &exe, size_px)
    }
}

/// Full path of the executable that owns `hwnd`.
pub fn window_exe(hwnd: HWND) -> Option<String> {
    unsafe {
        let mut pid = 0u32;
        GetWindowThreadProcessId(hwnd, Some(&mut pid));
        if pid == 0 {
            return None;
        }
        let h = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid).ok()?;
        let mut buf = vec![0u16; 1024];
        let mut len = buf.len() as u32;
        let r = QueryFullProcessImageNameW(h, PROCESS_NAME_WIN32, PWSTR(buf.as_mut_ptr()), &mut len);
        let _ = CloseHandle(h);
        r.ok()?;
        Some(String::from_utf16_lossy(&buf[..len as usize]))
    }
}

/// Resolve a bare program name ("notepad.exe") to a full path via the search path.
pub fn resolve_program(name: &str) -> Option<String> {
    let n = wide(name);
    let ext = wide(".exe");
    let mut buf = vec![0u16; MAX_PATH as usize * 4];
    let len = unsafe { SearchPathW(None, PCWSTR(n.as_ptr()), PCWSTR(ext.as_ptr()), Some(&mut buf), None) };
    if len == 0 || len as usize > buf.len() {
        None
    } else {
        Some(from_wide(&buf))
    }
}

/// Icon for a file, program or folder at `size_px`.
pub fn file_icon(gfx: &Gfx, path: &str, size_px: u32) -> Option<ID2D1Bitmap1> {
    let path = crate::util::expand_env(path);
    let full = if path.contains('\\') || path.contains('/') { Some(path.clone()) } else { resolve_program(&path) };
    unsafe {
        if let Some(full) = &full {
            let p = wide(full);
            let mut sfi = SHFILEINFOW::default();
            // Where the icon lives (often the file itself, index 0).
            if SHGetFileInfoW(
                PCWSTR(p.as_ptr()),
                FILE_FLAGS_AND_ATTRIBUTES(0),
                Some(&mut sfi),
                std::mem::size_of::<SHFILEINFOW>() as u32,
                SHGFI_ICONLOCATION,
            ) != 0
            {
                let loc = from_wide(&sfi.szDisplayName);
                let loc = if loc.is_empty() { full.clone() } else { loc };
                let lw = wide(&loc);
                let mut icon = HICON::default();
                let size = (size_px.min(256) & 0xffff) | (16 << 16);
                if SHDefExtractIconW(PCWSTR(lw.as_ptr()), sfi.iIcon, 0, Some(&mut icon), None, size).is_ok() && !icon.is_invalid() {
                    let icon = OwnedIcon(icon);
                    if let Some(b) = bitmap_from_hicon(gfx, icon.0) {
                        return Some(b);
                    }
                }
            }
            if let Some(b) = shell_icon(gfx, full, SHGFI_FLAGS(0)) {
                return Some(b);
            }
        }
        // Not on disk (URL, App Paths name...): the generic icon for its extension.
        let ext = std::path::Path::new(&path).extension().map(|e| format!(".{}", e.to_string_lossy())).unwrap_or_else(|| ".exe".into());
        shell_icon(gfx, &ext, SHGFI_USEFILEATTRIBUTES)
    }
}

unsafe fn shell_icon(gfx: &Gfx, path: &str, extra: SHGFI_FLAGS) -> Option<ID2D1Bitmap1> {
    let p = wide(path);
    let mut sfi = SHFILEINFOW::default();
    let ok = unsafe {
        SHGetFileInfoW(
            PCWSTR(p.as_ptr()),
            FILE_ATTRIBUTE_NORMAL,
            Some(&mut sfi),
            std::mem::size_of::<SHFILEINFOW>() as u32,
            SHGFI_ICON | SHGFI_LARGEICON | extra,
        )
    };
    if ok == 0 || sfi.hIcon.is_invalid() {
        return None;
    }
    let icon = OwnedIcon(sfi.hIcon);
    bitmap_from_hicon(gfx, icon.0)
}
