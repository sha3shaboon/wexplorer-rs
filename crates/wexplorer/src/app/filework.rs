//! The work behind Files' tools (M21), off the UI thread: picture sizes
//! and resizing (WIC), which programs hold a file (Restart Manager),
//! finding duplicates (size, then SHA-256), and renaming in an order that
//! never collides.

use std::path::{Path, PathBuf};

use windows::core::{Interface, HSTRING, PWSTR};
use windows::Win32::Foundation::{GENERIC_READ, GENERIC_WRITE, HWND, LPARAM, WPARAM};
use windows::Win32::Graphics::Imaging::*;
use windows::Win32::System::Com::*;
use windows::Win32::System::RestartManager::*;
use windows::Win32::UI::WindowsAndMessaging::PostMessageW;

use wex_core::filetools::{self, Dup, Format, ResizeSpec};
use wex_core::i18n::tx;

/// News from a worker (lParam: a boxed [`News`]).
pub const WM_WEX_FILETOOL: u32 = windows::Win32::UI::WindowsAndMessaging::WM_APP + 0x71;

/// A program holding a file.
#[derive(Debug, Clone, PartialEq)]
pub struct Holder {
    pub pid: u32,
    pub name: String,
    /// "App", "Service", "Explorer", "Console", "Critical" or "This shell".
    pub kind: &'static str,
}

#[derive(Debug)]
pub enum News {
    /// Picture sizes (path, width, height; 0×0: couldn't read).
    Sizes(Vec<(String, u32, u32)>),
    /// Resizing: done so far, of all, and the last error if any.
    Resized {
        done: usize,
        of: usize,
        failed: Vec<String>,
    },
    Holders(Result<Vec<Holder>, String>),
    /// Scanning for duplicates: files looked at.
    Scanning(usize),
    Duplicates(Vec<Vec<Dup>>),
}

/// The tool a piece of news is for (stale news is dropped).
pub struct Msg {
    pub id: u64,
    pub news: News,
}

fn post(to: isize, id: u64, news: News) {
    let raw = Box::into_raw(Box::new(Msg { id, news }));
    unsafe {
        if PostMessageW(Some(HWND(to as *mut _)), WM_WEX_FILETOOL, WPARAM(0), LPARAM(raw as isize)).is_err() {
            drop(Box::from_raw(raw));
        }
    }
}

fn with_wic<T>(f: impl FnOnce(&IWICImagingFactory) -> T) -> Option<T> {
    unsafe {
        let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
        let wic: Option<IWICImagingFactory> = CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER).ok();
        let out = wic.as_ref().map(f);
        CoUninitialize();
        out
    }
}

fn picture_size(wic: &IWICImagingFactory, path: &str) -> Option<(u32, u32)> {
    unsafe {
        let dec = wic.CreateDecoderFromFilename(&HSTRING::from(path), None, GENERIC_READ, WICDecodeMetadataCacheOnDemand).ok()?;
        let frame = dec.GetFrame(0).ok()?;
        let (mut w, mut h) = (0, 0);
        frame.GetSize(&mut w, &mut h).ok()?;
        Some((w, h))
    }
}

/// One picture's size (the self-test reads its results back).
pub fn picture_size_of(path: &str) -> Option<(u32, u32)> {
    with_wic(|wic| picture_size(wic, path)).flatten()
}

/// Read the pictures' sizes (headers only).
pub fn spawn_sizes(to: isize, id: u64, paths: Vec<String>) {
    super::log::spawn("filework", move || {
        let sizes = with_wic(|wic| {
            paths
                .iter()
                .map(|p| {
                    let (w, h) = picture_size(wic, p).unwrap_or((0, 0));
                    (p.clone(), w, h)
                })
                .collect()
        })
        .unwrap_or_default();
        post(to, id, News::Sizes(sizes));
    });
}

fn container_for(ext: &str) -> Option<windows::core::GUID> {
    Some(match ext.to_ascii_lowercase().as_str() {
        "jpg" | "jpeg" => GUID_ContainerFormatJpeg,
        "png" => GUID_ContainerFormatPng,
        "bmp" => GUID_ContainerFormatBmp,
        "gif" => GUID_ContainerFormatGif,
        "tif" | "tiff" => GUID_ContainerFormatTiff,
        _ => return None,
    })
}

/// Where a resized picture goes, and the name it ends up with (a format
/// Windows can't write, such as WebP or HEIC, becomes PNG).
pub fn resized_path(path: &str, spec: &ResizeSpec) -> PathBuf {
    let p = Path::new(path);
    let name = p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    let mut out = filetools::resized_name(&name, spec);
    let (stem, ext) = filetools::split_name(&out, false);
    if container_for(ext).is_none() {
        out = format!("{stem}.png");
    }
    p.with_file_name(out)
}

