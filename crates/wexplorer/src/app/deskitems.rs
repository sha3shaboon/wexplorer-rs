//! What is on the desktop: the merged user and public Desktop folders plus
//! the system icons (Recycle Bin, This PC...) turned on in Windows' desktop
//! icon settings. Scanned on a worker thread; icons follow in batches.

use std::collections::HashSet;
use std::time::{Instant, UNIX_EPOCH};

use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::Graphics::Imaging::{CLSID_WICImagingFactory, IWICImagingFactory};
use windows::Win32::System::Com::{
    CoCreateInstance, CoInitializeEx, CoTaskMemFree, CoUninitialize, CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED, COINIT_DISABLE_OLE1DDE,
};
use windows::Win32::System::Registry::{HKEY_CURRENT_USER, KEY_READ};
use windows::Win32::System::SystemServices::*;
use windows::Win32::UI::Shell::Common::ITEMIDLIST;
use windows::Win32::UI::Shell::*;
use windows::Win32::UI::WindowsAndMessaging::{PostMessageW, WM_APP};

use super::shellitem::{display_name, icon_pixels, item_from_parsing_name};
use super::{log, reg};

pub const WM_WEX_DESKSCAN: u32 = WM_APP + 14;

pub const RECYCLE_BIN: &str = "::{645FF040-5081-101B-9F08-00AA002F954E}";

/// System icons Windows can show on the desktop, and whether they are on by default.
const SYSTEM_ICONS: &[(&str, bool)] = &[
    ("::{20D04FE0-3AEA-1069-A2D8-08002B30309D}", false), // This PC
    ("::{59031A47-3F72-44A7-89C5-5595FE6B30EE}", false), // the user's files
    ("::{F02C1A0D-BE21-4350-88B0-7367FC96EF3C}", false), // Network
    (RECYCLE_BIN, true),
    ("::{5399E694-6CE5-4D6C-8FCE-1D8870FDCBA0}", false), // Control Panel
];

#[derive(Debug, Clone, PartialEq)]
pub struct DeskItem {
    /// Parsing name: a full path, or `::{CLSID}`.
    pub key: String,
    pub name: String,
    /// The name as it is edited when renaming (may include the extension).
    pub edit_name: String,
    pub folder: bool,
    pub link: bool,
    pub system: bool,
    pub can_rename: bool,
    pub can_delete: bool,
    /// Things can be dropped on it (folders, the Recycle Bin, programs).
    pub drop_target: bool,
    pub size: u64,
    pub modified: u64,
    pub kind: String,
    /// Changes when the icon may have changed.
    pub stamp: String,
}

pub enum DeskMsg {
    Items { generation: u64, items: Vec<DeskItem>, ms: f64 },
    Icons { generation: u64, px: u32, icons: Vec<(String, Vec<u8>)> },
    Done { generation: u64, extracted: usize, ms: f64 },
}

fn post(target: isize, msg: DeskMsg) {
    let ptr = Box::into_raw(Box::new(msg));
    unsafe {
        if PostMessageW(Some(HWND(target as *mut _)), WM_WEX_DESKSCAN, WPARAM(0), LPARAM(ptr as isize)).is_err() {
            drop(Box::from_raw(ptr));
        }
    }
}

/// Which system icons are turned on (Settings > Themes > Desktop icon settings).
fn system_icon_enabled(clsid_key: &str, default: bool) -> bool {
    let clsid = clsid_key.trim_start_matches("::");
    let path = r"Software\Microsoft\Windows\CurrentVersion\Explorer\HideDesktopIcons\NewStartPanel";
    match reg::open(HKEY_CURRENT_USER, path, KEY_READ).and_then(|k| k.get(clsid)) {
        Some(b) if b.len() >= 4 => u32::from_le_bytes([b[0], b[1], b[2], b[3]]) == 0,
        _ => default,
    }
}

/// Items in the Recycle Bin (for its full/empty icon).
fn recycle_bin_count() -> i64 {
    let mut info = SHQUERYRBINFO { cbSize: std::mem::size_of::<SHQUERYRBINFO>() as u32, ..Default::default() };
    unsafe { SHQueryRecycleBinW(None, &mut info) }.map(|_| info.i64NumItems).unwrap_or(0)
}

fn describe(item: &IShellItem) -> Option<DeskItem> {
    let key = display_name(item, SIGDN_DESKTOPABSOLUTEPARSING);
    let name = display_name(item, SIGDN_NORMALDISPLAY);
    if key.is_empty() || name.is_empty() {
        return None;
    }
    let edit_name = Some(display_name(item, SIGDN_PARENTRELATIVEEDITING)).filter(|s| !s.is_empty()).unwrap_or_else(|| name.clone());
    let mask = SFGAO_FOLDER | SFGAO_FILESYSTEM | SFGAO_LINK | SFGAO_CANRENAME | SFGAO_CANDELETE | SFGAO_DROPTARGET | SFGAO_STREAM;
    let attrs = unsafe { item.GetAttributes(mask) }.unwrap_or(SFGAO_FLAGS(0));
    let has = |f: SFGAO_FLAGS| attrs.0 & f.0 != 0;
    let system = key.starts_with("::");
    // Zip files are folders that are also files: treat them as files.
    let folder = has(SFGAO_FOLDER) && !has(SFGAO_STREAM);
    let (size, modified) = if system {
        (0, 0)
    } else {
        std::fs::metadata(&key)
            .map(|m| {
                let t = m.modified().ok().and_then(|t| t.duration_since(UNIX_EPOCH).ok()).map(|d| d.as_secs()).unwrap_or(0);
                (if m.is_file() { m.len() } else { 0 }, t)
            })
            .unwrap_or((0, 0))
    };
    let kind = if folder {
        String::new()
    } else {
        std::path::Path::new(&key).extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default()
    };
    let stamp = if key == RECYCLE_BIN { format!("{key}|{}", recycle_bin_count() > 0) } else { format!("{key}|{size}|{modified}") };
    Some(DeskItem {
        key,
        name,
        edit_name,
        folder,
        link: has(SFGAO_LINK),
        system,
        can_rename: has(SFGAO_CANRENAME),
        can_delete: has(SFGAO_CANDELETE),
        drop_target: has(SFGAO_DROPTARGET),
        size,
        modified,
        kind,
        stamp,
    })
}

