//! What apps tell the taskbar through `ITaskbarList3`: progress on their
//! button, an overlay badge, thumbnail toolbar buttons, a full-screen mark.
//!
//! Windows' own `ITaskbarList` object runs inside each app. It finds the
//! taskbar (`Shell_TrayWnd`), reads the window named by that window's
//! `TaskbandHWND` property, and sends it `WM_USER + n` messages, which is
//! how a shell that isn't Explorer receives them. This module decodes those
//! messages and keeps each window's state; the shell does the Win32 side.

use std::collections::HashMap;

use crate::taskbar::WindowId;

/// `WM_USER`.
pub const WM_USER: u32 = 0x0400;
/// The property on `Shell_TrayWnd` naming the window that gets the calls.
pub const PROPERTY: &str = "TaskbandHWND";
/// Sent to each app window once its button exists, so it may start calling.
pub const BUTTON_CREATED: &str = "TaskbarButtonCreated";
/// `ThumbBarAddButtons` and friends send clicks back as
/// `WM_COMMAND(MAKEWPARAM(id, THBN_CLICKED))`.
pub const THBN_CLICKED: u32 = 0x1800;
/// The full scale of a progress value: 0xFFFE is 100%.
pub const PROGRESS_FULL: u32 = 0xFFFE;

/// Offsets from `WM_USER` of the messages `ITaskbarList` sends.
pub mod msg {
    pub const ACTIVATE_TAB: u32 = 50;
    pub const MARK_FULLSCREEN: u32 = 60;
    pub const PROGRESS_VALUE: u32 = 64;
    pub const PROGRESS_STATE: u32 = 65;
    pub const REGISTER_TAB: u32 = 67;
    pub const UNREGISTER_TAB: u32 = 68;
    pub const SET_TAB_ORDER: u32 = 71;
    pub const SET_TAB_ACTIVE: u32 = 72;
    pub const THUMB_ADD: u32 = 76;
    pub const THUMB_UPDATE: u32 = 77;
    pub const THUMB_IMAGES: u32 = 78;
    pub const OVERLAY_ICON: u32 = 79;
    pub const THUMB_TOOLTIP: u32 = 80;
    pub const THUMB_CLIP: u32 = 81;
    pub const OVERLAY_TEXT: u32 = 85;
    pub const TAB_PROPERTIES: u32 = 87;
    /// The range the shell routes here.
    pub const FIRST: u32 = 50;
    pub const LAST: u32 = 90;
}

/// One decoded call. Handles are raw values; shared-memory blocks
/// (`SHAllocShared`) are read by the shell and passed on decoded.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Call {
    Fullscreen {
        hwnd: WindowId,
        on: bool,
    },
    Value {
        hwnd: WindowId,
        value: u32,
    },
    State {
        hwnd: WindowId,
        flags: u32,
    },
    /// `icon` 0 takes the badge away.
    Overlay {
        hwnd: WindowId,
        icon: isize,
    },
    /// The shell reads the description from the shared block.
    OverlayText {
        hwnd: WindowId,
        block: isize,
    },
    ThumbAdd {
        hwnd: WindowId,
        block: isize,
    },
    ThumbUpdate {
        hwnd: WindowId,
        block: isize,
    },
    ThumbImages {
        hwnd: WindowId,
        block: isize,
    },
    Tooltip {
        hwnd: WindowId,
        block: isize,
    },
    Clip {
        hwnd: WindowId,
        block: isize,
    },
    /// Tab calls and anything newer: logged, nothing else.
    Other {
        offset: u32,
    },
}

