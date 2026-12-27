//! Drag and drop on the desktop and in folder windows.
//!
//! Each of these windows is an OLE drop target that hands every drop to the
//! shell's own drop target for the place under the cursor: a folder or the
//! Recycle Bin icon, a program, or the folder shown itself. So copying,
//! moving, linking, recycling and running programs with dropped files all
//! behave exactly as in File Explorer. Icons dragged and dropped back onto
//! the desktop are only moved on the grid.
//!
//! Nothing here holds the shell state while it calls into another drop
//! target: those calls can pump messages and run for a long time.

use std::cell::{Cell, RefCell};

use windows::core::{implement, Ref, Result};
use windows::Win32::Foundation::{HWND, POINT, POINTL};
use windows::Win32::System::Com::{CoCreateInstance, IDataObject, CLSCTX_INPROC_SERVER};
use windows::Win32::System::Ole::*;
use windows::Win32::System::SystemServices::MODIFIERKEYS_FLAGS;
use windows::Win32::UI::Shell::*;

use wex_core::Point;
use wex_win::window;

use super::deskitems;
use super::log;
use super::shell::{with_shell, Shell};
use super::shellitem::{data_object, item_from_parsing_name};

thread_local! {
    /// Set while one of our own drags runs: the window it started in and
    /// where (window DIPs).
    static OWN_DRAG: Cell<Option<(isize, f32, f32)>> = const { Cell::new(None) };
    pub static DRAG_STATS: RefCell<DragStats> = RefCell::new(DragStats::default());
}

#[derive(Debug, Default, Clone)]
pub struct DragStats {
    pub drags: u32,
    pub drops: u32,
    /// The last drop: what it landed on ("" for the desktop) and the effect.
    pub last_drop: Option<(String, u32)>,
}

/// Where a drag is: on an item that takes drops, on a folder's background,
/// on the desktop icons being dragged (which means "move them"), or
/// somewhere nothing can be dropped.
#[derive(Debug, Clone, PartialEq)]
pub enum Spot {
    Item(String),
    Folder(String),
    Reposition,
    Nothing,
}

struct Over {
    spot: Spot,
    target: Option<IDropTarget>,
}

/// The drop target's state. It lives and is used on the UI thread only
/// (OLE calls a window's drop target on the window's thread).
struct Inner {
    hwnd: HWND,
    data: RefCell<Option<IDataObject>>,
    over: RefCell<Option<Over>>,
    helper: Option<IDropTargetHelper>,
}

struct UiThreadOnly(Inner);
// SAFETY: registered for a window of the UI thread, so OLE only calls it there.
unsafe impl Send for UiThreadOnly {}
unsafe impl Sync for UiThreadOnly {}

impl std::ops::Deref for UiThreadOnly {
    type Target = Inner;
    fn deref(&self) -> &Inner {
        &self.0
    }
}

#[implement(IDropTarget)]
struct DropTarget(UiThreadOnly);

impl std::ops::Deref for DropTarget {
    type Target = Inner;
    fn deref(&self) -> &Inner {
        &self.0
    }
}

fn pt_of(p: &POINTL) -> POINT {
    POINT { x: p.x, y: p.y }
}

/// What is under screen point `p` of window `hwnd` for this drag.
fn spot_at(hwnd: HWND, p: &POINTL) -> Spot {
    let own = OWN_DRAG.with(|o| o.get()).is_some_and(|(h, _, _)| h == hwnd.0 as isize);
    with_shell(|sh| sh.drop_spot(hwnd, (p.x, p.y), own)).flatten().unwrap_or(Spot::Nothing)
}

/// The shell's drop target for an item or a folder.
fn drop_target_for(spot: &Spot) -> Option<IDropTarget> {
    let key = match spot {
        Spot::Item(k) | Spot::Folder(k) => k.clone(),
        Spot::Reposition | Spot::Nothing => return None,
    };
    let item = item_from_parsing_name(&key).ok()?;
    unsafe { item.BindToHandler(None, &BHID_SFUIObject) }.ok()
}

impl DropTarget {
    fn new(hwnd: HWND) -> DropTarget {
        let helper = unsafe { CoCreateInstance(&CLSID_DragDropHelper, None, CLSCTX_INPROC_SERVER) }.ok();
        DropTarget(UiThreadOnly(Inner { hwnd, data: RefCell::new(None), over: RefCell::new(None), helper }))
    }
}

