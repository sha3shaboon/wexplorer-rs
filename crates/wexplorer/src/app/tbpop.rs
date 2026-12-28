//! The taskbar's pop-ups, rising from their button: a taskbar group's apps
//! with their open windows (its name renames in place), and a folder
//! stack's newest files as a glass grid of thumbnails, a scrolling list
//! past twenty. Files open on click and drag out to anywhere. They go on
//! Esc, a click elsewhere, or once something is chosen.

use std::collections::HashMap;
use std::os::windows::fs::MetadataExt;
use std::sync::{Arc, Mutex};
use std::time::{Instant, UNIX_EPOCH};
use wex_core::i18n::{tr, tr_fmt};

use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::Graphics::Direct2D::ID2D1Bitmap1;
use windows::Win32::Graphics::Imaging::{CLSID_WICImagingFactory, IWICImagingFactory};
use windows::Win32::System::Com::{
    CoCreateInstance, CoInitializeEx, CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED, COINIT_DISABLE_OLE1DDE,
};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    ReleaseCapture, SetCapture, SetFocus, TrackMouseEvent, TME_LEAVE, TRACKMOUSEEVENT, VIRTUAL_KEY, VK_ESCAPE,
};
use windows::Win32::UI::WindowsAndMessaging::*;

use wex_core::config::{PinKind, PinnedApp};
use wex_core::geom::PxRect;
use wex_core::taskbar::WindowId;
use wex_core::tbtools::{self, GroupLayout, StackEntry, StackLayout, StackView};
use wex_core::{symbols, Point, Rect};
use wex_win::calm::{self, Kind as Btn, State};
use wex_win::gfx::{Align, DecodedImage, Surface, TextStyle, Weight};
use wex_win::textbox::{TextBox, TextInput};
use wex_win::util::{loword, x_of, y_of};
use wex_win::window::{self, CreateSpec};

use super::launch::Origin;
use super::shell::{self, Shell, CLASS_TBPOP};
use super::{apps, log, mat};

/// Checks that the pop-up still has the foreground (else it closes).
pub const TIMER_TBPOP: usize = 34;
/// A stack's listing or pictures arrived (to the pop-up itself).
const WM_TBPOP_FEED: u32 = WM_APP + 0x7A;
/// How far the pointer moves before a press on a file is a drag.
const DRAG_START: f32 = 6.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Part {
    Title,
    Open,
    App(usize),
    Window(usize),
    Entry(usize),
}

/// What arrives from a stack's worker.
#[derive(Default)]
struct Feed {
    entries: Option<Result<Vec<StackEntry>, String>>,
    pics: Vec<(usize, u32, Vec<u8>)>,
}

enum Body {
    Group {
        apps: Vec<PinnedApp>,
        icons: Vec<Option<ID2D1Bitmap1>>,
        /// (app index, window, title), by app.
        windows: Vec<(usize, WindowId, String)>,
        layout: GroupLayout,
    },
    Stack {
        folder: String,
        entries: Option<Result<Vec<StackEntry>, String>>,
        pics: HashMap<usize, ID2D1Bitmap1>,
        layout: StackLayout,
    },
}

pub struct TbPop {
    pub hwnd: HWND,
    surface: Surface,
    /// The pinned entry it shows.
    pub pin: usize,
    name: String,
    body: Body,
    hover: Option<Part>,
    press: Option<(Part, Point)>,
    scroll: f32,
    rename: Option<TextBox>,
    opened: Instant,
    feed: Arc<Mutex<Feed>>,
    /// Where it rises from, in screen pixels.
    anchor: PxRect,
    max_h: f32,
}

impl TbPop {
    #[allow(dead_code)]
    fn size(&self) -> (f32, f32) {
        match &self.body {
            Body::Group { layout, .. } => (layout.w, layout.h),
            Body::Stack { layout, .. } => (layout.w, layout.h),
        }
    }

    fn hit(&self, p: Point) -> Option<Part> {
        match &self.body {
            Body::Group { layout, .. } => {
                if layout.title.contains(p) {
                    return Some(Part::Title);
                }
                if let Some(i) = layout.tiles.iter().position(|r| r.contains(p)) {
                    return Some(Part::App(i));
                }
                layout.windows.iter().position(|r| r.contains(p)).map(Part::Window)
            }
            Body::Stack { layout, entries, .. } => {
                if layout.open.contains(p) {
                    return Some(Part::Open);
                }
                let n = entries.as_ref().and_then(|e| e.as_ref().ok()).map_or(0, Vec::len);
                layout.hit(p, self.scroll).filter(|&i| i < n).map(Part::Entry)
            }
        }
    }
}

