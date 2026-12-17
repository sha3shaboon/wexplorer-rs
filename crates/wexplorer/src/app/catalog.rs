//! The installed apps, from the shell's Apps folder (`shell:AppsFolder`),
//! which merges the Start Menu folders of all users and the current user
//! with the registered Store (MSIX/AppX) apps, exactly as Windows' own
//! Start does.
//!
//! Scanning and icon extraction run on a worker thread. The last result is
//! cached on disk, so after a restart Start has every name and icon before
//! the scan even begins.

use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::time::Instant;

use windows::core::{Interface, PWSTR};
use windows::Win32::Foundation::{HWND, LPARAM, SIZE, WPARAM};
use windows::Win32::Graphics::Direct2D::ID2D1Bitmap1;
use windows::Win32::Graphics::Gdi::{DeleteObject, HPALETTE};
use windows::Win32::Graphics::Imaging::*;
use windows::Win32::Storage::EnhancedStorage::PKEY_Link_TargetParsingPath;
use windows::Win32::System::Com::{
    CoCreateInstance, CoInitializeEx, CoTaskMemFree, CoUninitialize, CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED, COINIT_DISABLE_OLE1DDE,
};
use windows::Win32::System::Threading::{GetCurrentThread, SetThreadPriority, THREAD_MODE_BACKGROUND_BEGIN};
use windows::Win32::UI::Shell::*;
use windows::Win32::UI::WindowsAndMessaging::{PostMessageW, WM_APP};

use wex_core::catalog::{decode_apps, decode_icons, encode_apps, encode_icons, sort_apps, App, IconPixels};
use wex_win::gfx::{DecodedImage, Gfx};

use super::log;

/// A [`CatalogMsg`] from the worker (`lParam` is a `Box<CatalogMsg>`).
pub const WM_WEX_CATALOG: u32 = WM_APP + 12;

pub enum CatalogMsg {
    Apps { apps: Vec<App>, from_cache: bool, ms: f64 },
    Icons(Vec<IconPixels>),
    Done { icons_ms: f64, extracted: usize },
}

/// An app icon: pixels until first drawn, then a Direct2D bitmap.
pub struct AppIcon {
    pub px: u32,
    pixels: Option<Vec<u8>>,
    bitmap: Option<ID2D1Bitmap1>,
}

#[derive(Default)]
pub struct Catalog {
    pub apps: Vec<App>,
    pub icons: HashMap<String, AppIcon>,
    /// A full scan has finished (not just the cache).
    pub scanned: bool,
    pub scanning: bool,
    pub last_scan: Option<Instant>,
    pub scan_ms: f64,
    pub icons_ms: f64,
    pub icons_done: bool,
    /// Icon size in pixels.
    pub icon_px: u32,
    /// Bumped whenever `apps` changes, so views rebuild their rows.
    pub revision: u64,
}

fn cache_dir() -> PathBuf {
    super::paths::state_dir().join("cache")
}

fn apps_cache() -> PathBuf {
    cache_dir().join("apps.txt")
}

fn icons_cache(px: u32) -> PathBuf {
    cache_dir().join(format!("icons-{px}.bin"))
}

impl Catalog {
    pub fn index_of(&self, id: &str) -> Option<usize> {
        self.apps.iter().position(|a| a.id == id)
    }

    /// The icon of app `id` as a bitmap, created on first use.
    pub fn bitmap(&mut self, gfx: &Gfx, id: &str) -> Option<ID2D1Bitmap1> {
        let icon = self.icons.get_mut(id)?;
        if icon.bitmap.is_none() {
            let pixels = icon.pixels.take()?;
            let img = DecodedImage { width: icon.px, height: icon.px, stride: icon.px * 4, pixels, source_size: (icon.px, icon.px) };
            icon.bitmap = gfx.bitmap_from_pixels(&img).ok();
        }
        icon.bitmap.clone()
    }

