//! Edge swipes (surface mode): a finger swiped in from the right edge of
//! the screen opens the notification center, from the left edge Task View,
//! and up from the taskbar's edge it brings up the collapsed taskbar, or
//! Start once the taskbar is up (that one is a gesture of the taskbar's
//! own, see `touch`).
//!
//! Each edge is a strip a few pixels wide, topmost and drawn with nothing.
//! It answers hit tests only for touch and pen: to the mouse it is not there
//! (`HTTRANSPARENT`), so a click on an app's scroll bar at the screen's edge
//! still reaches the app.

use wex_core::geom::PxRect;
use wex_core::i18n::tr;
use wex_win::window::{self, CreateSpec};
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::UI::WindowsAndMessaging::*;

use super::log;
use super::shell::{self, Shell, CLASS_EDGE};

/// How wide an edge strip is, in DIPs.
const STRIP: f32 = 6.0;
/// How far in a finger goes before the swipe counts, in DIPs.
pub(super) const SWIPE: f32 = 36.0;

const WM_POINTERUPDATE: u32 = 0x0245;
const WM_POINTERDOWN: u32 = 0x0246;
const WM_POINTERUP: u32 = 0x0247;
const WM_POINTERACTIVATE: u32 = 0x024B;
const WM_POINTERCAPTURECHANGED: u32 = 0x024C;
const PA_NOACTIVATE: isize = 3;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Side {
    Left,
    Right,
    /// From the taskbar's edge.
    Taskbar,
}

/// A finger that came down on an edge: where (screen pixels), and whether
/// its swipe was acted on.
#[derive(Debug, Clone, Copy)]
struct Contact {
    id: u32,
    x: i32,
    y: i32,
    done: bool,
}

#[derive(Default)]
pub struct Edges {
    windows: Vec<(Side, HWND)>,
    contact: Option<Contact>,
    /// The swipes acted on (for the self-test).
    pub swipes: Vec<Side>,
}

fn screen_xy(lp: LPARAM) -> (i32, i32) {
    ((lp.0 & 0xFFFF) as u16 as i16 as i32, ((lp.0 >> 16) & 0xFFFF) as u16 as i16 as i32)
}

impl Shell {
    /// Create, move or remove the edge strips: there while surface mode is on.
    pub fn sync_edges(&mut self) {
        let want = self.cfg.surface.active;
        if !want {
            // (The auto-hide taskbar's strip stays: see `sync_autohide_edge`.)
            let (gone, keep) = std::mem::take(&mut self.edges.windows).into_iter().partition(|(s, _)| *s != Side::Taskbar);
            self.edges.windows = keep;
            for (_, h) in gone {
                unsafe {
                    let _ = DestroyWindow(h);
                }
            }
            self.edges.contact = None;
            return;
        }
        let Some(mon) = window::primary_monitor() else { return };
        let w = (STRIP * wex_win::gfx::ui_scale(mon.dpi)).round().max(2.0) as i32;
        let (top, bottom) = (mon.work.top, mon.work.bottom);
        // No strip over a taskbar down that side: its own swipe works there.
        let bar_side = match self.main_bar().edge {
            wex_core::config::Edge::Left => Some(Side::Left),
            wex_core::config::Edge::Right => Some(Side::Right),
            _ => None,
        };
        if let Some(i) = self.edges.windows.iter().position(|(s, _)| Some(*s) == bar_side) {
            let (_, h) = self.edges.windows.remove(i);
            unsafe {
                let _ = DestroyWindow(h);
            }
        }
        for side in [Side::Left, Side::Right].into_iter().filter(|s| Some(*s) != bar_side) {
            let rect = match side {
                Side::Left => PxRect::new(mon.bounds.left, top, mon.bounds.left + w, bottom),
                Side::Right | Side::Taskbar => PxRect::new(mon.bounds.right - w, top, mon.bounds.right, bottom),
            };
            let existing = self.edges.windows.iter().find(|(s, _)| *s == side).map(|(_, h)| *h);
            let hwnd = match existing {
                Some(h) => h,
                None => {
                    let spec = CreateSpec {
                        class: CLASS_EDGE,
                        title: "",
                        style: WS_POPUP,
                        ex_style: WS_EX_TOOLWINDOW | WS_EX_TOPMOST | WS_EX_NOACTIVATE | WS_EX_NOREDIRECTIONBITMAP,
                        rect,
                        owner: None,
                    };
                    match window::create_window(&spec) {
                        Ok(h) => {
                            self.edges.windows.push((side, h));
                            h
                        }
                        Err(e) => {
                            log::error(&format!("edge swipe strip: {e}"));
                            continue;
                        }
                    }
                }
            };
            unsafe {
                let _ = SetWindowPos(
                    hwnd,
                    Some(HWND_TOPMOST),
                    rect.left,
                    rect.top,
                    rect.width(),
                    rect.height(),
                    SWP_NOACTIVATE | SWP_SHOWWINDOW,
                );
            }
        }
        let windows = if system_edges_released() { tr("Windows leaves the edges to us") } else { tr("Windows may keep the edges") };
        log::info(&format!("edge swipes on: {w} px strips ({windows})"));
    }

