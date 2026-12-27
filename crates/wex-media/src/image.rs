//! Photos: decoded with Windows' own codecs (WIC), turned upright from their
//! EXIF orientation, with FFmpeg for what Windows can't read (AVIF, HEIC
//! without the extension, odd formats); and saved back after editing.

use std::path::Path;
use wex_core::i18n::tr;

use windows::core::{Interface, GUID, PCWSTR};
use windows::Win32::Foundation::GENERIC_READ;
use windows::Win32::Graphics::Imaging::*;
use windows::Win32::System::Com::StructuredStorage::{PropVariantClear, PropVariantToStringAlloc, PropVariantToUInt16, PROPVARIANT};
use windows::Win32::System::Com::{CoCreateInstance, CoTaskMemFree, CLSCTX_INPROC_SERVER};

use wex_core::media::edit::Orient;
use wex_win::util::wide;

/// A decoded photo: straight (not premultiplied) BGRA, upright.
pub struct Photo {
    pub w: u32,
    pub h: u32,
    pub px: Vec<u8>,
    /// The file's own size, before any shrinking for the screen.
    pub source: (u32, u32),
    /// Pictures in the file (an animated GIF has more than one).
    pub frames: u32,
    /// What the info pane lists: (label, value).
    pub details: Vec<(String, String)>,
}

fn wic() -> windows::core::Result<IWICImagingFactory> {
    unsafe { CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER) }
}

/// Decodes `path`, shrinking it to at most `max` pixels across.
pub fn load(path: &Path, max: u32) -> Result<Photo, String> {
    match load_wic(path, max) {
        Ok(p) => Ok(p),
        Err(e) => load_ffmpeg(path, max).map_err(|e2| format!("{e} / {e2}")),
    }
}

fn load_wic(path: &Path, max: u32) -> windows::core::Result<Photo> {
    unsafe {
        let wic = wic()?;
        let p = wide(&path.to_string_lossy());
        let dec = wic.CreateDecoderFromFilename(PCWSTR(p.as_ptr()), None, GENERIC_READ, WICDecodeMetadataCacheOnDemand)?;
        let frames = dec.GetFrameCount().unwrap_or(1);
        let frame = dec.GetFrame(0)?;
        let mut details = Vec::new();
        let container = dec.GetContainerFormat().unwrap_or_default();
        details.push((tr("Format").to_string(), format_name(&container).to_string()));
        let meta = frame.GetMetadataQueryReader().ok();
        let orient = meta
            .as_ref()
            .and_then(|m| query_u16(m, "/app1/ifd/{ushort=274}").or_else(|| query_u16(m, "/ifd/{ushort=274}")))
            .map(Orient::from_exif)
            .unwrap_or_default();
        if let Some(m) = &meta {
            for (label, q) in [
                (tr("Taken"), "/app1/ifd/exif/{ushort=36867}"),
                (tr("Camera maker"), "/app1/ifd/{ushort=271}"),
                (tr("Camera model"), "/app1/ifd/{ushort=272}"),
            ] {
                if let Some(v) = query_string(m, q) {
                    details.push((label.to_string(), v.trim().trim_end_matches('\0').to_string()));
                }
            }
        }
        let (mut iw, mut ih) = (0u32, 0u32);
        frame.GetSize(&mut iw, &mut ih)?;
        let s = (max as f64 / iw.max(ih).max(1) as f64).min(1.0);
        let (w, h) = (((iw as f64 * s).round() as u32).max(1), ((ih as f64 * s).round() as u32).max(1));
        let source: IWICBitmapSource = if (w, h) != (iw, ih) {
            let scaler = wic.CreateBitmapScaler()?;
            scaler.Initialize(&frame, w, h, WICBitmapInterpolationModeFant)?;
            scaler.cast()?
        } else {
            frame.cast()?
        };
        let conv = wic.CreateFormatConverter()?;
        conv.Initialize(&source, &GUID_WICPixelFormat32bppBGRA, WICBitmapDitherTypeNone, None, 0.0, WICBitmapPaletteTypeMedianCut)?;
        let mut px = vec![0u8; (w * h * 4) as usize];
        conv.CopyPixels(std::ptr::null(), w * 4, &mut px)?;
        let (px, w, h) = orient.apply(&px, w, h);
        let source = orient.size(iw, ih);
        Ok(Photo { w, h, px, source, frames, details })
    }
}

unsafe fn query_u16(m: &IWICMetadataQueryReader, q: &str) -> Option<u16> {
    let name = wide(q);
    let mut v = PROPVARIANT::default();
    m.GetMetadataByName(PCWSTR(name.as_ptr()), &mut v).ok()?;
    let r = PropVariantToUInt16(&v).ok();
    let _ = PropVariantClear(&mut v);
    r
}

