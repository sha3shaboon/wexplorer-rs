//! Drop targets on the island (M35): drag files (or text, a link, a
//! picture) near the island and it opens into places to drop them: keep
//! on the shelf, share, copy the path, move to a folder, zip, convert or
//! halve pictures. The layout is four drops (with groups that open when
//! the pointer rests on them), two halves over a row of chips, or a fan
//! of capsules around the pointer.
//!
//! The mouse hook tells the shell when a drag comes near; the island's
//! window then takes drops over its whole rect until the button is let
//! go. The actions run off the UI thread and end in a banner on the
//! island.

use std::sync::Arc;
use std::time::Instant;

use windows::core::{implement, Interface, Ref, Result as WinResult, HSTRING};
use windows::ApplicationModel::DataTransfer::{DataRequestedEventArgs, DataTransferManager, TargetApplicationChosenEventArgs};
use windows::Foundation::{TypedEventHandler, Uri};
use windows::Storage::{IStorageItem, StorageFile, StorageFolder};
use windows::Win32::Foundation::{HWND, LPARAM, POINT, POINTL, WPARAM};
use windows::Win32::System::Com::{CoCreateInstance, IDataObject, CLSCTX_INPROC_SERVER};
use windows::Win32::System::Ole::*;
use windows::Win32::System::SystemServices::MODIFIERKEYS_FLAGS;
use windows::Win32::UI::Shell::{CLSID_DragDropHelper, IDataTransferManagerInterop, IDropTargetHelper};
use windows::Win32::UI::WindowsAndMessaging::{KillTimer, PostMessageW, SetTimer, WM_APP};
use windows_collections::IIterable;

use wex_core::filetools::Format;
use wex_core::hub::{self, Dragged, DropLayout, Target};
use wex_core::i18n::{tr, tr_fmt};
use wex_core::{symbols, Point, Rect};
use wex_win::window;

use super::fileops::{self, FileOp, FileOpDone, Ui};
use super::hub_paint::DropView;
use super::island_paint::Part;
use super::osd::OsdKind;
use super::shelfwin::{effect_for, read_drop, Dropped};
use super::shell::{self, with_shell, Shell};
use super::{filework, log, mat};

/// A worker's news for the drop targets (boxed `DropMsg` in the lParam).
pub const WM_WEX_HUBDROP: u32 = WM_APP + 0x79;

/// Resting on a group opens it; resting on Back closes it.
pub const TIMER_SPRING: usize = 20;
/// A drag that left goes away unless it comes back.
pub const TIMER_LEAVE: usize = 21;

pub fn is_timer(id: usize) -> bool {
    matches!(id, TIMER_SPRING | TIMER_LEAVE)
}

pub enum DropMsg {
    /// A folder was picked for Move to… (None: cancelled).
    MoveTo(Vec<String>, Option<String>),
    /// The files to share, ready on the UI thread.
    Share(Box<ShareData>),
    /// The share sheet handed it to this app.
    Shared(String),
    /// Pictures written: (made, failed, resized rather than converted).
    Pictures(Vec<String>, usize, bool),
}

/// What goes into the share sheet.
pub struct ShareData {
    title: String,
    items: Vec<windows::core::AgileReference<IStorageItem>>,
    text: Option<String>,
    url: Option<String>,
}

/// The drop targets' state.
#[derive(Default)]
pub struct DropState {
    /// A drag is near: the window takes drops everywhere on it.
    pub near: bool,
    /// A drag is over the window.
    pub inside: bool,
    pub what: Dragged,
    /// How many things are dragged (for the heading).
    count: usize,
    /// The open group (four drops only).
    pub group: Option<Target>,
    /// The target under the pointer (an index into `targets`).
    pub hover: Option<usize>,
    hover_since: Option<Instant>,
    /// The targets and their rects as last painted (window DIPs).
    pub targets: Vec<Target>,
    rects: Vec<Rect>,
    /// Recent Move to… folders (newest first).
    recent: Vec<String>,
    recent_loaded: bool,
    /// The share sheet's manager and its two handlers.
    share: Option<(DataTransferManager, i64, i64)>,
    /// Folders moved into, by running move (to remember when done).
    moving: Vec<String>,
}

fn recent_file() -> std::path::PathBuf {
    super::paths::config_dir().join("hub_moves.txt")
}