    /// The strip a finger swipes in from to bring up the auto-hidden
    /// taskbar: on `edge` of `screen` while it is out of sight (None: gone).
    pub fn sync_autohide_edge(&mut self, at: Option<(PxRect, wex_core::config::Edge)>) {
        let existing = self.edges.windows.iter().find(|(s, _)| *s == Side::Taskbar).map(|(_, h)| *h);
        let Some((screen, edge)) = at else {
            if let Some(h) = existing {
                unsafe {
                    let _ = ShowWindow(h, SW_HIDE);
                }
            }
            return;
        };
        let dpi = window::all_monitors().into_iter().find(|m| m.bounds == screen).map(|m| m.dpi).unwrap_or(96);
        let w = (STRIP * wex_win::gfx::ui_scale(dpi)).round().max(2.0) as i32;
        let rect = wex_core::taskbar::band_of(screen, edge, w);
        let hwnd = match existing {
            Some(h) => h,
            None => {
                let spec = CreateSpec {
                    class: CLASS_EDGE,
                    title: "",
                    style: WS_POPUP,
                    ex_style: WS_EX_TOOLWINDOW | WS_EX_TOPMOST | WS_EX_NOACTIVATE | WS_EX_NOREDIRECTIONBITMAP,
                    rect,
                    owner: None,
                };
                match window::create_window(&spec) {
                    Ok(h) => {
                        self.edges.windows.push((Side::Taskbar, h));
                        h
                    }
                    Err(e) => {
                        log::error(&format!("auto-hide swipe strip: {e}"));
                        return;
                    }
                }
            }
        };
        unsafe {
            let _ =
                SetWindowPos(hwnd, Some(HWND_TOPMOST), rect.left, rect.top, rect.width(), rect.height(), SWP_NOACTIVATE | SWP_SHOWWINDOW);
        }
    }

    pub fn is_edge(&self, hwnd: HWND) -> Option<Side> {
        self.edges.windows.iter().find(|(_, h)| *h == hwnd).map(|(s, _)| *s)
    }