    pub fn apply(&mut self, msg: CatalogMsg) {
        match msg {
            CatalogMsg::Apps { apps, from_cache, ms } => {
                // A fresh scan replaces the cached list; the cache only fills an empty catalog.
                if (!from_cache || self.apps.is_empty()) && self.apps != apps {
                    self.apps = apps;
                    self.revision += 1;
                }
                if !from_cache {
                    self.scanned = true;
                    self.scan_ms = ms;
                    log::info(&format!("app catalog: {} apps in {ms:.0} ms", self.apps.len()));
                }
            }
            CatalogMsg::Icons(icons) => {
                for i in icons {
                    if i.px == self.icon_px {
                        self.icons.insert(i.id, AppIcon { px: i.px, pixels: Some(i.pixels), bitmap: None });
                    }
                }
            }
            CatalogMsg::Done { icons_ms, extracted } => {
                self.scanning = false;
                self.icons_done = true;
                self.icons_ms = icons_ms;
                log::info(&format!("app icons: {extracted} extracted in {icons_ms:.0} ms, {} total", self.icons.len()));
            }
        }
    }

    /// Scan again (in the background) unless a scan ran in the last `min_age_s` seconds.
    pub fn refresh(&mut self, controller: HWND, min_age_s: u64) {
        if self.scanning || self.last_scan.is_some_and(|t| t.elapsed().as_secs() < min_age_s) {
            return;
        }
        self.scanning = true;
        self.last_scan = Some(Instant::now());
        let use_cache = self.apps.is_empty();
        spawn_scan(controller, self.icon_px, use_cache);
    }
}

fn post(controller: isize, msg: CatalogMsg) {
    let ptr = Box::into_raw(Box::new(msg));
    unsafe {
        if PostMessageW(Some(HWND(controller as *mut _)), WM_WEX_CATALOG, WPARAM(0), LPARAM(ptr as isize)).is_err() {
            drop(Box::from_raw(ptr));
        }
    }
}

fn spawn_scan(controller: HWND, px: u32, use_cache: bool) {
    let target = controller.0 as isize;
    std::thread::spawn(move || unsafe {
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE);
        scan(target, px, use_cache);
        CoUninitialize();
    });
}

fn scan(target: isize, px: u32, use_cache: bool) {
    let mut cached: HashMap<String, IconPixels> =
        std::fs::read(icons_cache(px)).map(|b| decode_icons(&b)).unwrap_or_default().into_iter().map(|i| (i.id.clone(), i)).collect();
    if use_cache {
        let apps = std::fs::read_to_string(apps_cache()).map(|t| decode_apps(&t)).unwrap_or_default();
        if !apps.is_empty() {
            post(target, CatalogMsg::Apps { apps, from_cache: true, ms: 0.0 });
            post(target, CatalogMsg::Icons(cached.values().cloned().collect()));
        }
    }

    let t0 = Instant::now();
    let items = match unsafe { enumerate() } {
        Ok(v) => v,
        Err(e) => {
            log::error(&format!("app catalog: cannot read the Apps folder: {e}"));
            post(target, CatalogMsg::Done { icons_ms: 0.0, extracted: 0 });
            return;
        }
    };
    let mut apps: Vec<App> = items.iter().map(|(a, _)| a.clone()).collect();
    sort_apps(&mut apps);
    post(target, CatalogMsg::Apps { apps: apps.clone(), from_cache: false, ms: t0.elapsed().as_secs_f64() * 1000.0 });

    // Icons for apps the cache does not have, at low priority. (On a rescan
    // the UI already holds every cached icon, so only new ones are sent.)
    unsafe {
        let _ = SetThreadPriority(GetCurrentThread(), THREAD_MODE_BACKGROUND_BEGIN);
    }
    let t1 = Instant::now();
    let wic: Option<IWICImagingFactory> = unsafe { CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER).ok() };
    let mut batch = Vec::new();
    let mut extracted = 0;
    let mut seen = HashSet::new();
    for (app, item) in &items {
        if !seen.insert(app.id.clone()) || cached.contains_key(&app.id) {
            continue;
        }
        let Some(wic) = &wic else { break };
        if let Some(pixels) = unsafe { icon_pixels(item, px, wic) } {
            let icon = IconPixels { id: app.id.clone(), px, pixels };
            cached.insert(app.id.clone(), icon.clone());
            batch.push(icon);
            extracted += 1;
        }
        if batch.len() >= 24 {
            post(target, CatalogMsg::Icons(std::mem::take(&mut batch)));
        }
    }
    if !batch.is_empty() {
        post(target, CatalogMsg::Icons(batch));
    }
    let icons_ms = t1.elapsed().as_secs_f64() * 1000.0;

    // Save: only icons of apps that still exist.
    let _ = std::fs::create_dir_all(cache_dir());
    let _ = std::fs::write(apps_cache(), encode_apps(&apps));
    let keep: Vec<IconPixels> = apps.iter().filter_map(|a| cached.remove(&a.id)).collect();
    let _ = std::fs::write(icons_cache(px), encode_icons(&keep));
    post(target, CatalogMsg::Done { icons_ms, extracted });
}

