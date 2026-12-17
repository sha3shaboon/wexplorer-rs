//! Notification area ("system tray"): the `Shell_NotifyIcon` wire format,
//! the icon model, and the callback messages sent back to apps.
//!
//! `Shell_NotifyIcon` in any process finds the window of class
//! `Shell_TrayWnd` and sends it `WM_COPYDATA` (`dwData == 1`) holding a
//! `SHELLTRAYDATA`: a magic number, the `NIM_*` command, and a
//! `NOTIFYICONDATAW` in which handles are always 32 bits, so 32- and 64-bit
//! apps send the same layout.

use crate::wire::{bytes16_at, u32_at, wstr_at};

pub const TRAY_MAGIC: u32 = 0x3475_3423;
/// `COPYDATASTRUCT::dwData` values sent to `Shell_TrayWnd`.
pub const COPYDATA_APPBAR: usize = 0;
pub const COPYDATA_NOTIFY: usize = 1;
pub const COPYDATA_ICON_RECT: usize = 3;

pub const NIM_ADD: u32 = 0;
pub const NIM_MODIFY: u32 = 1;
pub const NIM_DELETE: u32 = 2;
pub const NIM_SETFOCUS: u32 = 3;
pub const NIM_SETVERSION: u32 = 4;

pub const NIF_MESSAGE: u32 = 0x01;
pub const NIF_ICON: u32 = 0x02;
pub const NIF_TIP: u32 = 0x04;
pub const NIF_STATE: u32 = 0x08;
pub const NIF_INFO: u32 = 0x10;
pub const NIF_GUID: u32 = 0x20;
pub const NIF_SHOWTIP: u32 = 0x80;

pub const NIS_HIDDEN: u32 = 0x01;

pub const NIIF_NONE: u32 = 0;
pub const NIIF_INFO: u32 = 1;
pub const NIIF_WARNING: u32 = 2;
pub const NIIF_ERROR: u32 = 3;
pub const NIIF_USER: u32 = 4;
pub const NIIF_ICON_MASK: u32 = 0x0F;

// Callback messages (the low word of lParam for NOTIFYICON_VERSION_4).
pub const WM_MOUSEMOVE: u32 = 0x0200;
pub const WM_LBUTTONDOWN: u32 = 0x0201;
pub const WM_LBUTTONUP: u32 = 0x0202;
pub const WM_LBUTTONDBLCLK: u32 = 0x0203;
pub const WM_RBUTTONDOWN: u32 = 0x0204;
pub const WM_RBUTTONUP: u32 = 0x0205;
pub const WM_MBUTTONDOWN: u32 = 0x0207;
pub const WM_MBUTTONUP: u32 = 0x0208;
pub const WM_CONTEXTMENU: u32 = 0x007B;
const WM_USER: u32 = 0x0400;
pub const NIN_SELECT: u32 = WM_USER;
pub const NIN_KEYSELECT: u32 = WM_USER | 1;
pub const NIN_BALLOONSHOW: u32 = WM_USER + 2;
pub const NIN_BALLOONHIDE: u32 = WM_USER + 3;
pub const NIN_BALLOONTIMEOUT: u32 = WM_USER + 4;
pub const NIN_BALLOONUSERCLICK: u32 = WM_USER + 5;
pub const NIN_POPUPOPEN: u32 = WM_USER + 6;
pub const NIN_POPUPCLOSE: u32 = WM_USER + 7;

/// Byte offsets in `SHELLTRAYDATA`.
mod off {
    pub const MAGIC: usize = 0;
    pub const MESSAGE: usize = 4;
    const NID: usize = 8;
    pub const HWND: usize = NID + 4;
    pub const UID: usize = NID + 8;
    pub const FLAGS: usize = NID + 12;
    pub const CALLBACK: usize = NID + 16;
    pub const ICON: usize = NID + 20;
    pub const TIP: usize = NID + 24; // WCHAR[128]
    pub const STATE: usize = TIP + 256;
    pub const STATE_MASK: usize = STATE + 4;
    pub const INFO: usize = STATE_MASK + 4; // WCHAR[256]
    pub const VERSION: usize = INFO + 512; // union { uTimeout; uVersion }
    pub const INFO_TITLE: usize = VERSION + 4; // WCHAR[64]
    pub const INFO_FLAGS: usize = INFO_TITLE + 128;
    pub const GUID: usize = INFO_FLAGS + 4;
    pub const BALLOON_ICON: usize = GUID + 16;
    pub const END: usize = BALLOON_ICON + 4;
}
pub const SHELLTRAYDATA_SIZE: usize = off::END;

