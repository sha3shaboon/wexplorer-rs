//! Screen capture: the self-test's screenshots, Win+Shift+S and screen
//! recording.

use windows::core::{Result, PCWSTR};
use windows::Win32::Foundation::{GENERIC_WRITE, HANDLE, HWND};
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::Graphics::Imaging::*;
use windows::Win32::System::Com::IStream;
use windows::Win32::System::Ole::CF_DIB;

use wex_core::geom::PxRect;

use crate::gfx::{DecodedImage, Gfx};
use crate::util::wide;

/// Save the composed desktop inside `r` (physical pixels) as a PNG.
pub fn capture_png(gfx: &Gfx, r: PxRect, path: &str) -> Result<()> {
    unsafe {
        let screen = GetDC(None);
        let mem = CreateCompatibleDC(Some(screen));
        let bmp = CreateCompatibleBitmap(screen, r.width(), r.height());
        let old = SelectObject(mem, bmp.into());
        let blt = BitBlt(mem, 0, 0, r.width(), r.height(), Some(screen), r.left, r.top, SRCCOPY | CAPTUREBLT);
        SelectObject(mem, old);
        let _ = DeleteDC(mem);
        ReleaseDC(None, screen);
        let result = blt.and_then(|_| save_hbitmap(gfx, bmp, path));
        let _ = DeleteObject(bmp.into());
        result
    }
}

unsafe fn save_hbitmap(gfx: &Gfx, bmp: HBITMAP, path: &str) -> Result<()> {
    unsafe {
        let wic_bmp = gfx.wic.CreateBitmapFromHBITMAP(bmp, HPALETTE::default(), WICBitmapIgnoreAlpha)?;
        encode_png(gfx, &wic_bmp, path)
    }
}

unsafe fn encode_png(gfx: &Gfx, wic_bmp: &IWICBitmap, path: &str) -> Result<()> {
    unsafe {
        let stream = gfx.wic.CreateStream()?;
        let p = wide(path);
        stream.InitializeFromFilename(PCWSTR(p.as_ptr()), GENERIC_WRITE.0)?;
        let encoder = gfx.wic.CreateEncoder(&GUID_ContainerFormatPng, std::ptr::null())?;
        let istream: IStream = windows::core::Interface::cast(&stream)?;
        encoder.Initialize(&istream, WICBitmapEncoderNoCache)?;
        let mut frame = None;
        encoder.CreateNewFrame(&mut frame, std::ptr::null_mut())?;
        let frame = frame.expect("CreateNewFrame returned no frame");
        frame.Initialize(None)?;
        let (mut w, mut h) = (0u32, 0u32);
        wic_bmp.GetSize(&mut w, &mut h)?;
        frame.SetSize(w, h)?;
        let mut fmt = GUID_WICPixelFormat24bppBGR;
        frame.SetPixelFormat(&mut fmt)?;
        frame.WriteSource(wic_bmp, std::ptr::null())?;
        frame.Commit()?;
        encoder.Commit()?;
        Ok(())
    }
}

/// Copies of the screen into memory, made again and again into the same
/// buffer (a screenshot is one; a recording takes one each frame).
pub struct Grabber {
    screen: HDC,
    mem: HDC,
    bmp: HBITMAP,
    old: HGDIOBJ,
    bits: *mut u8,
    pub width: i32,
    pub height: i32,
}

impl Grabber {
    /// For pictures `w` x `h` pixels.
    pub fn new(w: i32, h: i32) -> Result<Grabber> {
        let (w, h) = (w.max(1), h.max(1));
        unsafe {
            let screen = GetDC(None);
            let mem = CreateCompatibleDC(Some(screen));
            let bmi = BITMAPINFO {
                bmiHeader: BITMAPINFOHEADER {
                    biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                    biWidth: w,
                    // Negative: rows top to bottom.
                    biHeight: -h,
                    biPlanes: 1,
                    biBitCount: 32,
                    biCompression: BI_RGB.0,
                    ..Default::default()
                },
                ..Default::default()
            };
            let mut bits = std::ptr::null_mut();
            let bmp = match CreateDIBSection(Some(mem), &bmi, DIB_RGB_COLORS, &mut bits, None, 0) {
                Ok(b) => b,
                Err(e) => {
                    let _ = DeleteDC(mem);
                    ReleaseDC(None, screen);
                    return Err(e);
                }
            };
            let old = SelectObject(mem, bmp.into());
            Ok(Grabber { screen, mem, bmp, old, bits: bits as *mut u8, width: w, height: h })
        }
    }

