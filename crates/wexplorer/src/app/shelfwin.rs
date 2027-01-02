//! The drop shelf (M22): a glass panel at the screen's right edge where
//! files, text, links and pictures are parked while you go and find where
//! they belong. It slides out when the pointer shakes or reaches the edge
//! while dragging, from Win+Shift+D, the palette or its taskbar button.
//! Between uses it hides; its taskbar button shows how many things it
//! holds.
//!
//! Files and folders stay where they are (the shelf points to them), so
//! dragging one out moves or copies it like any drag; something dropped
//! elsewhere leaves the shelf. Text, links and pictures are kept as small
//! files in the shelf's own folder.

use std::collections::HashMap;
use std::path::PathBuf;
use std::time::Instant;

use windows::core::{implement, Ref, Result as WinResult, PCWSTR};
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, POINTL, WPARAM};
use windows::Win32::Graphics::Direct2D::ID2D1Bitmap1;
use windows::Win32::System::Com::{CoCreateInstance, IDataObject, CLSCTX_INPROC_SERVER, DVASPECT_CONTENT, FORMATETC, TYMED_HGLOBAL};
use windows::Win32::System::DataExchange::RegisterClipboardFormatW;
use windows::Win32::System::Memory::{GlobalLock, GlobalSize, GlobalUnlock};
use windows::Win32::System::Ole::*;
use windows::Win32::System::SystemServices::MODIFIERKEYS_FLAGS;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetAsyncKeyState, ReleaseCapture, SetCapture, TrackMouseEvent, TME_LEAVE, TRACKMOUSEEVENT, VK_LBUTTON,
};
use windows::Win32::UI::Shell::{CLSID_DragDropHelper, DragQueryFileW, IDropTargetHelper, HDROP};
use windows::Win32::UI::WindowsAndMessaging::*;

use wex_core::geom::PxRect;
use wex_core::i18n::{tr, tr_fmt};
use wex_core::shelf::{self, ItemKind, Shelf};
use wex_core::{symbols, Point, Rect};
use wex_win::calm::{self, Kind as Btn, State};
use wex_win::gfx::{Align, Surface, Weight};
use wex_win::util::{x_of, y_of};
use wex_win::window::{self, CreateSpec};

use super::shell::{self, with_shell, Shell, CLASS_SHELF};
use super::{log, mat};

/// Folds or closes the shelf once a drag is over or the pointer has gone.
pub const TIMER_SHELF: usize = 43;
const MENU_OPEN: u32 = 9600;
const MENU_REVEAL: u32 = 9601;
const MENU_REMOVE: u32 = 9602;
/// How far the pointer moves before a press on an item is a drag.
const DRAG_START: f32 = 6.0;
/// The pointer gone this long puts the shelf away.
const FOLD_MS: u128 = 900;

/// How the shelf was opened.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Opened {
    /// A shake or the screen edge during a drag: it goes again if nothing lands.
    Drag,
    /// The hotkey, the palette, the taskbar button.
    Asked,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Part {
    Close,
    Row(usize),
    Remove(usize),
    All,
    Clear,
}

pub struct ShelfWin {
    pub hwnd: HWND,
    surface: Surface,
    opened: Opened,
    since: Instant,
    /// A drag is over the shelf.
    pub drag_over: bool,
    /// Something landed since it opened.
    dropped: bool,
    /// The pointer was over the shelf (and when it left).
    entered: bool,
    left_at: Option<Instant>,
    hover: Option<Part>,
    press: Option<(Part, Point)>,
    scroll: f32,
    icons: HashMap<u64, Option<ID2D1Bitmap1>>,
    /// The monitor's work area (pixels) and scale.
    work: PxRect,
    scale: f32,
}

/// What a drop brought.
#[derive(Debug, Clone, Default)]
pub struct Dropped {
    pub paths: Vec<(String, bool)>,
    pub text: Option<String>,
    pub url: Option<(String, String)>,
    /// A picture: its bytes and extension ("png" or "bmp").
    pub picture: Option<(Vec<u8>, &'static str)>,
}

impl Dropped {
    pub fn is_empty(&self) -> bool {
        self.paths.is_empty() && self.text.is_none() && self.url.is_none() && self.picture.is_none()
    }
}

// ---- Reading what is dropped ----

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(Some(0)).collect()
}

fn format_id(name: &str) -> u16 {
    let n = wide(name);
    unsafe { RegisterClipboardFormatW(PCWSTR(n.as_ptr())) as u16 }
}

fn fmt(cf: u16) -> FORMATETC {
    FORMATETC { cfFormat: cf, ptd: std::ptr::null_mut(), dwAspect: DVASPECT_CONTENT.0, lindex: -1, tymed: TYMED_HGLOBAL.0 as u32 }
}

const CF_HDROP: u16 = 15;
const CF_UNICODETEXT: u16 = 13;
const CF_DIB: u16 = 8;

pub(super) fn has(data: &IDataObject, cf: u16) -> bool {
    unsafe { data.QueryGetData(&fmt(cf)) }.is_ok()
}

/// The bytes of one format.
fn bytes(data: &IDataObject, cf: u16) -> Option<Vec<u8>> {
    unsafe {
        let mut medium = data.GetData(&fmt(cf)).ok()?;
        let h = medium.u.hGlobal;
        let p = GlobalLock(h) as *const u8;
        let out = if p.is_null() { None } else { Some(std::slice::from_raw_parts(p, GlobalSize(h)).to_vec()) };
        let _ = GlobalUnlock(h);
        ReleaseStgMedium(&mut medium);
        out
    }
}

