//! Icons for windows and files, converted to Direct2D bitmaps.

use windows::core::{PCWSTR, PWSTR};
use windows::Win32::Foundation::{CloseHandle, HWND, LPARAM, MAX_PATH, WPARAM};
use windows::Win32::Graphics::Direct2D::ID2D1Bitmap1;
use windows::Win32::Storage::FileSystem::{SearchPathW, FILE_ATTRIBUTE_NORMAL, FILE_FLAGS_AND_ATTRIBUTES};
use windows::Win32::System::Threading::{OpenProcess, QueryFullProcessImageNameW, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION};
use windows::Win32::UI::Shell::{SHDefExtractIconW, SHGetFileInfoW, SHFILEINFOW, SHGFI_FLAGS, SHGFI_ICONLOCATION, SHGFI_USEFILEATTRIBUTES};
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

/// An icon's size in pixels.
pub fn icon_size(icon: HICON) -> Option<(u32, u32)> {
    use windows::Win32::Graphics::Gdi::{DeleteObject, GetObjectW, BITMAP};
    unsafe {
        let mut info = ICONINFO::default();
        GetIconInfo(icon, &mut info).ok()?;
        let mut bm = BITMAP::default();
        let src = if info.hbmColor.is_invalid() { info.hbmMask } else { info.hbmColor };
        let got = GetObjectW(src.into(), std::mem::size_of::<BITMAP>() as i32, Some(&mut bm as *mut _ as *mut _));
        let _ = DeleteObject(info.hbmColor.into());
        let _ = DeleteObject(info.hbmMask.into());
        if got == 0 {
            return None;
        }
        // A mask-only icon stacks its AND and XOR masks.
        let h = if info.hbmColor.is_invalid() { bm.bmHeight / 2 } else { bm.bmHeight };
        Some((bm.bmWidth.max(0) as u32, h.max(0) as u32))
    }
}

/// An icon's pixels as premultiplied BGRA, scaled to `px` x `px`.
fn icon_pixels(gfx: &Gfx, icon: HICON, px: u32) -> Option<Vec<u8>> {
    use windows::Win32::Graphics::Imaging::*;
    unsafe {
        let wic = gfx.wic.CreateBitmapFromHICON(icon).ok()?;
        let scaler = gfx.wic.CreateBitmapScaler().ok()?;
        scaler.Initialize(&wic, px, px, WICBitmapInterpolationModeFant).ok()?;
        let conv = gfx.wic.CreateFormatConverter().ok()?;
        conv.Initialize(&scaler, &GUID_WICPixelFormat32bppPBGRA, WICBitmapDitherTypeNone, None, 0.0, WICBitmapPaletteTypeMedianCut).ok()?;
        let mut out = vec![0u8; (px * px * 4) as usize];
        conv.CopyPixels(std::ptr::null(), px * 4, &mut out).ok()?;
        Some(out)
    }
}

/// Whether two icons look the same at `px` (the same picture, whatever
/// sizes they were made at).
fn same_picture(gfx: &Gfx, a: HICON, b: HICON, px: u32) -> bool {
    match (icon_pixels(gfx, a, px), icon_pixels(gfx, b, px)) {
        (Some(x), Some(y)) => {
            let diff: u64 = x.iter().zip(&y).map(|(p, q)| p.abs_diff(*q) as u64).sum();
            // Different resolutions of one icon are drawn a little
            // differently; a different picture differs by far more.
            diff / (x.len() as u64).max(1) < 12
        }
        _ => false,
    }
}

/// The icon a window shows, asking it with a short timeout so a hung app
/// cannot stall the shell. Falls back to its class icon and then to its
/// executable's icon. `size_px` picks the best resolution: a window's icon
/// is often only 32 pixels, so when it is the executable's own icon, that
/// is taken from the executable at the size needed instead of enlarged.
pub fn window_icon(gfx: &Gfx, hwnd: HWND, size_px: u32) -> Option<ID2D1Bitmap1> {
    let found = window_hicon(hwnd, size_px);
    if let Some(h) = found {
        let small = icon_size(h).is_some_and(|(w, _)| w < size_px);
        if small {
            if let Some(sharper) = window_exe(hwnd).and_then(|exe| exe_icon_like(gfx, &exe, h, size_px)) {
                return Some(sharper);
            }
        }
        if let Some(b) = bitmap_from_hicon(gfx, h) {
            return Some(b);
        }
    }
    let exe = window_exe(hwnd)?;
    file_icon(gfx, &exe, size_px)
}

