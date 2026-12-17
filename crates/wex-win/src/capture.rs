//! Screen capture to PNG, used by the self-test to record what the shell
//! actually put on screen.

use windows::core::{Result, PCWSTR};
use windows::Win32::Foundation::GENERIC_WRITE;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::Graphics::Imaging::*;
use windows::Win32::System::Com::IStream;

use wex_core::geom::PxRect;

use crate::gfx::Gfx;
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
        frame.WriteSource(&wic_bmp, std::ptr::null())?;
        frame.Commit()?;
        encoder.Commit()?;
        Ok(())
    }
}
