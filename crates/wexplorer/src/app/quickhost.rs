//! The system backends behind quick settings and the notification center.
//!
//! Each backend runs on its own worker thread and posts `WM_WEX_QUICK` to
//! the controller (wParam names which one) when its state changed; the UI
//! thread then reads a snapshot. The quick settings backends start the
//! first time the flyout opens, so a shell that never opens it pays
//! nothing; notifications start with the shell, for the pop-ups.

use std::path::Path;

use windows::Win32::Foundation::HWND;
use windows::Win32::UI::WindowsAndMessaging::WM_APP;

use super::brightness::Brightness;
use super::media::Media;
use super::notify::Notifications;
use super::radios::Radios;
use super::wlan::Wlan;

pub const WM_WEX_QUICK: u32 = WM_APP + 24;

pub const CHANGED_RADIOS: usize = 1;
pub const CHANGED_WLAN: usize = 2;
pub const CHANGED_BRIGHTNESS: usize = 3;
pub const CHANGED_MEDIA: usize = 4;
pub const CHANGED_NOTIFY: usize = 5;

pub struct Backends {
    pub radios: Radios,
    pub wlan: Wlan,
    pub brightness: Brightness,
    pub media: Option<Media>,
}

impl Backends {
    pub fn start(notify: HWND, media: bool) -> Backends {
        Backends {
            radios: Radios::start(notify),
            wlan: Wlan::start(notify),
            brightness: Brightness::start(notify),
            media: media.then(|| Media::start(notify)),
        }
    }
}

#[derive(Default)]
pub struct QuickHost {
    pub backends: Option<Backends>,
    pub notifications: Option<Notifications>,
}

impl QuickHost {
    pub fn ensure_backends(&mut self, notify: HWND, media: bool) -> &Backends {
        self.backends.get_or_insert_with(|| Backends::start(notify, media))
    }

    pub fn start_notifications(&mut self, notify: HWND, state_dir: Option<&Path>) {
        if self.notifications.is_none() {
            self.notifications = Some(Notifications::start(notify, state_dir));
        }
    }
}