fn post(to: HWND, m: DropMsg) {
    let raw = Box::into_raw(Box::new(m));
    unsafe {
        if PostMessageW(Some(to), WM_WEX_HUBDROP, WPARAM(0), LPARAM(raw as isize)).is_err() {
            drop(Box::from_raw(raw));
            log::warn("island drop: news not delivered");
        }
    }
}

/// The name of a path's last part.
fn leaf(p: &str) -> String {
    std::path::Path::new(p.trim_end_matches(['\\', '/']))
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| p.to_owned())
}

/// Run `f` on the shell now, or right after it is free.
fn to_shell(f: impl Fn(&mut Shell) + 'static) {
    let f = std::rc::Rc::new(f);
    let g = f.clone();
    if with_shell(|sh| f(sh)).is_none() {
        window::defer(move || {
            with_shell(|sh| g(sh));
        });
    }
}

// ---- the OLE drop target on the island ----

struct Inner {
    hwnd: HWND,
    data: std::cell::RefCell<Option<IDataObject>>,
    helper: Option<IDropTargetHelper>,
}

struct UiOnly(Inner);
// SAFETY: registered for a window of the UI thread, so OLE only calls it there.
unsafe impl Send for UiOnly {}
unsafe impl Sync for UiOnly {}

#[implement(IDropTarget)]
struct IslandTarget(UiOnly);

fn pt(p: &POINTL) -> POINT {
    POINT { x: p.x, y: p.y }
}

/// What the targets care about in a drag.
fn dragged(d: &Dropped) -> (Dragged, usize) {
    let files = !d.paths.is_empty();
    let pictures = d.paths.iter().any(|(p, dir)| !dir && hub::is_picture(p));
    let n = if files { d.paths.len() } else { 1 };
    (Dragged { files, pictures }, n)
}

#[allow(non_snake_case)]
impl IDropTarget_Impl for IslandTarget_Impl {
    fn DragEnter(&self, data: Ref<IDataObject>, _keys: MODIFIERKEYS_FLAGS, p: &POINTL, effect: *mut DROPEFFECT) -> WinResult<()> {
        let me = &self.0 .0;
        *me.data.borrow_mut() = data.as_ref().cloned();
        let allowed = unsafe { *effect };
        let got = data.as_ref().map(read_drop).unwrap_or_default();
        let (what, n) = dragged(&got);
        let at = pt(p);
        let on = with_shell(|sh| {
            sh.hub_drag_enter(what, n);
            sh.hub_drag_over(at)
        })
        .flatten();
        unsafe {
            *effect = match (data.as_ref(), on) {
                (Some(d), Some(t)) if !t.is_group() && t != Target::Back => effect_for(d, allowed),
                _ => DROPEFFECT_NONE,
            };
            if let (Some(h), Some(d)) = (&me.helper, data.as_ref()) {
                let _ = h.DragEnter(me.hwnd, d, &at, *effect);
            }
        }
        Ok(())
    }

    fn DragOver(&self, _keys: MODIFIERKEYS_FLAGS, p: &POINTL, effect: *mut DROPEFFECT) -> WinResult<()> {
        let me = &self.0 .0;
        let allowed = unsafe { *effect };
        let at = pt(p);
        let on = with_shell(|sh| sh.hub_drag_over(at)).flatten();
        unsafe {
            *effect = match (me.data.borrow().as_ref(), on) {
                (Some(d), Some(t)) if !t.is_group() && t != Target::Back => effect_for(d, allowed),
                _ => DROPEFFECT_NONE,
            };
            if let Some(h) = &me.helper {
                let _ = h.DragOver(&at, *effect);
            }
        }
        Ok(())
    }

    fn DragLeave(&self) -> WinResult<()> {
        let me = &self.0 .0;
        *me.data.borrow_mut() = None;
        if let Some(h) = &me.helper {
            unsafe {
                let _ = h.DragLeave();
            }
        }
        to_shell(|sh| sh.hub_drag_leave());
        Ok(())
    }