/// Everything on the desktop, with the items kept for icon extraction.
fn enumerate() -> windows::core::Result<Vec<(DeskItem, IShellItem)>> {
    let mut out = Vec::new();
    let mut seen = HashSet::new();
    unsafe {
        let desktop = SHGetDesktopFolder()?;
        let mut list: Option<IEnumIDList> = None;
        let hr = desktop.EnumObjects(HWND::default(), (SHCONTF_FOLDERS.0 | SHCONTF_NONFOLDERS.0) as u32, &mut list);
        if hr.is_ok() {
            if let Some(list) = list {
                loop {
                    let mut pidl = [std::ptr::null_mut::<ITEMIDLIST>()];
                    let mut fetched = 0u32;
                    if list.Next(&mut pidl, Some(&mut fetched)).is_err() || fetched == 0 {
                        break;
                    }
                    let child = pidl[0];
                    let item: windows::core::Result<IShellItem> = SHCreateItemWithParent(None, &desktop, child);
                    CoTaskMemFree(Some(child as *const _));
                    let Ok(item) = item else { continue };
                    let Some(d) = describe(&item) else { continue };
                    if d.system {
                        // Only the system icons turned on in Windows' settings.
                        let on = SYSTEM_ICONS
                            .iter()
                            .find(|(k, _)| k.eq_ignore_ascii_case(&d.key))
                            .is_some_and(|(k, def)| system_icon_enabled(k, *def));
                        if !on {
                            continue;
                        }
                    }
                    if seen.insert(d.key.to_ascii_lowercase()) {
                        out.push((d, item));
                    }
                }
            }
        }
    }
    // System icons the enumeration does not list (some never are).
    for (k, def) in SYSTEM_ICONS {
        if !seen.contains(&k.to_ascii_lowercase()) && system_icon_enabled(k, *def) {
            if let Ok(item) = item_from_parsing_name(k) {
                if let Some(d) = describe(&item) {
                    seen.insert(d.key.to_ascii_lowercase());
                    out.push((d, item));
                }
            }
        }
    }
    Ok(out)
}

/// Scan the desktop on a worker thread. Icons are extracted for items whose
/// stamp is not in `known`.
pub fn spawn_scan(target: HWND, generation: u64, px: u32, known: HashSet<String>) {
    let target = target.0 as isize;
    log::spawn("deskitems", move || unsafe {
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE);
        scan(target, generation, px, &known);
        CoUninitialize();
    });
}

fn scan(target: isize, generation: u64, px: u32, known: &HashSet<String>) {
    let t0 = Instant::now();
    let found = match enumerate() {
        Ok(f) => f,
        Err(e) => {
            log::warn(&format!("desktop scan failed: {e}"));
            Vec::new()
        }
    };
    let items: Vec<DeskItem> = found.iter().map(|(d, _)| d.clone()).collect();
    post(target, DeskMsg::Items { generation, items, ms: t0.elapsed().as_secs_f64() * 1000.0 });
    let t1 = Instant::now();
    let wic: Option<IWICImagingFactory> = unsafe { CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER).ok() };
    let Some(wic) = wic else { return };
    let mut batch = Vec::new();
    let mut extracted = 0;
    for (d, item) in &found {
        if known.contains(&d.stamp) {
            continue;
        }
        // Pictures and videos show their content; folders and the rest their icon.
        let thumbnail = !d.system && !d.folder && !d.link;
        let thumb = if thumbnail { unsafe { icon_pixels(item, px, true, &wic) } } else { None };
        let pixels = thumb
            .or_else(|| if d.system { None } else { super::packicons::pixels_for(&wic, &d.key, d.folder, px) })
            .or_else(|| unsafe { icon_pixels(item, px, false, &wic) });
        if let Some(p) = pixels {
            batch.push((d.stamp.clone(), p));
            extracted += 1;
        }
        if batch.len() >= 8 {
            post(target, DeskMsg::Icons { generation, px, icons: std::mem::take(&mut batch) });
        }
    }
    if !batch.is_empty() {
        post(target, DeskMsg::Icons { generation, px, icons: batch });
    }
    post(target, DeskMsg::Done { generation, extracted, ms: t1.elapsed().as_secs_f64() * 1000.0 });
}

pub fn known_folder(id: &windows::core::GUID) -> Option<String> {
    let p = unsafe { SHGetKnownFolderPath(id, KNOWN_FOLDER_FLAG(0), None) }.ok()?;
    let s = unsafe { super::shellitem::take_string(p) };
    (!s.is_empty()).then_some(s)
}

/// The user's Desktop folder (where new and pasted items go).
pub fn user_desktop() -> Option<String> {
    known_folder(&FOLDERID_Desktop)
}

/// The folders whose contents show on the desktop.
pub fn desktop_folders() -> Vec<std::path::PathBuf> {
    [known_folder(&FOLDERID_Desktop), known_folder(&FOLDERID_PublicDesktop)].into_iter().flatten().map(std::path::PathBuf::from).collect()
}