    /// Copy the screen from `x`, `y` (physical pixels on the virtual
    /// screen), with the mouse pointer drawn in if `cursor`.
    pub fn grab(&mut self, x: i32, y: i32, cursor: bool) -> Result<()> {
        unsafe {
            BitBlt(self.mem, 0, 0, self.width, self.height, Some(self.screen), x, y, SRCCOPY | CAPTUREBLT)?;
            if cursor {
                draw_cursor(self.mem, x, y);
            }
            let _ = GdiFlush();
        }
        Ok(())
    }

    /// The last copy: BGRX rows top to bottom, `width * 4` bytes each.
    pub fn pixels(&self) -> &[u8] {
        unsafe { std::slice::from_raw_parts(self.bits, (self.width * self.height * 4) as usize) }
    }

    /// The last copy as an opaque picture of its own.
    pub fn picture(&self) -> Shot {
        let mut pixels = self.pixels().to_vec();
        for a in pixels.iter_mut().skip(3).step_by(4) {
            *a = 255;
        }
        Shot { width: self.width as u32, height: self.height as u32, pixels }
    }
}

impl Drop for Grabber {
    fn drop(&mut self) {
        unsafe {
            SelectObject(self.mem, self.old);
            let _ = DeleteObject(self.bmp.into());
            let _ = DeleteDC(self.mem);
            ReleaseDC(None, self.screen);
        }
    }
}

/// Draw the mouse pointer into `dc`, whose top-left is `x`, `y` on screen.
unsafe fn draw_cursor(dc: HDC, x: i32, y: i32) {
    use windows::Win32::UI::WindowsAndMessaging::{
        DrawIconEx, GetCursorInfo, GetIconInfo, CURSORINFO, CURSOR_SHOWING, DI_NORMAL, HICON, ICONINFO,
    };
    unsafe {
        let mut ci = CURSORINFO { cbSize: std::mem::size_of::<CURSORINFO>() as u32, ..Default::default() };
        if GetCursorInfo(&mut ci).is_err() || ci.flags.0 & CURSOR_SHOWING.0 == 0 || ci.hCursor.is_invalid() {
            return;
        }
        let icon = HICON(ci.hCursor.0);
        let mut info = ICONINFO::default();
        let (hx, hy) = if GetIconInfo(icon, &mut info).is_ok() {
            if !info.hbmMask.is_invalid() {
                let _ = DeleteObject(info.hbmMask.into());
            }
            if !info.hbmColor.is_invalid() {
                let _ = DeleteObject(info.hbmColor.into());
            }
            (info.xHotspot as i32, info.yHotspot as i32)
        } else {
            (0, 0)
        };
        let _ = DrawIconEx(dc, ci.ptScreenPos.x - hx - x, ci.ptScreenPos.y - hy - y, icon, 0, 0, 0, None, DI_NORMAL);
    }
}

/// An opaque BGRA picture (rows top to bottom, no padding).
#[derive(Clone)]
pub struct Shot {
    pub width: u32,
    pub height: u32,
    pub pixels: Vec<u8>,
}

impl Shot {
    /// The screen inside `r` (physical pixels), without the pointer.
    pub fn take(r: PxRect) -> Result<Shot> {
        let mut g = Grabber::new(r.width(), r.height())?;
        g.grab(r.left, r.top, false)?;
        Ok(g.picture())
    }

    /// The part inside `r`, given relative to this picture's top-left.
    pub fn crop(&self, r: PxRect) -> Shot {
        let l = r.left.clamp(0, self.width as i32) as usize;
        let t = r.top.clamp(0, self.height as i32) as usize;
        let rr = (r.right.clamp(0, self.width as i32) as usize).max(l);
        let b = (r.bottom.clamp(0, self.height as i32) as usize).max(t);
        let (w, h) = (rr - l, b - t);
        let stride = self.width as usize * 4;
        let mut pixels = Vec::with_capacity(w * h * 4);
        for y in t..b {
            pixels.extend_from_slice(&self.pixels[y * stride + l * 4..y * stride + rr * 4]);
        }
        Shot { width: w as u32, height: h as u32, pixels }
    }

    /// For drawing with [`crate::gfx::Gfx::bitmap_from_pixels`].
    pub fn image(&self) -> DecodedImage {
        DecodedImage {
            width: self.width,
            height: self.height,
            stride: self.width * 4,
            pixels: self.pixels.clone(),
            source_size: (self.width, self.height),
        }
    }