/// Decode `WM_USER + offset` with its parameters, or `None` outside the range.
pub fn decode(message: u32, wparam: usize, lparam: isize) -> Option<Call> {
    let offset = message.checked_sub(WM_USER)?;
    if !(msg::FIRST..=msg::LAST).contains(&offset) {
        return None;
    }
    let hwnd = wparam as WindowId;
    Some(match offset {
        // Here the window is in lParam and the flag in wParam.
        msg::MARK_FULLSCREEN => Call::Fullscreen { hwnd: lparam as usize as WindowId, on: wparam != 0 },
        msg::PROGRESS_VALUE => Call::Value { hwnd, value: (lparam as u32).min(PROGRESS_FULL) },
        msg::PROGRESS_STATE => Call::State { hwnd, flags: lparam as u32 },
        msg::OVERLAY_ICON => Call::Overlay { hwnd, icon: lparam },
        msg::OVERLAY_TEXT => Call::OverlayText { hwnd, block: lparam },
        msg::THUMB_ADD => Call::ThumbAdd { hwnd, block: lparam },
        msg::THUMB_UPDATE => Call::ThumbUpdate { hwnd, block: lparam },
        msg::THUMB_IMAGES => Call::ThumbImages { hwnd, block: lparam },
        msg::THUMB_TOOLTIP => Call::Tooltip { hwnd, block: lparam },
        msg::THUMB_CLIP => Call::Clip { hwnd, block: lparam },
        _ => Call::Other { offset },
    })
}

/// `TBPFLAG`.
pub mod flags {
    pub const NOPROGRESS: u32 = 0;
    pub const INDETERMINATE: u32 = 0x1;
    pub const NORMAL: u32 = 0x2;
    pub const ERROR: u32 = 0x4;
    pub const PAUSED: u32 = 0x8;
}

/// How a progress line looks.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Tone {
    #[default]
    Normal,
    Paused,
    Error,
}

/// A progress line on a taskbar button: a fraction, or moving when the
/// end is unknown.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Bar {
    pub fraction: Option<f32>,
    pub tone: Tone,
}

/// One window's progress, as `SetProgressState` and `SetProgressValue` leave it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Progress {
    pub flags: u32,
    pub value: u32,
}

impl Progress {
    /// What the line shows, or `None` for no progress.
    pub fn bar(&self) -> Option<Bar> {
        let f = self.flags;
        if f & flags::INDETERMINATE != 0 {
            return Some(Bar { fraction: None, tone: Tone::Normal });
        }
        let tone = if f & flags::ERROR != 0 {
            Tone::Error
        } else if f & flags::PAUSED != 0 {
            Tone::Paused
        } else if f & flags::NORMAL != 0 {
            Tone::Normal
        } else {
            return None;
        };
        Some(Bar { fraction: Some(self.value as f32 / PROGRESS_FULL as f32), tone })
    }

    /// `SetProgressValue`: normal unless paused or in error, and no longer
    /// indeterminate.
    fn set_value(&mut self, value: u32) {
        self.value = value.min(PROGRESS_FULL);
        if self.flags & (flags::ERROR | flags::PAUSED) == 0 {
            self.flags = flags::NORMAL;
        }
    }
}

/// A thumbnail toolbar button, as the app gave it (`THUMBBUTTON`).
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct ThumbButton {
    pub id: u32,
    /// The image list index, when the app uses one.
    pub image: Option<u32>,
    /// Its own icon handle, when the app gives one.
    pub icon: isize,
    pub tip: String,
    pub flags: u32,
}

/// `THUMBBUTTONFLAGS` and `THUMBBUTTONMASK`.
pub mod thumb {
    pub const MASK_BITMAP: u32 = 0x1;
    pub const MASK_ICON: u32 = 0x2;
    pub const MASK_TOOLTIP: u32 = 0x4;
    pub const MASK_FLAGS: u32 = 0x8;
    pub const DISABLED: u32 = 0x1;
    pub const DISMISSONCLICK: u32 = 0x2;
    pub const NOBACKGROUND: u32 = 0x4;
    pub const HIDDEN: u32 = 0x8;
    pub const NONINTERACTIVE: u32 = 0x10;
    /// At most seven buttons.
    pub const MAX: usize = 7;
}

impl ThumbButton {
    pub fn shown(&self) -> bool {
        self.flags & thumb::HIDDEN == 0
    }
    pub fn clickable(&self) -> bool {
        self.flags & (thumb::DISABLED | thumb::NONINTERACTIVE) == 0
    }
}

/// A `THUMBBUTTON` as read from the app's block: which fields it sets.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct ThumbUpdate {
    pub mask: u32,
    pub button: ThumbButton,
}

