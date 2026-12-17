//! AppBar host: docks and toolbars that reserve a screen edge through
//! `SHAppBarMessage`.
//!
//! `SHAppBarMessage` sends `WM_COPYDATA` (`dwData == 0`) to `Shell_TrayWnd`
//! holding an `APPBARMSGDATAV3`. Replies that carry a rectangle are written
//! into a shared-memory copy of the caller's `APPBARDATA`, named by
//! `hSharedMemory` and the caller's process id.

use crate::geom::PxRect;
use crate::wire::{i32_at, put_i32, put_u32, u32_at, u64_at};

pub const ABM_NEW: u32 = 0;
pub const ABM_REMOVE: u32 = 1;
pub const ABM_QUERYPOS: u32 = 2;
pub const ABM_SETPOS: u32 = 3;
pub const ABM_GETSTATE: u32 = 4;
pub const ABM_GETTASKBARPOS: u32 = 5;
pub const ABM_ACTIVATE: u32 = 6;
pub const ABM_GETAUTOHIDEBAR: u32 = 7;
pub const ABM_SETAUTOHIDEBAR: u32 = 8;
pub const ABM_WINDOWPOSCHANGED: u32 = 9;
pub const ABM_SETSTATE: u32 = 10;
pub const ABM_GETAUTOHIDEBAREX: u32 = 11;
pub const ABM_SETAUTOHIDEBAREX: u32 = 12;

pub const ABE_LEFT: u32 = 0;
pub const ABE_TOP: u32 = 1;
pub const ABE_RIGHT: u32 = 2;
pub const ABE_BOTTOM: u32 = 3;

pub const ABN_STATECHANGE: u32 = 0;
pub const ABN_POSCHANGED: u32 = 1;
pub const ABN_FULLSCREENAPP: u32 = 2;

pub const ABS_AUTOHIDE: u32 = 1;
pub const ABS_ALWAYSONTOP: u32 = 2;

/// Size of `APPBARDATAV2`, the 32-bit-handle `APPBARDATA` in messages and shared memory.
pub const APPBARDATA_SIZE: usize = 40;
pub const APPBARMSG_SIZE: usize = 64;

/// One decoded `SHAppBarMessage` call.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct AppBarMsg {
    pub message: u32,
    pub hwnd: u32,
    pub callback: u32,
    pub edge: u32,
    pub rect: PxRect,
    pub lparam: i32,
    /// Handle of the shared `APPBARDATA` for replies (valid with `pid`).
    pub shared: u64,
    pub pid: u32,
}

pub fn parse_appbar(b: &[u8]) -> Option<AppBarMsg> {
    if b.len() < APPBARMSG_SIZE {
        return None;
    }
    Some(AppBarMsg {
        hwnd: u32_at(b, 4),
        callback: u32_at(b, 8),
        edge: u32_at(b, 12),
        rect: PxRect::new(i32_at(b, 16), i32_at(b, 20), i32_at(b, 24), i32_at(b, 28)),
        lparam: i32_at(b, 32),
        message: u32_at(b, 40),
        shared: u64_at(b, 48),
        pid: u32_at(b, 56),
    })
}

/// Encode an `APPBARMSGDATAV3` (tests only need this; apps go through shell32).
pub fn encode_appbar(m: &AppBarMsg) -> Vec<u8> {
    let mut b = vec![0u8; APPBARMSG_SIZE];
    put_u32(&mut b, 0, APPBARDATA_SIZE as u32);
    put_u32(&mut b, 4, m.hwnd);
    put_u32(&mut b, 8, m.callback);
    put_u32(&mut b, 12, m.edge);
    write_rect(&mut b, m.rect);
    put_i32(&mut b, 32, m.lparam);
    put_u32(&mut b, 40, m.message);
    crate::wire::put_u64(&mut b, 48, m.shared);
    put_u32(&mut b, 56, m.pid);
    b
}

/// Write a reply rectangle into a shared `APPBARDATAV2`.
pub fn write_rect(abd: &mut [u8], r: PxRect) {
    put_i32(abd, 16, r.left);
    put_i32(abd, 20, r.top);
    put_i32(abd, 24, r.right);
    put_i32(abd, 28, r.bottom);
}