impl Inner {
    /// Follow the cursor: leave the old target and enter the new one when it changes.
    fn track(&self, keys: MODIFIERKEYS_FLAGS, pt: &POINTL, effect: *mut DROPEFFECT) {
        let spot = spot_at(self.hwnd, pt);
        let same = self.over.borrow().as_ref().is_some_and(|o| o.spot == spot);
        if !same {
            let old = self.over.borrow_mut().take();
            if let Some(t) = old.and_then(|o| o.target) {
                unsafe {
                    let _ = t.DragLeave();
                }
            }
            let target = drop_target_for(&spot);
            let data = self.data.borrow().clone();
            let entered = match (&target, &data) {
                (Some(t), Some(d)) => unsafe { t.DragEnter(d, keys, *pt, effect).is_ok() },
                _ => false,
            };
            *self.over.borrow_mut() = Some(Over { spot: spot.clone(), target: if entered { target } else { None } });
            if !entered {
                unsafe { *effect = self.own_effect(&spot) };
            }
            return;
        }
        let target = self.over.borrow().as_ref().and_then(|o| o.target.clone());
        match target {
            Some(t) => unsafe {
                if t.DragOver(keys, *pt, effect).is_err() {
                    *effect = DROPEFFECT_NONE;
                }
            },
            None => unsafe { *effect = self.own_effect(&spot) },
        }
    }

    fn own_effect(&self, spot: &Spot) -> DROPEFFECT {
        if *spot == Spot::Reposition {
            DROPEFFECT_MOVE
        } else {
            DROPEFFECT_NONE
        }
    }
}

#[allow(non_snake_case)]
impl IDropTarget_Impl for DropTarget_Impl {
    fn DragEnter(&self, data: Ref<IDataObject>, keys: MODIFIERKEYS_FLAGS, pt: &POINTL, effect: *mut DROPEFFECT) -> Result<()> {
        *self.data.borrow_mut() = data.as_ref().cloned();
        *self.over.borrow_mut() = None;
        let allowed = unsafe { *effect };
        self.track(keys, pt, effect);
        if let (Some(h), Some(d)) = (&self.helper, data.as_ref()) {
            unsafe {
                let _ = h.DragEnter(self.hwnd, d, &pt_of(pt), *effect);
            }
        }
        let _ = allowed;
        Ok(())
    }

    fn DragOver(&self, keys: MODIFIERKEYS_FLAGS, pt: &POINTL, effect: *mut DROPEFFECT) -> Result<()> {
        self.track(keys, pt, effect);
        if let Some(h) = &self.helper {
            unsafe {
                let _ = h.DragOver(&pt_of(pt), *effect);
            }
        }
        Ok(())
    }

    fn DragLeave(&self) -> Result<()> {
        let old = self.over.borrow_mut().take();
        if let Some(t) = old.and_then(|o| o.target) {
            unsafe {
                let _ = t.DragLeave();
            }
        }
        *self.data.borrow_mut() = None;
        if let Some(h) = &self.helper {
            unsafe {
                let _ = h.DragLeave();
            }
        }
        Ok(())
    }

    fn Drop(&self, data: Ref<IDataObject>, keys: MODIFIERKEYS_FLAGS, pt: &POINTL, effect: *mut DROPEFFECT) -> Result<()> {
        self.track(keys, pt, effect);
        let over = self.over.borrow_mut().take();
        *self.data.borrow_mut() = None;
        if let (Some(h), Some(d)) = (&self.helper, data.as_ref()) {
            unsafe {
                let _ = h.Drop(d, &pt_of(pt), *effect);
            }
        }
        let Some(over) = over else { return Ok(()) };
        let landed = match &over.spot {
            Spot::Item(k) | Spot::Folder(k) => k.clone(),
            _ => String::new(),
        };
        match (over.spot, over.target, data.as_ref()) {
            (Spot::Reposition, _, _) => {
                let start = OWN_DRAG.with(|o| o.get());
                if let Some((_, x, y)) = start {
                    let to = (pt.x, pt.y);
                    window::defer(move || {
                        with_shell(|sh| sh.desk_drop_reposition(Point::new(x, y), to));
                    });
                }
                // Nothing for the drag source to do: no file moved.
                unsafe { *effect = DROPEFFECT_NONE };
            }
            (_, Some(t), Some(d)) => unsafe {
                if let Err(e) = t.Drop(d, keys, *pt, effect) {
                    log::warn(&format!("drop failed: {e}"));
                    *effect = DROPEFFECT_NONE;
                }
            },
            _ => unsafe { *effect = DROPEFFECT_NONE },
        }
        let eff = unsafe { (*effect).0 };
        log::info(&format!("drop on {landed:?}: effect {eff}"));
        DRAG_STATS.with(|s| {
            let mut s = s.borrow_mut();
            s.drops += 1;
            s.last_drop = Some((landed, eff));
        });
        Ok(())
    }
}