    fn Drop(&self, data: Ref<IDataObject>, _keys: MODIFIERKEYS_FLAGS, p: &POINTL, effect: *mut DROPEFFECT) -> WinResult<()> {
        let me = &self.0 .0;
        *me.data.borrow_mut() = None;
        let Some(d) = data.as_ref() else { return Ok(()) };
        let at = pt(p);
        let on = with_shell(|sh| sh.hub_drag_over(at)).flatten();
        unsafe {
            *effect = match on {
                Some(t) if !t.is_group() && t != Target::Back => effect_for(d, *effect),
                _ => DROPEFFECT_NONE,
            };
            if let Some(h) = &me.helper {
                let _ = h.Drop(d, &at, *effect);
            }
        }
        let got = read_drop(d);
        log::info(&format!("island drop on {on:?}: {} paths, text {}, link {}", got.paths.len(), got.text.is_some(), got.url.is_some()));
        // Out of OLE's call first: an action may show a window.
        window::defer(move || {
            with_shell(|sh| sh.hub_drop(on, got));
        });
        Ok(())
    }
}

/// Take drops on the island's window.
pub fn register(hwnd: HWND) {
    let helper = unsafe { CoCreateInstance(&CLSID_DragDropHelper, None, CLSCTX_INPROC_SERVER) }.ok();
    let target: IDropTarget = IslandTarget(UiOnly(Inner { hwnd, data: std::cell::RefCell::new(None), helper })).into();
    if let Err(e) = unsafe { RegisterDragDrop(hwnd, &target) } {
        log::warn(&format!("island: drops unavailable: {e}"));
    }
}

impl Shell {
    pub fn hub_drops_on(&self) -> bool {
        self.cfg.island.enabled && self.cfg.island.drops
    }

    pub fn hub_drop_layout(&self) -> DropLayout {
        self.cfg.island.drop_layout.resolve(self.hub_layout())
    }

    fn island_hwnd(&self) -> Option<HWND> {
        self.island.win.as_ref().map(|w| w.hwnd)
    }

    fn hub_recent(&mut self) -> &[String] {
        let d = &mut self.island.drop;
        if !d.recent_loaded {
            d.recent_loaded = true;
            d.recent = std::fs::read_to_string(recent_file())
                .unwrap_or_default()
                .lines()
                .map(str::trim)
                .filter(|l| !l.is_empty() && std::path::Path::new(l).is_dir())
                .take(3)
                .map(str::to_owned)
                .collect();
        }
        &self.island.drop.recent
    }

    fn hub_remember(&mut self, dest: &str) {
        let _ = self.hub_recent();
        hub::remember(&mut self.island.drop.recent, dest);
        let f = recent_file();
        if let Some(dir) = f.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        if let Err(e) = std::fs::write(&f, self.island.drop.recent.join("\r\n")) {
            log::warn(&format!("island drop: saving recent folders: {e}"));
        }
    }

    /// The targets for what is dragged now (and the open group).
    fn hub_refresh_targets(&mut self) {
        let n = self.hub_recent().len();
        let d = &self.island.drop;
        let t = hub::targets(self.hub_drop_layout(), d.group, n, d.what);
        self.island.drop.targets = t;
        self.island.drop.rects.clear();
    }

    /// The mouse hook: a drag came near the island (or was let go).
    pub fn hub_drag_near(&mut self, near: bool) {
        if !self.hub_drops_on() {
            return;
        }
        if near {
            if super::shelfwin::in_move_size() {
                return;
            }
            self.island.drop.near = true;
            if let Some(w) = &mut self.island.win {
                // The whole window takes the drag, not only the capsule.
                unsafe {
                    let _ = windows::Win32::Graphics::Gdi::SetWindowRgn(w.hwnd, None, true);
                }
                w.fitted = false;
            }
            log::info("island: a drag came near");
        } else {
            self.island.drop.near = false;
            if !self.island.drop.inside {
                self.hub_drop_close();
            }
            if let Some(w) = &self.island.win {
                shell::invalidate(w.hwnd);
            }
        }
    }

    /// A drag came over the island: show the targets.
    pub fn hub_drag_enter(&mut self, what: Dragged, count: usize) {
        if !self.hub_drops_on() {
            return;
        }
        if let Some(h) = self.island_hwnd() {
            unsafe {
                let _ = KillTimer(Some(h), TIMER_LEAVE);
            }
        }
        let d = &mut self.island.drop;
        d.inside = true;
        if self.island.model.dropping() {
            return;
        }
        d.what = what;
        d.count = count;
        d.group = None;
        d.hover = None;
        d.hover_since = None;
        self.hub_refresh_targets();
        let size = hub::drop_size(self.hub_drop_layout());
        log::info(&format!("island: drop targets for {count} ({what:?})"));
        self.island.model.set_drop(Some(size));
        self.island_morph(mat::now());
    }

