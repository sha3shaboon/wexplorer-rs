//! Dropping links on the window: a link dragged from a browser, text with
//! links in it, or `.url` shortcut files.

use wex_core::i18n::tr;
use windows::core::{implement, Ref, Result as WinResult, PCWSTR};
use windows::Win32::Foundation::{HWND, POINT, POINTL};
use windows::Win32::System::Com::{CoCreateInstance, IDataObject, CLSCTX_INPROC_SERVER, DVASPECT_CONTENT, FORMATETC, TYMED_HGLOBAL};
use windows::Win32::System::DataExchange::RegisterClipboardFormatW;
use windows::Win32::System::Memory::{GlobalLock, GlobalSize, GlobalUnlock};
use windows::Win32::System::Ole::{
    IDropTarget, IDropTarget_Impl, RegisterDragDrop, ReleaseStgMedium, DROPEFFECT, DROPEFFECT_COPY, DROPEFFECT_LINK, DROPEFFECT_NONE,
};
use windows::Win32::System::SystemServices::MODIFIERKEYS_FLAGS;
use windows::Win32::UI::Shell::{CLSID_DragDropHelper, DragQueryFileW, IDropTargetHelper, HDROP};

use wex_core::downloads as dl;
use wex_core::downloads::Origin;
use wex_win::util::wide;

use crate::app::with;

const CF_HDROP: u16 = 15;
const CF_UNICODETEXT: u16 = 13;

fn format_id(name: &str) -> u16 {
    let n = wide(name);
    unsafe { RegisterClipboardFormatW(PCWSTR(n.as_ptr())) as u16 }
}

fn fmt(cf: u16) -> FORMATETC {
    FORMATETC { cfFormat: cf, ptd: std::ptr::null_mut(), dwAspect: DVASPECT_CONTENT.0, lindex: -1, tymed: TYMED_HGLOBAL.0 as u32 }
}

fn has(data: &IDataObject, cf: u16) -> bool {
    unsafe { data.QueryGetData(&fmt(cf)) }.is_ok()
}

fn bytes(data: &IDataObject, cf: u16) -> Option<Vec<u8>> {
    unsafe {
        let mut medium = data.GetData(&fmt(cf)).ok()?;
        let h = medium.u.hGlobal;
        let p = GlobalLock(h) as *const u8;
        let out = if p.is_null() { None } else { Some(std::slice::from_raw_parts(p, GlobalSize(h)).to_vec()) };
        let _ = GlobalUnlock(h);
        ReleaseStgMedium(&mut medium);
        out
    }
}

fn wide_text(b: &[u8]) -> String {
    let w: Vec<u16> = b.chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).collect();
    let n = w.iter().position(|&c| c == 0).unwrap_or(w.len());
    String::from_utf16_lossy(&w[..n])
}

/// The address in a `.url` file (`URL=` in `[InternetShortcut]`).
pub fn url_file_link(text: &str) -> Option<String> {
    text.lines().map(str::trim).find_map(|l| l.strip_prefix("URL=")).map(str::to_owned).filter(|u| dl::can_fetch(u))
}

/// Every link in what was dropped.
fn links(data: &IDataObject) -> Vec<String> {
    if let Some(u) = bytes(data, format_id("UniformResourceLocatorW")).map(|b| wide_text(&b)) {
        let l = dl::links_in(&u);
        if !l.is_empty() {
            return l;
        }
    }
    if let Some(t) = bytes(data, CF_UNICODETEXT).map(|b| wide_text(&b)) {
        let l = dl::links_in(&t);
        if !l.is_empty() {
            return l;
        }
    }
    let mut out = Vec::new();
    unsafe {
        let Ok(mut medium) = data.GetData(&fmt(CF_HDROP)) else { return out };
        let drop = HDROP(medium.u.hGlobal.0);
        for i in 0..DragQueryFileW(drop, u32::MAX, None) {
            let n = DragQueryFileW(drop, i, None) as usize;
            let mut buf = vec![0u16; n + 1];
            let got = DragQueryFileW(drop, i, Some(&mut buf)) as usize;
            let p = String::from_utf16_lossy(&buf[..got]);
            if p.to_ascii_lowercase().ends_with(".url") {
                if let Some(u) = std::fs::read_to_string(&p).ok().as_deref().and_then(url_file_link) {
                    out.push(u);
                }
            }
        }
        ReleaseStgMedium(&mut medium);
    }
    out
}