fn wide_text(b: &[u8]) -> String {
    let w: Vec<u16> = b.chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).collect();
    let n = w.iter().position(|&c| c == 0).unwrap_or(w.len());
    String::from_utf16_lossy(&w[..n])
}

fn dropped_paths(data: &IDataObject) -> Vec<(String, bool)> {
    let mut out = Vec::new();
    unsafe {
        let Ok(mut medium) = data.GetData(&fmt(CF_HDROP)) else { return out };
        let drop = HDROP(medium.u.hGlobal.0);
        for i in 0..DragQueryFileW(drop, u32::MAX, None) {
            let n = DragQueryFileW(drop, i, None) as usize;
            let mut buf = vec![0u16; n + 1];
            let got = DragQueryFileW(drop, i, Some(&mut buf)) as usize;
            let p = String::from_utf16_lossy(&buf[..got]);
            let dir = std::path::Path::new(&p).is_dir();
            out.push((p, dir));
        }
        ReleaseStgMedium(&mut medium);
    }
    out
}

/// Everything the shelf can keep from a drop.
pub fn read_drop(data: &IDataObject) -> Dropped {
    let mut d = Dropped::default();
    if has(data, CF_HDROP) {
        d.paths = dropped_paths(data);
        if !d.paths.is_empty() {
            return d;
        }
    }
    let url_cf = format_id("UniformResourceLocatorW");
    let text = bytes(data, CF_UNICODETEXT).map(|b| wide_text(&b)).filter(|t| !t.trim().is_empty());
    if let Some(url) = bytes(data, url_cf).map(|b| wide_text(&b)).filter(|u| !u.trim().is_empty()) {
        let title = text.clone().filter(|t| t.trim() != url.trim()).unwrap_or_default();
        d.url = Some((url.trim().to_owned(), title));
        return d;
    }
    if let Some(t) = text {
        match shelf::as_url(&t) {
            Some(u) => d.url = Some((u, String::new())),
            None => d.text = Some(t),
        }
        return d;
    }
    if let Some(png) = bytes(data, format_id("PNG")) {
        d.picture = Some((png, "png"));
    } else if let Some(dib) = bytes(data, CF_DIB) {
        d.picture = bmp_from_dib(&dib).map(|b| (b, "bmp"));
    }
    d
}

/// A .bmp file from a packed DIB (the header Windows leaves off).
fn bmp_from_dib(dib: &[u8]) -> Option<Vec<u8>> {
    if dib.len() < 40 {
        return None;
    }
    let header = u32::from_le_bytes(dib[0..4].try_into().ok()?);
    let bits = u16::from_le_bytes(dib[14..16].try_into().ok()?) as u32;
    let compression = u32::from_le_bytes(dib[16..20].try_into().ok()?);
    let used = u32::from_le_bytes(dib[32..36].try_into().ok()?);
    let colors = if used > 0 {
        used
    } else if bits <= 8 {
        1 << bits
    } else {
        0
    };
    let masks = if compression == 3 && header == 40 { 12 } else { 0 };
    let off = 14 + header + masks + colors * 4;
    let mut out = Vec::with_capacity(14 + dib.len());
    out.extend_from_slice(b"BM");
    out.extend_from_slice(&((14 + dib.len()) as u32).to_le_bytes());
    out.extend_from_slice(&[0; 4]);
    out.extend_from_slice(&off.to_le_bytes());
    out.extend_from_slice(dib);
    Some(out)
}

/// What a drop of this would do: files are only pointed to (link, so the
/// source keeps them), the rest is copied.
pub(super) fn effect_for(data: &IDataObject, allowed: DROPEFFECT) -> DROPEFFECT {
    let pick = |want: DROPEFFECT| {
        if allowed.0 & want.0 != 0 {
            want
        } else if allowed.0 & DROPEFFECT_COPY.0 != 0 {
            DROPEFFECT_COPY
        } else {
            DROPEFFECT_NONE
        }
    };
    if has(data, CF_HDROP) {
        pick(DROPEFFECT_LINK)
    } else if has(data, CF_UNICODETEXT)
        || has(data, format_id("UniformResourceLocatorW"))
        || has(data, CF_DIB)
        || has(data, format_id("PNG"))
    {
        pick(DROPEFFECT_COPY)
    } else {
        DROPEFFECT_NONE
    }
}

// ---- The drop target ----

struct TargetInner {
    hwnd: HWND,
    data: std::cell::RefCell<Option<IDataObject>>,
    helper: Option<IDropTargetHelper>,
}

struct UiOnly(TargetInner);
// SAFETY: registered for a window of the UI thread, so OLE only calls it there.
unsafe impl Send for UiOnly {}
unsafe impl Sync for UiOnly {}

#[implement(IDropTarget)]
struct ShelfTarget(UiOnly);

fn pt(p: &POINTL) -> POINT {
    POINT { x: p.x, y: p.y }
}

/// Tell the shell a drag is over the shelf or has gone (now or, when the
/// shell is busy, right after).
fn drag_state(over: bool) {
    if with_shell(|sh| sh.shelf_drag(over)).is_none() {
        window::defer(move || {
            with_shell(|sh| sh.shelf_drag(over));
        });
    }
}

