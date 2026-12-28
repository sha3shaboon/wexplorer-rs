//! Hosting the notification area: receiving `Shell_NotifyIcon` traffic sent
//! to our `Shell_TrayWnd`, keeping a bitmap of each icon, and forwarding
//! mouse input back to the owning app as its callback message.

use std::collections::HashMap;

use windows::core::w;
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::Graphics::Direct2D::ID2D1Bitmap1;
use windows::Win32::System::DataExchange::COPYDATASTRUCT;
use windows::Win32::UI::WindowsAndMessaging::*;

use wex_core::geom::PxRect;
use wex_core::tray::{
    callback_messages, callback_params, message_name, parse_icon_rect_request, parse_notify, TrayChange, TrayModel, TrayMouse,
    COPYDATA_APPBAR, COPYDATA_ICON_RECT, COPYDATA_NOTIFY, NIF_ICON,
};
use wex_win::icons::bitmap_from_hicon;

use super::log;
use super::shell::{Mode, Shell};

/// A tray message that arrived while the shell state was busy, replayed
/// from the message loop (`lParam` is a `Box<Vec<u8>>`).
pub const WM_WEX_TRAYDATA: u32 = WM_APP + 7;

#[derive(Default)]
pub struct TrayHost {
    pub model: TrayModel,
    bitmaps: HashMap<(u32, u32), Option<ID2D1Bitmap1>>,
    pub taskbar_created: u32,
    /// The icon (owner, id) under the mouse, for version 4 pop-up events.
    pub hover: Option<(u32, u32)>,
    pub popup_open: Option<(u32, u32)>,
}

/// Window handles travel as 32 bits; widen them the way Windows does (sign extension).
pub fn hwnd_from_u32(h: u32) -> HWND {
    HWND(h as i32 as isize as *mut _)
}

pub fn hwnd_to_u32(h: HWND) -> u32 {
    h.0 as isize as u32
}

impl TrayHost {
    pub fn new() -> TrayHost {
        TrayHost { taskbar_created: taskbar_created_message(), ..Default::default() }
    }
}

pub fn taskbar_created_message() -> u32 {
    unsafe { RegisterWindowMessageW(w!("TaskbarCreated")) }
}

impl Shell {
    pub fn tray_enabled(&self) -> bool {
        self.mode == Mode::Shell && self.cfg.taskbar.show_tray
    }

    /// Ask every app to (re-)add its icons, as Explorer does when its taskbar starts.
    pub fn broadcast_taskbar_created(&self) {
        let msg = self.tray.taskbar_created;
        log::info("broadcasting TaskbarCreated");
        // From a worker thread: a broadcast that reaches our own windows from
        // this thread would be handled re-entrantly.
        log::spawn("trayhost", move || unsafe {
            let _ = SendNotifyMessageW(HWND_BROADCAST, msg, WPARAM(0), LPARAM(0));
        });
    }

    /// `WM_COPYDATA` sent to `Shell_TrayWnd`.
    pub fn tray_copydata(&mut self, cds: &COPYDATASTRUCT) -> LRESULT {
        let bytes = copydata_bytes(cds);
        match cds.dwData {
            COPYDATA_NOTIFY => LRESULT(self.tray_notify(bytes) as isize),
            COPYDATA_APPBAR => self.appbar_copydata(bytes),
            COPYDATA_ICON_RECT => self.tray_icon_rect(bytes),
            _ => LRESULT(0),
        }
    }

    pub fn tray_notify(&mut self, bytes: &[u8]) -> bool {
        if !self.tray_enabled() {
            return false;
        }
        let Some(d) = parse_notify(bytes) else { return false };
        // Read the icon now: apps may destroy it as soon as the call returns.
        let bitmap = (d.has(NIF_ICON) && d.icon != 0).then(|| bitmap_from_hicon(&self.gfx, HICON(d.icon as i32 as isize as *mut _)));
        let (ok, change) = self.tray.model.apply(&d);
        if !ok {
            return false;
        }
        let key = self.tray.model.find(d.hwnd, d.uid, d.guid()).map(|i| {
            let ic = &self.tray.model.icons()[i];
            (ic.hwnd, ic.uid)
        });
        match key {
            Some(k) => {
                if let Some(b) = bitmap {
                    self.tray.bitmaps.insert(k, b);
                }
            }
            None => {
                // Deleted.
                let model = &self.tray.model;
                self.tray.bitmaps.retain(|(h, u), _| model.find(*h, *u, None).is_some());
                if matches!(&self.balloon, Some(b) if b.kind == super::bubble::BubbleKind::Balloon { hwnd: d.hwnd, uid: d.uid }) {
                    self.close_balloon(wex_core::tray::NIN_BALLOONHIDE);
                }
            }
        }
        match change {
            TrayChange::None => {}
            TrayChange::Redraw => self.taskbar.invalidate(),
            TrayChange::Balloon(i) => {
                self.taskbar.invalidate();
                self.show_tray_balloon(i);
            }
            TrayChange::Focus(_) => {}
        }
        true
    }

    fn show_tray_balloon(&mut self, index: usize) {
        let Some(icon) = self.tray.model.icons().get(index).cloned() else { return };
        let Some(b) = icon.balloon.clone() else { return };
        let bmp = self.tray_bitmap(icon.hwnd, icon.uid);
        let anchor = self.tray_icon_screen_rect(index).unwrap_or(self.taskbar.rect);
        self.show_balloon(icon.hwnd, icon.uid, &b, bmp, anchor);
        if let Some(i) = self.tray.model.icon_mut(index) {
            i.balloon = None;
        }
    }

