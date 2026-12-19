//! Edge swipes (surface mode): a finger swiped in from the right edge of
//! the screen opens the notification center, from the left edge Task View,
//! and up from the taskbar's edge it brings up the collapsed taskbar, or
//! Start once the taskbar is up.
//!
//! Each edge is a strip a few pixels wide, topmost and drawn with nothing.
//! It answers hit tests only for touch and pen: to the mouse it is not there
//! (`HTTRANSPARENT`), so a click on an app's scroll bar at the screen's edge
//! still reaches the app.

use wex_core::config::Edge;
use wex_core::geom::PxRect;
use wex_win::window::{self, CreateSpec};
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::UI::WindowsAndMessaging::*;

use super::log;
use super::shell::{self, Shell, CLASS_EDGE};

/// How wide an edge strip is, in DIPs.
const STRIP: f32 = 6.0;
/// How far in a finger goes before the swipe counts, in DIPs.
const SWIPE: f32 = 36.0;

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
    /// A finger on the main taskbar (it may swipe away from the edge).
    bar: Option<Contact>,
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
            for (_, h) in std::mem::take(&mut self.edges.windows) {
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
        for side in [Side::Left, Side::Right] {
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
        log::info(&format!("edge swipes on: {w} px strips"));
    }

    pub fn is_edge(&self, hwnd: HWND) -> Option<Side> {
        self.edges.windows.iter().find(|(_, h)| *h == hwnd).map(|(s, _)| *s)
    }

    pub fn edge_message(&mut self, hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> Option<LRESULT> {
        let side = self.is_edge(hwnd)?;
        match msg {
            WM_NCHITTEST => {
                let (mouse, why) = wex_win::touch::input_source(screen_xy(lp));
                if why != "mouse" {
                    log::info(&format!("hit test on the {side:?} edge at {:?}: {why}", screen_xy(lp)));
                }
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
                let inward = match side {
                    Side::Left => (x - c.x) as f32 / s,
                    Side::Right | Side::Taskbar => (c.x - x) as f32 / s,
                };
                let along = (y - c.y).abs() as f32 / s;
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

    /// A finger on the main taskbar, watched (not handled: the taskbar gets
    /// it as the mouse). Swiped away from the screen's edge, it brings up the
    /// collapsed taskbar, or Start if the taskbar is up.
    pub fn taskbar_swipe(&mut self, msg: u32, wp: WPARAM, lp: LPARAM) {
        let id = (wp.0 & 0xFFFF) as u32;
        match msg {
            WM_POINTERDOWN => {
                log::info(&format!("pointer {id} down on the taskbar (a finger: {})", wex_win::touch::is_touch(id)));
                if self.edges.bar.is_none() && wex_win::touch::is_touch(id) {
                    let (x, y) = screen_xy(lp);
                    self.edges.bar = Some(Contact { id, x, y, done: false });
                }
            }
            WM_POINTERUPDATE => {
                let Some(c) = self.edges.bar.filter(|c| c.id == id && !c.done) else { return };
                let (x, y) = screen_xy(lp);
                let s = self.taskbar.scale();
                let inward = match self.cfg.taskbar.position {
                    Edge::Bottom => (c.y - y) as f32 / s,
                    Edge::Top => (y - c.y) as f32 / s,
                };
                let along = (x - c.x).abs() as f32 / s;
                if inward >= SWIPE && inward > along {
                    self.edges.bar = Some(Contact { done: true, ..c });
                    self.edge_swiped(Side::Taskbar);
                }
            }
            WM_POINTERUP | WM_POINTERCAPTURECHANGED if msg == WM_POINTERCAPTURECHANGED || self.edges.bar.is_some_and(|c| c.id == id) => {
                self.edges.bar = None;
            }
            _ => {}
        }
    }

    fn edge_swiped(&mut self, side: Side) {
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
                if self.taskbar.collapsed {
                    self.set_taskbar_collapsed(false);
                } else if !self.start_visible() {
                    self.show_start(false);
                }
            }
        }
    }
}