#[allow(non_snake_case)]
impl IDropTarget_Impl for ShelfTarget_Impl {
    fn DragEnter(&self, data: Ref<IDataObject>, _keys: MODIFIERKEYS_FLAGS, p: &POINTL, effect: *mut DROPEFFECT) -> WinResult<()> {
        let me = &self.0 .0;
        *me.data.borrow_mut() = data.as_ref().cloned();
        unsafe {
            *effect = data.as_ref().map(|d| effect_for(d, *effect)).unwrap_or(DROPEFFECT_NONE);
            if let (Some(h), Some(d)) = (&me.helper, data.as_ref()) {
                let _ = h.DragEnter(me.hwnd, d, &pt(p), *effect);
            }
        }
        drag_state(true);
        Ok(())
    }

    fn DragOver(&self, _keys: MODIFIERKEYS_FLAGS, p: &POINTL, effect: *mut DROPEFFECT) -> WinResult<()> {
        let me = &self.0 .0;
        unsafe {
            *effect = me.data.borrow().as_ref().map(|d| effect_for(d, *effect)).unwrap_or(DROPEFFECT_NONE);
            if let Some(h) = &me.helper {
                let _ = h.DragOver(&pt(p), *effect);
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
        drag_state(false);
        Ok(())
    }

    fn Drop(&self, data: Ref<IDataObject>, _keys: MODIFIERKEYS_FLAGS, p: &POINTL, effect: *mut DROPEFFECT) -> WinResult<()> {
        let me = &self.0 .0;
        *me.data.borrow_mut() = None;
        let Some(d) = data.as_ref() else { return Ok(()) };
        unsafe {
            *effect = effect_for(d, *effect);
            if let Some(h) = &me.helper {
                let _ = h.Drop(d, &pt(p), *effect);
            }
        }
        let got = read_drop(d);
        log::info(&format!(
            "shelf drop: {} paths, text {}, link {}, picture {}",
            got.paths.len(),
            got.text.is_some(),
            got.url.is_some(),
            got.picture.is_some()
        ));
        window::defer(move || {
            with_shell(|sh| {
                sh.shelf_drag(false);
                sh.shelf_take(got);
            });
        });
        Ok(())
    }
}

fn register_target(hwnd: HWND) {
    let helper = unsafe { CoCreateInstance(&CLSID_DragDropHelper, None, CLSCTX_INPROC_SERVER) }.ok();
    let target: IDropTarget = ShelfTarget(UiOnly(TargetInner { hwnd, data: std::cell::RefCell::new(None), helper })).into();
    if let Err(e) = unsafe { RegisterDragDrop(hwnd, &target) } {
        log::warn(&format!("shelf: drops unavailable: {e}"));
    }
}

fn now() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0)
}

impl ShelfWin {
    fn work_dips(&self) -> Rect {
        let s = self.scale;
        Rect::new(self.work.left as f32 / s, self.work.top as f32 / s, self.work.width() as f32 / s, self.work.height() as f32 / s)
    }

    fn layout(&self, n: usize) -> shelf::Layout {
        shelf::layout(self.work_dips(), n, false)
    }

    /// The window's rect (pixels) for `n` items.
    fn rect_for(&self, n: usize) -> PxRect {
        let s = self.scale;
        let r = self.layout(n).rect;
        PxRect::new((r.x * s).round() as i32, (r.y * s).round() as i32, (r.right() * s).round() as i32, (r.bottom() * s).round() as i32)
    }

    fn hit(&self, p: Point, n: usize) -> Option<Part> {
        let l = self.layout(n);
        if l.close.contains(p) {
            return Some(Part::Close);
        }
        if n > 0 && l.all.contains(p) {
            return Some(Part::All);
        }
        if n > 0 && l.clear.contains(p) {
            return Some(Part::Clear);
        }
        if l.list.contains(p) {
            let y = p.y - l.list.y + self.scroll;
            for (i, r) in l.rows.iter().enumerate() {
                if y >= r.y && y < r.bottom() {
                    let x = Rect::new(l.list.x + r.right() - 36.0, l.list.y + r.y - self.scroll + (r.h - 28.0) / 2.0, 28.0, 28.0);
                    return Some(if x.contains(p) { Part::Remove(i) } else { Part::Row(i) });
                }
            }
        }
        None
    }
}

fn kind_symbol(k: ItemKind) -> char {
    match k {
        ItemKind::File => symbols::DESCRIPTION,
        ItemKind::Folder => symbols::FOLDER,
        ItemKind::Text => symbols::EDIT_NOTE,
        ItemKind::Link => symbols::LINK,
        ItemKind::Picture => symbols::IMAGE,
    }
}

fn kind_word(k: ItemKind) -> &'static str {
    match k {
        ItemKind::File => tr("File"),
        ItemKind::Folder => tr("Folder"),
        ItemKind::Text => tr("Text"),
        ItemKind::Link => tr("Link"),
        ItemKind::Picture => tr("Picture"),
    }
}

impl Shell {
    fn shelf_file(&self) -> PathBuf {
        match &self.opts.selftest {
            Some(dir) => dir.join("shelf.toml"),
            None => super::paths::state_dir().join("shelf.toml"),
        }
    }

    /// Where text, links and pictures are kept.
    pub fn shelf_dir(&self) -> PathBuf {
        match &self.opts.selftest {
            Some(dir) => dir.join("Shelf"),
            None => super::paths::state_dir().join("Shelf"),
        }
    }