/// One decoded `Shell_NotifyIcon` call.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct NotifyData {
    pub message: u32,
    pub hwnd: u32,
    pub uid: u32,
    pub flags: u32,
    pub callback: u32,
    pub icon: u32,
    pub tip: String,
    pub state: u32,
    pub state_mask: u32,
    pub info: String,
    /// `uVersion` for NIM_SETVERSION, `uTimeout` (ignored since Vista) otherwise.
    pub version: u32,
    pub info_title: String,
    pub info_flags: u32,
    pub guid: [u8; 16],
    pub balloon_icon: u32,
}

impl NotifyData {
    pub fn has(&self, flag: u32) -> bool {
        self.flags & flag != 0
    }

    pub fn guid(&self) -> Option<[u8; 16]> {
        (self.has(NIF_GUID) && self.guid != [0; 16]).then_some(self.guid)
    }
}

/// Decode a `SHELLTRAYDATA`. Fields past the end of a short buffer read as zero.
pub fn parse_notify(b: &[u8]) -> Option<NotifyData> {
    if b.len() < off::ICON + 4 || u32_at(b, off::MAGIC) != TRAY_MAGIC {
        return None;
    }
    Some(NotifyData {
        message: u32_at(b, off::MESSAGE),
        hwnd: u32_at(b, off::HWND),
        uid: u32_at(b, off::UID),
        flags: u32_at(b, off::FLAGS),
        callback: u32_at(b, off::CALLBACK),
        icon: u32_at(b, off::ICON),
        tip: wstr_at(b, off::TIP, 128),
        state: u32_at(b, off::STATE),
        state_mask: u32_at(b, off::STATE_MASK),
        info: wstr_at(b, off::INFO, 256),
        version: u32_at(b, off::VERSION),
        info_title: wstr_at(b, off::INFO_TITLE, 64),
        info_flags: u32_at(b, off::INFO_FLAGS),
        guid: bytes16_at(b, off::GUID),
        balloon_icon: u32_at(b, off::BALLOON_ICON),
    })
}

/// Encode a `SHELLTRAYDATA` (used by tests and the self-test tray client's checks).
pub fn encode_notify(d: &NotifyData) -> Vec<u8> {
    use crate::wire::{put_u32, put_wstr};
    let mut b = vec![0u8; SHELLTRAYDATA_SIZE];
    put_u32(&mut b, off::MAGIC, TRAY_MAGIC);
    put_u32(&mut b, off::MESSAGE, d.message);
    put_u32(&mut b, 8, 956); // cbSize of a 32-bit NOTIFYICONDATAW
    put_u32(&mut b, off::HWND, d.hwnd);
    put_u32(&mut b, off::UID, d.uid);
    put_u32(&mut b, off::FLAGS, d.flags);
    put_u32(&mut b, off::CALLBACK, d.callback);
    put_u32(&mut b, off::ICON, d.icon);
    put_wstr(&mut b, off::TIP, 128, &d.tip);
    put_u32(&mut b, off::STATE, d.state);
    put_u32(&mut b, off::STATE_MASK, d.state_mask);
    put_wstr(&mut b, off::INFO, 256, &d.info);
    put_u32(&mut b, off::VERSION, d.version);
    put_wstr(&mut b, off::INFO_TITLE, 64, &d.info_title);
    put_u32(&mut b, off::INFO_FLAGS, d.info_flags);
    b[off::GUID..off::GUID + 16].copy_from_slice(&d.guid);
    put_u32(&mut b, off::BALLOON_ICON, d.balloon_icon);
    b
}

/// `Shell_NotifyIconGetRect` request (`WM_COPYDATA` with `dwData == 3`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct IconRectRequest {
    /// 1: return the top-left corner, 2: the bottom-right corner.
    pub corner: u32,
    pub hwnd: u32,
    pub uid: u32,
    pub guid: Option<[u8; 16]>,
}