impl Shell {
    /// Toggle pinned entry `pin`'s pop-up (a group or a stack).
    pub fn toggle_pin_pop(&mut self, pin: usize, rename: bool) {
        if self.tbpop.as_ref().is_some_and(|p| p.pin == pin) && !rename {
            self.close_tbpop();
            return;
        }
        self.close_tbpop();
        let Some(entry) = self.cfg.taskbar.pinned.get(pin).cloned() else { return };
        let Some(button) = self.groups().iter().position(|g| g.pinned == Some(pin)) else { return };
        let Some(anchor) = self.button_rect(button) else { return };
        let Some(mon) = window::monitor_of_window(self.taskbar.hwnd) else { return };
        let scale = wex_win::gfx::ui_scale(mon.dpi);
        let max_h = (mon.work.height() as f32 / scale - 48.0).max(240.0);
        let feed = Arc::new(Mutex::new(Feed::default()));
        let body = match entry.kind() {
            PinKind::Group => {
                let (windows, apps_n) = self.group_windows(pin);
                let px = (40.0 * scale).round() as u32;
                let icons =
                    entry.group.iter().map(|a| wex_win::icons::file_icon(&self.gfx, a.icon.as_deref().unwrap_or(&a.command), px)).collect();
                Body::Group { layout: tbtools::group_layout(apps_n, windows.len()), apps: entry.group.clone(), icons, windows }
            }
            PinKind::Stack => {
                Body::Stack { folder: entry.command.clone(), entries: None, pics: HashMap::new(), layout: tbtools::stack_layout(0, max_h) }
            }
            PinKind::App => return,
        };
        let t0 = Instant::now();
        let mut pop_name = entry.name.clone();
        if pop_name.is_empty() {
            pop_name = tr("Group").into();
        }
        let (w, h) = match &body {
            Body::Group { layout, .. } => (layout.w, layout.h),
            Body::Stack { layout, .. } => (layout.w, layout.h.max(160.0)),
        };
        let rect = self.tbpop_rect(anchor, w, h, scale);
        let hwnd = match window::create_window(&CreateSpec {
            class: CLASS_TBPOP,
            title: if entry.kind() == PinKind::Stack { tr("Folder stack") } else { tr("Taskbar group") },
            style: WS_POPUP,
            ex_style: WS_EX_TOOLWINDOW | WS_EX_TOPMOST | WS_EX_NOREDIRECTIONBITMAP,
            rect,
            owner: None,
        }) {
            Ok(h) => h,
            Err(e) => return log::error(&format!("taskbar pop-up window: {e}")),
        };
        let surface = match Surface::new(&self.gfx, hwnd, rect.width() as u32, rect.height() as u32, mon.dpi) {
            Ok(mut s) => {
                s.set_label("taskbar_pop");
                s
            }
            Err(e) => {
                log::error(&format!("taskbar pop-up surface: {e}"));
                unsafe {
                    let _ = DestroyWindow(hwnd);
                }
                return;
            }
        };
        wex_win::backdrop::round_corners(hwnd, false);
        wex_win::backdrop::apply(hwnd, self.cfg.taskbar.backdrop, self.cfg.theme.menu_background, self.cfg.theme.tokens.dark);
        if let Body::Stack { folder, .. } = &body {
            start_stack(
                folder.clone(),
                (tbtools::tile_parts(Rect::new(0.0, 0.0, tbtools::TILE_W, tbtools::TILE_H)).0.w * scale).round() as u32,
                hwnd,
                feed.clone(),
            );
        }
        let mut pop = TbPop {
            hwnd,
            surface,
            pin,
            name: pop_name,
            body,
            hover: None,
            press: None,
            scroll: 0.0,
            rename: None,
            opened: Instant::now(),
            feed,
            anchor,
            max_h,
        };
        if rename && matches!(pop.body, Body::Group { .. }) {
            pop.rename = Some(rename_box(&pop.name, &self.cfg.theme.font_family));
        }
        self.tbpop = Some(pop);
        self.paint_tbpop();
        unsafe {
            let _ = ShowWindow(hwnd, SW_SHOW);
        }
        super::startmenu::force_foreground(hwnd);
        unsafe {
            let _ = SetFocus(Some(hwnd));
            SetTimer(Some(hwnd), TIMER_TBPOP, 250, None);
        }
        log::info(&format!(
            "taskbar pop-up for pinned entry {pin} ({:?}) opened in {:.1} ms",
            entry.kind(),
            t0.elapsed().as_secs_f64() * 1000.0
        ));
    }

