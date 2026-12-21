//! Before a paste: when names are taken in the folder, a Material dialog
//! shows each pair side by side (a preview, the size and date, which is
//! newer) and asks once for all: Replace, Keep both or Skip.

use std::collections::HashMap;
use std::os::windows::fs::MetadataExt;

use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::Graphics::Direct2D::ID2D1Bitmap1;
use windows::Win32::UI::Input::KeyboardAndMouse::{ReleaseCapture, SetCapture, SetFocus, VK_ESCAPE};
use windows::Win32::UI::WindowsAndMessaging::*;

use wex_core::files::conflict::{self, Conflict, Resolve, Side};
use wex_core::files::entry::civil;
use wex_core::geom::PxRect;
use wex_core::{symbols, Color, Point, Rect};
use wex_win::gfx::{Align, Surface, TextStyle, Weight};
use wex_win::util::{x_of, y_of};
use wex_win::window::{self, CreateSpec};

use super::fileops::{self, FileOp};
use super::log;
use super::mat;
use super::shell::{self, Shell, CLASS_CONFLICT};

/// A preview for the dialog (lParam: a boxed [`Preview`]).
pub const WM_WEX_CONFLICT: u32 = WM_APP + 0x64;

const W: f32 = 560.0;
const PAD: f32 = 24.0;
const TOP: f32 = 96.0;
const ROW_H: f32 = 84.0;
const SHOWN: usize = 4;
const THUMB: f32 = 48.0;
const BTN_H: f32 = 40.0;

/// Where the paste goes once a choice is made.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PasteTo {
    Folder(isize),
    Desktop,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Choice {
    Replace,
    KeepBoth,
    Skip,
    Cancel,
}

const CHOICES: [Choice; 4] = [Choice::Replace, Choice::KeepBoth, Choice::Skip, Choice::Cancel];

impl Choice {
    fn label(self) -> &'static str {
        match self {
            Choice::Replace => "Replace",
            Choice::KeepBoth => "Keep both",
            Choice::Skip => "Skip",
            Choice::Cancel => "Cancel",
        }
    }
}

pub struct ConflictBox {
    pub hwnd: HWND,
    id: u64,
    surface: Surface,
    dest: String,
    dest_name: String,
    to: PasteTo,
    pub conflicts: Vec<Conflict>,
    previews: HashMap<String, ID2D1Bitmap1>,
    hover: Option<Choice>,
    pressed: Option<Choice>,
}

pub struct Preview {
    id: u64,
    path: String,
    pixels: Vec<u8>,
    px: u32,
}

fn height(n: usize) -> f32 {
    let rows = n.min(SHOWN) as f32 * ROW_H;
    let more = if n > SHOWN { 28.0 } else { 0.0 };
    TOP + rows + more + 16.0 + BTN_H + PAD
}

fn button_rects(h: f32) -> Vec<(Choice, Rect)> {
    let y = h - PAD - BTN_H;
    let mut x = W - PAD;
    let mut out = Vec::new();
    for c in CHOICES {
        let w = if c == Choice::KeepBoth { 112.0 } else { 96.0 };
        x -= w;
        out.push((c, Rect::new(x, y, w, BTN_H)));
        x -= 8.0;
    }
    out
}

fn look(path: &str) -> Option<Side> {
    let m = std::fs::metadata(path).ok()?;
    Some(Side { path: path.to_owned(), folder: m.is_dir(), size: if m.is_dir() { 0 } else { m.len() }, modified: m.last_write_time() })
}

impl Shell {
    /// Paste into `dest`, asking first when names there are taken.
    pub fn paste_checked(&mut self, dest: String, to: PasteTo) {
        let (keys, _) = fileops::clipboard_keys();
        let conflicts = conflict::find(&keys, &dest, look);
        if conflicts.is_empty() {
            self.paste_now(to, FileOp::Paste { dest, resolve: Resolve::Ask, skip: Vec::new() });
        } else {
            log::info(&format!("paste into {dest}: {} name(s) taken; asking", conflicts.len()));
            self.open_conflict(dest, to, conflicts);
        }
    }

    fn paste_now(&mut self, to: PasteTo, op: FileOp) {
        match to {
            PasteTo::Folder(h) => self.fm_paste_op(HWND(h as *mut _), op),
            PasteTo::Desktop => self.desk_fileop(op),
        }
    }