/// Write a reply edge into a shared `APPBARDATAV2`.
pub fn write_edge(abd: &mut [u8], edge: u32) {
    put_u32(abd, 12, edge);
}

pub fn read_rect(abd: &[u8]) -> PxRect {
    PxRect::new(i32_at(abd, 16), i32_at(abd, 20), i32_at(abd, 24), i32_at(abd, 28))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Bar {
    pub hwnd: u32,
    pub callback: u32,
    /// Docked edge and rectangle once the bar called ABM_SETPOS.
    pub edge: Option<u32>,
    pub rect: PxRect,
}

/// The registered appbars and the space they reserve.
#[derive(Debug, Default, Clone)]
pub struct AppBarHost {
    bars: Vec<Bar>,
}

impl AppBarHost {
    pub fn bars(&self) -> &[Bar] {
        &self.bars
    }

    pub fn get(&self, hwnd: u32) -> Option<&Bar> {
        self.bars.iter().find(|b| b.hwnd == hwnd)
    }

    /// ABM_NEW. Fails when the window is already registered.
    pub fn register(&mut self, hwnd: u32, callback: u32) -> bool {
        if hwnd == 0 || self.get(hwnd).is_some() {
            return false;
        }
        self.bars.push(Bar { hwnd, callback, edge: None, rect: PxRect::default() });
        true
    }

    /// ABM_REMOVE. Returns true when the bar was registered.
    pub fn remove(&mut self, hwnd: u32) -> bool {
        let before = self.bars.len();
        self.bars.retain(|b| b.hwnd != hwnd);
        before != self.bars.len()
    }

    /// The area left on a monitor after `base` (the monitor minus the
    /// taskbar) loses every docked bar on that monitor except `skip`.
    pub fn work_area(&self, monitor: PxRect, base: PxRect, skip: Option<u32>) -> PxRect {
        let mut a = base;
        for b in self.bars.iter().filter(|b| Some(b.hwnd) != skip) {
            let Some(edge) = b.edge else { continue };
            if !b.rect.intersects(&monitor) {
                continue;
            }
            match edge {
                ABE_LEFT => a.left = a.left.max(b.rect.right),
                ABE_TOP => a.top = a.top.max(b.rect.bottom),
                ABE_RIGHT => a.right = a.right.min(b.rect.left),
                _ => a.bottom = a.bottom.min(b.rect.top),
            }
        }
        a
    }

    /// ABM_QUERYPOS: move a proposed rectangle off the taskbar and the other
    /// bars. The docked edge moves inwards (keeping the bar's thickness) and
    /// the sides are clipped to the free area.
    pub fn query_pos(&self, hwnd: u32, edge: u32, rc: PxRect, monitor: PxRect, base: PxRect) -> PxRect {
        let a = self.work_area(monitor, base, Some(hwnd));
        let mut r = rc;
        match edge {
            ABE_LEFT | ABE_RIGHT => {
                r.top = r.top.max(a.top);
                r.bottom = r.bottom.min(a.bottom);
                let shift = if edge == ABE_LEFT { (a.left - r.left).max(0) } else { (a.right - r.right).min(0) };
                r.left += shift;
                r.right += shift;
            }
            _ => {
                r.left = r.left.max(a.left);
                r.right = r.right.min(a.right);
                let shift = if edge == ABE_TOP { (a.top - r.top).max(0) } else { (a.bottom - r.bottom).min(0) };
                r.top += shift;
                r.bottom += shift;
            }
        }
        r
    }

    /// ABM_SETPOS: adjust like QUERYPOS, then reserve the result. Returns the
    /// granted rectangle, or `None` for an unregistered window.
    pub fn set_pos(&mut self, hwnd: u32, edge: u32, rc: PxRect, monitor: PxRect, base: PxRect) -> Option<PxRect> {
        self.get(hwnd)?;
        let r = self.query_pos(hwnd, edge.min(ABE_BOTTOM), rc, monitor, base);
        let bar = self.bars.iter_mut().find(|b| b.hwnd == hwnd)?;
        bar.edge = Some(edge.min(ABE_BOTTOM));
        bar.rect = r;
        Some(r)
    }

    /// Drop bars whose window is gone. Returns true when any was removed.
    pub fn prune(&mut self, alive: impl Fn(u32) -> bool) -> bool {
        let before = self.bars.len();
        self.bars.retain(|b| alive(b.hwnd));
        before != self.bars.len()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const MON: PxRect = PxRect::new(0, 0, 1920, 1080);
    /// Monitor minus a 48 px bottom taskbar.
    const BASE: PxRect = PxRect::new(0, 0, 1920, 1032);

    #[test]
    fn wire_roundtrip() {
        let m = AppBarMsg {
            message: ABM_SETPOS,
            hwnd: 0x1234,
            callback: 0x8010,
            edge: ABE_LEFT,
            rect: PxRect::new(-5, 0, 100, 1080),
            lparam: -1,
            shared: 0xAABB_CCDD_0011,
            pid: 4242,
        };
        let b = encode_appbar(&m);
        assert_eq!(parse_appbar(&b), Some(m));
        assert!(parse_appbar(&b[..63]).is_none());
        let mut abd = vec![0u8; APPBARDATA_SIZE];
        write_rect(&mut abd, PxRect::new(1, 2, 3, 4));
        write_edge(&mut abd, ABE_TOP);
        assert_eq!(read_rect(&abd), PxRect::new(1, 2, 3, 4));
        assert_eq!(u32_at(&abd, 12), ABE_TOP);
    }

    #[test]
    fn register_and_remove() {
        let mut h = AppBarHost::default();
        assert!(h.register(1, 100));
        assert!(!h.register(1, 100), "a window registers once");
        assert!(!h.register(0, 100));
        assert!(h.remove(1));
        assert!(!h.remove(1));
    }

    #[test]
    fn left_bar_avoids_taskbar_and_reserves_space() {
        let mut h = AppBarHost::default();
        h.register(1, 100);
        let proposed = PxRect::new(0, 0, 100, 1080);
        let q = h.query_pos(1, ABE_LEFT, proposed, MON, BASE);
        assert_eq!(q, PxRect::new(0, 0, 100, 1032), "bottom clipped above the taskbar");
        assert_eq!(h.set_pos(1, ABE_LEFT, proposed, MON, BASE), Some(q));
        assert_eq!(h.work_area(MON, BASE, None), PxRect::new(100, 0, 1920, 1032));
        assert_eq!(h.work_area(MON, BASE, Some(1)), BASE);
    }

    #[test]
    fn second_bar_on_same_edge_stacks() {
        let mut h = AppBarHost::default();
        h.register(1, 100);
        h.register(2, 100);
        h.set_pos(1, ABE_TOP, PxRect::new(0, 0, 1920, 30), MON, BASE);
        let r = h.set_pos(2, ABE_TOP, PxRect::new(0, 0, 1920, 40), MON, BASE).unwrap();
        assert_eq!(r, PxRect::new(0, 30, 1920, 70), "pushed below the first, same thickness");
        assert_eq!(h.work_area(MON, BASE, None).top, 70);

        // A bottom bar sits above the taskbar.
        h.register(3, 100);
        let r = h.set_pos(3, ABE_BOTTOM, PxRect::new(0, 1040, 1920, 1080), MON, BASE).unwrap();
        assert_eq!(r, PxRect::new(0, 992, 1920, 1032));
        let r = h.set_pos(3, ABE_RIGHT, PxRect::new(1820, 0, 1920, 1080), MON, BASE).unwrap();
        assert_eq!(r, PxRect::new(1820, 70, 1920, 1032), "a side bar fits between top bars and the taskbar");
    }

    #[test]
    fn bars_on_other_monitors_do_not_count() {
        let mut h = AppBarHost::default();
        h.register(1, 100);
        h.set_pos(1, ABE_LEFT, PxRect::new(1920, 0, 2020, 1080), PxRect::new(1920, 0, 3840, 1080), PxRect::new(1920, 0, 3840, 1080));
        assert_eq!(h.work_area(MON, BASE, None), BASE);
    }

    #[test]
    fn unregistered_setpos_fails_and_prune() {
        let mut h = AppBarHost::default();
        assert_eq!(h.set_pos(9, ABE_LEFT, MON, MON, BASE), None);
        h.register(1, 1);
        h.register(2, 1);
        assert!(h.prune(|w| w == 2));
        assert_eq!(h.bars().len(), 1);
    }
}
