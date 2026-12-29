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

/// An icon as a bitmap of `size_px` pixels: a bigger icon is shrunk here,
/// once and smoothly, so it is then drawn pixel for pixel; one that is not
/// bigger is kept at its own size.
pub fn bitmap_at(gfx: &Gfx, icon: HICON, size_px: u32) -> Option<ID2D1Bitmap1> {
    use windows::Win32::Graphics::Imaging::*;
    let bigger = icon_size(icon).is_some_and(|(w, h)| w > size_px || h > size_px);
    if !bigger || size_px == 0 {
        return bitmap_from_hicon(gfx, icon);
    }
    unsafe {
        let wic = gfx.wic.CreateBitmapFromHICON(icon).ok()?;
        // Premultiplied first, so the transparent edge doesn't bleed its
        // (often black) colour into the shrunk picture.
        let pm = gfx.wic.CreateFormatConverter().ok()?;
        pm.Initialize(&wic, &GUID_WICPixelFormat32bppPBGRA, WICBitmapDitherTypeNone, None, 0.0, WICBitmapPaletteTypeMedianCut).ok()?;
        let scaler = gfx.wic.CreateBitmapScaler().ok()?;
        scaler.Initialize(&pm, size_px, size_px, WICBitmapInterpolationModeHighQualityCubic).ok()?;
        gfx.bitmap_from_wic(&windows::core::Interface::cast(&scaler).ok()?).ok()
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
        if let Some(b) = bitmap_at(gfx, h, size_px) {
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
    bitmap_at(gfx, icon.0, size_px)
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
        // Ask for a size the icon was drawn at: for any other size Windows
        // shrinks or grows the nearest one by dropping or doubling pixels,
        // which leaves jagged edges. A bigger one is shrunk smoothly by
        // `bitmap_at`.
        let want = native_sizes(&loc, sfi.iIcon).map_or(size_px.min(256), |sizes| pick_size(&sizes, size_px));
        let size = (want & 0xffff) | (16 << 16);
        if SHDefExtractIconW(PCWSTR(lw.as_ptr()), sfi.iIcon, 0, Some(&mut icon), None, size).is_ok() && !icon.is_invalid() {
            Some(OwnedIcon(icon))
        } else {
            None
        }
    }
}

/// The size to load from those an icon has: the smallest at least `need`
/// pixels (shrinking is smooth), else the largest.
pub fn pick_size(sizes: &[u32], need: u32) -> u32 {
    let need = need.clamp(1, 256);
    sizes.iter().copied().filter(|&s| s >= need).min().or_else(|| sizes.iter().copied().max()).unwrap_or(need)
}

/// The sizes, in pixels, drawn in the icon at `index` of `file` (an index
/// below 0 is a resource id, as in "file,-101"), or of an .ico file.
fn native_sizes(file: &str, index: i32) -> Option<Vec<u32>> {
    if file.to_ascii_lowercase().ends_with(".ico") {
        return ico_sizes(&std::fs::read(file).ok()?, 16);
    }
    use windows::Win32::System::LibraryLoader::*;
    unsafe {
        let w = wide(file);
        let module = LoadLibraryExW(PCWSTR(w.as_ptr()), None, LOAD_LIBRARY_AS_DATAFILE | LOAD_LIBRARY_AS_IMAGE_RESOURCE).ok()?;
        let sizes = (|| {
            // RT_GROUP_ICON is resource type 14.
            let group = PCWSTR(14 as *const u16);
            let name: Vec<u16>;
            let id = if index < 0 {
                PCWSTR(index.unsigned_abs() as usize as *const u16)
            } else {
                let mut names: Vec<ResName> = Vec::new();
                let _ = EnumResourceNamesW(Some(module), group, Some(collect_name), &mut names as *mut _ as isize);
                match names.into_iter().nth(index as usize)? {
                    ResName::Id(n) => PCWSTR(n as usize as *const u16),
                    ResName::Name(s) => {
                        name = s;
                        PCWSTR(name.as_ptr())
                    }
                }
            };
            let res = FindResourceW(Some(module), id, group);
            if res.is_invalid() {
                return None;
            }
            let len = SizeofResource(Some(module), res) as usize;
            let data = LoadResource(Some(module), res).ok()?;
            let ptr = LockResource(data) as *const u8;
            if ptr.is_null() || len < 6 {
                return None;
            }
            ico_sizes(std::slice::from_raw_parts(ptr, len), 14)
        })();
        let _ = windows::Win32::Foundation::FreeLibrary(module);
        sizes
    }
}

enum ResName {
    Id(u16),
    Name(Vec<u16>),
}

unsafe extern "system" fn collect_name(_: windows::Win32::Foundation::HMODULE, _: PCWSTR, name: PCWSTR, out: isize) -> windows::core::BOOL {
    let names = unsafe { &mut *(out as *mut Vec<ResName>) };
    let raw = name.0 as usize;
    if raw <= 0xffff {
        names.push(ResName::Id(raw as u16));
    } else {
        let mut v: Vec<u16> = unsafe { name.as_wide() }.to_vec();
        v.push(0);
        names.push(ResName::Name(v));
    }
    true.into()
}

/// The sizes listed in an icon directory: an .ico file's (16-byte entries)
/// or a group icon resource's (14-byte entries). A width of 0 means 256.
pub fn ico_sizes(data: &[u8], entry: usize) -> Option<Vec<u32>> {
    if data.len() < 6 || u16::from_le_bytes([data[2], data[3]]) != 1 {
        return None;
    }
    let count = u16::from_le_bytes([data[4], data[5]]) as usize;
    let mut sizes: Vec<u32> = (0..count).filter_map(|i| data.get(6 + i * entry)).map(|&w| if w == 0 { 256 } else { w as u32 }).collect();
    sizes.sort_unstable();
    sizes.dedup();
    (!sizes.is_empty()).then_some(sizes)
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
            if let Some(b) = extract_icon(full, size_px).and_then(|icon| bitmap_at(gfx, icon.0, size_px)) {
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
    bitmap_at(gfx, icon.0, size_px)
}

/// A picture from an icon pack (PNG or anything WIC reads, or SVG drawn by
/// Direct2D) at `px` × `px`, fitted and centred, as premultiplied BGRA.
/// Works on any thread with COM started.
pub fn picture_pixels(wic: &windows::Win32::Graphics::Imaging::IWICImagingFactory, path: &std::path::Path, px: u32) -> Option<Vec<u8>> {
    let svg = path.extension().is_some_and(|e| e.eq_ignore_ascii_case("svg"));
    let pixels = if svg { svg_pixels(wic, path, px) } else { raster_pixels(wic, path, px) };
    pixels.ok().filter(|p| p.chunks_exact(4).any(|c| c[3] != 0))
}

fn raster_pixels(
    wic: &windows::Win32::Graphics::Imaging::IWICImagingFactory,
    path: &std::path::Path,
    px: u32,
) -> windows::core::Result<Vec<u8>> {
    use windows::core::Interface;
    use windows::Win32::Foundation::GENERIC_READ;
    use windows::Win32::Graphics::Imaging::*;
    unsafe {
        let name = wide(&path.to_string_lossy());
        let dec = wic.CreateDecoderFromFilename(PCWSTR(name.as_ptr()), None, GENERIC_READ, WICDecodeMetadataCacheOnDemand)?;
        let frame = dec.GetFrame(0)?;
        let (mut w, mut h) = (0u32, 0u32);
        frame.GetSize(&mut w, &mut h)?;
        let fit = (px as f32 / w.max(1) as f32).min(px as f32 / h.max(1) as f32);
        let (sw, sh) = (((w as f32 * fit).round() as u32).clamp(1, px), ((h as f32 * fit).round() as u32).clamp(1, px));
        let conv = wic.CreateFormatConverter()?;
        conv.Initialize(&frame, &GUID_WICPixelFormat32bppPBGRA, WICBitmapDitherTypeNone, None, 0.0, WICBitmapPaletteTypeMedianCut)?;
        let source: IWICBitmapSource = if (w, h) != (sw, sh) {
            let scaler = wic.CreateBitmapScaler()?;
            scaler.Initialize(&conv, sw, sh, WICBitmapInterpolationModeHighQualityCubic)?;
            scaler.cast()?
        } else {
            conv.cast()?
        };
        let mut part = vec![0u8; (sw * sh * 4) as usize];
        source.CopyPixels(std::ptr::null(), sw * 4, &mut part)?;
        let mut pixels = vec![0u8; (px * px * 4) as usize];
        let (ox, oy) = ((px - sw) / 2, (px - sh) / 2);
        for row in 0..sh {
            let src = (row * sw * 4) as usize;
            let dst = (((oy + row) * px + ox) * 4) as usize;
            pixels[dst..dst + (sw * 4) as usize].copy_from_slice(&part[src..src + (sw * 4) as usize]);
        }
        Ok(pixels)
    }
}

fn svg_pixels(
    wic: &windows::Win32::Graphics::Imaging::IWICImagingFactory,
    path: &std::path::Path,
    px: u32,
) -> windows::core::Result<Vec<u8>> {
    use windows::core::{w, Interface};
    use windows::Win32::Graphics::Direct2D::Common::*;
    use windows::Win32::Graphics::Direct2D::*;
    use windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM;
    use windows::Win32::Graphics::Imaging::*;
    let bytes = std::fs::read(path).map_err(|_| windows::core::Error::from(windows::Win32::Foundation::E_FAIL))?;
    unsafe {
        let stream = windows::Win32::UI::Shell::SHCreateMemStream(Some(&bytes))
            .ok_or(windows::core::Error::from(windows::Win32::Foundation::E_OUTOFMEMORY))?;
        let factory: ID2D1Factory1 = D2D1CreateFactory(D2D1_FACTORY_TYPE_SINGLE_THREADED, None)?;
        let bitmap = wic.CreateBitmap(px, px, &GUID_WICPixelFormat32bppPBGRA, WICBitmapCacheOnLoad)?;
        let props = D2D1_RENDER_TARGET_PROPERTIES {
            r#type: D2D1_RENDER_TARGET_TYPE_SOFTWARE,
            pixelFormat: D2D1_PIXEL_FORMAT { format: DXGI_FORMAT_B8G8R8A8_UNORM, alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED },
            dpiX: 96.0,
            dpiY: 96.0,
            ..Default::default()
        };
        let rt = factory.CreateWicBitmapRenderTarget(&bitmap, &props)?;
        let dc: ID2D1DeviceContext5 = rt.cast()?;
        let size = D2D_SIZE_F { width: px as f32, height: px as f32 };
        let doc = dc.CreateSvgDocument(&stream, size)?;
        // Drawn to fit: a picture with a size and no viewBox gets one.
        let root = doc.GetRoot()?;
        if !root.IsAttributeSpecified(w!("viewBox"), None).as_bool() {
            let mut lw = D2D1_SVG_LENGTH::default();
            let mut lh = D2D1_SVG_LENGTH::default();
            let len = std::mem::size_of::<D2D1_SVG_LENGTH>() as u32;
            let got_w = root.GetAttributeValue2(w!("width"), D2D1_SVG_ATTRIBUTE_POD_TYPE_LENGTH, &mut lw as *mut _ as *mut _, len).is_ok();
            let got_h = root.GetAttributeValue2(w!("height"), D2D1_SVG_ATTRIBUTE_POD_TYPE_LENGTH, &mut lh as *mut _ as *mut _, len).is_ok();
            if got_w
                && got_h
                && lw.units == D2D1_SVG_LENGTH_UNITS_NUMBER
                && lh.units == D2D1_SVG_LENGTH_UNITS_NUMBER
                && lw.value > 0.0
                && lh.value > 0.0
            {
                let vb = D2D1_SVG_VIEWBOX { x: 0.0, y: 0.0, width: lw.value, height: lh.value };
                let _ = root.SetAttributeValue2(
                    w!("viewBox"),
                    D2D1_SVG_ATTRIBUTE_POD_TYPE_VIEWBOX,
                    &vb as *const _ as *const _,
                    std::mem::size_of::<D2D1_SVG_VIEWBOX>() as u32,
                );
            }
        }
        let full = D2D1_SVG_LENGTH { value: 100.0, units: D2D1_SVG_LENGTH_UNITS_PERCENTAGE };
        let len = std::mem::size_of::<D2D1_SVG_LENGTH>() as u32;
        let _ = root.SetAttributeValue2(w!("width"), D2D1_SVG_ATTRIBUTE_POD_TYPE_LENGTH, &full as *const _ as *const _, len);
        let _ = root.SetAttributeValue2(w!("height"), D2D1_SVG_ATTRIBUTE_POD_TYPE_LENGTH, &full as *const _ as *const _, len);
        dc.BeginDraw();
        dc.Clear(Some(&D2D1_COLOR_F { r: 0.0, g: 0.0, b: 0.0, a: 0.0 }));
        dc.DrawSvgDocument(&doc);
        dc.EndDraw(None, None)?;
        let mut pixels = vec![0u8; (px * px * 4) as usize];
        bitmap.CopyPixels(std::ptr::null(), px * 4, &mut pixels)?;
        Ok(pixels)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn picks_a_size_the_icon_has() {
        let sizes = [16, 24, 32, 48, 256];
        assert_eq!(pick_size(&sizes, 30), 32);
        assert_eq!(pick_size(&sizes, 36), 48);
        assert_eq!(pick_size(&sizes, 48), 48);
        assert_eq!(pick_size(&sizes, 60), 256);
        // Nothing big enough: the largest, enlarged smoothly.
        assert_eq!(pick_size(&[16, 32], 48), 32);
    }

    #[test]
    fn reads_icon_directories() {
        // An .ico header with entries 16 px, 256 px (written as 0), 32 px.
        let mut ico = vec![0, 0, 1, 0, 3, 0];
        for w in [16u8, 0, 32] {
            let mut e = vec![0u8; 16];
            e[0] = w;
            e[1] = w;
            ico.extend(e);
        }
        assert_eq!(ico_sizes(&ico, 16), Some(vec![16, 32, 256]));
        assert_eq!(ico_sizes(&[0, 0, 2, 0, 0, 0], 16), None, "a cursor file");
    }
}
