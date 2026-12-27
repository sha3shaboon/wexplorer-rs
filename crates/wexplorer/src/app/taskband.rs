//! Other apps' `ITaskbarList3` calls: progress on their taskbar button, an
//! overlay badge, thumbnail toolbar buttons and the full-screen mark.
//!
//! Windows' `ITaskbarList` object runs inside each app. It reads the
//! `TaskbandHWND` property of `Shell_TrayWnd` and sends that window
//! `WM_USER + n` messages; Explorer's taskbar would answer them. Here the
//! property names the controller, which hands the messages to
//! [`Shell::taskband_message`]. Apps only start calling once their button
//! exists, which they learn from the registered `TaskbarButtonCreated`
//! message: with Explorer gone, the shell sends it.
//!
//! In dev mode Explorer's taskbar has the property and answers the calls;
//! this does nothing there.

use std::collections::{HashMap, HashSet};

use windows::Win32::Foundation::{HANDLE, HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::Graphics::Direct2D::ID2D1Bitmap1;
use windows::Win32::System::Memory::{VirtualQuery, MEMORY_BASIC_INFORMATION};
use windows::Win32::System::Threading::GetCurrentProcessId;
use windows::Win32::UI::Shell::{SHLockShared, SHUnlockShared};
use windows::Win32::UI::WindowsAndMessaging::{
    CopyIcon, DestroyIcon, PostMessageW, RegisterWindowMessageW, RemovePropW, SendNotifyMessageW, SetPropW, HICON, WM_COMMAND,
};
use windows_core::{w, PCWSTR};

use wex_core::taskbar::WindowId;
use wex_core::tasklist::{self as tl, Bar, Call, Tone};

use super::log;
use super::shell::{Mode, Shell};
use super::tracker;

/// The shell's side: what came in, and what was made of it.
#[derive(Default)]
pub struct Taskband {
    pub list: tl::TaskList,
    /// Each overlay badge, drawn once.
    pub badges: HashMap<WindowId, ID2D1Bitmap1>,
    /// Windows told their button exists.
    announced: HashSet<WindowId>,
    /// `TaskbarButtonCreated`.
    created_msg: u32,
    /// Every call seen, for the self-test and the log: (offset, count).
    pub seen: HashMap<u32, u32>,
}

/// Point `Shell_TrayWnd`'s `TaskbandHWND` at `target`.
pub fn install(tray: HWND, target: HWND) {
    unsafe {
        if let Err(e) = SetPropW(tray, w!("TaskbandHWND"), Some(HANDLE(target.0))) {
            log::warn(&format!("TaskbandHWND: {e}"));
        }
    }
}

pub fn uninstall(tray: HWND) {
    unsafe {
        let _ = RemovePropW(tray, w!("TaskbandHWND"));
    }
}

/// A shared block (`SHAllocShared`) the app sent, read while locked.
fn with_block<R>(block: isize, f: impl FnOnce(&[u8]) -> R) -> Option<R> {
    if block == 0 {
        return None;
    }
    unsafe {
        let p = SHLockShared(HANDLE(block as *mut _), GetCurrentProcessId());
        if p.is_null() {
            return None;
        }
        // The block's size isn't given: read no further than its mapping.
        let mut mbi = MEMORY_BASIC_INFORMATION::default();
        let len = if VirtualQuery(Some(p), &mut mbi, std::mem::size_of::<MEMORY_BASIC_INFORMATION>()) != 0 {
            (mbi.BaseAddress as usize + mbi.RegionSize).saturating_sub(p as usize).min(64 * 1024)
        } else {
            0
        };
        let r = f(std::slice::from_raw_parts(p as *const u8, len));
        let _ = SHUnlockShared(p);
        Some(r)
    }
}

/// The shell's own copy of an app's icon, which the app may destroy.
fn own_icon(icon: isize) -> isize {
    if icon == 0 {
        return 0;
    }
    unsafe { CopyIcon(HICON(icon as *mut _)).map(|h| h.0 as isize).unwrap_or(0) }
}

fn destroy_icon(icon: isize) {
    if icon != 0 {
        unsafe {
            let _ = DestroyIcon(HICON(icon as *mut _));
        }
    }
}

/// The download manager's progress, as a bar.
pub fn download_bar(b: (Option<f32>, bool)) -> Bar {
    Bar { fraction: b.0, tone: if b.1 { Tone::Paused } else { Tone::Normal } }
}

impl Shell {
    /// `WM_USER + n` from an app's `ITaskbarList`, or `None` for another message.
    pub(super) fn taskband_message(&mut self, msg: u32, wp: WPARAM, lp: LPARAM) -> Option<LRESULT> {
        if self.mode != Mode::Shell {
            return None;
        }
        let call = tl::decode(msg, wp.0, lp.0)?;
        *self.taskband.seen.entry(msg - tl::WM_USER).or_default() += 1;
        let changed = match call {
            Call::Overlay { hwnd, icon } => {
                let mine = own_icon(icon);
                let badge = (mine != 0).then(|| wex_win::icons::bitmap_from_hicon(&self.gfx, HICON(mine as *mut _))).flatten();
                let text = self.taskband.list.overlay.get(&hwnd).map(|o| o.1.clone()).unwrap_or_default();
                if let Some((old, _)) = self.taskband.list.overlay.remove(&hwnd) {
                    destroy_icon(old);
                }
                match badge {
                    Some(b) => {
                        self.taskband.list.overlay.insert(hwnd, (mine, text));
                        self.taskband.badges.insert(hwnd, b);
                    }
                    None => {
                        destroy_icon(mine);
                        self.taskband.badges.remove(&hwnd);
                    }
                }
                true
            }
            Call::OverlayText { hwnd, block } => {
                let text = with_block(block, tl::read_text).unwrap_or_default();
                match self.taskband.list.overlay.get_mut(&hwnd) {
                    Some(o) => o.1 = text,
                    None => {
                        self.taskband.list.overlay.insert(hwnd, (0, text));
                    }
                }
                false
            }
            Call::ThumbAdd { hwnd, block } => {
                let mut read = with_block(block, tl::read_buttons).unwrap_or_default();
                for u in &mut read {
                    u.button.icon = own_icon(u.button.icon);
                }
                self.taskband.list.add_buttons(hwnd, read)
            }
            Call::ThumbUpdate { hwnd, block } => {
                let mut read = with_block(block, tl::read_buttons).unwrap_or_default();
                for u in &mut read {
                    if u.mask & tl::thumb::MASK_ICON != 0 {
                        u.button.icon = own_icon(u.button.icon);
                    }
                }
                // Icons replaced by the update are destroyed with it.
                let old: Vec<isize> = self
                    .taskband
                    .list
                    .buttons
                    .get(&hwnd)
                    .map(|l| {
                        l.iter()
                            .filter(|b| read.iter().any(|u| u.button.id == b.id && u.mask & tl::thumb::MASK_ICON != 0))
                            .map(|b| b.icon)
                            .collect()
                    })
                    .unwrap_or_default();
                let changed = self.taskband.list.update_buttons(hwnd, read);
                old.into_iter().for_each(destroy_icon);
                changed
            }
            Call::Tooltip { hwnd, block } => {
                let text = with_block(block, tl::read_text).unwrap_or_default();
                self.taskband.list.tooltip.insert(hwnd, text);
                false
            }
            Call::ThumbImages { .. } | Call::Clip { .. } => false,
            Call::Fullscreen { .. } => {
                let changed = self.taskband.list.apply(call);
                if changed {
                    // The taskbar steps aside for it, or comes back.
                    let front = unsafe { windows::Win32::UI::WindowsAndMessaging::GetForegroundWindow() };
                    self.on_foreground(front);
                }
                false
            }
            Call::Other { offset } => {
                if self.taskband.seen.get(&offset) == Some(&1) {
                    log::info(&format!("ITaskbarList call WM_USER+{offset} (not shown)"));
                }
                false
            }
            other => self.taskband.list.apply(other),
        };
        if changed {
            self.taskbar.invalidate();
            self.invalidate_bars();
        }
        Some(LRESULT(0))
    }

    /// A window got its button: tell it, once, so it may call `ITaskbarList`.
    pub(super) fn announce_button(&mut self, hwnd: HWND) {
        if self.mode != Mode::Shell {
            return;
        }
        let id = tracker::id_of(hwnd);
        if !self.taskband.announced.insert(id) {
            return;
        }
        if self.taskband.created_msg == 0 {
            self.taskband.created_msg = unsafe { RegisterWindowMessageW(PCWSTR(wex_win::util::wide(tl::BUTTON_CREATED).as_ptr())) };
        }
        unsafe {
            let _ = SendNotifyMessageW(hwnd, self.taskband.created_msg, WPARAM(0), LPARAM(0));
        }
    }

    /// A window is gone: its progress, badge and buttons go with it.
    pub(super) fn taskband_forget(&mut self, id: WindowId) {
        self.taskband.announced.remove(&id);
        self.taskband.badges.remove(&id);
        let buttons: Vec<isize> = self.taskband.list.buttons.get(&id).map(|l| l.iter().map(|b| b.icon).collect()).unwrap_or_default();
        if let Some(icon) = self.taskband.list.forget(id) {
            destroy_icon(icon);
        }
        buttons.into_iter().for_each(destroy_icon);
    }

    /// The line on a window's button: the download manager's, else the app's own.
    pub(super) fn button_bar(&self, id: WindowId, now: f64) -> Option<Bar> {
        self.downloads.bar_for(id, now).map(download_bar).or_else(|| self.taskband.list.bar(id))
    }

    /// The overlay badge on a window's button.
    pub(super) fn button_badge(&self, id: WindowId) -> Option<ID2D1Bitmap1> {
        self.taskband.badges.get(&id).cloned()
    }

    /// A thumbnail toolbar button was clicked: the app hears it as
    /// `WM_COMMAND(MAKEWPARAM(id, THBN_CLICKED))`.
    pub(super) fn taskband_click(&mut self, id: WindowId, button: u32) -> bool {
        let Some(b) = self.taskband.list.buttons.get(&id).and_then(|l| l.iter().find(|b| b.id == button)) else { return false };
        if !b.clickable() {
            return false;
        }
        let wp = (tl::THBN_CLICKED as usize) << 16 | (button as usize & 0xFFFF);
        unsafe { PostMessageW(Some(tracker::hwnd_of(id)), WM_COMMAND, WPARAM(wp), LPARAM(0)) }.is_ok()
    }

    /// Whether the app said this window is full screen.
    pub(super) fn marked_full_screen(&self, hwnd: HWND) -> bool {
        self.taskband.list.fullscreen.contains(&tracker::id_of(hwnd))
    }
}