/// Make a window take drops (the shell decides what is under the cursor).
pub fn register(hwnd: HWND) {
    let target: IDropTarget = DropTarget::new(hwnd).into();
    if let Err(e) = unsafe { RegisterDragDrop(hwnd, &target) } {
        log::warn(&format!("drag and drop unavailable: {e}"));
    }
}

pub fn revoke(hwnd: HWND) {
    unsafe {
        let _ = RevokeDragDrop(hwnd);
    }
}

/// Whether one of our own drags is under way.
pub fn own_drag_active() -> bool {
    OWN_DRAG.with(|o| o.get()).is_some()
}

/// Drag `keys` out of window `src` (run after the current message: the
/// drag loop pumps messages until the button is released). `start` is the
/// press point in window DIPs; `done` runs when the drag is over.
pub fn begin_drag(src: HWND, keys: Vec<String>, start: Point, done: impl FnOnce(&mut Shell) + 'static) {
    begin_drag_then(src, keys, start, move |sh, _| done(sh));
}

/// As [`begin_drag`]; `done` also gets the drop's effect (0: nothing
/// took it).
pub fn begin_drag_then(src: HWND, keys: Vec<String>, start: Point, done: impl FnOnce(&mut Shell, u32) + 'static) {
    if keys.is_empty() {
        return;
    }
    window::defer(move || {
        let data = match data_object(&keys) {
            Ok(d) => d,
            Err(e) => {
                log::warn(&format!("cannot drag {} items: {e}", keys.len()));
                return;
            }
        };
        DRAG_STATS.with(|s| s.borrow_mut().drags += 1);
        OWN_DRAG.with(|o| o.set(Some((src.0 as isize, start.x, start.y))));
        let r = unsafe { SHDoDragDrop(Some(src), &data, None, DROPEFFECT_COPY | DROPEFFECT_MOVE | DROPEFFECT_LINK) };
        OWN_DRAG.with(|o| o.set(None));
        log::info(&format!("drag of {} items ended: {r:?}", keys.len()));
        let effect = r.map(|e| e.0).unwrap_or(0);
        with_shell(|sh| done(sh, effect));
    });
}

impl Shell {
    /// What a drag at screen point `at` over window `hwnd` is on. `own`: a
    /// drag that started in that window.
    fn drop_spot(&self, hwnd: HWND, at: (i32, i32), own: bool) -> Option<Spot> {
        if self.desktop.as_ref().is_some_and(|d| d.hwnd == hwnd) {
            return self.desk_drop_spot(at, own);
        }
        self.fm_drop_spot(hwnd, at, own)
    }

    /// What a drag at screen point `at` is over. `own`: one of our own drags.
    fn desk_drop_spot(&self, at: (i32, i32), own: bool) -> Option<Spot> {
        let desk = self.desk.as_ref()?;
        let d = self.desktop.as_ref()?;
        let (scale, origin) = (d.scale(), d.origin());
        let p = self.desk_flip_point(Point::new((at.0 - origin.left) as f32 / scale, (at.1 - origin.top) as f32 / scale));
        Some(match desk.hit(p) {
            Some(i) if own && desk.selected.contains(&i) => Spot::Reposition,
            Some(i) if desk.items[i].drop_target => Spot::Item(desk.items[i].key.clone()),
            Some(_) | None if own => Spot::Reposition,
            _ => Spot::Folder(deskitems::user_desktop()?),
        })
    }

    fn desk_drop_reposition(&mut self, from: Point, to_screen: (i32, i32)) {
        let Some(d) = &self.desktop else { return };
        let (scale, origin) = (d.scale(), d.origin());
        let to = self.desk_flip_point(Point::new((to_screen.0 - origin.left) as f32 / scale, (to_screen.1 - origin.top) as f32 / scale));
        self.desk_move_selection(from, to);
    }

    /// Start dragging the selected icons (after the mouse moved with the button down).
    pub fn desk_begin_drag(&mut self, start: Point) {
        let Some(hwnd) = self.desktop.as_ref().map(|d| d.hwnd) else { return };
        let keys = self.desk.as_ref().map(|d| d.selected_keys()).unwrap_or_default();
        begin_drag(hwnd, keys, start, |sh| sh.desk_rescan());
    }
}