    /// Write it to `path` as a PNG.
    pub fn save_png(&self, gfx: &Gfx, path: &str) -> Result<()> {
        unsafe {
            let src =
                gfx.wic.CreateBitmapFromMemory(self.width, self.height, &GUID_WICPixelFormat32bppBGR, self.width * 4, &self.pixels)?;
            encode_png(gfx, &src, path)
        }
    }

    /// Put it on the clipboard as a bitmap (CF_DIB) and, for programs
    /// that keep transparency and quality, as PNG file bytes.
    pub fn to_clipboard(&self, owner: HWND, png: Option<&[u8]>) -> Result<()> {
        use windows::Win32::System::DataExchange::{
            CloseClipboard, EmptyClipboard, OpenClipboard, RegisterClipboardFormatW, SetClipboardData,
        };
        let header = BITMAPINFOHEADER {
            biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: self.width as i32,
            // Positive: rows bottom to top, as every reader expects.
            biHeight: self.height as i32,
            biPlanes: 1,
            biBitCount: 32,
            biCompression: BI_RGB.0,
            biSizeImage: self.width * self.height * 4,
            ..Default::default()
        };
        let mut dib = Vec::with_capacity(std::mem::size_of::<BITMAPINFOHEADER>() + self.pixels.len());
        let head = unsafe { std::slice::from_raw_parts(&header as *const _ as *const u8, std::mem::size_of::<BITMAPINFOHEADER>()) };
        dib.extend_from_slice(head);
        let stride = self.width as usize * 4;
        for row in self.pixels.chunks_exact(stride.max(1)).rev() {
            dib.extend_from_slice(row);
        }
        unsafe {
            // Another program can hold the clipboard for a moment.
            let mut opened = OpenClipboard(Some(owner));
            for _ in 0..10 {
                if opened.is_ok() {
                    break;
                }
                std::thread::sleep(std::time::Duration::from_millis(20));
                opened = OpenClipboard(Some(owner));
            }
            opened?;
            let result = (|| {
                EmptyClipboard()?;
                SetClipboardData(CF_DIB.0 as u32, Some(global_copy(&dib)?))?;
                if let Some(png) = png {
                    let name = wide("PNG");
                    let cf = RegisterClipboardFormatW(PCWSTR(name.as_ptr()));
                    if cf != 0 {
                        SetClipboardData(cf, Some(global_copy(png)?))?;
                    }
                }
                Ok(())
            })();
            let _ = CloseClipboard();
            result
        }
    }
}

/// `bytes` in movable global memory, for the clipboard (which then owns it).
unsafe fn global_copy(bytes: &[u8]) -> Result<HANDLE> {
    use windows::Win32::System::Memory::{GlobalAlloc, GlobalLock, GlobalUnlock, GMEM_MOVEABLE};
    unsafe {
        let h = GlobalAlloc(GMEM_MOVEABLE, bytes.len().max(1))?;
        let p = GlobalLock(h) as *mut u8;
        if !p.is_null() {
            std::ptr::copy_nonoverlapping(bytes.as_ptr(), p, bytes.len());
        }
        let _ = GlobalUnlock(h);
        Ok(HANDLE(h.0))
    }
}

/// The composed desktop inside `r` (physical pixels), as 0x00RRGGBB per
/// pixel, row by row from the top.
pub fn capture_pixels(r: PxRect) -> Option<Vec<u32>> {
    let (w, h) = (r.width(), r.height());
    if w <= 0 || h <= 0 {
        return None;
    }
    unsafe {
        let screen = GetDC(None);
        let mem = CreateCompatibleDC(Some(screen));
        let bmp = CreateCompatibleBitmap(screen, w, h);
        let old = SelectObject(mem, bmp.into());
        let blt = BitBlt(mem, 0, 0, w, h, Some(screen), r.left, r.top, SRCCOPY | CAPTUREBLT);
        SelectObject(mem, old);
        let mut out = vec![0u32; (w * h) as usize];
        let mut info = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: w,
                // Negative: top-down rows.
                biHeight: -h,
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB.0,
                ..Default::default()
            },
            ..Default::default()
        };
        let lines =
            if blt.is_ok() { GetDIBits(mem, bmp, 0, h as u32, Some(out.as_mut_ptr() as *mut _), &mut info, DIB_RGB_COLORS) } else { 0 };
        let _ = DeleteDC(mem);
        ReleaseDC(None, screen);
        let _ = DeleteObject(bmp.into());
        (lines == h).then(|| out.into_iter().map(|p| p & 0x00FF_FFFF).collect())
    }
}