    /// The pointer moved over the island (screen pixels): the target under it.
    pub fn hub_drag_over(&mut self, at: POINT) -> Option<Target> {
        let layout = self.hub_drop_layout();
        let w = self.island.win.as_ref()?;
        if !self.island.model.dropping() {
            return None;
        }
        let p = Point::new((at.x - w.win.left) as f32 / w.scale, (at.y - w.win.top) as f32 / w.scale);
        let hwnd = w.hwnd;
        let d = &mut self.island.drop;
        let hover = hub::hit(layout, &d.rects, p);
        if hover != d.hover {
            d.hover = hover;
            d.hover_since = hover.map(|_| Instant::now());
            let springs = hover.and_then(|i| d.targets.get(i)).is_some_and(|t| t.is_group() || *t == Target::Back);
            unsafe {
                if springs {
                    SetTimer(Some(hwnd), TIMER_SPRING, hub::SPRING_MS, None);
                } else {
                    let _ = KillTimer(Some(hwnd), TIMER_SPRING);
                }
            }
            shell::invalidate(hwnd);
        } else if d.hover_since.is_some() {
            // The spring's ring fills while resting.
            shell::invalidate(hwnd);
        }
        d.hover.and_then(|i| d.targets.get(i).copied())
    }

    pub fn hub_drag_leave(&mut self) {
        self.island.drop.inside = false;
        self.island.drop.hover = None;
        if let Some(h) = self.island_hwnd() {
            unsafe {
                let _ = KillTimer(Some(h), TIMER_SPRING);
                SetTimer(Some(h), TIMER_LEAVE, 350, None);
            }
            shell::invalidate(h);
        }
    }

    pub fn hub_drop_timer(&mut self, id: usize) {
        let Some(h) = self.island_hwnd() else { return };
        unsafe {
            let _ = KillTimer(Some(h), id);
        }
        match id {
            TIMER_SPRING => {
                let d = &mut self.island.drop;
                let Some(t) = d.hover.and_then(|i| d.targets.get(i).copied()) else { return };
                d.group = if t == Target::Back { None } else { Some(t) };
                d.hover = None;
                d.hover_since = None;
                log::info(&format!("island: drop group {:?}", d.group));
                self.hub_refresh_targets();
                shell::invalidate(h);
            }
            TIMER_LEAVE if !self.island.drop.inside && !self.island.drop.near => self.hub_drop_close(),
            _ => {}
        }
    }

    /// Put the targets away.
    pub fn hub_drop_close(&mut self) {
        let d = &mut self.island.drop;
        d.inside = false;
        d.hover = None;
        d.hover_since = None;
        d.group = None;
        if self.island.model.dropping() {
            self.island.model.set_drop(None);
            self.island_morph(mat::now());
        }
        if let Some(w) = &mut self.island.win {
            w.fitted = false;
            shell::invalidate(w.hwnd);
        }
    }

    /// What the painter shows.
    pub fn hub_drop_view(&self, anchor: wex_core::island::Anchor) -> Option<DropView> {
        if !self.island.model.dropping() {
            return None;
        }
        let d = &self.island.drop;
        let targets = d.targets.clone();
        let names: Vec<String> = targets
            .iter()
            .map(|t| match t {
                Target::Folder(i) => d.recent.get(*i as usize).map(|p| leaf(p)).unwrap_or_default(),
                t => t.name().to_owned(),
            })
            .collect();
        let what = if d.what.files {
            if d.count == 1 {
                tr("1 item").to_owned()
            } else {
                tr_fmt("{n} items", &[("n", &d.count)])
            }
        } else {
            tr("Drop to keep or share").to_owned()
        };
        let spring = match (d.hover, d.hover_since) {
            (Some(i), Some(t)) if targets.get(i).is_some_and(|t| t.is_group() || *t == Target::Back) => {
                (t.elapsed().as_millis() as f32 / hub::SPRING_MS as f32).min(1.0)
            }
            _ => 0.0,
        };
        Some(DropView { layout: self.hub_drop_layout(), targets, names, hover: d.hover, spring, what, group: d.group, anchor })
    }