    /// What the shelf holds (read from disk the first time; gone files dropped).
    pub fn shelf_items(&mut self) -> &mut Shelf {
        if self.shelf_model.is_none() {
            let mut s = Shelf::parse(&std::fs::read_to_string(self.shelf_file()).unwrap_or_default());
            s.prune(|p| std::path::Path::new(p).exists());
            self.shelf_model = Some(s);
        }
        self.shelf_model.get_or_insert_with(Shelf::default)
    }

    fn shelf_save(&mut self) {
        let text = self.shelf_items().to_toml();
        let file = self.shelf_file();
        if let Some(d) = file.parent() {
            let _ = std::fs::create_dir_all(d);
        }
        if let Err(e) = std::fs::write(&file, text) {
            log::warn(&format!("shelf: cannot save {}: {e}", file.display()));
        }
        self.taskbar.invalidate();
    }

    fn shelf_delete_kept(&self, files: Vec<String>) {
        let dir = self.shelf_dir();
        for f in files {
            // Only ever the shelf's own copies.
            if std::path::Path::new(&f).starts_with(&dir) {
                let _ = std::fs::remove_file(&f);
            }
        }
    }

    pub fn shelf_count(&mut self) -> usize {
        self.shelf_items().items.len()
    }

    /// Open the shelf on the monitor at `at` (or the primary).
    pub fn open_shelf(&mut self, opened: Opened, at: Option<(i32, i32)>) {
        if let Some(s) = &mut self.shelf {
            if opened == Opened::Asked {
                s.opened = Opened::Asked;
            }
            s.since = Instant::now();
            s.left_at = None;
            self.shelf_place();
            return;
        }
        let mon = match at {
            Some((x, y)) => window::monitor_info(unsafe {
                windows::Win32::Graphics::Gdi::MonitorFromPoint(POINT { x, y }, windows::Win32::Graphics::Gdi::MONITOR_DEFAULTTONEAREST)
            }),
            None => window::primary_monitor(),
        };
        let Some(mon) = mon else { return };
        let scale = mon.dpi as f32 / 96.0;
        let n = self.shelf_count();
        let r0 = shelf::layout(Rect::new(0.0, 0.0, 1000.0, 1000.0), n, false).rect;
        let rect = PxRect::new(0, 0, (r0.w * scale) as i32, (r0.h * scale) as i32);
        let hwnd = match window::create_window(&CreateSpec {
            class: CLASS_SHELF,
            title: tr("Drop shelf"),
            style: WS_POPUP,
            ex_style: WS_EX_TOOLWINDOW | WS_EX_TOPMOST | WS_EX_NOACTIVATE | WS_EX_NOREDIRECTIONBITMAP,
            rect,
            owner: None,
        }) {
            Ok(h) => h,
            Err(e) => return log::error(&format!("shelf window: {e}")),
        };
        let surface = match Surface::new(&self.gfx, hwnd, rect.width().max(1) as u32, rect.height().max(1) as u32, mon.dpi) {
            Ok(mut s) => {
                s.set_label("shelf");
                s
            }
            Err(e) => {
                log::error(&format!("shelf surface: {e}"));
                unsafe {
                    let _ = DestroyWindow(hwnd);
                }
                return;
            }
        };
        wex_win::backdrop::round_corners(hwnd, false);
        wex_win::backdrop::apply(hwnd, self.cfg.taskbar.backdrop, self.cfg.theme.menu_background, self.cfg.theme.tokens.dark);
        register_target(hwnd);
        self.shelf = Some(ShelfWin {
            hwnd,
            surface,
            opened,
            since: Instant::now(),
            drag_over: false,
            dropped: false,
            entered: false,
            left_at: None,
            hover: None,
            press: None,
            scroll: 0.0,
            icons: HashMap::new(),
            work: mon.work,
            scale,
        });
        self.shelf_place();
        unsafe {
            let _ = ShowWindow(hwnd, SW_SHOWNOACTIVATE);
            SetTimer(Some(hwnd), TIMER_SHELF, 200, None);
        }
        log::info(&format!("shelf opened ({opened:?}), {n} items"));
    }

    /// Open it, or put it away when it is out (the hotkey and the button).
    pub fn toggle_shelf(&mut self) {
        match &self.shelf {
            Some(_) => self.close_shelf(),
            None => self.open_shelf(Opened::Asked, None),
        }
    }

    /// Size and place the window for what it holds and whether it is out.
    fn shelf_place(&mut self) {
        let n = self.shelf_count();
        let dpi = self.shelf.as_ref().map(|s| (s.scale * 96.0).round() as u32).unwrap_or(96);
        let Some(s) = &mut self.shelf else { return };
        let r = s.rect_for(n);
        let max = shelf::max_scroll(&s.layout(n));
        s.scroll = s.scroll.min(max);
        if let Err(e) = s.surface.resize(r.width().max(1) as u32, r.height().max(1) as u32, dpi) {
            log::warn(&format!("shelf resize: {e}"));
        }
        unsafe {
            let _ = SetWindowPos(s.hwnd, Some(HWND_TOPMOST), r.left, r.top, r.width(), r.height(), SWP_NOACTIVATE);
        }
        self.paint_shelf();
    }

    pub fn close_shelf(&mut self) {
        let Some(s) = self.shelf.take() else { return };
        unsafe {
            let _ = KillTimer(Some(s.hwnd), TIMER_SHELF);
            let _ = RevokeDragDrop(s.hwnd);
            let _ = DestroyWindow(s.hwnd);
        }
    }