fn resize_one(wic: &IWICImagingFactory, path: &str, spec: &ResizeSpec) -> Result<bool, String> {
    resize_to(wic, path, spec, resized_path(path, spec))
}

/// `path` scaled to `percent` of its size (100: only converted) as
/// `format`, written beside it under a name not yet taken. The new file's
/// path, or None when there was nothing to do.
pub fn scale_picture(path: &str, percent: u32, format: Format) -> Result<Option<PathBuf>, String> {
    let spec = ResizeSpec { size: filetools::Size::Scale(percent), shrink_only: false, format, ..Default::default() };
    let want = resized_path(path, &spec);
    let out = free_name(&want);
    let made = with_wic(|wic| resize_to(wic, path, &spec, out.clone())).ok_or("Windows Imaging isn't available")??;
    Ok(made.then_some(out))
}

/// `p`, or `p (2)`, `p (3)`… where `p` is taken.
pub fn free_name(p: &Path) -> PathBuf {
    if !p.exists() {
        return p.to_path_buf();
    }
    let stem = p.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
    let ext = p.extension().map(|s| format!(".{}", s.to_string_lossy())).unwrap_or_default();
    (2..10_000).map(|n| p.with_file_name(format!("{stem} ({n}){ext}"))).find(|c| !c.exists()).unwrap_or_else(|| p.to_path_buf())
}

fn resize_to(wic: &IWICImagingFactory, path: &str, spec: &ResizeSpec, out: PathBuf) -> Result<bool, String> {
    let e = |what: &str, err: windows::core::Error| format!("{what}: {}", err.message());
    unsafe {
        let dec = wic
            .CreateDecoderFromFilename(&HSTRING::from(path), None, GENERIC_READ, WICDecodeMetadataCacheOnDemand)
            .map_err(|x| e("open", x))?;
        let frame = dec.GetFrame(0).map_err(|x| e("read", x))?;
        let (mut w, mut h) = (0, 0);
        frame.GetSize(&mut w, &mut h).map_err(|x| e("size", x))?;
        let Some(((tw, th), (cx, cy, cw, ch))) = filetools::target(w, h, spec) else { return Ok(false) };
        let scaler = wic.CreateBitmapScaler().map_err(|x| e("scale", x))?;
        scaler.Initialize(&frame, tw, th, WICBitmapInterpolationModeHighQualityCubic).map_err(|x| e("scale", x))?;
        let source: IWICBitmapSource = if (cx, cy, cw, ch) == (0, 0, tw, th) {
            scaler.cast().map_err(|x| e("scale", x))?
        } else {
            let clip = wic.CreateBitmapClipper().map_err(|x| e("crop", x))?;
            let r = WICRect { X: cx as i32, Y: cy as i32, Width: cw as i32, Height: ch as i32 };
            clip.Initialize(&scaler, &r).map_err(|x| e("crop", x))?;
            clip.cast().map_err(|x| e("crop", x))?
        };
        let ext = out.extension().map(|x| x.to_string_lossy().into_owned()).unwrap_or_default();
        let container = match spec.format {
            Format::Jpeg => GUID_ContainerFormatJpeg,
            Format::Png => GUID_ContainerFormatPng,
            Format::Keep => container_for(&ext).unwrap_or(GUID_ContainerFormatPng),
        };
        // Written beside it first, so a failure leaves the original whole.
        let tmp = out.with_extension(format!("{ext}.wex-tmp"));
        let written = (|| -> windows::core::Result<()> {
            let stream = wic.CreateStream()?;
            stream.InitializeFromFilename(&HSTRING::from(tmp.as_os_str()), GENERIC_WRITE.0)?;
            let enc = wic.CreateEncoder(&container, std::ptr::null())?;
            enc.Initialize(&stream, WICBitmapEncoderNoCache)?;
            let mut fe = None;
            let mut props = None;
            enc.CreateNewFrame(&mut fe, &mut props)?;
            let fe = fe.ok_or_else(|| windows::core::Error::from(windows::Win32::Foundation::E_FAIL))?;
            fe.Initialize(props.as_ref())?;
            fe.SetSize(cw, ch)?;
            let mut pf = GUID_WICPixelFormat32bppBGRA;
            fe.SetPixelFormat(&mut pf)?;
            let conv = wic.CreateFormatConverter()?;
            conv.Initialize(&source, &pf, WICBitmapDitherTypeNone, None, 0.0, WICBitmapPaletteTypeMedianCut)?;
            fe.WriteSource(&conv, std::ptr::null())?;
            fe.Commit()?;
            enc.Commit()?;
            Ok(())
        })();
        drop(dec);
        if let Err(x) = written {
            let _ = std::fs::remove_file(&tmp);
            return Err(e("write", x));
        }
        std::fs::rename(&tmp, &out).map_err(|x| {
            let _ = std::fs::remove_file(&tmp);
            format!("save: {x}")
        })?;
        // In place with a new format: the old file goes.
        if spec.in_place && out != Path::new(path) {
            let _ = std::fs::remove_file(path);
        }
        Ok(true)
    }
}

