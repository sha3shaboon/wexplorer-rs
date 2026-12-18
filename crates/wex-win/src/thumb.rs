//! Live window previews: DWM draws another window's current content into a
//! rectangle of one of ours (`DwmRegisterThumbnail`). DWM composes them on
//! top of our window's own drawing, so we draw around them, not over them.

use windows::Win32::Foundation::{HWND, RECT};
use windows::Win32::Graphics::Dwm::*;

use wex_core::geom::PxRect;

pub struct Thumb {
    id: isize,
}

impl Thumb {
    /// Show `source` in `dest` (a top-level window of ours). Placed with [`Thumb::place`].
    pub fn register(dest: HWND, source: HWND) -> Option<Thumb> {
        unsafe { DwmRegisterThumbnail(dest, source) }.ok().map(|id| Thumb { id })
    }

    /// The source window's size in pixels, as DWM sees it.
    pub fn source_size(&self) -> Option<(i32, i32)> {
        let s = unsafe { DwmQueryThumbnailSourceSize(self.id) }.ok()?;
        (s.cx > 0 && s.cy > 0).then_some((s.cx, s.cy))
    }

    /// Put the preview at `r` (pixels, in `dest`'s client area).
    pub fn place(&self, r: PxRect, opacity: u8) {
        let props = DWM_THUMBNAIL_PROPERTIES {
            dwFlags: DWM_TNP_RECTDESTINATION | DWM_TNP_VISIBLE | DWM_TNP_OPACITY | DWM_TNP_SOURCECLIENTAREAONLY,
            rcDestination: RECT { left: r.left, top: r.top, right: r.right, bottom: r.bottom },
            opacity,
            fVisible: true.into(),
            fSourceClientAreaOnly: false.into(),
            ..Default::default()
        };
        let _ = unsafe { DwmUpdateThumbnailProperties(self.id, &props) };
    }

    pub fn hide(&self) {
        let props = DWM_THUMBNAIL_PROPERTIES { dwFlags: DWM_TNP_VISIBLE, fVisible: false.into(), ..Default::default() };
        let _ = unsafe { DwmUpdateThumbnailProperties(self.id, &props) };
    }
}

impl Drop for Thumb {
    fn drop(&mut self) {
        let _ = unsafe { DwmUnregisterThumbnail(self.id) };
    }
}