    pub fn close_tbpop(&mut self) -> bool {
        let Some(p) = self.tbpop.take() else { return false };
        unsafe {
            let _ = KillTimer(Some(p.hwnd), TIMER_TBPOP);
            let _ = DestroyWindow(p.hwnd);
        }
        self.taskbar.invalidate();
        true
    }

    #[allow(dead_code)]
    pub fn tbpop_is_open(&self) -> bool {
        self.tbpop.is_some()
    }

    /// The pop-up's window rect for `w` x `h` DIPs rising from `anchor`.
    pub(super) fn tbpop_rect(&self, anchor: PxRect, w: f32, h: f32, scale: f32) -> PxRect {
        let work = window::monitor_of_window(self.taskbar.hwnd).map(|m| m.work).unwrap_or(self.taskbar.band);
        let px = |r: PxRect| Rect::new(r.left as f32, r.top as f32, r.width() as f32, r.height() as f32);
        let (pw, ph) = ((w * scale).round(), (h * scale).round());
        let o = tbtools::pop_origin(px(anchor), px(self.taskbar.rect), self.taskbar.edge, pw, ph, px(work), (10.0 * scale).round());
        PxRect::new(o.x as i32, o.y as i32, o.x as i32 + pw as i32, o.y as i32 + ph as i32)
    }

    /// A group's open windows as (app index, window, title), by app, and
    /// how many apps it has.
    fn group_windows(&self, pin: usize) -> (Vec<(usize, WindowId, String)>, usize) {
        let Some(entry) = self.cfg.taskbar.pinned.get(pin) else { return (Vec::new(), 0) };
        let keys: Vec<String> = entry.group.iter().map(apps::pinned_key).collect();
        let wins = self.groups().into_iter().find(|g| g.pinned == Some(pin)).map(|g| g.windows).unwrap_or_default();
        let mut out: Vec<(usize, WindowId, String)> = wins
            .iter()
            .filter_map(|w| {
                let item = self.model.get(*w)?;
                let app = keys.iter().position(|k| !k.is_empty() && *k == item.app).unwrap_or(0);
                Some((app, *w, item.title.clone()))
            })
            .collect();
        out.sort_by_key(|(a, _, _)| *a);
        (out, entry.group.len())
    }