/// Everything the apps have said, per window.
#[derive(Debug, Default)]
pub struct TaskList {
    pub progress: HashMap<WindowId, Progress>,
    /// The badge's icon handle (the shell's own copy) and its description.
    pub overlay: HashMap<WindowId, (isize, String)>,
    pub fullscreen: Vec<WindowId>,
    pub buttons: HashMap<WindowId, Vec<ThumbButton>>,
    pub tooltip: HashMap<WindowId, String>,
}

impl TaskList {
    /// Apply a decoded call that carries no shared block. Returns whether
    /// anything shown changed.
    pub fn apply(&mut self, call: Call) -> bool {
        match call {
            Call::Value { hwnd, value } => {
                let p = self.progress.entry(hwnd).or_default();
                let before = *p;
                p.set_value(value);
                before != *p
            }
            Call::State { hwnd, flags } => {
                if flags == flags::NOPROGRESS {
                    return self.progress.remove(&hwnd).is_some();
                }
                let p = self.progress.entry(hwnd).or_default();
                let before = *p;
                p.flags = flags;
                before != *p
            }
            Call::Fullscreen { hwnd, on } => {
                let had = self.fullscreen.contains(&hwnd);
                if on && !had {
                    self.fullscreen.push(hwnd);
                } else if !on {
                    self.fullscreen.retain(|&h| h != hwnd);
                }
                had != on
            }
            _ => false,
        }
    }

    pub fn bar(&self, hwnd: WindowId) -> Option<Bar> {
        self.progress.get(&hwnd).and_then(|p| p.bar())
    }

    /// Add the buttons of `ThumbBarAddButtons`: only the first call counts.
    pub fn add_buttons(&mut self, hwnd: WindowId, buttons: Vec<ThumbUpdate>) -> bool {
        if self.buttons.contains_key(&hwnd) {
            return false;
        }
        let list = buttons.into_iter().take(thumb::MAX).map(|u| u.button).collect();
        self.buttons.insert(hwnd, list);
        true
    }

    /// `ThumbBarUpdateButtons`: change the fields each one's mask names.
    pub fn update_buttons(&mut self, hwnd: WindowId, updates: Vec<ThumbUpdate>) -> bool {
        let Some(list) = self.buttons.get_mut(&hwnd) else { return false };
        let mut changed = false;
        for u in updates {
            let Some(b) = list.iter_mut().find(|b| b.id == u.button.id) else { continue };
            let before = b.clone();
            if u.mask & thumb::MASK_BITMAP != 0 {
                b.image = u.button.image;
            }
            if u.mask & thumb::MASK_ICON != 0 {
                b.icon = u.button.icon;
            }
            if u.mask & thumb::MASK_TOOLTIP != 0 {
                b.tip = u.button.tip.clone();
            }
            if u.mask & thumb::MASK_FLAGS != 0 {
                b.flags = u.button.flags;
            }
            changed |= *b != before;
        }
        changed
    }

    /// A window is gone: forget it. Returns the overlay icon to destroy.
    pub fn forget(&mut self, hwnd: WindowId) -> Option<isize> {
        self.progress.remove(&hwnd);
        self.fullscreen.retain(|&h| h != hwnd);
        self.buttons.remove(&hwnd);
        self.tooltip.remove(&hwnd);
        self.overlay.remove(&hwnd).map(|(icon, _)| icon).filter(|&i| i != 0)
    }
}