    /// After a paint: the targets' rects, for the hit test.
    pub fn hub_drop_painted(&mut self, hot: &[(Rect, Part)]) {
        let mut rects: Vec<(usize, Rect)> =
            hot.iter().filter_map(|(r, p)| if let Part::Drop(i) = p { Some((*i, *r)) } else { None }).collect();
        rects.sort_by_key(|(i, _)| *i);
        self.island.drop.rects = rects.into_iter().map(|(_, r)| r).collect();
    }

    /// Dropped on `target` (None: between targets).
    pub fn hub_drop(&mut self, target: Option<Target>, d: Dropped) {
        self.island.drop.near = false;
        self.hub_drop_close();
        let Some(t) = target.filter(|t| !t.is_group() && *t != Target::Back) else { return };
        if d.is_empty() {
            return;
        }
        self.hub_run(t, d);
    }

    fn hub_banner(&mut self, glyph: char, text: String) {
        log::info(&format!("island drop: {text}"));
        self.island_osd(OsdKind::Note(glyph, text));
    }

    /// Do what `t` does with `d`.
    pub fn hub_run(&mut self, t: Target, d: Dropped) {
        let keys: Vec<String> = d.paths.iter().map(|(p, _)| p.clone()).collect();
        let Some(hwnd) = self.island_hwnd() else { return };
        match t {
            Target::Keep => {
                self.shelf_keep(d, false);
                let n = self.shelf_count();
                self.hub_banner(symbols::INBOX, tr_fmt("Kept on the shelf \u{00B7} {n}", &[("n", &n)]));
            }
            Target::Share => self.hub_share(d),
            Target::CopyPath => {
                let text =
                    keys.iter().map(|k| if k.contains(' ') { format!("\"{k}\"") } else { k.clone() }).collect::<Vec<_>>().join("\r\n");
                if wex_win::clipboard::set_text(self.controller, &text) {
                    let msg =
                        if keys.len() == 1 { tr("Path copied").to_owned() } else { tr_fmt("{n} paths copied", &[("n", &keys.len())]) };
                    self.hub_banner(symbols::CONTENT_COPY, msg);
                }
            }
            Target::MoveTo => {
                let to = self.controller.0 as isize;
                let owner = hwnd.0 as isize;
                log::spawn("island-move", move || {
                    let dest = wex_win::dialog::pick_folder(HWND(owner as *mut _), tr("Move to")).map(|p| p.to_string_lossy().into_owned());
                    post(HWND(to as *mut _), DropMsg::MoveTo(keys, dest));
                });
            }
            Target::Folder(i) => {
                let dest = self.hub_recent().get(i as usize).cloned();
                if let Some(dest) = dest {
                    self.hub_move(keys, dest);
                }
            }
            Target::Zip => {
                let first = std::path::Path::new(&keys[0]);
                let dir = first.parent().map(|p| p.to_path_buf()).unwrap_or_default();
                let name = if keys.len() == 1 {
                    first.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_else(|| "Archive".into())
                } else {
                    dir.file_name().map(|s| s.to_string_lossy().into_owned()).unwrap_or_else(|| "Archive".into())
                };
                let out = filework::free_name(&dir.join(format!("{name}.zip"))).to_string_lossy().into_owned();
                self.hub_banner(symbols::FOLDER_ZIP, tr("Zipping\u{2026}").into());
                fileops::spawn(FileOp::Compress { keys, out, format: wex_archive::NewFormat::Zip }, hwnd, hwnd, Ui::Quiet);
            }
            Target::Convert | Target::Resize => {
                let resize = t == Target::Resize;
                let pics: Vec<String> = keys.into_iter().filter(|k| hub::is_picture(k)).collect();
                let to = self.controller.0 as isize;
                self.hub_banner(symbols::TRANSFORM, if resize { tr("Resizing\u{2026}") } else { tr("Converting\u{2026}") }.into());
                log::spawn("island-pictures", move || {
                    let (mut made, mut failed) = (Vec::new(), 0);
                    for p in &pics {
                        let (percent, format) = if resize {
                            (50, Format::Keep)
                        } else if p.to_ascii_lowercase().ends_with(".png") {
                            (100, Format::Jpeg)
                        } else {
                            (100, Format::Png)
                        };
                        match filework::scale_picture(p, percent, format) {
                            Ok(Some(out)) => made.push(out.to_string_lossy().into_owned()),
                            Ok(None) => {}
                            Err(e) => {
                                log::warn(&format!("island drop: {p}: {e}"));
                                failed += 1;
                            }
                        }
                    }
                    post(HWND(to as *mut _), DropMsg::Pictures(made, failed, resize));
                });
            }
            Target::PathMove | Target::Tools | Target::Back => {}
        }
    }