    pub fn edge_message(&mut self, hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> Option<LRESULT> {
        let side = self.is_edge(hwnd)?;
        match msg {
            WM_NCHITTEST => {
                // The mouse passes through to what is under the strip.
                let (mouse, _) = wex_win::touch::input_source(screen_xy(lp));
                Some(LRESULT(if mouse { HTTRANSPARENT as isize } else { HTCLIENT as isize }))
            }
            WM_MOUSEACTIVATE => Some(LRESULT(MA_NOACTIVATE as isize)),
            WM_POINTERACTIVATE => Some(LRESULT(PA_NOACTIVATE)),
            WM_PAINT => {
                shell::validate_paint(hwnd);
                Some(LRESULT(0))
            }
            WM_POINTERDOWN => {
                let id = (wp.0 & 0xFFFF) as u32;
                log::info(&format!("touch on the {side:?} edge at {:?}", screen_xy(lp)));
                if self.edges.contact.is_none() {
                    let (x, y) = screen_xy(lp);
                    self.edges.contact = Some(Contact { id, x, y, done: false });
                }
                Some(LRESULT(0))
            }
            WM_POINTERUPDATE => {
                let id = (wp.0 & 0xFFFF) as u32;
                let Some(c) = self.edges.contact.filter(|c| c.id == id && !c.done) else { return Some(LRESULT(0)) };
                let (x, y) = screen_xy(lp);
                let s = wex_win::gfx::ui_scale(unsafe { windows::Win32::UI::HiDpi::GetDpiForWindow(hwnd) }.max(96));
                let bar = self.main_bar().edge;
                let (inward, along) = match (side, bar) {
                    (Side::Left, _) | (Side::Taskbar, wex_core::config::Edge::Left) => (x - c.x, y - c.y),
                    (Side::Taskbar, wex_core::config::Edge::Bottom) => (c.y - y, x - c.x),
                    (Side::Taskbar, wex_core::config::Edge::Top) => (y - c.y, x - c.x),
                    (Side::Right | Side::Taskbar, _) => (c.x - x, y - c.y),
                };
                let (inward, along) = (inward as f32 / s, along.abs() as f32 / s);
                if inward >= SWIPE && inward > along {
                    self.edges.contact = Some(Contact { done: true, ..c });
                    self.edge_swiped(side);
                }
                Some(LRESULT(0))
            }
            WM_POINTERUP | WM_POINTERCAPTURECHANGED => {
                let id = (wp.0 & 0xFFFF) as u32;
                if msg == WM_POINTERCAPTURECHANGED || self.edges.contact.is_some_and(|c| c.id == id) {
                    self.edges.contact = None;
                }
                Some(LRESULT(0))
            }
            // The mouse never meant this strip: nothing to do.
            WM_MOUSEMOVE | WM_LBUTTONDOWN | WM_LBUTTONUP | WM_RBUTTONDOWN | WM_RBUTTONUP => Some(LRESULT(0)),
            WM_DESTROY => {
                self.edges.windows.retain(|(_, h)| *h != hwnd);
                None
            }
            _ => None,
        }
    }

    pub(super) fn edge_swiped(&mut self, side: Side) {
        log::info(&format!("edge swipe from the {side:?}"));
        self.edges.swipes.push(side);
        match side {
            Side::Right => {
                if self.quick.center.is_none() {
                    self.open_center();
                }
            }
            Side::Left => {
                if self.task_view.is_none() {
                    self.open_task_view();
                }
            }
            Side::Taskbar => {
                if self.taskbar.autohide.on && self.taskbar.autohide.hidden {
                    self.autohide_reveal(super::autohide::Why::Swipe);
                } else if self.taskbar.collapsed {
                    self.set_taskbar_collapsed(false);
                } else if !self.start_visible() {
                    self.show_start(false);
                }
            }
        }
    }
}

/// Whether the EdgeUI policy turns off Windows' own edge swipes. Without it,
/// Windows holds a touch that starts at a screen edge for Explorer's edge UI,
/// and with no Explorer running nothing gets it (the installer sets it).
pub fn system_edges_released() -> bool {
    use windows::Win32::System::Registry::{HKEY_LOCAL_MACHINE, KEY_READ};
    super::reg::open(HKEY_LOCAL_MACHINE, r"SOFTWARE\Policies\Microsoft\Windows\EdgeUI", KEY_READ)
        .and_then(|k| k.get("AllowEdgeSwipe"))
        .is_some_and(|v| v.len() >= 4 && u32::from_le_bytes([v[0], v[1], v[2], v[3]]) == 0)
}
