//! Shell namespace helpers shared by Start, the desktop and the extension
//! host: strings from the shell, items from parsing names, and icons or
//! thumbnails as premultiplied pixels.

use windows::core::{Interface, PCWSTR, PWSTR};
use windows::Win32::Foundation::SIZE;
use windows::Win32::Graphics::Gdi::{DeleteObject, HPALETTE};
use windows::Win32::Graphics::Imaging::*;
use windows::Win32::System::Com::CoTaskMemFree;
use windows::Win32::UI::Shell::*;

use wex_win::util::wide;

/// A shell-allocated string, freed after copying.
pub unsafe fn take_string(p: PWSTR) -> String {
    let s = unsafe { p.to_string() }.unwrap_or_default();
    unsafe { CoTaskMemFree(Some(p.0 as *const _)) };
    s
}

/// An item from its parsing name: a path, or `::{CLSID}` for system folders.
pub fn item_from_parsing_name(name: &str) -> windows::core::Result<IShellItem> {
    let w = wide(name);
    unsafe { SHCreateItemFromParsingName(PCWSTR(w.as_ptr()), None) }
}

pub fn display_name(item: &IShellItem, sigdn: SIGDN) -> String {
    unsafe { item.GetDisplayName(sigdn).map(|p| take_string(p)).unwrap_or_default() }
}

/// The item's image as `px` x `px` premultiplied BGRA: its icon, or with
/// `thumbnail` a picture of its content where there is one. Pictures that
/// are not square are fitted and centered.
pub unsafe fn icon_pixels(item: &IShellItem, px: u32, thumbnail: bool, wic: &IWICImagingFactory) -> Option<Vec<u8>> {
    unsafe {
        let factory: IShellItemImageFactory = item.cast().ok()?;
        // Thumbnail only: without one, Windows would hand back the type's icon,
        // which the caller asks for itself (and remembers as icon-only).
        let flags = if thumbnail { SIIGBF_RESIZETOFIT | SIIGBF_THUMBNAILONLY } else { SIIGBF_ICONONLY };
        let hbmp = factory.GetImage(SIZE { cx: px as i32, cy: px as i32 }, flags).ok()?;
        let result = (|| -> windows::core::Result<Vec<u8>> {
            let bmp = wic.CreateBitmapFromHBITMAP(hbmp, HPALETTE::default(), WICBitmapUsePremultipliedAlpha)?;
            let (mut w, mut h) = (0u32, 0u32);
            bmp.GetSize(&mut w, &mut h)?;
            let fit = (px as f32 / w.max(1) as f32).min(px as f32 / h.max(1) as f32);
            let (sw, sh) = (((w as f32 * fit).round() as u32).clamp(1, px), ((h as f32 * fit).round() as u32).clamp(1, px));
            let source: IWICBitmapSource = if (w, h) != (sw, sh) {
                let scaler = wic.CreateBitmapScaler()?;
                scaler.Initialize(&bmp, sw, sh, WICBitmapInterpolationModeFant)?;
                scaler.cast()?
            } else {
                bmp.cast()?
            };
            let conv = wic.CreateFormatConverter()?;
            conv.Initialize(&source, &GUID_WICPixelFormat32bppPBGRA, WICBitmapDitherTypeNone, None, 0.0, WICBitmapPaletteTypeMedianCut)?;
            let mut part = vec![0u8; (sw * sh * 4) as usize];
            conv.CopyPixels(std::ptr::null(), sw * 4, &mut part)?;
            // Thumbnails often come without alpha: all zero means opaque.
            if part.chunks_exact(4).all(|c| c[3] == 0) && thumbnail {
                part.chunks_exact_mut(4).for_each(|c| c[3] = 255);
            }
            let mut pixels = vec![0u8; (px * px * 4) as usize];
            let (ox, oy) = ((px - sw) / 2, (px - sh) / 2);
            for row in 0..sh {
                let src = (row * sw * 4) as usize;
                let dst = (((oy + row) * px + ox) * 4) as usize;
                pixels[dst..dst + (sw * 4) as usize].copy_from_slice(&part[src..src + (sw * 4) as usize]);
            }
            Ok(pixels)
        })();
        let _ = DeleteObject(hbmp.into());
        result.ok().filter(|p| p.chunks_exact(4).any(|c| c[3] != 0))
    }
}

/// An absolute item ID list, freed on drop.
pub struct Pidl(pub *mut windows::Win32::UI::Shell::Common::ITEMIDLIST);

impl Pidl {
    pub fn parse(name: &str) -> Option<Pidl> {
        let w = wide(name);
        let mut p = std::ptr::null_mut();
        unsafe { SHParseDisplayName(PCWSTR(w.as_ptr()), None, &mut p, 0, None) }.ok()?;
        (!p.is_null()).then_some(Pidl(p))
    }
}

impl Drop for Pidl {
    fn drop(&mut self) {
        unsafe { ILFree(Some(self.0 as *const _)) };
    }
}

/// The items named by parsing names, as one array. Items that no longer
/// exist are left out; with none left this fails.
pub fn item_array(keys: &[String]) -> windows::core::Result<IShellItemArray> {
    let pidls: Vec<Pidl> = keys.iter().filter_map(|k| Pidl::parse(k)).collect();
    if pidls.is_empty() {
        return Err(windows::core::Error::from(windows::Win32::Foundation::E_INVALIDARG));
    }
    let raw: Vec<*const windows::Win32::UI::Shell::Common::ITEMIDLIST> = pidls.iter().map(|p| p.0 as *const _).collect();
    unsafe { SHCreateShellItemArrayFromIDLists(&raw) }
}

/// A data object for the items (for the clipboard and drag and drop).
/// Items in different folders cannot share one; then only the items in the
/// first item's folder are used.
pub fn data_object(keys: &[String]) -> windows::core::Result<windows::Win32::System::Com::IDataObject> {
    let array = item_array(keys)?;
    match unsafe { array.BindToHandler(None, &BHID_DataObject) } {
        Ok(d) => Ok(d),
        Err(e) => {
            let first = keys.first().map(|k| parent_of(k)).unwrap_or_default();
            let same: Vec<String> = keys.iter().filter(|k| parent_of(k) == first).cloned().collect();
            if same.len() == keys.len() {
                return Err(e);
            }
            unsafe { item_array(&same)?.BindToHandler(None, &BHID_DataObject) }
        }
    }
}

fn parent_of(key: &str) -> String {
    std::path::Path::new(key).parent().map(|p| p.to_string_lossy().to_lowercase()).unwrap_or_default()
}