    fn open_conflict(&mut self, dest: String, to: PasteTo, conflicts: Vec<Conflict>) {
        self.close_conflict();
        let owner = match to {
            PasteTo::Folder(h) => HWND(h as *mut _),
            PasteTo::Desktop => unsafe { GetForegroundWindow() },
        };
        let Some(mon) = window::monitor_of_window(owner).or_else(window::primary_monitor) else { return };
        let scale = wex_win::gfx::ui_scale(mon.dpi);
        let hd = height(conflicts.len());
        let (w, h) = ((W * scale).round() as i32, (hd * scale).round() as i32);
        let x = mon.work.left + (mon.work.width() - w) / 2;
        let y = mon.work.top + (mon.work.height() - h) / 2;
        let hwnd = match window::create_window(&CreateSpec {
            class: CLASS_CONFLICT,
            title: "Replace or skip",
            style: WS_POPUP,
            ex_style: WS_EX_TOPMOST | WS_EX_NOREDIRECTIONBITMAP,
            rect: PxRect::new(x, y, x + w, y + h),
            owner: Some(owner),
        }) {
            Ok(h) => h,
            Err(e) => {
                log::error(&format!("conflict dialog: {e}"));
                return;
            }
        };
        let surface = match Surface::new(&self.gfx, hwnd, w as u32, h as u32, mon.dpi) {
            Ok(mut s) => {
                s.set_label("conflict");
                s
            }
            Err(e) => {
                log::error(&format!("conflict surface: {e}"));
                unsafe {
                    let _ = DestroyWindow(hwnd);
                }
                return;
            }
        };
        wex_win::backdrop::round_corners(hwnd, false);
        let id = self.next_sheet;
        self.next_sheet += 1;
        // Previews (pictures get their thumbnails) come from a worker.
        let paths: Vec<String> = conflicts.iter().take(SHOWN).flat_map(|c| [c.from.path.clone(), c.here.path.clone()]).collect();
        spawn_previews(self.controller.0 as isize, id, paths, (THUMB * scale).round() as u32);
        let dest_name = wex_core::props::name_of(&dest);
        self.conflict =
            Some(ConflictBox { hwnd, id, surface, dest, dest_name, to, conflicts, previews: HashMap::new(), hover: None, pressed: None });
        self.paint_conflict();
        unsafe {
            let _ = ShowWindow(hwnd, SW_SHOW);
            let _ = SetForegroundWindow(hwnd);
            let _ = SetFocus(Some(hwnd));
        }
    }

    pub fn close_conflict(&mut self) {
        if let Some(c) = self.conflict.take() {
            unsafe {
                let _ = DestroyWindow(c.hwnd);
            }
        }
    }

    pub fn conflict_preview(&mut self, p: Preview) {
        let gfx = self.gfx.clone();
        let Some(c) = self.conflict.as_mut().filter(|c| c.id == p.id) else { return };
        let img = wex_win::gfx::DecodedImage { width: p.px, height: p.px, stride: p.px * 4, pixels: p.pixels, source_size: (p.px, p.px) };
        if let Ok(b) = gfx.bitmap_from_pixels(&img) {
            c.previews.insert(p.path, b);
        }
        let h = c.hwnd;
        shell::invalidate(h);
    }

    /// The person's answer (also from the self-test and screen readers).
    pub fn conflict_choose(&mut self, choice: Choice) {
        let Some(c) = self.conflict.take() else { return };
        unsafe {
            let _ = DestroyWindow(c.hwnd);
        }
        log::info(&format!("paste into {}: {choice:?}", c.dest));
        let resolve = match choice {
            Choice::Cancel => return,
            Choice::Replace => Resolve::Replace,
            Choice::KeepBoth => Resolve::KeepBoth,
            Choice::Skip => Resolve::Skip,
        };
        let skip = if resolve == Resolve::Skip { c.conflicts.iter().map(|k| k.from.path.clone()).collect() } else { Vec::new() };
        self.paste_now(c.to, FileOp::Paste { dest: c.dest, resolve, skip });
    }