unsafe fn query_string(m: &IWICMetadataQueryReader, q: &str) -> Option<String> {
    let name = wide(q);
    let mut v = PROPVARIANT::default();
    m.GetMetadataByName(PCWSTR(name.as_ptr()), &mut v).ok()?;
    let r = PropVariantToStringAlloc(&v).ok().map(|p| {
        let s = p.to_string().unwrap_or_default();
        CoTaskMemFree(Some(p.0 as *const _));
        s
    });
    let _ = PropVariantClear(&mut v);
    r.filter(|s| !s.trim().is_empty())
}

fn format_name(g: &GUID) -> &'static str {
    match *g {
        x if x == GUID_ContainerFormatJpeg => "JPEG",
        x if x == GUID_ContainerFormatPng => "PNG",
        x if x == GUID_ContainerFormatGif => "GIF",
        x if x == GUID_ContainerFormatBmp => "BMP",
        x if x == GUID_ContainerFormatTiff => "TIFF",
        x if x == GUID_ContainerFormatIco => tr("Icon"),
        x if x == GUID_ContainerFormatWebp => "WebP",
        x if x == GUID_ContainerFormatHeif => "HEIF",
        x if x == GUID_ContainerFormatWmp => "JPEG XR",
        x if x == GUID_ContainerFormatDds => "DDS",
        _ => tr("Image"),
    }
}

/// A still decoded with FFmpeg: its first picture.
fn load_ffmpeg(path: &Path, max: u32) -> Result<Photo, String> {
    use crate::ff::*;
    let api = api().ok_or_else(|| load_error().unwrap_or_default())?;
    let input = Input::open(api, path)?;
    input.find_info()?;
    let idx = input.best(AVMEDIA_TYPE_VIDEO).ok_or("no picture in the file")?;
    let st = input.stream(idx).ok_or("no stream")?;
    let dec = Decoder::open(api, st)?;
    let pkt = Packet::new(api);
    let frame = Frame::new(api);
    let format = unsafe { cstr((*(*input.ctx).iformat).name) };
    let mut tries = 0;
    loop {
        let r = unsafe { (api.av_read_frame)(input.ctx, pkt.p) };
        unsafe {
            if r < 0 {
                (api.avcodec_send_packet)(dec.ctx, std::ptr::null());
            } else if (*pkt.p).stream_index == idx {
                (api.avcodec_send_packet)(dec.ctx, pkt.p);
            }
        }
        pkt.unref();
        if unsafe { (api.avcodec_receive_frame)(dec.ctx, frame.f) } >= 0 {
            break;
        }
        tries += 1;
        if r < 0 || tries > 500 {
            return Err("couldn't decode a picture".into());
        }
    }
    let f = unsafe { &*frame.f };
    let (iw, ih) = (f.width, f.height);
    let s = (max as f64 / iw.max(ih).max(1) as f64).min(1.0);
    let (w, h) = (((iw as f64 * s) as i32).max(1), ((ih as f64 * s) as i32).max(1));
    let mut px = vec![0u8; (w * h * 4) as usize];
    unsafe {
        let sws = (api.sws_getContext)(
            iw,
            ih,
            f.format,
            w,
            h,
            AV_PIX_FMT_BGRA,
            SWS_BICUBIC as i32,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            std::ptr::null(),
        );
        if sws.is_null() {
            return Err("can't convert the picture".into());
        }
        let dst = [px.as_mut_ptr(), std::ptr::null_mut(), std::ptr::null_mut(), std::ptr::null_mut()];
        let stride = [w * 4, 0, 0, 0];
        (api.sws_scale)(sws, f.data.as_ptr() as *const *const u8, f.linesize.as_ptr(), 0, ih, dst.as_ptr(), stride.as_ptr());
        (api.sws_freeContext)(sws);
    }
    Ok(Photo {
        w: w as u32,
        h: h as u32,
        px,
        source: (iw as u32, ih as u32),
        frames: 1,
        details: vec![(tr("Format").into(), format.to_uppercase())],
    })
}