    /// Where target `i` is on screen, as last painted (self-test).
    pub fn hub_drop_point(&self, i: usize) -> Option<POINT> {
        let w = self.island.win.as_ref()?;
        let r = self.island.drop.rects.get(i)?;
        Some(POINT { x: w.win.left + ((r.x + r.w / 2.0) * w.scale) as i32, y: w.win.top + ((r.y + r.h / 2.0) * w.scale) as i32 })
    }

    pub fn hub_move(&mut self, keys: Vec<String>, dest: String) {
        let Some(hwnd) = self.island_hwnd() else { return };
        self.island.drop.moving.push(dest.clone());
        fileops::spawn(FileOp::Move { keys, dest }, hwnd, hwnd, Ui::Normal);
    }

    /// A move, zip or other file operation from a drop finished.
    pub fn hub_fileop_done(&mut self, done: FileOpDone) {
        log::info(&format!(
            "island drop: {} {} in {:.0} ms{}",
            done.op.name(),
            if done.ok { "done" } else { "failed" },
            done.ms,
            done.error.as_deref().map(|e| format!(": {e}")).unwrap_or_default()
        ));
        match &done.op {
            FileOp::Move { dest, keys } => {
                self.island.drop.moving.retain(|d| d != dest);
                if done.ok {
                    let dest = dest.clone();
                    self.hub_remember(&dest);
                    let text = tr_fmt("Moved {n} to {folder}", &[("n", &keys.len()), ("folder", &leaf(&dest))]);
                    self.hub_banner(symbols::DRIVE_FILE_MOVE, text);
                } else {
                    self.hub_banner(symbols::ERROR, tr("Couldn't move them").into());
                }
            }
            FileOp::Compress { out, .. } => {
                if done.ok {
                    let text = tr_fmt("Zipped to {name}", &[("name", &leaf(out))]);
                    self.hub_banner(symbols::FOLDER_ZIP, text);
                } else {
                    self.hub_banner(symbols::ERROR, tr("Couldn't zip them").into());
                }
            }
            _ => {}
        }
    }

    pub fn hub_drop_message(&mut self, m: DropMsg) {
        match m {
            DropMsg::MoveTo(keys, Some(dest)) => self.hub_move(keys, dest),
            DropMsg::MoveTo(_, None) => log::info("island drop: move cancelled"),
            DropMsg::Share(data) => self.hub_show_share(*data),
            DropMsg::Shared(app) => {
                let text = if app.is_empty() { tr("Shared").to_owned() } else { tr_fmt("Shared with {app}", &[("app", &app)]) };
                self.hub_banner(symbols::SHARE, text);
            }
            DropMsg::Pictures(made, failed, resize) => {
                let n = made.len();
                let text = match (n, failed, resize) {
                    (0, _, _) => tr("Nothing was changed").to_owned(),
                    (n, 0, true) => tr_fmt("Resized {n} to half", &[("n", &n)]),
                    (n, 0, false) => tr_fmt("Converted {n}", &[("n", &n)]),
                    (n, f, _) => tr_fmt("{n} done, {f} failed", &[("n", &n), ("f", &f)]),
                };
                self.hub_banner(symbols::TRANSFORM, text);
            }
        }
    }

    // ---- sharing ----

