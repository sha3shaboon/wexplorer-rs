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

use super::bluetooth::Bluetooth;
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
pub const CHANGED_BLUETOOTH: usize = 6;

pub struct Backends {
    pub radios: Radios,
    pub bluetooth: Bluetooth,
    pub wlan: Wlan,
    pub brightness: Brightness,
    pub media: Option<Media>,
}

impl Backends {
    pub fn start(notify: HWND, media: bool) -> Backends {
        Backends {
            radios: Radios::start(notify),
            bluetooth: Bluetooth::start(notify),
            wlan: Wlan::start(notify),
            brightness: Brightness::start(notify),
            media: media.then(|| Media::start(notify)),
        }
    }
}

/// A toast button pressed, with what the toast's inputs held.
#[derive(Debug, Clone)]
pub struct Reply {
    pub id: i64,
    pub args: String,
    pub inputs: Vec<(String, String)>,
}

#[derive(Default)]
pub struct QuickHost {
    pub backends: Option<Backends>,
    pub notifications: Option<Notifications>,
    /// Focus ("do not disturb"): no notification pop-ups.
    pub focus: bool,
    /// The notification center and calendar, when open.
    pub center: Option<super::center::Center>,
    /// Notification pop-ups on screen, newest last.
    pub toasts: Vec<super::toastpop::ToastPopup>,
    /// Notifications already seen (shown, popped up or there at start).
    pub seen: std::collections::HashSet<i64>,
    /// Notifications that arrived since the center was last opened.
    pub unread: usize,
    /// The first store read has been taken as "already seen".
    pub primed: bool,
    pub osd: Option<super::osd::Osd>,
    /// The last toast button pressed: notification, its arguments, and what
    /// the reply boxes and choice lists held (for the self-test).
    pub last_reply: Option<Reply>,
    /// Our own toasts' ids count down from -1 (the store's are positive).
    pub local_toast_id: i64,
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