/// Decodes picture bytes (an embedded album cover) to fit `max`.
pub fn load_bytes(bytes: &[u8], max: u32) -> Option<Photo> {
    unsafe {
        let wic = wic().ok()?;
        let stream = wic.CreateStream().ok()?;
        stream.InitializeFromMemory(bytes).ok()?;
        let dec = wic.CreateDecoderFromStream(&stream, std::ptr::null(), WICDecodeMetadataCacheOnDemand).ok()?;
        let frame = dec.GetFrame(0).ok()?;
        let (mut iw, mut ih) = (0u32, 0u32);
        frame.GetSize(&mut iw, &mut ih).ok()?;
        let s = (max as f64 / iw.max(ih).max(1) as f64).min(1.0);
        let (w, h) = (((iw as f64 * s).round() as u32).max(1), ((ih as f64 * s).round() as u32).max(1));
        let scaler = wic.CreateBitmapScaler().ok()?;
        scaler.Initialize(&frame, w, h, WICBitmapInterpolationModeFant).ok()?;
        let conv = wic.CreateFormatConverter().ok()?;
        conv.Initialize(&scaler, &GUID_WICPixelFormat32bppBGRA, WICBitmapDitherTypeNone, None, 0.0, WICBitmapPaletteTypeMedianCut).ok()?;
        let mut px = vec![0u8; (w * h * 4) as usize];
        conv.CopyPixels(std::ptr::null(), w * 4, &mut px).ok()?;
        Some(Photo { w, h, px, source: (iw, ih), frames: 1, details: Vec::new() })
    }
}

/// Straight BGRA to premultiplied, for Direct2D.
pub fn premultiply(px: &[u8]) -> Vec<u8> {
    let mut out = px.to_vec();
    for p in out.chunks_exact_mut(4) {
        let a = p[3] as u32;
        if a < 255 {
            for c in &mut p[..3] {
                *c = ((*c as u32 * a + 127) / 255) as u8;
            }
        }
    }
    out
}

/// Whether Save can write this file's format back.
pub fn can_save(path: &Path) -> bool {
    encoder_for(path).is_some()
}

fn encoder_for(path: &Path) -> Option<GUID> {
    let ext = path.extension()?.to_str()?.to_ascii_lowercase();
    Some(match ext.as_str() {
        "jpg" | "jpeg" | "jpe" | "jfif" => GUID_ContainerFormatJpeg,
        "png" => GUID_ContainerFormatPng,
        "bmp" | "dib" => GUID_ContainerFormatBmp,
        "tif" | "tiff" => GUID_ContainerFormatTiff,
        _ => return None,
    })
}

/// Writes straight BGRA pixels to `path` in the format its extension
/// names, through a temporary file so a failure leaves the old one.
pub fn save(path: &Path, px: &[u8], w: u32, h: u32) -> Result<(), String> {
    let fmt = encoder_for(path).ok_or(tr("Windows can't write this format"))?;
    let tmp = path.with_extension(format!("{}.wex-tmp", path.extension().and_then(|e| e.to_str()).unwrap_or("img")));
    let r = unsafe { save_wic(&tmp, fmt, px, w, h) };
    if let Err(e) = r {
        let _ = std::fs::remove_file(&tmp);
        return Err(format!("{} ({:#010x})", e.message(), e.code().0));
    }
    std::fs::rename(&tmp, path).map_err(|e| {
        let _ = std::fs::remove_file(&tmp);
        e.to_string()
    })
}

unsafe fn save_wic(path: &Path, fmt: GUID, px: &[u8], w: u32, h: u32) -> windows::core::Result<()> {
    let wic = wic()?;
    let stream = wic.CreateStream()?;
    let p = wide(&path.to_string_lossy());
    stream.InitializeFromFilename(PCWSTR(p.as_ptr()), windows::Win32::Foundation::GENERIC_WRITE.0)?;
    let enc = wic.CreateEncoder(&fmt, std::ptr::null())?;
    enc.Initialize(&stream, WICBitmapEncoderNoCache)?;
    let mut frame = None;
    let mut bag = None;
    enc.CreateNewFrame(&mut frame, &mut bag)?;
    let frame = frame.ok_or_else(|| windows::core::Error::from_hresult(windows::Win32::Foundation::E_FAIL))?;
    frame.Initialize(bag.as_ref())?;
    frame.SetSize(w, h)?;
    // JPEG has no alpha: hand it BGR (WIC converts when the encoder asks).
    let opaque = fmt == GUID_ContainerFormatJpeg || px.chunks_exact(4).all(|p| p[3] == 255);
    let want = if opaque { GUID_WICPixelFormat24bppBGR } else { GUID_WICPixelFormat32bppBGRA };
    let mut pf = want;
    frame.SetPixelFormat(&mut pf)?;
    if pf == GUID_WICPixelFormat32bppBGRA {
        frame.WritePixels(h, w * 4, px)?;
    } else {
        // Convert to what the encoder took.
        let bmp = wic.CreateBitmapFromMemory(w, h, &GUID_WICPixelFormat32bppBGRA, w * 4, px)?;
        let conv = wic.CreateFormatConverter()?;
        conv.Initialize(&bmp, &pf, WICBitmapDitherTypeNone, None, 0.0, WICBitmapPaletteTypeMedianCut)?;
        frame.WriteSource(&conv, std::ptr::null())?;
    }
    frame.Commit()?;
    enc.Commit()?;
    Ok(())
}