fn effect_for(data: &IDataObject, allowed: DROPEFFECT) -> DROPEFFECT {
    let usable = has(data, format_id("UniformResourceLocatorW")) || has(data, CF_UNICODETEXT) || has(data, CF_HDROP);
    if !usable {
        DROPEFFECT_NONE
    } else if allowed.0 & DROPEFFECT_COPY.0 != 0 {
        DROPEFFECT_COPY
    } else if allowed.0 & DROPEFFECT_LINK.0 != 0 {
        DROPEFFECT_LINK
    } else {
        DROPEFFECT_NONE
    }
}

struct Inner {
    hwnd: HWND,
    data: std::cell::RefCell<Option<IDataObject>>,
    helper: Option<IDropTargetHelper>,
}

struct UiOnly(Inner);
// SAFETY: registered for a window of the UI thread, so OLE only calls it there.
unsafe impl Send for UiOnly {}
unsafe impl Sync for UiOnly {}

#[implement(IDropTarget)]
struct Target(UiOnly);

fn pt(p: &POINTL) -> POINT {
    POINT { x: p.x, y: p.y }
}

fn set_over(over: bool) {
    let done = with(|a| {
        a.drag_over = over;
        a.invalidate();
    });
    if done.is_none() {
        wex_win::window::defer(move || {
            with(|a| {
                a.drag_over = over;
                a.invalidate();
            });
        });
    }
}

#[allow(non_snake_case)]
impl IDropTarget_Impl for Target_Impl {
    fn DragEnter(&self, data: Ref<IDataObject>, _keys: MODIFIERKEYS_FLAGS, p: &POINTL, effect: *mut DROPEFFECT) -> WinResult<()> {
        let me = &self.0 .0;
        *me.data.borrow_mut() = data.as_ref().cloned();
        unsafe {
            *effect = data.as_ref().map(|d| effect_for(d, *effect)).unwrap_or(DROPEFFECT_NONE);
            if let (Some(h), Some(d)) = (&me.helper, data.as_ref()) {
                let _ = h.DragEnter(me.hwnd, d, &pt(p), *effect);
            }
        }
        set_over(true);
        Ok(())
    }

    fn DragOver(&self, _keys: MODIFIERKEYS_FLAGS, p: &POINTL, effect: *mut DROPEFFECT) -> WinResult<()> {
        let me = &self.0 .0;
        unsafe {
            *effect = me.data.borrow().as_ref().map(|d| effect_for(d, *effect)).unwrap_or(DROPEFFECT_NONE);
            if let Some(h) = &me.helper {
                let _ = h.DragOver(&pt(p), *effect);
            }
        }
        Ok(())
    }

    fn DragLeave(&self) -> WinResult<()> {
        let me = &self.0 .0;
        *me.data.borrow_mut() = None;
        if let Some(h) = &me.helper {
            unsafe {
                let _ = h.DragLeave();
            }
        }
        set_over(false);
        Ok(())
    }

    fn Drop(&self, data: Ref<IDataObject>, _keys: MODIFIERKEYS_FLAGS, p: &POINTL, effect: *mut DROPEFFECT) -> WinResult<()> {
        let me = &self.0 .0;
        *me.data.borrow_mut() = None;
        let Some(d) = data.as_ref() else { return Ok(()) };
        unsafe {
            *effect = effect_for(d, *effect);
            if let Some(h) = &me.helper {
                let _ = h.Drop(d, &pt(p), *effect);
            }
        }
        let got = links(d);
        crate::log(&format!("dropped {} link(s)", got.len()));
        wex_win::window::defer(move || {
            with(|a| {
                a.drag_over = false;
                if got.is_empty() {
                    a.snack(tr("No link in what was dropped"));
                } else {
                    a.add_text(&got.join("\n"), Origin::Dropped);
                }
            });
        });
        Ok(())
    }
}

pub fn register(hwnd: HWND) {
    let helper = unsafe { CoCreateInstance(&CLSID_DragDropHelper, None, CLSCTX_INPROC_SERVER) }.ok();
    let target: IDropTarget = Target(UiOnly(Inner { hwnd, data: std::cell::RefCell::new(None), helper })).into();
    if let Err(e) = unsafe { RegisterDragDrop(hwnd, &target) } {
        crate::log(&format!("drops unavailable: {e}"));
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn url_files() {
        let t = "[InternetShortcut]\r\nURL=https://example.com/a.zip\r\nIconIndex=0\r\n";
        assert_eq!(super::url_file_link(t).as_deref(), Some("https://example.com/a.zip"));
        assert_eq!(super::url_file_link("[InternetShortcut]\nURL=file:///C:/x"), None);
    }
}