unsafe fn take_string(p: PWSTR) -> String {
    let s = unsafe { p.to_string() }.unwrap_or_default();
    unsafe { CoTaskMemFree(Some(p.0 as *const _)) };
    s
}

/// Every item of the Apps folder, with the item kept for icon extraction.
unsafe fn enumerate() -> windows::core::Result<Vec<(App, IShellItem)>> {
    unsafe {
        let folder: IShellItem = SHGetKnownFolderItem(&FOLDERID_AppsFolder, KF_FLAG_DEFAULT, None)?;
        let items: IEnumShellItems = folder.BindToHandler(None, &BHID_EnumItems)?;
        let mut out = Vec::new();
        loop {
            let mut slot = [None];
            let mut fetched = 0u32;
            if items.Next(&mut slot, Some(&mut fetched)).is_err() || fetched == 0 {
                break;
            }
            let Some(item) = slot[0].take() else { break };
            let name = item.GetDisplayName(SIGDN_NORMALDISPLAY).map(|p| take_string(p)).unwrap_or_default();
            let id = item.GetDisplayName(SIGDN_PARENTRELATIVEPARSING).map(|p| take_string(p)).unwrap_or_default();
            if name.trim().is_empty() || id.is_empty() {
                continue;
            }
            let target = item
                .cast::<IShellItem2>()
                .ok()
                .and_then(|i2| i2.GetString(&PKEY_Link_TargetParsingPath).ok())
                .map(|p| take_string(p))
                .filter(|t| !t.is_empty());
            // Store apps are named "Package_PublisherId!AppId".
            let packaged = id.contains('!') && !id.contains('\\');
            out.push((App { id, name, target, packaged }, item));
        }
        Ok(out)
    }
}

/// The item's icon as `px` x `px` premultiplied BGRA.
unsafe fn icon_pixels(item: &IShellItem, px: u32, wic: &IWICImagingFactory) -> Option<Vec<u8>> {
    unsafe {
        let factory: IShellItemImageFactory = item.cast().ok()?;
        let hbmp = factory.GetImage(SIZE { cx: px as i32, cy: px as i32 }, SIIGBF_ICONONLY).ok()?;
        let result = (|| -> windows::core::Result<Vec<u8>> {
            let bmp = wic.CreateBitmapFromHBITMAP(hbmp, HPALETTE::default(), WICBitmapUsePremultipliedAlpha)?;
            let (mut w, mut h) = (0u32, 0u32);
            bmp.GetSize(&mut w, &mut h)?;
            let source: IWICBitmapSource = if (w, h) != (px, px) {
                let scaler = wic.CreateBitmapScaler()?;
                scaler.Initialize(&bmp, px, px, WICBitmapInterpolationModeFant)?;
                scaler.cast()?
            } else {
                bmp.cast()?
            };
            let conv = wic.CreateFormatConverter()?;
            conv.Initialize(&source, &GUID_WICPixelFormat32bppPBGRA, WICBitmapDitherTypeNone, None, 0.0, WICBitmapPaletteTypeMedianCut)?;
            let mut pixels = vec![0u8; (px * px * 4) as usize];
            conv.CopyPixels(std::ptr::null(), px * 4, &mut pixels)?;
            Ok(pixels)
        })();
        let _ = DeleteObject(hbmp.into());
        result.ok().filter(|p| p.chunks_exact(4).any(|c| c[3] != 0))
    }
}