/// Read the `THUMBBUTTON` array of an `SHAllocShared` block: a 32-bit count
/// and then the buttons in the 32-bit layout, which the shell gets from
/// 32-bit and 64-bit apps alike (handles fit in 32 bits): 540 bytes of
/// dwMask, iId, iBitmap, hIcon (u32 each), szTip (260 UTF-16 units) and
/// dwFlags. Seen on Windows 11 24H2: a 64-bit app's "Previous" tooltip
/// starts at byte 20 of the block.
pub fn read_buttons(block: &[u8]) -> Vec<ThumbUpdate> {
    const SIZE: usize = 540;
    const HEADER: usize = 4;
    const TIP: usize = 16;
    const FLAGS: usize = TIP + 520;
    let rd32 = |b: &[u8], at: usize| b.get(at..at + 4).map(|s| u32::from_le_bytes(s.try_into().unwrap()));
    let Some(count) = rd32(block, 0) else { return Vec::new() };
    let count = (count as usize).min(thumb::MAX);
    (0..count)
        .filter_map(|i| {
            let b = block.get(HEADER + i * SIZE..HEADER + (i + 1) * SIZE)?;
            let mask = rd32(b, 0)?;
            let id = rd32(b, 4)?;
            let image = rd32(b, 8)?;
            // A handle, sign-extended as Windows does.
            let icon = rd32(b, 12)? as i32 as isize;
            let units: Vec<u16> = b[TIP..FLAGS].chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).take_while(|&u| u != 0).collect();
            let flags = rd32(b, FLAGS)?;
            Some(ThumbUpdate {
                mask,
                button: ThumbButton {
                    id,
                    image: (mask & thumb::MASK_BITMAP != 0).then_some(image),
                    icon: if mask & thumb::MASK_ICON != 0 { icon } else { 0 },
                    tip: String::from_utf16_lossy(&units),
                    flags: if mask & thumb::MASK_FLAGS != 0 { flags } else { 0 },
                },
            })
        })
        .collect()
}