    pub fn paint_tbpop(&mut self) {
        let theme = &self.cfg.theme;
        let t = &theme.tokens;
        let family = theme.font_family.clone();
        let model = &self.model;
        let Some(pop) = &mut self.tbpop else { return };
        let (w, h) = pop.surface.size_dip();
        let hover = pop.hover;
        let pressed = pop.press.map(|(p, _)| p);
        let scroll = pop.scroll;
        let name = pop.name.clone();
        let st = |part: Part| State::new(hover == Some(part), pressed == Some(part));
        let ink = t.m.on_surface;
        let ink2 = t.m.on_surface_variant;
        let rename = &mut pop.rename;
        let body = &pop.body;
        let result = pop.surface.draw(|p| {
            p.clear(wex_core::Color::TRANSPARENT);
            p.glass(Rect::new(0.0, 0.0, w, h), wex_core::design::shape::SURFACE, theme.menu_background, t.rim, theme.menu_border, t.sheen);
            match body {
                Body::Group { apps, icons, windows, layout } => {
                    // The name: click to rename.
                    match rename {
                        Some(tb) => tb.paint(p, layout.title, theme, true, true),
                        None => {
                            if hover == Some(Part::Title) {
                                p.fill_round(layout.title, wex_core::design::shape::SMALL, t.subtle_hover);
                            }
                            p.text(
                                &name,
                                layout.title.inset(10.0, 0.0),
                                &mat::text(&family, wex_core::design::ty::BODY_LARGE, Weight::SemiBold),
                                ink,
                            );
                            if hover == Some(Part::Title) {
                                let r = Rect::new(layout.title.right() - 30.0, layout.title.y, 28.0, layout.title.h);
                                p.text(&symbols::EDIT.to_string(), r, &calm::sym(15.0).align(Align::Center), ink2);
                            }
                        }
                    }
                    for (i, (app, tile)) in apps.iter().zip(&layout.tiles).enumerate() {
                        let part = Part::App(i);
                        calm::option_back(p, tile.inset(3.0, 3.0), false, st(part), t);
                        let s = 40.0;
                        let ir = Rect::new((tile.x + (tile.w - s) / 2.0).round(), tile.y + 10.0, s, s);
                        match icons.get(i).cloned().flatten() {
                            Some(b) => p.icon(&b, ir, 1.0),
                            None => letter(p, ir, &app.name, &family, t),
                        }
                        let running = windows.iter().filter(|(a, _, _)| *a == i).count();
                        if running > 0 {
                            p.fill_round(Rect::new(tile.x + tile.w / 2.0 - 6.0, ir.bottom() + 3.0, 12.0, 3.0), 1.5, t.accent);
                        }
                        let nr = Rect::new(tile.x + 4.0, ir.bottom() + 8.0, tile.w - 8.0, 18.0);
                        p.text(&app.name, nr, &mat::text(&family, wex_core::design::ty::CAPTION, Weight::Normal).align(Align::Center), ink);
                    }
                    if let Some(hr) = layout.windows_head {
                        p.text(tr("Open windows"), hr, &mat::text(&family, wex_core::design::ty::CAPTION, Weight::SemiBold), ink2);
                    }
                    for (k, ((app, id, title), row)) in windows.iter().zip(&layout.windows).enumerate() {
                        let part = Part::Window(k);
                        let active = model.active() == Some(*id);
                        calm::option_back(p, *row, active, st(part), t);
                        let ir = Rect::new(row.x + 10.0, row.y + (row.h - 18.0) / 2.0, 18.0, 18.0);
                        if let Some(b) = icons.get(*app).cloned().flatten() {
                            p.icon(&b, ir, 1.0);
                        }
                        let title = if title.is_empty() { "(untitled)" } else { title.as_str() };
                        let tr = Rect::new(ir.right() + 10.0, row.y, row.right() - ir.right() - 20.0, row.h);
                        p.text(title, tr, &mat::text(&family, wex_core::design::ty::BODY, Weight::Normal), ink);
                    }
                }
                Body::Stack { entries, pics, layout, .. } => {
                    p.text(&name, layout.title, &mat::text(&family, wex_core::design::ty::BODY_LARGE, Weight::SemiBold), ink);
                    calm::button(p, layout.open, tr("Open in Files"), &calm::label(&family, 13.0), Btn::Secondary, st(Part::Open), t);
                    let list = entries.as_ref().map(|e| e.as_ref().map(Vec::as_slice));
                    match list {
                        None => p.text(
                            tr("Loading\u{2026}"),
                            layout.body,
                            &mat::text(&family, wex_core::design::ty::BODY, Weight::Normal).align(Align::Center),
                            ink2,
                        ),
                        Some(Err(e)) => p.text(
                            e,
                            layout.body.inset(8.0, 0.0),
                            &mat::text(&family, wex_core::design::ty::BODY, Weight::Normal).align(Align::Center),
                            ink2,
                        ),
                        Some(Ok([])) => p.text(
                            tr("This folder is empty"),
                            layout.body,
                            &mat::text(&family, wex_core::design::ty::BODY, Weight::Normal).align(Align::Center),
                            ink2,
                        ),
                        Some(Ok(list)) => {
                            let now = std::time::SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0);
                            p.push_clip(layout.body);
                            for (i, e) in list.iter().enumerate() {
                                let Some(r) = layout.item(i, scroll) else { continue };
                                if r.bottom() < layout.body.y || r.y > layout.body.bottom() {
                                    continue;
                                }
                                let part = Part::Entry(i);
                                match layout.view {
                                    StackView::Grid { .. } => {
                                        calm::option_back(p, r.inset(3.0, 3.0), false, st(part), t);
                                        let (pic, nr) = tbtools::tile_parts(r);
                                        match pics.get(&i) {
                                            Some(b) => p.icon(b, pic, 1.0),
                                            None => {
                                                calm::symbol_tile(p, pic, if e.dir { symbols::FOLDER } else { symbols::DESCRIPTION }, t)
                                            }
                                        }
                                        p.text(
                                            &e.name,
                                            nr,
                                            &mat::text(&family, wex_core::design::ty::CAPTION, Weight::Normal).align(Align::Center),
                                            ink,
                                        );
                                    }
                                    StackView::List => {
                                        calm::option_back(p, r.inset(0.0, 2.0), false, st(part), t);
                                        let ir = Rect::new(r.x + 8.0, r.y + (r.h - 28.0) / 2.0, 28.0, 28.0);
                                        match pics.get(&i) {
                                            Some(b) => p.icon(b, ir, 1.0),
                                            None => calm::symbol_tile(p, ir, if e.dir { symbols::FOLDER } else { symbols::DESCRIPTION }, t),
                                        }
                                        let ago = tbtools::ago(now, e.modified);
                                        let font = mat::text(&family, wex_core::design::ty::CAPTION, Weight::Normal);
                                        let tr = Rect::new(ir.right() + 10.0, r.y, r.right() - ir.right() - 110.0, r.h);
                                        p.text(&e.name, tr, &mat::text(&family, wex_core::design::ty::BODY, Weight::Normal), ink);
                                        p.text(&ago, Rect::new(r.right() - 96.0, r.y, 88.0, r.h), &font.align(Align::Trailing), ink2);
                                    }
                                }
                            }
                            p.pop_clip();
                            if layout.max_scroll > 0.0 {
                                // A thin bar shows where the list is.
                                let track = layout.body.inset(0.0, 4.0);
                                let frac = layout.body.h / (layout.body.h + layout.max_scroll);
                                let bh = (track.h * frac).max(24.0);
                                let by = track.y + (track.h - bh) * (scroll / layout.max_scroll);
                                p.fill_round(Rect::new(w - 7.0, by, 3.0, bh), 1.5, ink2.with_alpha(0.5));
                            }
                        }
                    }
                }
            }
        });
        if let Err(e) = result {
            self.render_failed("taskbar pop-up", &e);
        }
    }

    pub fn tbpop_message(&mut self, hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> Option<LRESULT> {
        if self.tbpop.as_ref().map(|p| p.hwnd) != Some(hwnd) {
            return None;
        }
        let scale = self.tbpop.as_ref().map(|p| p.surface.scale()).unwrap_or(1.0);
        let pt = Point::new(x_of(lp) as f32 / scale, y_of(lp) as f32 / scale);
        match msg {
            WM_PAINT => {
                self.paint_tbpop();
                shell::validate_paint(hwnd);
                Some(LRESULT(0))
            }
            WM_ERASEBKGND => Some(LRESULT(1)),
            WM_ACTIVATE => {
                if loword(wp) != WA_INACTIVE {
                    unsafe {
                        let _ = SetFocus(Some(hwnd));
                    }
                }
                Some(LRESULT(0))
            }
            WM_TIMER if wp.0 == TIMER_TBPOP => {
                let fg = unsafe { GetForegroundWindow() };
                let dragging = super::dragdrop::own_drag_active();
                let ours = fg == hwnd
                    || dragging
                    || self.menu.as_ref().is_some_and(|m| m.hwnd == fg)
                    || self.tbpop.as_ref().is_some_and(|p| p.opened.elapsed().as_millis() < 400);
                if !ours {
                    self.close_tbpop();
                }
                Some(LRESULT(0))
            }
            WM_TBPOP_FEED => {
                self.tbpop_fed();
                Some(LRESULT(0))
            }
            WM_MOUSEWHEEL => {
                let delta = ((wp.0 >> 16) & 0xFFFF) as u16 as i16 as f32;
                if let Some(pop) = &mut self.tbpop {
                    if let Body::Stack { layout, .. } = &pop.body {
                        pop.scroll = (pop.scroll - delta / 120.0 * tbtools::ROW_H * 2.0).clamp(0.0, layout.max_scroll);
                        shell::invalidate(hwnd);
                    }
                }
                Some(LRESULT(0))
            }
            WM_KEYDOWN | WM_SYSKEYDOWN => {
                let vk = VIRTUAL_KEY(wp.0 as u16);
                if let Some(r) = self.tbpop.as_mut().and_then(|p| p.rename.as_mut()).map(|tb| tb.key(hwnd, vk)) {
                    self.rename_input(r);
                    return Some(LRESULT(0));
                }
                if vk == VK_ESCAPE {
                    self.close_tbpop();
                }
                Some(LRESULT(0))
            }
            WM_CHAR => {
                if let Some(r) = self.tbpop.as_mut().and_then(|p| p.rename.as_mut()).map(|tb| tb.char(wp.0 as u16)) {
                    self.rename_input(r);
                }
                Some(LRESULT(0))
            }
            WM_MOUSEMOVE => {
                let mut start_drag = None;
                if let Some(pop) = &mut self.tbpop {
                    let hover = pop.hit(pt);
                    if pop.hover != hover {
                        pop.hover = hover;
                        shell::invalidate(hwnd);
                    }
                    if let Some((Part::Entry(i), at)) = pop.press {
                        if (pt.x - at.x).hypot(pt.y - at.y) > DRAG_START {
                            pop.press = None;
                            if let Body::Stack { entries: Some(Ok(list)), .. } = &pop.body {
                                start_drag = list.get(i).map(|e| (e.path.clone(), at));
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
                if let Some((path, at)) = start_drag {
                    unsafe {
                        let _ = ReleaseCapture();
                    }
                    // The file goes wherever it is dropped; the stack goes once it is.
                    super::dragdrop::begin_drag(hwnd, vec![path], at, |sh| {
                        sh.close_tbpop();
                    });
                }
                Some(LRESULT(0))
            }
            wex_win::util::WM_MOUSELEAVE => {
                if let Some(pop) = &mut self.tbpop {
                    if pop.hover.take().is_some() {
                        shell::invalidate(hwnd);
                    }
                }
                Some(LRESULT(0))
            }
            WM_LBUTTONDOWN | WM_LBUTTONDBLCLK => {
                let Some(pop) = &mut self.tbpop else { return Some(LRESULT(0)) };
                let part = pop.hit(pt);
                if pop.rename.is_some() && part != Some(Part::Title) {
                    // A click elsewhere keeps the new name.
                    let r = TextInput::Submit;
                    self.rename_input(r);
                    return Some(LRESULT(0));
                }
                if let (Some(Part::Title), Some(tb)) = (part, pop.rename.as_mut()) {
                    tb.mouse_down(&self.gfx, pt, false, msg == WM_LBUTTONDBLCLK);
                    shell::invalidate(hwnd);
                    return Some(LRESULT(0));
                }
                pop.press = part.map(|p| (p, pt));
                unsafe { SetCapture(hwnd) };
                shell::invalidate(hwnd);
                Some(LRESULT(0))
            }
            WM_LBUTTONUP => {
                unsafe {
                    let _ = ReleaseCapture();
                }
                let Some(pop) = &mut self.tbpop else { return Some(LRESULT(0)) };
                let pressed = pop.press.take();
                let part = pop.hit(pt);
                shell::invalidate(hwnd);
                if let (Some((a, _)), Some(b)) = (pressed, part) {
                    if a == b {
                        self.tbpop_click(b);
                    }
                }
                Some(LRESULT(0))
            }
            WM_RBUTTONUP => {
                let part = self.tbpop.as_ref().and_then(|p| p.hit(pt));
                if let (Some(Part::App(i)), Some(pin)) = (part, self.tbpop.as_ref().map(|p| p.pin)) {
                    self.open_member_menu(pin, i);
                }
                Some(LRESULT(0))
            }
            _ => None,
        }
    }

    fn tbpop_click(&mut self, part: Part) {
        let Some(pop) = &self.tbpop else { return };
        let pin = pop.pin;
        match (part, &pop.body) {
            (Part::Title, Body::Group { .. }) => {
                let tb = rename_box(&pop.name, &self.cfg.theme.font_family);
                if let Some(pop) = &mut self.tbpop {
                    pop.rename = Some(tb);
                    shell::invalidate(pop.hwnd);
                }
            }
            (Part::App(i), Body::Group { apps, .. }) => {
                let Some(app) = apps.get(i).cloned() else { return };
                self.close_tbpop();
                self.launch_simple(&app.command, &app.args, Origin::Pinned);
                log::info(&format!("group {pin}: started {}", app.name));
            }
            (Part::Window(k), Body::Group { windows, .. }) => {
                let Some(&(_, id, _)) = windows.get(k) else { return };
                self.close_tbpop();
                self.activate_window(id);
            }
            (Part::Open, Body::Stack { folder, .. }) => {
                let folder = folder.clone();
                self.close_tbpop();
                self.open_folder_window(&folder);
            }
            (Part::Entry(i), Body::Stack { entries: Some(Ok(list)), .. }) => {
                let Some(e) = list.get(i).cloned() else { return };
                self.close_tbpop();
                if e.dir {
                    self.open_folder_window(&e.path);
                } else {
                    self.launch_simple(&e.path, "", Origin::Menu);
                }
            }
            _ => {}
        }
    }

    fn rename_input(&mut self, r: TextInput) {
        let Some(pop) = &mut self.tbpop else { return };
        let hwnd = pop.hwnd;
        match r {
            TextInput::Submit => {
                let text = pop.rename.take().map(|tb| tb.edit.text().trim().to_string()).unwrap_or_default();
                let pin = pop.pin;
                if !text.is_empty() && text != pop.name {
                    pop.name = text.clone();
                    self.rename_pin(pin, &text);
                }
            }
            TextInput::Cancel => {
                pop.rename = None;
            }
            _ => {}
        }
        shell::invalidate(hwnd);
    }

    /// A stack's worker has something: the listing (the pop-up takes its
    /// size) or a batch of pictures.
    fn tbpop_fed(&mut self) {
        let Some(pop) = &mut self.tbpop else { return };
        let (entries, pics) = {
            let mut f = pop.feed.lock().unwrap_or_else(|e| e.into_inner());
            (f.entries.take(), std::mem::take(&mut f.pics))
        };
        let gfx = self.gfx.clone();
        let mut resized = None;
        if let Body::Stack { entries: have, pics: got, layout, .. } = &mut pop.body {
            if let Some(list) = entries {
                let n = list.as_ref().map_or(0, Vec::len);
                *layout = tbtools::stack_layout(n, pop.max_h);
                *have = Some(list);
                resized = Some((layout.w, layout.h.max(if n == 0 { 160.0 } else { 0.0 })));
            }
            for (i, px, pixels) in pics {
                if pixels.len() as u32 != px * px * 4 {
                    continue;
                }
                let img = DecodedImage { width: px, height: px, stride: px * 4, pixels, source_size: (px, px) };
                if let Ok(b) = gfx.bitmap_from_pixels(&img) {
                    got.insert(i, b);
                }
            }
        }
        let hwnd = pop.hwnd;
        let anchor = pop.anchor;
        let dpi = pop.surface.dpi() as u32;
        if let Some((w, h)) = resized {
            let scale = pop.surface.scale();
            let rect = self.tbpop_rect(anchor, w, h, scale);
            if let Some(pop) = &mut self.tbpop {
                let _ = pop.surface.resize(rect.width() as u32, rect.height() as u32, dpi);
            }
            unsafe {
                let _ = SetWindowPos(hwnd, None, rect.left, rect.top, rect.width(), rect.height(), SWP_NOZORDER | SWP_NOACTIVATE);
            }
        }
        self.paint_tbpop();
    }

    /// The pop-up's size and what it shows, for the self-test.
    #[allow(dead_code)]
    pub fn tbpop_state(&self) -> Option<(usize, f32, f32, usize, bool)> {
        let p = self.tbpop.as_ref()?;
        let (w, h) = p.size();
        let n = match &p.body {
            Body::Group { apps, .. } => apps.len(),
            Body::Stack { entries, .. } => entries.as_ref().and_then(|e| e.as_ref().ok()).map_or(0, Vec::len),
        };
        let list = matches!(&p.body, Body::Stack { layout, .. } if layout.view == StackView::List);
        Some((p.pin, w, h, n, list))
    }

    /// The pop-up for screen readers: its name, then each app and window,
    /// or each file.
    pub fn tbpop_a11y(&mut self) -> Option<wex_core::a11y::Tree> {
        use wex_core::a11y::{id, Node, Role, Tree};
        let pop = self.tbpop.as_ref()?;
        let origin = window::window_rect(pop.hwnd);
        let scale = pop.surface.scale();
        let px = |r: Rect| super::a11y::to_px(origin, scale, r);
        let mut t = Tree::new(Role::Pane, &pop.name, origin);
        match &pop.body {
            Body::Group { apps, windows, layout, .. } => {
                t.add(0, Node::button(id(1, 0), tr_fmt("Rename {name}", &[("name", &pop.name)]), px(layout.title)));
                for (i, (a, r)) in apps.iter().zip(&layout.tiles).enumerate() {
                    t.add(0, Node::button(id(3, i), tr_fmt("Start {name}", &[("name", &a.name)]), px(*r)));
                }
                for (k, ((_, _, title), r)) in windows.iter().zip(&layout.windows).enumerate() {
                    t.add(0, Node::button(id(4, k), title.clone(), px(*r)).with_help("open window"));
                }
            }
            Body::Stack { entries, layout, .. } => {
                t.add(0, Node::button(id(2, 0), tr("Open in Files"), px(layout.open)));
                if let Some(Ok(list)) = entries {
                    for (i, e) in list.iter().enumerate() {
                        let Some(r) =
                            layout.item(i, pop.scroll).filter(|r| r.y >= layout.body.y - 1.0 && r.bottom() <= layout.body.bottom() + 1.0)
                        else {
                            continue;
                        };
                        t.add(0, Node::button(id(5, i), e.name.clone(), px(r)).with_help(if e.dir { "folder" } else { "file" }));
                    }
                }
            }
        }
        Some(t)
    }

    pub fn tbpop_a11y_act(&mut self, node: u32, action: wex_core::a11y::Action) {
        use wex_core::a11y::Action;
        if !matches!(action, Action::Invoke | Action::Select) {
            return;
        }
        let (cat, i) = wex_core::a11y::split_id(node);
        let part = match cat {
            1 => Part::Title,
            2 => Part::Open,
            3 => Part::App(i),
            4 => Part::Window(i),
            5 => Part::Entry(i),
            _ => return,
        };
        self.tbpop_click(part);
    }

    /// The pop-up's window, for screenshots.
    #[allow(dead_code)]
    pub fn tbpop_hwnd(&self) -> Option<HWND> {
        self.tbpop.as_ref().map(|p| p.hwnd)
    }
}

fn rename_box(name: &str, family: &str) -> TextBox {
    let mut tb = TextBox::new(TextStyle::new(family, wex_core::design::ty::BODY_LARGE).weight(Weight::SemiBold));
    tb.edit.set_text(name);
    tb.edit.select_all();
    tb.placeholder = tr("Group name").into();
    tb
}

fn letter(p: &mut wex_win::gfx::Painter, r: Rect, name: &str, family: &str, t: &wex_core::design::Tokens) {
    let tint = mat::tint_of(t, &name.to_lowercase());
    p.fill_round(r, (r.h * 0.3).round(), tint.container);
    let ch = name.chars().next().map(|c| c.to_uppercase().to_string()).unwrap_or_default();
    p.text(&ch, r, &TextStyle::new(family, (r.h * 0.48).round()).align(Align::Center).weight(Weight::SemiBold), tint.on_container);
}

/// List `folder`'s newest entries on a thread, then make their pictures
/// at `px`, posting each step to the pop-up `to`.
fn start_stack(folder: String, px: u32, to: HWND, feed: Arc<Mutex<Feed>>) {
    let to = to.0 as isize;
    let post = move || unsafe {
        let _ = PostMessageW(Some(HWND(to as *mut _)), WM_TBPOP_FEED, WPARAM(0), LPARAM(0));
    };
    log::spawn("tbpop", move || {
        let t0 = Instant::now();
        let listed = list_folder(&folder);
        let entries = listed.clone().unwrap_or_default();
        feed.lock().unwrap_or_else(|e| e.into_inner()).entries = Some(listed);
        post();
        log::info(&format!("stack {folder}: {} entries listed in {:.1} ms", entries.len(), t0.elapsed().as_secs_f64() * 1000.0));
        if entries.is_empty() {
            return;
        }
        unsafe {
            let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE);
        }
        let wic: Option<IWICImagingFactory> = unsafe { CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER).ok() };
        let Some(wic) = wic else { return };
        // Small in a list, bigger in a grid.
        let px = if entries.len() > tbtools::GRID_MAX { (px / 2).max(24) } else { px };
        let mut batch = Vec::new();
        for (i, e) in entries.iter().enumerate() {
            let Ok(item) = super::shellitem::item_from_parsing_name(&e.path) else { continue };
            let pixels = unsafe {
                if e.dir {
                    super::shellitem::icon_pixels(&item, px, false, &wic)
                } else {
                    super::shellitem::icon_pixels(&item, px, true, &wic).or_else(|| super::shellitem::icon_pixels(&item, px, false, &wic))
                }
            };
            if let Some(p) = pixels {
                batch.push((i, px, p));
            }
            if batch.len() >= 6 {
                feed.lock().unwrap_or_else(|e| e.into_inner()).pics.append(&mut batch);
                post();
            }
        }
        if !batch.is_empty() {
            feed.lock().unwrap_or_else(|e| e.into_inner()).pics.append(&mut batch);
            post();
        }
        log::info(&format!("stack {folder}: pictures in {:.1} ms", t0.elapsed().as_secs_f64() * 1000.0));
    });
}

/// The folder's entries, newest first (hidden and system ones left out).
fn list_folder(folder: &str) -> Result<Vec<StackEntry>, String> {
    let path = wex_win::util::expand_env(folder);
    let rd = std::fs::read_dir(&path).map_err(|e| format!("Cannot open {path}: {e}"))?;
    const HIDDEN: u32 = 0x2;
    const SYSTEM: u32 = 0x4;
    let mut out = Vec::new();
    for e in rd.flatten() {
        let Ok(md) = e.metadata() else { continue };
        if md.file_attributes() & (HIDDEN | SYSTEM) != 0 {
            continue;
        }
        let modified = md.modified().ok().and_then(|t| t.duration_since(UNIX_EPOCH).ok()).map_or(0, |d| d.as_secs());
        out.push(StackEntry {
            name: e.file_name().to_string_lossy().into_owned(),
            path: e.path().to_string_lossy().into_owned(),
            modified,
            dir: md.is_dir(),
        });
    }
    Ok(tbtools::newest(out, tbtools::STACK_MAX))
}