    /// A shake or the screen edge while dragging (from the mouse hook).
    pub fn shelf_triggered(&mut self, how: usize, at: (i32, i32)) {
        let t = &self.cfg.tools;
        let wanted = match how {
            1 => t.shelf_shake,
            2 => t.shelf_edge,
            _ => false,
        };
        if !wanted || in_move_size() {
            return;
        }
        if self.shelf.is_some() {
            return;
        }
        log::info(&format!("shelf: {} while dragging", if how == 1 { "shake" } else { "edge" }));
        self.open_shelf(Opened::Drag, Some(at));
    }

    /// A drag came over the shelf (or went).
    pub fn shelf_drag(&mut self, over: bool) {
        let Some(s) = &mut self.shelf else { return };
        s.drag_over = over;
        if over {
            s.entered = true;
            s.left_at = None;
        } else {
            s.left_at = Some(Instant::now());
        }
        shell::invalidate(s.hwnd);
    }

    /// Keep what was dropped.
    pub fn shelf_take(&mut self, d: Dropped) {
        self.shelf_keep(d, true);
    }

    /// Keep what was dropped; with `show`, the shelf opens to show it.
    pub fn shelf_keep(&mut self, d: Dropped, show: bool) {
        if d.is_empty() {
            return;
        }
        let t = now();
        let dir = self.shelf_dir();
        let taken: Vec<String> =
            std::fs::read_dir(&dir).into_iter().flatten().flatten().map(|e| e.file_name().to_string_lossy().into_owned()).collect();
        let write = |name: String, bytes: &[u8]| -> Option<String> {
            let _ = std::fs::create_dir_all(&dir);
            let path = dir.join(shelf::unique_name(&name, &taken));
            match std::fs::write(&path, bytes) {
                Ok(()) => Some(path.to_string_lossy().into_owned()),
                Err(e) => {
                    log::warn(&format!("shelf: cannot keep {}: {e}", path.display()));
                    None
                }
            }
        };
        let mut gone = Vec::new();
        if !d.paths.is_empty() {
            gone.extend(self.shelf_items().add_paths(&d.paths, t));
        }
        if let Some(text) = d.text {
            if let Some(p) = write(shelf::text_file_name(&text), text.replace("\r\n", "\n").replace('\n', "\r\n").as_bytes()) {
                gone.extend(self.shelf_items().add_kept(ItemKind::Text, p, shelf::text_label(&text), String::new(), t));
            }
        }
        if let Some((url, title)) = d.url {
            if let Some(p) = write(shelf::link_file_name(&url, &title), shelf::link_file(&url).as_bytes()) {
                gone.extend(self.shelf_items().add_kept(ItemKind::Link, p, shelf::link_label(&url, &title), url, t));
            }
        }
        if let Some((bytes, ext)) = d.picture {
            let st = unsafe { windows::Win32::System::SystemInformation::GetLocalTime() };
            let name =
                format!("Picture {:04}-{:02}-{:02} {:02}{:02}{:02}.{ext}", st.wYear, st.wMonth, st.wDay, st.wHour, st.wMinute, st.wSecond);
            if let Some(p) = write(name.clone(), &bytes) {
                gone.extend(self.shelf_items().add_kept(ItemKind::Picture, p, name, String::new(), t));
            }
        }
        self.shelf_delete_kept(gone);
        self.shelf_save();
        if !show {
            if self.shelf.is_some() {
                self.shelf_place();
            }
            return;
        }
        if self.shelf.is_none() {
            self.open_shelf(Opened::Asked, None);
        }
        if let Some(s) = &mut self.shelf {
            s.dropped = true;
            // Show the newest at the bottom.
            s.scroll = f32::MAX;
        }
        self.shelf_place();
    }

    /// Take items off the shelf.
    pub fn shelf_remove(&mut self, ids: &[u64]) {
        let gone = self.shelf_items().remove(ids);
        self.shelf_delete_kept(gone);
        if let Some(s) = &mut self.shelf {
            s.icons.retain(|k, _| !ids.contains(k));
        }
        self.shelf_save();
        if self.shelf_count() == 0 {
            if let Some(s) = &mut self.shelf {
                s.opened = Opened::Asked;
            }
        }
        self.shelf_place();
    }

    pub fn shelf_clear(&mut self) {
        let ids: Vec<u64> = self.shelf_items().items.iter().map(|i| i.id).collect();
        self.shelf_remove(&ids);
    }

    /// Files moved by Files: the shelf follows them.
    pub fn shelf_renamed(&mut self, from: &str, to: &str) {
        if self.shelf_items().renamed(from, to) {
            self.shelf_save();
            if let Some(s) = &self.shelf {
                shell::invalidate(s.hwnd);
            }
        }
    }

    /// Drag items out (`ids`); dropped somewhere, they leave the shelf.
    fn shelf_drag_out(&mut self, ids: Vec<u64>, at: Point) {
        let Some(hwnd) = self.shelf.as_ref().map(|s| s.hwnd) else { return };
        let paths: Vec<String> = ids.iter().filter_map(|id| self.shelf_items().find(*id).map(|i| i.path.clone())).collect();
        unsafe {
            let _ = ReleaseCapture();
        }
        super::dragdrop::begin_drag_then(hwnd, paths, at, move |sh, effect| {
            // A link leaves the file where it is: keep the item.
            if effect != 0 && effect & DROPEFFECT_LINK.0 == 0 {
                let moved = effect & DROPEFFECT_MOVE.0 != 0;
                // Moved kept copies are gone already; only drop the items.
                if moved {
                    sh.shelf_items().items.retain(|i| !ids.contains(&i.id));
                    sh.shelf_save();
                    sh.shelf_place();
                } else {
                    sh.shelf_remove(&ids);
                }
            }
            let left = sh.shelf_items().prune(|p| std::path::Path::new(p).exists());
            if left {
                sh.shelf_save();
                sh.shelf_place();
            }
        });
    }

