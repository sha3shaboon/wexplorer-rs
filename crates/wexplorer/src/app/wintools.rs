//! Window tools: keep a window on top (Win+Ctrl+T), shown by an accent
//! border while it stays there; the colour picker (Win+Shift+C) and text
//! from the screen (Win+Shift+T) on the screenshot overlay.

use windows::Win32::Foundation::{COLORREF, HWND};
use windows::Win32::Graphics::Dwm::{DwmSetWindowAttribute, DWMWA_BORDER_COLOR};
use windows::Win32::UI::WindowsAndMessaging::*;

use wex_core::snip::Purpose;
use wex_core::{symbols, tools};

use super::osd::OsdKind;
use super::shell::Shell;
use super::{log, tracker};

/// DWM's "use the default border" colour.
const DEFAULT_BORDER: u32 = 0xFFFF_FFFF;

fn set_border(hwnd: HWND, color: u32) {
    let r = unsafe {
        DwmSetWindowAttribute(hwnd, DWMWA_BORDER_COLOR, &COLORREF(color) as *const _ as *const _, std::mem::size_of::<COLORREF>() as u32)
    };
    if let Err(e) = r {
        log::info(&format!("window border: {e}"));
    }
}

pub fn is_topmost(hwnd: HWND) -> bool {
    unsafe { GetWindowLongPtrW(hwnd, GWL_EXSTYLE) as u32 & WS_EX_TOPMOST.0 != 0 }
}

impl Shell {
    /// Keep `hwnd` above other windows, or stop.
    pub fn toggle_on_top(&mut self, hwnd: HWND) {
        let t = tracker::traits(hwnd, self.own_pid);
        if hwnd.0.is_null() || !tracker::is_top_level(hwnd) || !t.visible || t.own || t.tool_window {
            log::info("on top: no app window in front");
            return;
        }
        let on = !is_topmost(hwnd);
        let after = if on { HWND_TOPMOST } else { HWND_NOTOPMOST };
        let r = unsafe { SetWindowPos(hwnd, Some(after), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE) };
        log::info(&format!("on top {}: {:?} {r:?}", if on { "on" } else { "off" }, tracker::title(hwnd)));
        let accent = self.cfg.theme.tokens.m.primary;
        // COLORREF is 0x00BBGGRR.
        let bgr = |c: wex_core::Color| {
            let (r, g, b) = ((c.r * 255.0).round() as u32, (c.g * 255.0).round() as u32, (c.b * 255.0).round() as u32);
            (b << 16) | (g << 8) | r
        };
        set_border(hwnd, if on { bgr(accent) } else { DEFAULT_BORDER });
        if on {
            self.on_top.insert(hwnd.0 as isize);
        } else {
            self.on_top.remove(&(hwnd.0 as isize));
        }
        let text = if on { "Kept on top" } else { "No longer on top" };
        self.show_osd(OsdKind::Note(symbols::PUSH_PIN, text.into()));
    }

    /// Win+Shift+C: the frozen screen and a loupe; a click copies the
    /// colour under the pointer.
    pub fn start_color_picker(&mut self) {
        self.open_snip(Purpose::Color);
    }

    /// Win+Shift+T: drag around text on the frozen screen to copy it.
    pub fn start_text_capture(&mut self) {
        self.open_snip(Purpose::Text);
    }

    /// Copy the colour at `at` (screen pixels) and close the overlay.
    pub fn pick_color(&mut self, at: (i32, i32)) {
        let Some(s) = &self.snip else { return };
        let rgb = s.color_at_screen(at.0, at.1);
        self.close_snip();
        let Some((r, g, b)) = rgb else { return };
        let text = tools::format_color(r, g, b, tools::ColorFormat::parse(&self.cfg.tools.color_format));
        let copied = wex_win::clipboard::set_text(self.controller, &text);
        log::info(&format!("colour picker: {text} at {at:?}, copied {copied}"));
        self.last_color = Some(text.clone());
        self.show_osd(OsdKind::Note(symbols::COLORIZE, format!("Copied {text}")));
    }
}