/// The executable's icon at `size_px`, if it is the picture `like` shows.
fn exe_icon_like(gfx: &Gfx, exe: &str, like: HICON, size_px: u32) -> Option<ID2D1Bitmap1> {
    let icon = extract_icon(exe, size_px)?;
    let (w, _) = icon_size(icon.0)?;
    if w < size_px.min(256) || !same_picture(gfx, icon.0, like, 32) {
        return None;
    }
    bitmap_from_hicon(gfx, icon.0)
}

/// The icon `path` shows (its own, or its type's) at `size_px`.
fn extract_icon(path: &str, size_px: u32) -> Option<OwnedIcon> {
    unsafe {
        let p = wide(path);
        let mut sfi = SHFILEINFOW::default();
        if SHGetFileInfoW(
            PCWSTR(p.as_ptr()),
            FILE_FLAGS_AND_ATTRIBUTES(0),
            Some(&mut sfi),
            std::mem::size_of::<SHFILEINFOW>() as u32,
            SHGFI_ICONLOCATION,
        ) == 0
        {
            return None;
        }
        let loc = from_wide(&sfi.szDisplayName);
        let loc = if loc.is_empty() { path.to_owned() } else { loc };
        let lw = wide(&loc);
        let mut icon = HICON::default();
        let size = (size_px.min(256) & 0xffff) | (16 << 16);
        if SHDefExtractIconW(PCWSTR(lw.as_ptr()), sfi.iIcon, 0, Some(&mut icon), None, size).is_ok() && !icon.is_invalid() {
            Some(OwnedIcon(icon))
        } else {
            None
        }
    }
}

/// The window's own icon handle (not owned: the window keeps it).
fn window_hicon(hwnd: HWND, size_px: u32) -> Option<HICON> {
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
                return Some(h);
            }
        }
        for idx in [GCLP_HICON, GCLP_HICONSM] {
            let h = HICON(GetClassLongPtrW(hwnd, idx) as *mut _);
            if !h.is_invalid() {
                return Some(h);
            }
        }
        None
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
            // Where the icon lives (often the file itself, index 0), at the size asked.
            if let Some(b) = extract_icon(full, size_px).and_then(|icon| bitmap_from_hicon(gfx, icon.0)) {
                return Some(b);
            }
            if let Some(b) = shell_icon(gfx, full, SHGFI_FLAGS(0), size_px) {
                return Some(b);
            }
        }
        // Not on disk (URL, App Paths name...): the generic icon for its extension.
        let ext = std::path::Path::new(&path).extension().map(|e| format!(".{}", e.to_string_lossy())).unwrap_or_else(|| ".exe".into());
        shell_icon(gfx, &ext, SHGFI_USEFILEATTRIBUTES, size_px)
    }
}

/// The shell's icon for `path` from its system image list: the 48-pixel or
/// 256-pixel list when more than 32 pixels are needed, rather than
/// enlarging the 32-pixel one.
unsafe fn shell_icon(gfx: &Gfx, path: &str, extra: SHGFI_FLAGS, size_px: u32) -> Option<ID2D1Bitmap1> {
    use windows::Win32::UI::Controls::{IImageList, ILD_TRANSPARENT};
    use windows::Win32::UI::Shell::{SHGetImageList, SHGFI_SYSICONINDEX, SHIL_EXTRALARGE, SHIL_JUMBO, SHIL_LARGE};
    let p = wide(path);
    let mut sfi = SHFILEINFOW::default();
    let ok = unsafe {
        SHGetFileInfoW(
            PCWSTR(p.as_ptr()),
            FILE_ATTRIBUTE_NORMAL,
            Some(&mut sfi),
            std::mem::size_of::<SHFILEINFOW>() as u32,
            SHGFI_SYSICONINDEX | extra,
        )
    };
    if ok == 0 {
        return None;
    }
    let list = if size_px > 48 {
        SHIL_JUMBO
    } else if size_px > 32 {
        SHIL_EXTRALARGE
    } else {
        SHIL_LARGE
    };
    let images: IImageList = unsafe { SHGetImageList(list as i32) }.ok()?;
    let icon = OwnedIcon(unsafe { images.GetIcon(sfi.iIcon, ILD_TRANSPARENT.0) }.ok()?);
    bitmap_from_hicon(gfx, icon.0)
}