    fn shelf_click(&mut self, part: Part) {
        let ids: Vec<u64> = self.shelf_items().items.iter().map(|i| i.id).collect();
        match part {
            Part::Close => self.close_shelf(),
            Part::Clear => self.shelf_clear(),
            Part::Remove(i) => {
                if let Some(id) = ids.get(i) {
                    self.shelf_remove(&[*id]);
                }
            }
            Part::Row(i) => {
                if let Some(p) = ids.get(i).and_then(|id| self.shelf_items().find(*id)).map(|it| it.path.clone()) {
                    self.open_path(&p);
                }
            }
            Part::All => {}
        }
    }

    fn open_shelf_menu(&mut self, id: u64, at: (i32, i32)) {
        use wex_core::menu::MenuItem;
        let items = vec![
            MenuItem::action(MENU_OPEN, tr("&Open")),
            MenuItem::action(MENU_REVEAL, tr("Show in &Files")),
            MenuItem::Separator,
            MenuItem::action(MENU_REMOVE, tr("&Take off the shelf")),
        ];
        self.show_menu(super::popup::Purpose::Shelf(id), items, at, super::popup::AnchorKind::AtPoint);
    }

    /// A choice from an item's menu.
    pub fn shelf_menu_command(&mut self, id: u64, cmd: u32) {
        let Some(path) = self.shelf_items().find(id).map(|i| i.path.clone()) else { return };
        match cmd {
            MENU_OPEN => self.open_path(&path),
            MENU_REVEAL => {
                let p = std::path::Path::new(&path);
                if let Some(dir) = p.parent() {
                    self.open_folder_window_selecting(&dir.to_string_lossy(), Some(path.clone()));
                }
            }
            MENU_REMOVE => self.shelf_remove(&[id]),
            _ => {}
        }
    }

    pub(super) fn open_path(&mut self, p: &str) {
        if std::path::Path::new(p).is_dir() {
            self.open_folder_window(p);
        } else {
            self.launch_simple(p, "", super::launch::Origin::Menu);
        }
    }

    pub fn paint_shelf(&mut self) {
        let items = self.shelf_items().items.clone();
        let theme = self.cfg.theme.clone();
        let t = &theme.tokens;
        let family = theme.font_family.clone();
        let gfx = self.gfx.clone();
        let Some(s) = &mut self.shelf else { return };
        let icon_px = (32.0 * s.scale).round() as u32;
        for it in &items {
            s.icons.entry(it.id).or_insert_with(|| wex_win::icons::file_icon(&gfx, &it.path, icon_px));
        }
        let (w, h) = s.surface.size_dip();
        let l = s.layout(items.len());
        let (hover, drag_over, scroll) = (s.hover, s.drag_over, s.scroll);
        let pressed = s.press.map(|(p, _)| p);
        let st = |part: Part| State::new(hover == Some(part), pressed == Some(part));
        let icons = &s.icons;
        let ink = t.m.on_surface;
        let ink2 = t.m.on_surface_variant;
        let result = s.surface.draw(|p| {
            p.clear(wex_core::Color::TRANSPARENT);
            p.glass(Rect::new(0.0, 0.0, w, h), wex_core::design::shape::SURFACE, theme.menu_background, t.rim, theme.menu_border, t.sheen);
            let head = Rect::new(l.title.x, l.title.y, 24.0, l.title.h);
            p.text(&symbols::SHELVES.to_string(), head, &calm::sym(18.0).align(Align::Center), ink);
            let title_r = Rect::new(l.title.x + 30.0, l.title.y, l.title.w - 30.0, l.title.h);
            p.text(tr("Shelf"), title_r, &mat::text(&family, wex_core::design::ty::BODY_LARGE, Weight::SemiBold), ink);
            if !items.is_empty() {
                let count = if items.len() == 1 { tr("1 item").to_owned() } else { tr_fmt("{n} items", &[("n", &items.len())]) };
                p.text(&count, title_r, &mat::text(&family, wex_core::design::ty::CAPTION, Weight::Normal).align(Align::Trailing), ink2);
            }
            calm::icon_button(p, l.close, symbols::CLOSE, 16.0, st(Part::Close), t, None);
            let list = l.list;
            if items.is_empty() {
                let r = list.inset(4.0, 6.0);
                let line = if drag_over { t.accent } else { ink2.with_alpha(0.5) };
                if drag_over {
                    p.fill_round(r, 12.0, t.accent.with_alpha(0.12));
                }
                p.stroke_round(r, 12.0, line, 1.5);
                p.text(
                    &symbols::MOVE_TO_INBOX.to_string(),
                    Rect::new(r.x, r.y + 22.0, r.w, 36.0),
                    &calm::sym(28.0).align(Align::Center),
                    line,
                );
                let words = tr("Drop files, text, links or pictures here");
                p.text(
                    words,
                    Rect::new(r.x + 16.0, r.y + 64.0, r.w - 32.0, 44.0),
                    &mat::text(&family, wex_core::design::ty::BODY, Weight::Normal).align(Align::Center),
                    ink2,
                );
            } else {
                p.push_clip(list);
                for (i, (it, row)) in items.iter().zip(&l.rows).enumerate() {
                    let r = Rect::new(list.x + row.x, list.y + row.y - scroll, row.w, row.h);
                    if r.bottom() < list.y || r.y > list.bottom() {
                        continue;
                    }
                    let part = Part::Row(i);
                    let rowhover = matches!(hover, Some(Part::Row(k) | Part::Remove(k)) if k == i);
                    calm::option_back(p, r, false, State::new(rowhover, pressed == Some(part)), t);
                    let ir = Rect::new(r.x + 8.0, r.y + (r.h - 32.0) / 2.0, 32.0, 32.0);
                    match icons.get(&it.id).cloned().flatten() {
                        Some(b) if it.kind != ItemKind::Text => p.icon(&b, ir, 1.0),
                        _ => calm::symbol_tile(p, ir, kind_symbol(it.kind), t),
                    }
                    let tx = ir.right() + 10.0;
                    let tw = r.right() - tx - if rowhover { 40.0 } else { 8.0 };
                    p.text(
                        &it.label,
                        Rect::new(tx, r.y + 5.0, tw, 20.0),
                        &mat::text(&family, wex_core::design::ty::BODY, Weight::Normal),
                        ink,
                    );
                    let sub =
                        if it.kind == ItemKind::Link { shelf::host_of(&it.url).unwrap_or_default() } else { kind_word(it.kind).to_owned() };
                    p.text(
                        &sub,
                        Rect::new(tx, r.y + 25.0, tw, 17.0),
                        &mat::text(&family, wex_core::design::ty::CAPTION, Weight::Normal),
                        ink2,
                    );
                    if rowhover {
                        let x = Rect::new(r.right() - 36.0, r.y + (r.h - 28.0) / 2.0, 28.0, 28.0);
                        calm::icon_button(p, x, symbols::CLOSE, 14.0, st(Part::Remove(i)), t, None);
                    }
                }
                p.pop_clip();
                if drag_over {
                    p.stroke_round(list.inset(1.0, 1.0), 10.0, t.accent, 1.5);
                }
                let max = (l.content_h - list.h).max(0.0);
                if max > 0.0 {
                    let track = list.inset(0.0, 4.0);
                    let bh = (track.h * list.h / l.content_h).max(24.0);
                    let by = track.y + (track.h - bh) * (scroll / max);
                    p.fill_round(Rect::new(w - 6.0, by, 3.0, bh), 1.5, ink2.with_alpha(0.5));
                }
                let font = calm::label(&family, 13.0);
                calm::button_with(p, l.all, symbols::DRAG_PAN, tr("Drag all"), &font, Btn::Secondary, st(Part::All), t);
                calm::button(p, l.clear, tr("Clear"), &font, Btn::Quiet, st(Part::Clear), t);
            }
        });
        if let Err(e) = result {
            self.render_failed("shelf", &e);
        }
    }