    /// Ready what is dropped for the share sheet (files are found off the
    /// UI thread), then show it.
    fn hub_share(&mut self, d: Dropped) {
        let to = self.controller.0 as isize;
        let (mut paths, text, url) = (d.paths.clone(), d.text.clone(), d.url.as_ref().map(|u| u.0.clone()));
        if let Some((bytes, ext)) = &d.picture {
            let dir = std::env::temp_dir().join("wexplorer-share");
            let _ = std::fs::create_dir_all(&dir);
            let f = dir.join(format!("Picture.{ext}"));
            if std::fs::write(&f, bytes).is_ok() {
                paths.push((f.to_string_lossy().into_owned(), false));
            }
        }
        let title = match (paths.len(), &text, &url) {
            (1, _, _) => leaf(&paths[0].0),
            (n, _, _) if n > 1 => tr_fmt("{n} items", &[("n", &n)]),
            (_, _, Some(u)) => u.clone(),
            _ => tr("Text").to_owned(),
        };
        log::spawn("island-share", move || {
            let mut items = Vec::new();
            for (p, dir) in &paths {
                let h = HSTRING::from(p.as_str());
                let item: WinResult<IStorageItem> = if *dir {
                    StorageFolder::GetFolderFromPathAsync(&h).and_then(|op| op.join()).and_then(|f| f.cast())
                } else {
                    StorageFile::GetFileFromPathAsync(&h).and_then(|op| op.join()).and_then(|f| f.cast())
                };
                match item.and_then(|i| windows::core::AgileReference::new(&i)) {
                    Ok(a) => items.push(a),
                    Err(e) => log::warn(&format!("share: {p}: {e}")),
                }
            }
            post(HWND(to as *mut _), DropMsg::Share(Box::new(ShareData { title, items, text, url })));
        });
    }

    fn hub_show_share(&mut self, data: ShareData) {
        let Some(hwnd) = self.island_hwnd() else { return };
        let to = self.controller.0 as isize;
        let shown = (|| -> WinResult<()> {
            let interop = windows::core::factory::<DataTransferManager, IDataTransferManagerInterop>()?;
            let dtm: DataTransferManager = unsafe { interop.GetForWindow(hwnd)? };
            if let Some((old, a, b)) = self.island.drop.share.take() {
                let _ = old.RemoveDataRequested(a);
                let _ = old.RemoveTargetApplicationChosen(b);
            }
            let data = Arc::new(data);
            let asked = dtm.DataRequested(&TypedEventHandler::new(move |_, args: Ref<DataRequestedEventArgs>| {
                let Some(args) = args.as_ref() else { return Ok(()) };
                let pkg = args.Request()?.Data()?;
                pkg.Properties()?.SetTitle(&HSTRING::from(data.title.as_str()))?;
                if !data.items.is_empty() {
                    let items: Vec<Option<IStorageItem>> = data.items.iter().filter_map(|a| a.resolve().ok()).map(Some).collect();
                    pkg.SetStorageItemsReadOnly(&IIterable::<IStorageItem>::from_marshaled(items)?)?;
                }
                if let Some(t) = &data.text {
                    pkg.SetText(&HSTRING::from(t.as_str()))?;
                }
                if let Some(u) = &data.url {
                    if let Ok(uri) = Uri::CreateUri(&HSTRING::from(u.as_str())) {
                        pkg.SetWebLink(&uri)?;
                    }
                }
                Ok(())
            }))?;
            let chosen = dtm.TargetApplicationChosen(&TypedEventHandler::new(move |_, args: Ref<TargetApplicationChosenEventArgs>| {
                let app = args.as_ref().and_then(|a| a.ApplicationName().ok()).map(|h| h.to_string_lossy()).unwrap_or_default();
                post(HWND(to as *mut _), DropMsg::Shared(app));
                Ok(())
            }))?;
            self.island.drop.share = Some((dtm, asked, chosen));
            super::startmenu::force_foreground(hwnd);
            unsafe { interop.ShowShareUIForWindow(hwnd) }
        })();
        if let Err(e) = shown {
            log::warn(&format!("share: {e}"));
            self.hub_banner(symbols::ERROR, tr("Sharing isn't available").into());
        }
    }

    /// Whether the share sheet can be reached from the island (self-test).
    pub fn hub_share_ready(&self) -> bool {
        let Some(hwnd) = self.island_hwnd() else { return false };
        windows::core::factory::<DataTransferManager, IDataTransferManagerInterop>()
            .and_then(|i| unsafe { i.GetForWindow::<DataTransferManager>(hwnd) })
            .is_ok()
    }
}