/// Read a NUL-terminated UTF-16 string from a shared block.
pub fn read_text(block: &[u8]) -> String {
    let units: Vec<u16> = block.chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).take_while(|&u| u != 0).collect();
    String::from_utf16_lossy(&units)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decoding() {
        assert_eq!(decode(WM_USER + 64, 0x1234, 0x7FFF), Some(Call::Value { hwnd: 0x1234, value: 0x7FFF }));
        assert_eq!(decode(WM_USER + 64, 1, 0x1_0000), Some(Call::Value { hwnd: 1, value: PROGRESS_FULL }));
        assert_eq!(decode(WM_USER + 65, 7, 8), Some(Call::State { hwnd: 7, flags: flags::PAUSED }));
        assert_eq!(decode(WM_USER + 60, 1, 0x99), Some(Call::Fullscreen { hwnd: 0x99, on: true }));
        assert_eq!(decode(WM_USER + 79, 5, 0x42), Some(Call::Overlay { hwnd: 5, icon: 0x42 }));
        assert_eq!(decode(WM_USER + 67, 5, 6), Some(Call::Other { offset: 67 }));
        assert_eq!(decode(WM_USER + 49, 0, 0), None);
        assert_eq!(decode(WM_USER + 91, 0, 0), None);
        assert_eq!(decode(10, 0, 0), None);
    }

    #[test]
    fn progress_follows_the_documented_rules() {
        let mut t = TaskList::default();
        // A value alone means normal progress.
        assert!(t.apply(Call::Value { hwnd: 1, value: PROGRESS_FULL / 4 }));
        let b = t.bar(1).unwrap();
        assert_eq!(b.tone, Tone::Normal);
        assert!((b.fraction.unwrap() - 0.25).abs() < 0.001);
        // Indeterminate moves; a value afterwards clears it.
        t.apply(Call::State { hwnd: 1, flags: flags::INDETERMINATE });
        assert_eq!(t.bar(1), Some(Bar { fraction: None, tone: Tone::Normal }));
        t.apply(Call::Value { hwnd: 1, value: PROGRESS_FULL / 2 });
        assert_eq!(t.bar(1).unwrap().fraction, Some(0.5));
        // Paused and error keep their colour through new values.
        t.apply(Call::State { hwnd: 1, flags: flags::PAUSED });
        t.apply(Call::Value { hwnd: 1, value: PROGRESS_FULL });
        assert_eq!(t.bar(1), Some(Bar { fraction: Some(1.0), tone: Tone::Paused }));
        t.apply(Call::State { hwnd: 1, flags: flags::ERROR });
        assert_eq!(t.bar(1).unwrap().tone, Tone::Error);
        // No progress takes the line away.
        assert!(t.apply(Call::State { hwnd: 1, flags: flags::NOPROGRESS }));
        assert_eq!(t.bar(1), None);
        assert!(!t.apply(Call::State { hwnd: 1, flags: flags::NOPROGRESS }));
        // Unchanged calls report no change.
        t.apply(Call::Value { hwnd: 2, value: 10 });
        assert!(!t.apply(Call::Value { hwnd: 2, value: 10 }));
    }

    #[test]
    fn fullscreen_and_forgetting() {
        let mut t = TaskList::default();
        assert!(t.apply(Call::Fullscreen { hwnd: 3, on: true }));
        assert!(!t.apply(Call::Fullscreen { hwnd: 3, on: true }));
        assert_eq!(t.fullscreen, vec![3]);
        t.overlay.insert(3, (0x55, "2 unread".into()));
        t.apply(Call::Value { hwnd: 3, value: 1 });
        assert_eq!(t.forget(3), Some(0x55));
        assert!(t.fullscreen.is_empty() && t.progress.is_empty() && t.overlay.is_empty());
        assert!(t.apply(Call::Fullscreen { hwnd: 4, on: true }));
        assert!(t.apply(Call::Fullscreen { hwnd: 4, on: false }));
    }

    fn button_bytes(mask: u32, id: u32, image: u32, icon: u32, tip: &str, flags: u32) -> Vec<u8> {
        let mut b = vec![0u8; 540];
        b[0..4].copy_from_slice(&mask.to_le_bytes());
        b[4..8].copy_from_slice(&id.to_le_bytes());
        b[8..12].copy_from_slice(&image.to_le_bytes());
        b[12..16].copy_from_slice(&icon.to_le_bytes());
        for (i, u) in tip.encode_utf16().enumerate() {
            b[16 + i * 2..18 + i * 2].copy_from_slice(&u.to_le_bytes());
        }
        b[536..540].copy_from_slice(&flags.to_le_bytes());
        b
    }

    #[test]
    fn thumbnail_buttons_from_a_block() {
        let all = thumb::MASK_ICON | thumb::MASK_TOOLTIP | thumb::MASK_FLAGS;
        let mut block = 2u32.to_le_bytes().to_vec();
        block.extend(button_bytes(all, 10, 0, 0x111, "Previous", 0));
        block.extend(button_bytes(all, 11, 0, 0x222, "Play", thumb::DISMISSONCLICK));
        // As in a mapping, which is longer than what it holds.
        block.resize(4096, 0);
        // The tooltip where Windows 11 puts it.
        assert_eq!(&block[20..22], &u16::from(b'P').to_le_bytes());
        let read = read_buttons(&block);
        assert_eq!(read.len(), 2);
        assert_eq!(read[0].button.tip, "Previous");
        assert_eq!(read[1].button, ThumbButton { id: 11, image: None, icon: 0x222, tip: "Play".into(), flags: thumb::DISMISSONCLICK });
        let mut bitmap = 1u32.to_le_bytes().to_vec();
        bitmap.extend(button_bytes(thumb::MASK_BITMAP, 4, 2, 0, "", 0));
        assert_eq!(read_buttons(&bitmap)[0].button.image, Some(2));
        // Handles are sign-extended.
        let mut neg = 1u32.to_le_bytes().to_vec();
        neg.extend(button_bytes(thumb::MASK_ICON, 4, 0, 0xFFFF_FFF0, "", 0));
        assert_eq!(read_buttons(&neg)[0].button.icon, -16);
        assert!(read_buttons(&[1, 0]).is_empty());

        let mut t = TaskList::default();
        assert!(t.add_buttons(9, read));
        assert!(!t.add_buttons(9, Vec::new()), "only the first add counts");
        // Pause: the tip and icon change, the flags are left alone.
        let upd = ThumbUpdate {
            mask: thumb::MASK_TOOLTIP | thumb::MASK_ICON,
            button: ThumbButton { id: 11, icon: 0x333, tip: "Pause".into(), flags: thumb::HIDDEN, ..Default::default() },
        };
        assert!(t.update_buttons(9, vec![upd.clone()]));
        assert!(!t.update_buttons(9, vec![upd]));
        let b = &t.buttons[&9][1];
        assert_eq!((b.tip.as_str(), b.icon, b.flags), ("Pause", 0x333, thumb::DISMISSONCLICK));
        assert!(b.shown() && b.clickable());
    }

    #[test]
    fn text_blocks() {
        let mut b: Vec<u8> = "3 unread".encode_utf16().flat_map(|u| u.to_le_bytes()).collect();
        b.extend([0, 0, b'x', 0]);
        assert_eq!(read_text(&b), "3 unread");
    }
}