    pub fn tray_bitmap(&self, hwnd: u32, uid: u32) -> Option<ID2D1Bitmap1> {
        self.tray.bitmaps.get(&(hwnd, uid)).cloned().flatten()
    }

    /// `Shell_NotifyIconGetRect`: one corner of an icon, packed as x/y words.
    fn tray_icon_rect(&mut self, bytes: &[u8]) -> LRESULT {
        let Some(req) = parse_icon_rect_request(bytes) else { return LRESULT(0) };
        let Some(i) = self.tray.model.find(req.hwnd, req.uid, req.guid) else { return LRESULT(0) };
        let Some(r) = self.tray_icon_screen_rect(i) else { return LRESULT(0) };
        let (x, y) = if req.corner == 2 { (r.right, r.bottom) } else { (r.left, r.top) };
        LRESULT(((x as u32 & 0xFFFF) | ((y as u32 & 0xFFFF) << 16)) as i32 as isize)
    }

    /// Screen rect of a tray icon (model index), when it is on the bar.
    pub fn tray_icon_screen_rect(&self, index: usize) -> Option<PxRect> {
        let visible = self.tray.model.visible();
        let slot = visible.iter().position(|&v| v == index)?;
        // The current layout, so an icon added a moment ago already has its place.
        let r = *self.current_layout().tray.get(slot)?;
        Some(self.taskbar.to_screen(r))
    }

    /// Forward a mouse event on a tray icon (model index) to its app.
    pub fn tray_mouse(&mut self, index: usize, ev: TrayMouse, cursor: (i32, i32)) {
        let Some(icon) = self.tray.model.icons().get(index).cloned() else { return };
        let owner = hwnd_from_u32(icon.hwnd);
        if !unsafe { IsWindow(Some(owner)).as_bool() } {
            // The app died without removing its icon.
            if self.tray.model.remove_owner(icon.hwnd) {
                self.taskbar.invalidate();
            }
            return;
        }
        if icon.callback == 0 {
            return;
        }
        if matches!(ev, TrayMouse::LeftUp | TrayMouse::RightUp | TrayMouse::LeftDouble | TrayMouse::MiddleUp) {
            // Let the app bring up its window or menu in front of everything.
            let mut pid = 0u32;
            unsafe {
                GetWindowThreadProcessId(owner, Some(&mut pid));
                let _ = AllowSetForegroundWindow(pid);
            }
        }
        for msg in callback_messages(ev, icon.version) {
            self.tray_send(&icon, msg, cursor);
        }
    }

    /// Send one callback message to an icon's owner (by identity).
    pub fn tray_notify_owner(&mut self, hwnd: u32, uid: u32, msg: u32, anchor: Option<(i32, i32)>) {
        let Some(i) = self.tray.model.find(hwnd, uid, None) else { return };
        let icon = self.tray.model.icons()[i].clone();
        let anchor = anchor.or_else(|| self.tray_icon_screen_rect(i).map(|r| (r.left, r.top))).unwrap_or((0, 0));
        self.tray_send(&icon, msg, anchor);
    }

    fn tray_send(&self, icon: &wex_core::tray::TrayIcon, msg: u32, anchor: (i32, i32)) {
        if icon.callback == 0 {
            return;
        }
        let (wp, lp) = callback_params(icon.version, icon.uid, msg, anchor);
        if msg != wex_core::tray::WM_MOUSEMOVE {
            log::info(&format!("tray -> {:#x}/{}: {}", icon.hwnd, icon.uid, message_name(msg)));
        }
        unsafe {
            let _ = SendNotifyMessageW(hwnd_from_u32(icon.hwnd), icon.callback, WPARAM(wp), LPARAM(lp));
        }
    }

    /// Hover tracking for version 4 icons that draw their own pop-up.
    pub fn tray_hover(&mut self, index: Option<usize>, cursor: (i32, i32)) {
        let key = index.and_then(|i| self.tray.model.icons().get(i)).map(|ic| (ic.hwnd, ic.uid));
        if key == self.tray.hover {
            return;
        }
        if let Some((h, u)) = self.tray.popup_open.take() {
            self.tray_notify_owner(h, u, wex_core::tray::NIN_POPUPCLOSE, Some(cursor));
        }
        self.tray.hover = key;
    }

    /// The mouse rested on a tray icon: standard tooltip or the app's own pop-up.
    pub fn tray_hovered(&mut self, index: usize, cursor: (i32, i32)) {
        let Some(icon) = self.tray.model.icons().get(index).cloned() else { return };
        if icon.wants_standard_tip() {
            let anchor = self.tray_icon_screen_rect(index).unwrap_or(self.taskbar.rect);
            self.show_tip(&icon.tip, anchor);
        } else if self.tray.popup_open.is_none() {
            self.tray.popup_open = Some((icon.hwnd, icon.uid));
            self.tray_notify_owner(icon.hwnd, icon.uid, wex_core::tray::NIN_POPUPOPEN, Some(cursor));
        }
    }

    /// A window was destroyed: drop its icons.
    pub fn tray_owner_gone(&mut self, hwnd: HWND) {
        if self.tray.model.remove_owner(hwnd_to_u32(hwnd)) {
            let model = &self.tray.model;
            self.tray.bitmaps.retain(|(h, u), _| model.find(*h, *u, None).is_some());
            self.taskbar.invalidate();
        }
    }
}

pub fn copydata_bytes(cds: &COPYDATASTRUCT) -> &[u8] {
    if cds.lpData.is_null() || cds.cbData == 0 {
        &[]
    } else {
        unsafe { std::slice::from_raw_parts(cds.lpData as *const u8, cds.cbData as usize) }
    }
}