    pub fn shelf_message(&mut self, hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> Option<LRESULT> {
        if self.shelf.as_ref().map(|s| s.hwnd) != Some(hwnd) {
            return None;
        }
        let scale = self.shelf.as_ref().map(|s| s.surface.scale()).unwrap_or(1.0);
        let p = Point::new(x_of(lp) as f32 / scale, y_of(lp) as f32 / scale);
        let n = self.shelf_count();
        match msg {
            WM_PAINT => {
                shell::validate_paint(hwnd);
                self.paint_shelf();
                Some(LRESULT(0))
            }
            WM_ERASEBKGND => Some(LRESULT(1)),
            WM_MOUSEACTIVATE => Some(LRESULT(MA_NOACTIVATE as isize)),
            WM_TIMER if wp.0 == TIMER_SHELF => {
                self.shelf_tick();
                Some(LRESULT(0))
            }
            WM_MOUSEWHEEL => {
                let delta = ((wp.0 >> 16) & 0xFFFF) as u16 as i16 as f32;
                if let Some(s) = &mut self.shelf {
                    let max = shelf::max_scroll(&s.layout(n));
                    s.scroll = (s.scroll - delta / 120.0 * shelf::ROW * 1.5).clamp(0.0, max);
                    shell::invalidate(hwnd);
                }
                Some(LRESULT(0))
            }
            WM_MOUSEMOVE => {
                let mut drag = None;
                if let Some(s) = &mut self.shelf {
                    s.entered = true;
                    s.left_at = None;
                    let hover = s.hit(p, n);
                    if s.hover != hover {
                        s.hover = hover;
                        shell::invalidate(hwnd);
                    }
                    if let Some((part, at)) = s.press {
                        if (p.x - at.x).hypot(p.y - at.y) > DRAG_START {
                            match part {
                                Part::Row(i) => drag = Some((vec![i], at)),
                                Part::All => drag = Some(((0..n).collect(), at)),
                                _ => {}
                            }
                            if drag.is_some() {
                                s.press = None;
                            }
                        }
                    }
                    let mut tme = TRACKMOUSEEVENT {
                        cbSize: std::mem::size_of::<TRACKMOUSEEVENT>() as u32,
                        dwFlags: TME_LEAVE,
                        hwndTrack: hwnd,
                        dwHoverTime: 0,
                    };
                    unsafe {
                        let _ = TrackMouseEvent(&mut tme);
                    }
                }
                if let Some((rows, at)) = drag {
                    let ids: Vec<u64> = rows.iter().filter_map(|i| self.shelf_items().items.get(*i).map(|it| it.id)).collect();
                    self.shelf_drag_out(ids, at);
                }
                Some(LRESULT(0))
            }
            wex_win::util::WM_MOUSELEAVE => {
                if let Some(s) = &mut self.shelf {
                    s.hover = None;
                    s.left_at = Some(Instant::now());
                    shell::invalidate(hwnd);
                }
                Some(LRESULT(0))
            }
            WM_LBUTTONDOWN | WM_LBUTTONDBLCLK => {
                if let Some(s) = &mut self.shelf {
                    s.press = s.hit(p, n).map(|part| (part, p));
                    unsafe { SetCapture(hwnd) };
                    shell::invalidate(hwnd);
                }
                Some(LRESULT(0))
            }
            WM_LBUTTONUP => {
                unsafe {
                    let _ = ReleaseCapture();
                }
                let Some(s) = &mut self.shelf else { return Some(LRESULT(0)) };
                let pressed = s.press.take();
                let part = s.hit(p, n);
                shell::invalidate(hwnd);
                if let (Some((a, _)), Some(b)) = (pressed, part) {
                    if a == b {
                        self.shelf_click(b);
                    }
                }
                Some(LRESULT(0))
            }
            WM_RBUTTONUP => {
                if let Some(Part::Row(i) | Part::Remove(i)) = self.shelf.as_ref().and_then(|s| s.hit(p, n)) {
                    if let Some(id) = self.shelf_items().items.get(i).map(|it| it.id) {
                        self.open_shelf_menu(id, super::taskbar::cursor_pos());
                    }
                }
                Some(LRESULT(0))
            }
            _ => None,
        }
    }

    /// Every 200 ms: a drag that ended elsewhere puts away a shelf it
    /// opened; so does the pointer leaving one a drag opened. One opened on
    /// purpose stays until it is closed.
    fn shelf_tick(&mut self) {
        let button = unsafe { GetAsyncKeyState(VK_LBUTTON.0 as i32) } as u16 & 0x8000 != 0;
        let dragging = super::dragdrop::own_drag_active();
        let Some(s) = &self.shelf else { return };
        if s.drag_over || dragging || s.press.is_some() {
            return;
        }
        let by_drag_unused = s.opened == Opened::Drag && !s.dropped && !button && s.since.elapsed().as_millis() > 300;
        let gone = s.opened == Opened::Drag && s.entered && s.left_at.is_some_and(|t| t.elapsed().as_millis() > FOLD_MS) && !button;
        let pointer_out = !window::window_rect(s.hwnd).contains(super::taskbar::cursor_pos().0, super::taskbar::cursor_pos().1);
        if by_drag_unused || (gone && pointer_out) {
            self.close_shelf();
        }
    }

    pub fn shelf_a11y(&mut self) -> Option<wex_core::a11y::Tree> {
        use wex_core::a11y::{id, Node, Role, Tree};
        let items = self.shelf_items().items.clone();
        let s = self.shelf.as_ref()?;
        let origin = window::window_rect(s.hwnd);
        let px = |x: Rect| super::a11y::to_px(origin, s.scale, x);
        let mut tree = Tree::new(Role::Window, tr("Drop shelf"), origin);
        let l = s.layout(items.len());
        tree.add(0, Node::button(id(1, 0), tr("Put the shelf away"), px(l.close)));
        for (i, (it, row)) in items.iter().zip(&l.rows).enumerate() {
            let r = Rect::new(l.list.x + row.x, l.list.y + row.y - s.scroll, row.w, row.h);
            let n = Node::new(id(2, i), Role::ListItem, format!("{}, {}", it.label, kind_word(it.kind)), px(r));
            tree.add(0, n.with_help(tr("Enter opens it; drag it out to move or copy it")));
            tree.add(
                0,
                Node::button(id(3, i), format!("Take {} off the shelf", it.label), px(Rect::new(r.right() - 36.0, r.y + 10.0, 28.0, 28.0))),
            );
        }
        if !items.is_empty() {
            tree.add(0, Node::button(id(4, 0), tr("Drag all"), px(l.all)));
            tree.add(0, Node::button(id(5, 0), tr("Clear the shelf"), px(l.clear)));
        }
        Some(tree)
    }

    pub fn shelf_a11y_act(&mut self, node: u32, action: wex_core::a11y::Action) {
        use wex_core::a11y::{split_id, Action};
        if !matches!(action, Action::Invoke) {
            return;
        }
        match split_id(node) {
            (1, _) => self.shelf_click(Part::Close),
            (2, i) => self.shelf_click(Part::Row(i)),
            (3, i) => self.shelf_click(Part::Remove(i)),
            (5, _) => self.shelf_click(Part::Clear),
            _ => {}
        }
    }
}

/// Whether a window is being moved or sized (dragging a title bar to the
/// screen's edge snaps it; that is no reason for the shelf).
pub(super) fn in_move_size() -> bool {
    use windows::Win32::UI::WindowsAndMessaging::{GetGUIThreadInfo, GetWindowThreadProcessId, GUITHREADINFO, GUI_INMOVESIZE};
    unsafe {
        let fg = GetForegroundWindow();
        let thread = GetWindowThreadProcessId(fg, None);
        let mut gi = GUITHREADINFO { cbSize: std::mem::size_of::<GUITHREADINFO>() as u32, ..Default::default() };
        GetGUIThreadInfo(thread, &mut gi).is_ok() && gi.flags.0 & GUI_INMOVESIZE.0 != 0
    }
}