pub fn parse_icon_rect_request(b: &[u8]) -> Option<IconRectRequest> {
    if b.len() < 24 || u32_at(b, 0) != TRAY_MAGIC {
        return None;
    }
    let guid = bytes16_at(b, 24);
    Some(IconRectRequest { corner: u32_at(b, 4), hwnd: u32_at(b, 16), uid: u32_at(b, 20), guid: (guid != [0; 16]).then_some(guid) })
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Balloon {
    pub title: String,
    pub text: String,
    /// `NIIF_*` flags.
    pub flags: u32,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TrayIcon {
    pub hwnd: u32,
    pub uid: u32,
    pub guid: Option<[u8; 16]>,
    pub callback: u32,
    /// The app's `HICON`, valid in every process (user handles are global).
    pub icon: u32,
    /// Bumped whenever the icon handle is set, so renderers re-read it.
    pub icon_rev: u32,
    pub tip: String,
    pub hidden: bool,
    pub version: u32,
    /// Version 4 apps get the standard tooltip only with `NIF_SHOWTIP`.
    pub show_tip: bool,
    /// A balloon waiting to be shown.
    pub balloon: Option<Balloon>,
}

impl TrayIcon {
    fn matches(&self, hwnd: u32, uid: u32, guid: Option<[u8; 16]>) -> bool {
        match (guid, self.guid) {
            (Some(g), Some(mine)) => g == mine,
            _ => self.hwnd == hwnd && self.uid == uid,
        }
    }

    /// Whether our own tooltip should be shown on hover (otherwise the app
    /// draws its own on `NIN_POPUPOPEN`).
    pub fn wants_standard_tip(&self) -> bool {
        self.version < 4 || self.show_tip
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TrayChange {
    None,
    /// Something visible changed (added, modified, removed).
    Redraw,
    /// The icon at this index has a new balloon to show.
    Balloon(usize),
    /// Keyboard focus should move to this icon.
    Focus(usize),
}

#[derive(Debug, Default, Clone)]
pub struct TrayModel {
    icons: Vec<TrayIcon>,
}

impl TrayModel {
    pub fn icons(&self) -> &[TrayIcon] {
        &self.icons
    }

    pub fn icon_mut(&mut self, index: usize) -> Option<&mut TrayIcon> {
        self.icons.get_mut(index)
    }

    pub fn find(&self, hwnd: u32, uid: u32, guid: Option<[u8; 16]>) -> Option<usize> {
        self.icons.iter().position(|i| i.matches(hwnd, uid, guid))
    }

    /// Indices of icons shown in the tray (not hidden by the app).
    pub fn visible(&self) -> Vec<usize> {
        (0..self.icons.len()).filter(|&i| !self.icons[i].hidden).collect()
    }

    /// Apply one `Shell_NotifyIcon` call with the same rules as Explorer.
    /// Returns whether the call succeeds (the app sees it as the result of
    /// `Shell_NotifyIcon`) and what changed.
    pub fn apply(&mut self, d: &NotifyData) -> (bool, TrayChange) {
        let found = self.find(d.hwnd, d.uid, d.guid());
        match d.message {
            NIM_ADD => {
                if found.is_some() {
                    return (false, TrayChange::None);
                }
                self.icons.push(TrayIcon {
                    hwnd: d.hwnd,
                    uid: d.uid,
                    guid: d.guid(),
                    callback: 0,
                    icon: 0,
                    icon_rev: 0,
                    tip: String::new(),
                    hidden: false,
                    version: 0,
                    show_tip: false,
                    balloon: None,
                });
                let i = self.icons.len() - 1;
                let change = self.update(i, d);
                (true, if matches!(change, TrayChange::Balloon(_)) { change } else { TrayChange::Redraw })
            }
            NIM_MODIFY => match found {
                Some(i) => (true, self.update(i, d)),
                None => (false, TrayChange::None),
            },
            NIM_DELETE => match found {
                Some(i) => {
                    self.icons.remove(i);
                    (true, TrayChange::Redraw)
                }
                None => (false, TrayChange::None),
            },
            NIM_SETFOCUS => match found {
                Some(i) => (true, TrayChange::Focus(i)),
                None => (false, TrayChange::None),
            },
            NIM_SETVERSION => match found {
                Some(i) if d.version <= 4 => {
                    self.icons[i].version = d.version;
                    (true, TrayChange::None)
                }
                _ => (false, TrayChange::None),
            },
            _ => (false, TrayChange::None),
        }
    }

    fn update(&mut self, i: usize, d: &NotifyData) -> TrayChange {
        let icon = &mut self.icons[i];
        let mut change = TrayChange::None;
        if d.has(NIF_MESSAGE) {
            icon.callback = d.callback;
        }
        if d.has(NIF_ICON) {
            icon.icon = d.icon;
            icon.icon_rev = icon.icon_rev.wrapping_add(1);
            change = TrayChange::Redraw;
        }
        if d.has(NIF_TIP) {
            icon.tip.clone_from(&d.tip);
        }
        if d.has(NIF_SHOWTIP) {
            icon.show_tip = true;
        }
        if d.has(NIF_STATE) && d.state_mask & NIS_HIDDEN != 0 {
            let hidden = d.state & NIS_HIDDEN != 0;
            if hidden != icon.hidden {
                icon.hidden = hidden;
                change = TrayChange::Redraw;
            }
        }
        if d.has(NIF_INFO) {
            if d.info.is_empty() {
                icon.balloon = None;
            } else if !icon.hidden {
                icon.balloon = Some(Balloon { title: d.info_title.clone(), text: d.info.clone(), flags: d.info_flags });
                change = TrayChange::Balloon(i);
            }
        }
        change
    }

    /// Forget every icon of a window that went away (apps that crash never
    /// send NIM_DELETE). Returns true when any icon was removed.
    pub fn remove_owner(&mut self, hwnd: u32) -> bool {
        let before = self.icons.len();
        self.icons.retain(|i| i.hwnd != hwnd);
        before != self.icons.len()
    }

    /// Drop every icon whose owner fails `alive` (e.g. `IsWindow`).
    pub fn prune(&mut self, alive: impl Fn(u32) -> bool) -> bool {
        let before = self.icons.len();
        self.icons.retain(|i| alive(i.hwnd));
        before != self.icons.len()
    }
}

/// `(wParam, lParam)` of a callback message for an icon of this version.
/// Version 4 puts the anchor point in wParam and the message and icon id in
/// lParam; older versions send the icon id and the message.
pub fn callback_params(version: u32, uid: u32, msg: u32, anchor: (i32, i32)) -> (usize, isize) {
    if version >= 4 {
        let wp = ((anchor.0 as u32 & 0xFFFF) | ((anchor.1 as u32 & 0xFFFF) << 16)) as usize;
        let lp = ((msg & 0xFFFF) | ((uid & 0xFFFF) << 16)) as isize;
        (wp, lp)
    } else {
        (uid as usize, msg as isize)
    }
}

/// A mouse event on an icon, as the taskbar sees it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TrayMouse {
    Move,
    LeftDown,
    LeftUp,
    LeftDouble,
    RightDown,
    RightUp,
    MiddleDown,
    MiddleUp,
    /// Hover started / ended (version 4 pop-up UI).
    HoverStart,
    HoverEnd,
}

/// The callback messages Explorer sends for a mouse event, in order.
pub fn callback_messages(ev: TrayMouse, version: u32) -> Vec<u32> {
    let v3 = version >= 3;
    let v4 = version >= 4;
    match ev {
        TrayMouse::Move => vec![WM_MOUSEMOVE],
        TrayMouse::LeftDown => vec![WM_LBUTTONDOWN],
        TrayMouse::LeftUp if v3 => vec![WM_LBUTTONUP, NIN_SELECT],
        TrayMouse::LeftUp => vec![WM_LBUTTONUP],
        TrayMouse::LeftDouble => vec![WM_LBUTTONDBLCLK],
        TrayMouse::RightDown => vec![WM_RBUTTONDOWN],
        TrayMouse::RightUp if v3 => vec![WM_RBUTTONUP, WM_CONTEXTMENU],
        TrayMouse::RightUp => vec![WM_RBUTTONUP],
        TrayMouse::MiddleDown => vec![WM_MBUTTONDOWN],
        TrayMouse::MiddleUp => vec![WM_MBUTTONUP],
        TrayMouse::HoverStart if v4 => vec![NIN_POPUPOPEN],
        TrayMouse::HoverEnd if v4 => vec![NIN_POPUPCLOSE],
        TrayMouse::HoverStart | TrayMouse::HoverEnd => vec![],
    }
}

/// Name of a callback message, for logs and the self-test client.
pub fn message_name(msg: u32) -> &'static str {
    match msg {
        WM_MOUSEMOVE => "WM_MOUSEMOVE",
        WM_LBUTTONDOWN => "WM_LBUTTONDOWN",
        WM_LBUTTONUP => "WM_LBUTTONUP",
        WM_LBUTTONDBLCLK => "WM_LBUTTONDBLCLK",
        WM_RBUTTONDOWN => "WM_RBUTTONDOWN",
        WM_RBUTTONUP => "WM_RBUTTONUP",
        WM_MBUTTONDOWN => "WM_MBUTTONDOWN",
        WM_MBUTTONUP => "WM_MBUTTONUP",
        WM_CONTEXTMENU => "WM_CONTEXTMENU",
        NIN_SELECT => "NIN_SELECT",
        NIN_KEYSELECT => "NIN_KEYSELECT",
        NIN_BALLOONSHOW => "NIN_BALLOONSHOW",
        NIN_BALLOONHIDE => "NIN_BALLOONHIDE",
        NIN_BALLOONTIMEOUT => "NIN_BALLOONTIMEOUT",
        NIN_BALLOONUSERCLICK => "NIN_BALLOONUSERCLICK",
        NIN_POPUPOPEN => "NIN_POPUPOPEN",
        NIN_POPUPCLOSE => "NIN_POPUPCLOSE",
        _ => "?",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn add(hwnd: u32, uid: u32) -> NotifyData {
        NotifyData {
            message: NIM_ADD,
            hwnd,
            uid,
            flags: NIF_MESSAGE | NIF_ICON | NIF_TIP,
            callback: 0x8001,
            icon: 0x1234,
            tip: "Hello".into(),
            ..Default::default()
        }
    }

    #[test]
    fn wire_roundtrip_and_offsets() {
        let d = NotifyData {
            info: "Body".into(),
            info_title: "Title".into(),
            info_flags: NIIF_WARNING,
            version: 4,
            state: NIS_HIDDEN,
            state_mask: NIS_HIDDEN,
            guid: [7; 16],
            balloon_icon: 9,
            ..add(0x10, 3)
        };
        let b = encode_notify(&d);
        assert_eq!(b.len(), 964, "SHELLTRAYDATA with a full 32-bit NOTIFYICONDATAW");
        assert_eq!(parse_notify(&b), Some(d));
    }

    #[test]
    fn rejects_bad_magic_and_tolerates_short_data() {
        let mut b = encode_notify(&add(1, 1));
        assert!(parse_notify(&b[..20]).is_none());
        let short = parse_notify(&b[..32]).expect("old, short structures still parse");
        assert_eq!(short.icon, 0x1234);
        assert_eq!(short.tip, "");
        b[0] = 0;
        assert!(parse_notify(&b).is_none());
    }

    #[test]
    fn add_modify_delete() {
        let mut m = TrayModel::default();
        assert_eq!(m.apply(&add(1, 1)), (true, TrayChange::Redraw));
        assert!(!m.apply(&add(1, 1)).0, "adding twice fails, like Explorer");
        assert!(m.apply(&add(1, 2)).0);
        assert_eq!(m.icons().len(), 2);

        let tip_only = NotifyData { message: NIM_MODIFY, flags: NIF_TIP, tip: "New".into(), icon: 0xFFFF, ..add(1, 1) };
        assert_eq!(m.apply(&tip_only), (true, TrayChange::None));
        let i = &m.icons()[0];
        assert_eq!((i.tip.as_str(), i.icon, i.icon_rev), ("New", 0x1234, 1), "only flagged fields change");

        let icon = NotifyData { message: NIM_MODIFY, flags: NIF_ICON, icon: 0x5678, ..add(1, 1) };
        assert_eq!(m.apply(&icon), (true, TrayChange::Redraw));
        assert_eq!(m.icons()[0].icon_rev, 2);

        assert!(!m.apply(&NotifyData { message: NIM_MODIFY, ..add(9, 9) }).0);
        assert_eq!(m.apply(&NotifyData { message: NIM_DELETE, ..add(1, 1) }), (true, TrayChange::Redraw));
        assert!(!m.apply(&NotifyData { message: NIM_DELETE, ..add(1, 1) }).0);
        assert_eq!(m.icons().len(), 1);
    }

    #[test]
    fn guid_identity() {
        let mut m = TrayModel::default();
        let g = NotifyData { flags: NIF_GUID | NIF_ICON, guid: [5; 16], ..add(1, 1) };
        m.apply(&g);
        // Same GUID from a new window (app restarted) is the same icon.
        let modify = NotifyData { message: NIM_MODIFY, hwnd: 2, uid: 0, ..g.clone() };
        assert!(m.apply(&modify).0);
        assert_eq!(m.find(77, 77, Some([5; 16])), Some(0));
    }

    #[test]
    fn hidden_state_and_version() {
        let mut m = TrayModel::default();
        m.apply(&add(1, 1));
        let hide = NotifyData { message: NIM_MODIFY, flags: NIF_STATE, state: NIS_HIDDEN, state_mask: NIS_HIDDEN, ..add(1, 1) };
        assert_eq!(m.apply(&hide), (true, TrayChange::Redraw));
        assert!(m.visible().is_empty());
        let unmasked = NotifyData { state: 0, state_mask: 0, ..hide.clone() };
        assert_eq!(m.apply(&unmasked), (true, TrayChange::None), "state without the mask bit is ignored");
        assert!(m.icons()[0].hidden);

        assert!(m.icons()[0].wants_standard_tip());
        assert!(m.apply(&NotifyData { message: NIM_SETVERSION, version: 4, ..add(1, 1) }).0);
        assert!(!m.icons()[0].wants_standard_tip(), "version 4 draws its own pop-up");
        m.apply(&NotifyData { message: NIM_MODIFY, flags: NIF_SHOWTIP, ..add(1, 1) });
        assert!(m.icons()[0].wants_standard_tip());
        assert!(!m.apply(&NotifyData { message: NIM_SETVERSION, version: 9, ..add(1, 1) }).0);
    }

    #[test]
    fn balloons() {
        let mut m = TrayModel::default();
        let d =
            NotifyData { flags: NIF_ICON | NIF_INFO, info: "Done".into(), info_title: "Copy".into(), info_flags: NIIF_INFO, ..add(1, 1) };
        assert_eq!(m.apply(&d), (true, TrayChange::Balloon(0)));
        assert_eq!(m.icons()[0].balloon.as_ref().map(|b| b.text.as_str()), Some("Done"));
        let clear = NotifyData { message: NIM_MODIFY, flags: NIF_INFO, info: String::new(), ..add(1, 1) };
        m.apply(&clear);
        assert!(m.icons()[0].balloon.is_none());
    }

    #[test]
    fn owners_going_away() {
        let mut m = TrayModel::default();
        m.apply(&add(1, 1));
        m.apply(&add(1, 2));
        m.apply(&add(2, 1));
        assert!(m.remove_owner(1));
        assert!(!m.remove_owner(1));
        assert_eq!(m.icons().len(), 1);
        assert!(m.prune(|h| h != 2));
        assert!(m.icons().is_empty());
    }

    #[test]
    fn callback_encoding() {
        assert_eq!(callback_params(0, 7, WM_LBUTTONUP, (100, 200)), (7, WM_LBUTTONUP as isize));
        let (wp, lp) = callback_params(4, 7, WM_CONTEXTMENU, (100, 200));
        assert_eq!(wp, 100 | (200 << 16));
        assert_eq!(lp, (WM_CONTEXTMENU | (7 << 16)) as isize);
        // Negative coordinates (monitors left of the primary) keep 16 bits each.
        let (wp, _) = callback_params(4, 1, WM_MOUSEMOVE, (-1, 5));
        assert_eq!(wp, 0xFFFF | (5 << 16));
    }

    #[test]
    fn callback_sequences() {
        assert_eq!(callback_messages(TrayMouse::LeftUp, 0), vec![WM_LBUTTONUP]);
        assert_eq!(callback_messages(TrayMouse::LeftUp, 4), vec![WM_LBUTTONUP, NIN_SELECT]);
        assert_eq!(callback_messages(TrayMouse::RightUp, 3), vec![WM_RBUTTONUP, WM_CONTEXTMENU]);
        assert_eq!(callback_messages(TrayMouse::HoverStart, 3), Vec::<u32>::new());
        assert_eq!(callback_messages(TrayMouse::HoverStart, 4), vec![NIN_POPUPOPEN]);
        assert_eq!(message_name(NIN_SELECT), "NIN_SELECT");
    }

    #[test]
    fn icon_rect_request() {
        let mut b = vec![0u8; 40];
        crate::wire::put_u32(&mut b, 0, TRAY_MAGIC);
        crate::wire::put_u32(&mut b, 4, 2);
        crate::wire::put_u32(&mut b, 16, 0xAB);
        crate::wire::put_u32(&mut b, 20, 3);
        assert_eq!(parse_icon_rect_request(&b), Some(IconRectRequest { corner: 2, hwnd: 0xAB, uid: 3, guid: None }));
        assert!(parse_icon_rect_request(&b[..10]).is_none());
    }
}
