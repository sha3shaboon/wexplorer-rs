//! Video wallpapers: a file looped without sound by Media Foundation's
//! media engine, its frames handed over as a Direct2D bitmap. Frames are
//! decoded in software into a picture no wider than [`MAX_WIDTH`] and
//! scaled up by the desktop: smooth enough behind icons, and light.

use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::Arc;

use windows::core::{implement, Interface, Result, BSTR};
use windows::Win32::Foundation::RECT;
use windows::Win32::Graphics::Direct2D::Common::{D2D1_ALPHA_MODE_PREMULTIPLIED, D2D1_PIXEL_FORMAT, D2D_SIZE_U};
use windows::Win32::Graphics::Direct2D::{ID2D1Bitmap1, D2D1_BITMAP_OPTIONS_NONE, D2D1_BITMAP_PROPERTIES1};
use windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM;
use windows::Win32::Graphics::Imaging::{GUID_WICPixelFormat32bppPBGRA, IWICBitmap, WICBitmapCacheOnLoad, WICBitmapLockRead, WICRect};
use windows::Win32::Media::MediaFoundation::*;
use windows::Win32::System::Com::{CoCreateInstance, CLSCTX_INPROC_SERVER};

use crate::gfx::Gfx;

/// Frames are decoded at most this wide.
pub const MAX_WIDTH: u32 = 1920;

#[implement(IMFMediaEngineNotify)]
struct Notify {
    /// The last error the engine reported (0: none).
    error: Arc<AtomicU32>,
}

impl IMFMediaEngineNotify_Impl for Notify_Impl {
    fn EventNotify(&self, event: u32, param1: usize, _param2: u32) -> Result<()> {
        if event == MF_MEDIA_ENGINE_EVENT_ERROR.0 as u32 {
            self.error.store((param1 as u32).max(1), Ordering::Relaxed);
        }
        Ok(())
    }
}

pub struct VideoWall {
    engine: IMFMediaEngine,
    error: Arc<AtomicU32>,
    picture: Option<(IWICBitmap, ID2D1Bitmap1, (u32, u32))>,
    last_pts: Option<i64>,
    pub frames: u64,
    playing: bool,
}

fn started() -> bool {
    static STARTED: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *STARTED.get_or_init(|| unsafe { MFStartup(MF_VERSION, MFSTARTUP_LITE).is_ok() })
}

/// Whether Media Foundation is on this machine (Windows Server and N
/// editions may lack it).
pub fn available() -> bool {
    started()
}

impl VideoWall {
    /// Start looping `path`, muted.
    pub fn open(path: &str) -> Result<VideoWall> {
        if !started() {
            return Err(windows::core::Error::from(windows::Win32::Foundation::E_FAIL));
        }
        unsafe {
            let factory: IMFMediaEngineClassFactory = CoCreateInstance(&CLSID_MFMediaEngineClassFactory, None, CLSCTX_INPROC_SERVER)?;
            let mut attrs = None;
            MFCreateAttributes(&mut attrs, 2)?;
            let attrs = attrs.ok_or(windows::core::Error::from(windows::Win32::Foundation::E_FAIL))?;
            let error = Arc::new(AtomicU32::new(0));
            let notify: IMFMediaEngineNotify = Notify { error: error.clone() }.into();
            attrs.SetUnknown(&MF_MEDIA_ENGINE_CALLBACK, &notify)?;
            attrs.SetUINT32(&MF_MEDIA_ENGINE_VIDEO_OUTPUT_FORMAT, DXGI_FORMAT_B8G8R8A8_UNORM.0 as u32)?;
            let engine = factory.CreateInstance(0, &attrs)?;
            engine.SetMuted(true)?;
            engine.SetLoop(true)?;
            engine.SetAutoPlay(true)?;
            engine.SetSource(&BSTR::from(path))?;
            Ok(VideoWall { engine, error, picture: None, last_pts: None, frames: 0, playing: true })
        }
    }

    /// Why it does not play, if it reported a problem.
    pub fn error(&self) -> Option<u32> {
        Some(self.error.load(Ordering::Relaxed)).filter(|e| *e != 0)
    }

    pub fn set_playing(&mut self, on: bool) {
        if on != self.playing {
            self.playing = on;
            unsafe {
                let _ = if on { self.engine.Play() } else { self.engine.Pause() };
            }
        }
    }

    /// The newest frame, if one has come since the last call; else the
    /// last one (None before the first).
    pub fn frame(&mut self, gfx: &Gfx) -> Option<ID2D1Bitmap1> {
        unsafe {
            let fresh = match self.engine.OnVideoStreamTick() {
                Ok(pts) if Some(pts) != self.last_pts => {
                    self.last_pts = Some(pts);
                    true
                }
                _ => false,
            };
            if fresh {
                let _ = self.take_frame(gfx);
            }
        }
        self.picture.as_ref().map(|p| p.1.clone())
    }

    unsafe fn take_frame(&mut self, gfx: &Gfx) -> Result<()> {
        unsafe {
            let (mut w, mut h) = (0u32, 0u32);
            self.engine.GetNativeVideoSize(Some(&mut w), Some(&mut h))?;
            if w == 0 || h == 0 {
                return Ok(());
            }
            let (tw, th) = if w > MAX_WIDTH { (MAX_WIDTH, ((h as u64 * MAX_WIDTH as u64) / w as u64).max(1) as u32) } else { (w, h) };
            if self.picture.as_ref().is_none_or(|p| p.2 != (tw, th)) {
                let wic = gfx.wic.CreateBitmap(tw, th, &GUID_WICPixelFormat32bppPBGRA, WICBitmapCacheOnLoad)?;
                let props = D2D1_BITMAP_PROPERTIES1 {
                    pixelFormat: D2D1_PIXEL_FORMAT { format: DXGI_FORMAT_B8G8R8A8_UNORM, alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED },
                    dpiX: 96.0,
                    dpiY: 96.0,
                    bitmapOptions: D2D1_BITMAP_OPTIONS_NONE,
                    ..Default::default()
                };
                let bmp = gfx.res_ctx.CreateBitmap(D2D_SIZE_U { width: tw, height: th }, None, 0, &props)?;
                self.picture = Some((wic, bmp, (tw, th)));
            }
            let Some((wic, bmp, _)) = &self.picture else { return Ok(()) };
            let dst = RECT { left: 0, top: 0, right: tw as i32, bottom: th as i32 };
            self.engine.TransferVideoFrame(&wic.cast::<windows::core::IUnknown>()?, None, &dst, None)?;
            let lock = wic.Lock(&WICRect { X: 0, Y: 0, Width: tw as i32, Height: th as i32 }, WICBitmapLockRead.0 as u32)?;
            let mut size = 0u32;
            let mut data = std::ptr::null_mut();
            lock.GetDataPointer(&mut size, &mut data)?;
            let stride = lock.GetStride()?;
            if !data.is_null() {
                // Video has no alpha: opaque, whatever the decoder wrote there.
                let pixels = std::slice::from_raw_parts_mut(data, size as usize);
                pixels.chunks_exact_mut(4).for_each(|c| c[3] = 255);
                bmp.CopyFromMemory(None, data as *const _, stride)?;
                self.frames += 1;
            }
            Ok(())
        }
    }
}

impl Drop for VideoWall {
    fn drop(&mut self) {
        unsafe {
            let _ = self.engine.Shutdown();
        }
    }
}