    pub fn paint_conflict(&mut self) {
        let offset = super::archives::utc_offset_min();
        let theme = &self.cfg.theme;
        let t = &theme.tokens;
        let Some(c) = &mut self.conflict else { return };
        shell::validate_paint(c.hwnd);
        let hd = height(c.conflicts.len());
        let title = mat::text(&theme.font_family, theme.font_size + 7.0, Weight::SemiBold);
        let body = TextStyle::new(&theme.font_family, theme.font_size);
        let name_t = mat::text(&theme.font_family, theme.font_size + 1.0, Weight::SemiBold);
        let small = TextStyle::new(&theme.font_family, theme.font_size - 1.0);
        let btn = mat::text(&theme.font_family, theme.font_size, Weight::SemiBold).align(Align::Center);
        let (hover, pressed) = (c.hover, c.pressed);
        let (conflicts, previews, dest_name) = (&c.conflicts, &c.previews, &c.dest_name);
        let result = c.surface.draw(|p| {
            p.fill_rect(Rect::new(0.0, 0.0, W, hd), t.m.surface_container_low);
            p.text(&conflict::heading(conflicts.len(), dest_name), Rect::new(PAD, 22.0, W - 2.0 * PAD, 30.0), &title, t.m.on_surface);
            p.text(
                "Choose what happens to each pasted item whose name is taken.",
                Rect::new(PAD, 56.0, W - 2.0 * PAD, 22.0),
                &body,
                t.m.on_surface_variant,
            );
            let half = (W - 2.0 * PAD - 16.0) / 2.0;
            for (i, k) in conflicts.iter().take(SHOWN).enumerate() {
                let y = TOP + i as f32 * ROW_H;
                let card = Rect::new(PAD, y, W - 2.0 * PAD, ROW_H - 8.0);
                p.fill_round(card, 16.0, t.m.surface_container);
                p.text(&k.name, Rect::new(card.x + 16.0, y + 6.0, card.w - 32.0, 22.0), &name_t, t.m.on_surface);
                let newer = k.pasted_newer();
                for (j, (side, label)) in [(&k.from, "Pasted"), (&k.here, "Already here")].into_iter().enumerate() {
                    let x = card.x + 12.0 + j as f32 * (half + 16.0);
                    let thumb = Rect::new(x, y + 28.0, THUMB - 8.0, THUMB - 8.0);
                    match previews.get(&side.path) {
                        Some(b) => p.icon(b, thumb, 1.0),
                        None => {
                            p.fill_round(thumb, 10.0, t.m.secondary_container);
                            let g = if side.folder { symbols::FOLDER } else { symbols::DESCRIPTION };
                            p.text(&g.to_string(), thumb, &mat::sym(22.0), t.m.on_secondary_container);
                        }
                    }
                    let tx = thumb.right() + 10.0;
                    let is_newer = newer == Some(j == 0);
                    let head = if is_newer { format!("{label} \u{b7} newer") } else { label.to_owned() };
                    p.text(
                        &head,
                        Rect::new(tx, y + 28.0, x + half - tx, 18.0),
                        &small,
                        if is_newer { t.m.primary } else { t.m.on_surface_variant },
                    );
                    let when = (side.modified != 0).then(|| civil(side.modified, offset));
                    p.text(&conflict::side_line(side, when), Rect::new(tx, y + 46.0, x + half - tx, 20.0), &body, t.m.on_surface);
                }
                if k.looks_same() {
                    p.text(
                        "Same size and date",
                        Rect::new(card.right() - 160.0, y + 6.0, 144.0, 22.0),
                        &small.clone().align(Align::Trailing),
                        t.m.on_surface_variant,
                    );
                }
            }
            if conflicts.len() > SHOWN {
                let y = TOP + SHOWN as f32 * ROW_H;
                p.text(
                    &format!("and {} more", conflicts.len() - SHOWN),
                    Rect::new(PAD, y, W - 2.0 * PAD, 22.0),
                    &body,
                    t.m.on_surface_variant,
                );
            }
            for (ch, r) in button_rects(hd) {
                let lit = hover == Some(ch);
                let down = pressed == Some(ch);
                match ch {
                    Choice::Replace => {
                        let fill = if down {
                            t.m.primary.mix(Color::BLACK, 0.12)
                        } else if lit {
                            t.m.primary.mix(Color::WHITE, 0.08)
                        } else {
                            t.m.primary
                        };
                        p.fill_round(r, r.h / 2.0, fill);
                        p.text(ch.label(), r, &btn, t.m.on_primary);
                    }
                    Choice::KeepBoth | Choice::Skip => {
                        let fill =
                            if lit { t.m.secondary_container.mix(t.m.on_secondary_container, 0.08) } else { t.m.secondary_container };
                        p.fill_round(r, r.h / 2.0, fill);
                        p.text(ch.label(), r, &btn, t.m.on_secondary_container);
                    }
                    Choice::Cancel => {
                        if lit {
                            p.fill_round(r, r.h / 2.0, t.m.surface_container_high);
                        }
                        p.text(ch.label(), r, &btn, t.m.primary);
                    }
                }
            }
        });
        if let Err(e) = result {
            self.render_failed("conflict dialog", &e);
        }
    }