/// Resize the pictures, telling progress after each.
pub fn spawn_resize(to: isize, id: u64, paths: Vec<String>, spec: ResizeSpec) {
    super::log::spawn("filework", move || {
        let of = paths.len();
        let mut failed = Vec::new();
        let ran = with_wic(|wic| {
            for (i, p) in paths.iter().enumerate() {
                if let Err(err) = resize_one(wic, p, &spec) {
                    super::log::warn(&format!("resize {p}: {err}"));
                    failed.push(format!("{}: {err}", Path::new(p).file_name().map(|n| n.to_string_lossy()).unwrap_or_default()));
                }
                post(to, id, News::Resized { done: i + 1, of, failed: failed.clone() });
            }
        });
        if ran.is_none() {
            post(to, id, News::Resized { done: of, of, failed: vec!["Windows Imaging isn't available".into()] });
        }
    });
}

fn app_kind(t: RM_APP_TYPE) -> &'static str {
    if t == RmService {
        tx("Service")
    } else if t == RmExplorer {
        tx("Explorer")
    } else if t == RmConsole {
        tx("Console")
    } else if t == RmCritical {
        tx("Critical")
    } else {
        tx("App")
    }
}

/// Restart Manager: who holds `paths`, after asking them to close first
/// when `close` is set.
fn holders(paths: &[String], close: bool) -> Result<Vec<Holder>, String> {
    unsafe {
        let mut session = 0u32;
        let mut key = [0u16; 64];
        let r = RmStartSession(&mut session, None, PWSTR(key.as_mut_ptr()));
        if r.0 != 0 {
            return Err(format!("Restart Manager didn't start ({})", r.0));
        }
        let wide: Vec<HSTRING> = paths.iter().map(HSTRING::from).collect();
        let names: Vec<windows::core::PCWSTR> = wide.iter().map(|h| windows::core::PCWSTR(h.as_ptr())).collect();
        let result = (|| {
            let r = RmRegisterResources(session, Some(&names), None, None);
            if r.0 != 0 {
                return Err(format!("couldn't look at the file ({})", r.0));
            }
            if close {
                // Never this shell itself (it may hold the file for a preview).
                let mut me = RM_UNIQUE_PROCESS { dwProcessId: std::process::id(), ..Default::default() };
                let mut t = [windows::Win32::Foundation::FILETIME::default(); 3];
                let cur = windows::Win32::System::Threading::GetCurrentProcess();
                if windows::Win32::System::Threading::GetProcessTimes(cur, &mut me.ProcessStartTime, &mut t[0], &mut t[1], &mut t[2])
                    .is_ok()
                {
                    let _ = RmAddFilter(session, None, Some(&me), None, RmNoShutdown);
                }
                // Graceful: apps are asked, as at sign-out; none is forced.
                let r = RmShutdown(session, 0, None);
                if r.0 != 0 {
                    super::log::info(&format!("filetool: RmShutdown {}", r.0));
                }
            }
            let (mut needed, mut n, mut reasons) = (0u32, 0u32, 0u32);
            let mut list: Vec<RM_PROCESS_INFO> = Vec::new();
            for _ in 0..4 {
                n = list.len() as u32;
                let ptr = if list.is_empty() { None } else { Some(list.as_mut_ptr()) };
                let r = RmGetList(session, &mut needed, &mut n, ptr, &mut reasons);
                if r.0 == 0 {
                    break;
                }
                if r.0 == 234 {
                    // ERROR_MORE_DATA
                    list = vec![std::mem::zeroed(); needed as usize + 2];
                    continue;
                }
                return Err(format!("couldn't list what holds it ({})", r.0));
            }
            list.truncate(n as usize);
            Ok(list
                .iter()
                .map(|p| {
                    let len = p.strAppName.iter().position(|&c| c == 0).unwrap_or(p.strAppName.len());
                    let ours = p.Process.dwProcessId == std::process::id();
                    Holder {
                        pid: p.Process.dwProcessId,
                        name: String::from_utf16_lossy(&p.strAppName[..len]),
                        kind: if ours { tx("This shell") } else { app_kind(p.ApplicationType) },
                    }
                })
                .collect())
        })();
        let _ = RmEndSession(session);
        result
    }
}