    pub fn conflict_message(&mut self, hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> Option<LRESULT> {
        let c = self.conflict.as_mut().filter(|c| c.hwnd == hwnd)?;
        let s = c.surface.scale();
        let pt = Point::new(x_of(lp) as f32 / s, y_of(lp) as f32 / s);
        let at = button_rects(height(c.conflicts.len())).into_iter().find(|(_, r)| r.contains(pt)).map(|(ch, _)| ch);
        match msg {
            WM_PAINT => self.paint_conflict(),
            WM_KEYDOWN if wp.0 == VK_ESCAPE.0 as usize => self.conflict_choose(Choice::Cancel),
            WM_MOUSEMOVE => {
                if at != c.hover {
                    c.hover = at;
                    shell::invalidate(hwnd);
                }
            }
            WM_LBUTTONDOWN => match at {
                Some(ch) => {
                    c.pressed = Some(ch);
                    unsafe { SetCapture(hwnd) };
                    shell::invalidate(hwnd);
                }
                None => {
                    let raw = hwnd.0 as isize;
                    window::defer(move || unsafe {
                        let _ = ReleaseCapture();
                        SendMessageW(HWND(raw as *mut _), WM_NCLBUTTONDOWN, Some(WPARAM(HTCAPTION as usize)), Some(LPARAM(0)));
                    });
                }
            },
            WM_LBUTTONUP => {
                unsafe {
                    let _ = ReleaseCapture();
                }
                let pressed = c.pressed.take();
                shell::invalidate(hwnd);
                if let Some(ch) = pressed.filter(|p| Some(*p) == at) {
                    self.conflict_choose(ch);
                }
            }
            WM_SETCURSOR => {
                unsafe {
                    if let Ok(cur) = LoadCursorW(None, IDC_ARROW) {
                        SetCursor(Some(cur));
                    }
                }
                return Some(LRESULT(1));
            }
            WM_CLOSE => self.conflict_choose(Choice::Cancel),
            _ => return None,
        }
        Some(LRESULT(0))
    }

    pub fn conflict_a11y(&mut self) -> Option<wex_core::a11y::Tree> {
        use wex_core::a11y::{id, Node, Role, Tree};
        let c = self.conflict.as_ref()?;
        let origin = window::window_rect(c.hwnd);
        let scale = c.surface.scale();
        let px = |x: Rect| super::a11y::to_px(origin, scale, x);
        let hd = height(c.conflicts.len());
        let mut t = Tree::new(Role::Window, "Replace or skip", origin);
        t.add(
            0,
            Node::new(
                id(1, 0),
                Role::Text,
                conflict::heading(c.conflicts.len(), &c.dest_name),
                px(Rect::new(PAD, 22.0, W - 2.0 * PAD, 30.0)),
            ),
        );
        for (i, k) in c.conflicts.iter().take(SHOWN).enumerate() {
            let r = Rect::new(PAD, TOP + i as f32 * ROW_H, W - 2.0 * PAD, ROW_H - 8.0);
            t.add(0, Node::new(id(2, i), Role::Text, k.name.clone(), px(r)));
        }
        for (i, (ch, r)) in button_rects(hd).into_iter().enumerate() {
            t.add(0, Node::button(id(4, i), ch.label(), px(r)));
        }
        Some(t)
    }

    pub fn conflict_a11y_act(&mut self, node: u32, action: wex_core::a11y::Action) {
        if let ((4, i), wex_core::a11y::Action::Invoke) = (wex_core::a11y::split_id(node), action) {
            if let Some(ch) = CHOICES.get(i) {
                self.conflict_choose(*ch);
            }
        }
    }
}

fn spawn_previews(to: isize, id: u64, paths: Vec<String>, px: u32) {
    std::thread::spawn(move || unsafe {
        use windows::Win32::System::Com::*;
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE);
        let wic: Option<windows::Win32::Graphics::Imaging::IWICImagingFactory> =
            CoCreateInstance(&windows::Win32::Graphics::Imaging::CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER).ok();
        if let Some(wic) = wic {
            for path in paths {
                let Ok(item) = super::shellitem::item_from_parsing_name(&path) else { continue };
                let pixels =
                    super::shellitem::icon_pixels(&item, px, true, &wic).or_else(|| super::shellitem::icon_pixels(&item, px, false, &wic));
                if let Some(pixels) = pixels {
                    let raw = Box::into_raw(Box::new(Preview { id, path, pixels, px }));
                    if PostMessageW(Some(HWND(to as *mut _)), WM_WEX_CONFLICT, WPARAM(0), LPARAM(raw as isize)).is_err() {
                        drop(Box::from_raw(raw));
                    }
                }
            }
        }
        CoUninitialize();
    });
}