pub fn spawn_holders(to: isize, id: u64, paths: Vec<String>, close: bool) {
    super::log::spawn("filework", move || post(to, id, News::Holders(holders(&paths, close))));
}

const FILETIME_UNIX: u64 = 11_644_473_600;

fn unix_of(m: &std::fs::Metadata) -> u64 {
    use std::os::windows::fs::MetadataExt;
    (m.last_write_time() / 10_000_000).saturating_sub(FILETIME_UNIX)
}

fn sha256(path: &str) -> Option<[u8; 32]> {
    use sha2::Digest;
    use std::io::Read;
    let mut f = std::fs::File::open(path).ok()?;
    let mut h = sha2::Sha256::new();
    let mut buf = vec![0u8; 256 * 1024];
    loop {
        let n = f.read(&mut buf).ok()?;
        if n == 0 {
            break;
        }
        h.update(&buf[..n]);
    }
    Some(h.finalize().into())
}

/// Every file under `roots` (links and hidden system folders skipped).
fn walk(roots: &[String], found: &mut Vec<Dup>, tick: &mut impl FnMut(usize)) {
    use std::os::windows::fs::MetadataExt;
    const REPARSE: u32 = 0x400;
    const HIDDEN_SYSTEM: u32 = 0x2 | 0x4;
    let mut stack: Vec<PathBuf> = roots.iter().map(PathBuf::from).collect();
    while let Some(dir) = stack.pop() {
        let Ok(rd) = std::fs::read_dir(&dir) else { continue };
        for e in rd.flatten() {
            let Ok(m) = e.metadata() else { continue };
            let attrs = m.file_attributes();
            if attrs & REPARSE != 0 {
                continue;
            }
            if m.is_dir() {
                if attrs & HIDDEN_SYSTEM != HIDDEN_SYSTEM {
                    stack.push(e.path());
                }
            } else {
                found.push(Dup { path: e.path().to_string_lossy().into_owned(), size: m.len(), modified: unix_of(&m) });
                if found.len() % 500 == 0 {
                    tick(found.len());
                }
            }
        }
    }
}

/// Find files alike under `roots`: same size, then same SHA-256.
pub fn find_duplicates(roots: &[String], mut tick: impl FnMut(usize)) -> Vec<Vec<Dup>> {
    let mut files = Vec::new();
    walk(roots, &mut files, &mut tick);
    tick(files.len());
    let sizes: Vec<u64> = files.iter().map(|f| f.size).collect();
    let mut out = Vec::new();
    for group in filetools::same_size(&sizes) {
        for alike in filetools::same_content(&group, |i| sha256(&files[i].path)) {
            out.push(alike.into_iter().map(|i| files[i].clone()).collect());
        }
    }
    out
}

pub fn spawn_duplicates(to: isize, id: u64, roots: Vec<String>) {
    super::log::spawn("filework", move || {
        let groups = find_duplicates(&roots, |n| post(to, id, News::Scanning(n)));
        post(to, id, News::Duplicates(groups));
    });
}

/// Rename `(old, new)` names in `dir`, cycles through temporary names.
/// Returns what was done (for undo) and the first error.
pub fn rename_all(dir: &str, pairs: &[(String, String)]) -> (Vec<(String, String)>, Option<String>) {
    let stamp = std::process::id();
    let steps = filetools::order(pairs, |i| format!(".wex-rename-{stamp}-{i}"));
    let mut done: Vec<(String, String)> = Vec::new();
    for (from, to) in steps {
        let (a, b) = (Path::new(dir).join(&from), Path::new(dir).join(&to));
        if let Err(e) = std::fs::rename(&a, &b) {
            return (collapse(done), Some(format!("{from}: {e}")));
        }
        done.push((from, to));
    }
    (collapse(done), None)
}

/// Steps through temporary names as plain old → new pairs.
fn collapse(steps: Vec<(String, String)>) -> Vec<(String, String)> {
    let mut out: Vec<(String, String)> = Vec::new();
    for (from, to) in steps {
        if let Some(p) = out.iter_mut().find(|p| p.1 == from) {
            p.1 = to;
        } else {
            out.push((from, to));
        }
    }
    out.retain(|(a, b)| a != b);
    out
}
