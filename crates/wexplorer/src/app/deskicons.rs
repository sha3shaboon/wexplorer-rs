//! Desktop icons: what is on the desktop drawn on the wallpaper, with
//! selection, rubber-band selection, keyboard navigation, type-to-find,
//! inline rename, clipboard and file operations, and context menus.
//!
//! The items come from the shell namespace ([`super::deskitems`]); the grid,
//! sorting and selection rules from [`wex_core::desktop`].

use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::time::Instant;
use wex_core::i18n::tr;

use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, WPARAM};
use windows::Win32::Graphics::Direct2D::ID2D1Bitmap1;
use windows::Win32::System::DataExchange::AddClipboardFormatListener;
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::WindowsAndMessaging::*;

use wex_core::color::Color;
use wex_core::config::Theme;
use wex_core::desktop::{self as dk, Cell, DesktopView, Dir, Grid, IconSize, SortInfo, SortKey};
use wex_core::exthost::Target;
use wex_core::menu::MenuItem;
use wex_core::{Point, Rect};
use wex_win::gfx::{Align, DecodedImage, Gfx, Painter, TextStyle};
use wex_win::textbox::{TextBox, TextInput};
use wex_win::util::{x_of, y_of, WM_MOUSELEAVE};
use wex_win::window;

use super::deskitems::{self, DeskItem, DeskMsg, RECYCLE_BIN};
use super::fileops::{self, FileOp, FileOpDone};
use super::launch::Origin;
use super::popup::{ids, Purpose};
use super::shell::{self, Mode, Shell, TIMER_DESKSCAN};
use super::watch::{self, Watcher};
use super::{log, paths};

/// Posted by the desktop folder watchers.
pub const WM_WEX_DESKCHANGED: u32 = WM_APP + 17;

/// Menu commands of the desktop and its icons.
pub mod cmd {
    pub const OPEN: u32 = 80;
    pub const CUT: u32 = 81;
    pub const COPY: u32 = 82;
    pub const PASTE: u32 = 83;
    pub const DELETE: u32 = 84;
    pub const RENAME: u32 = 85;
    pub const PROPERTIES: u32 = 86;
    pub const NEW_FOLDER: u32 = 87;
    pub const SIZE_LARGE: u32 = 88;
    pub const SIZE_MEDIUM: u32 = 89;
    pub const SIZE_SMALL: u32 = 90;
    pub const AUTO_ARRANGE: u32 = 91;
    pub const SHOW_ICONS: u32 = 92;
    pub const SORT_NAME: u32 = 93;
    pub const SORT_SIZE: u32 = 94;
    pub const SORT_TYPE: u32 = 95;
    pub const SORT_MODIFIED: u32 = 96;
    pub const DISPLAY: u32 = 97;
}

/// A press of the left button, until it is released.
#[derive(Debug, Clone)]
pub struct Press {
    pub pt: Point,
    pub item: Option<usize>,
    pub moved: bool,
    /// A plain click on a selected icon selects only it, unless it turns into a drag.
    pub select_on_release: bool,
}

pub struct Rename {
    pub key: String,
    pub original: String,
    pub text: TextBox,
    pub rect: Rect,
}

pub struct DeskIcons {
    pub items: Vec<DeskItem>,
    pub cells: Vec<Cell>,
    /// Size of each label as drawn (two lines at most), for hit testing.
    label_sizes: Vec<(f32, f32)>,
    pub view: DesktopView,
    state_path: PathBuf,
    pub grid: Grid,
    pub selected: HashSet<usize>,
    pub focus: Option<usize>,
    pub anchor: Option<usize>,
    pub hover: Option<usize>,
    /// Icons by item stamp.
    pub bitmaps: HashMap<String, ID2D1Bitmap1>,
    pub px: u32,
    generation: u64,
    scanning: bool,
    rescan: bool,
    pub press: Option<Press>,
    /// Rubber band: start, current point, and the selection it started from.
    pub band: Option<(Point, Point, HashSet<usize>)>,
    pub rename: Option<Rename>,
    typed: String,
    typed_at: Option<Instant>,
    /// Lowercase keys of items cut to the clipboard (drawn faded).
    pub cut: HashSet<String>,
    /// Lowercase keys to select once the next scan lists them.
    select_after_scan: Vec<String>,
    /// Start renaming the next new folder that shows up.
    pub rename_new_folder: bool,
    tracking_mouse: bool,
    pub stats: DeskStats,
    _watcher: Option<Watcher>,
    /// How the icons looked when last asked to redraw: what changed since
    /// is all that is drawn again.
    look: std::cell::RefCell<Option<Look>>,
}

/// What one icon looks like on screen, to tell which ones changed.
#[derive(Debug, Clone, PartialEq)]
struct ItemLook {
    area: Rect,
    name: String,
    stamp: String,
    drawn: bool,
    selected: bool,
    hover: bool,
    focus: bool,
    cut: bool,
}

#[derive(Debug, Clone, PartialEq)]
struct Look {
    shown: bool,
    focused: bool,
    items: Vec<ItemLook>,
    band: Option<Rect>,
    rename: Option<Rect>,
}

#[derive(Debug, Default, Clone)]
pub struct DeskStats {
    pub scans: u32,
    pub last_scan_ms: f64,
    pub last_icons_ms: f64,
    pub icons_extracted: usize,
    pub scan_started: Option<Instant>,
    /// From asking for a scan until its icons were all in.
    pub last_total_ms: f64,
    pub fileops: u32,
    pub last_fileop: Option<(String, bool, f64)>,
}

/// A desktop item as a line symbol on a quiet rounded square: the symbol
/// and its colours. None keeps its own picture (photos, unknown things).
fn desk_symbol(it: &DeskItem, t: &wex_core::design::Tokens) -> Option<(char, Color, Color)> {
    use wex_core::symbols as s;
    let key = it.key.to_ascii_uppercase();
    let tint = |k: usize, sym: char| Some((sym, t.tints[k].container, t.tints[k].on_container));
    if key.starts_with("::") {
        return if key.contains("20D04FE0-3AEA-1069-A2D8-08002B30309D") {
            tint(1, s::COMPUTER)
        } else if key.contains("645FF040-5081-101B-9F08-00AA002F954E") {
            Some((s::DELETE, t.group_hover, t.m.on_surface))
        } else if key.contains("F02C1A0D-BE21-4350-88B0-7367FC96EF3C") {
            tint(4, s::LAN)
        } else if key.contains("59031A47-3F72-44A7-89C5-5595FE6B30EE") {
            tint(2, s::PERSON)
        } else if key.contains("5399E694-6CE5-4D6C-8FCE-1D8870FDCBA0") || key.contains("21EC2020-3AEA-1069-A2DD-08002B30309D") {
            tint(5, s::TUNE)
        } else {
            None
        };
    }
    if it.folder {
        return tint(0, s::FOLDER);
    }
    let name = it.name.to_lowercase();
    if it.link || key.ends_with(".EXE") {
        let sym = s::for_app(&it.name, &it.key)?;
        let k = wex_core::shape::tint_for_key(&name);
        return tint(k, sym);
    }
    let ext = it.key.rsplit_once('.').map(|(_, e)| e.to_ascii_lowercase()).unwrap_or_default();
    let sym = s::for_file(&ext);
    // Photos and videos keep their thumbnails.
    if sym == s::IMAGE || sym == s::MOVIE {
        return None;
    }
    let k = wex_core::shape::tint_for_key(&ext);
    tint(k, sym)
}

/// Labels under icons are captions on the type scale, as on Windows'
/// own desktop.
fn label_style(theme: &Theme) -> TextStyle {
    TextStyle::new(&theme.font_family, label_size(theme)).align(Align::Center).wrapped()
}

fn label_size(theme: &Theme) -> f32 {
    // A base size set larger than the default grows the labels with it.
    wex_core::design::ty::snap(theme.font_size - 2.0).max(wex_core::design::ty::CAPTION)
}

impl DeskIcons {
    fn new(state_path: PathBuf) -> DeskIcons {
        let view = DesktopView::parse(&std::fs::read_to_string(&state_path).unwrap_or_default());
        DeskIcons {
            items: Vec::new(),
            cells: Vec::new(),
            label_sizes: Vec::new(),
            view,
            state_path,
            grid: Grid::new(Rect::new(0.0, 0.0, 800.0, 600.0), IconSize::Medium),
            selected: HashSet::new(),
            focus: None,
            anchor: None,
            hover: None,
            bitmaps: HashMap::new(),
            px: 48,
            generation: 0,
            scanning: false,
            rescan: false,
            press: None,
            band: None,
            rename: None,
            typed: String::new(),
            typed_at: None,
            cut: HashSet::new(),
            select_after_scan: Vec::new(),
            rename_new_folder: false,
            tracking_mouse: false,
            stats: DeskStats::default(),
            _watcher: None,
            look: std::cell::RefCell::new(None),
        }
    }

    fn save(&self) {
        if let Some(dir) = self.state_path.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        let _ = std::fs::write(&self.state_path, self.view.to_text());
    }

    /// A scan is running (icons may still be coming).
    pub fn busy(&self) -> bool {
        self.scanning
    }

    pub fn keys(&self) -> Vec<String> {
        self.items.iter().map(|i| i.key.clone()).collect()
    }

    pub fn index_of(&self, key: &str) -> Option<usize> {
        self.items.iter().position(|i| i.key.eq_ignore_ascii_case(key))
    }

    /// Selected items in display order.
    pub fn selection(&self) -> Vec<usize> {
        let mut v: Vec<usize> = self.selected.iter().copied().filter(|&i| i < self.items.len()).collect();
        v.sort_by_key(|&i| self.grid.index(self.cells[i]));
        v
    }

    pub fn selected_keys(&self) -> Vec<String> {
        self.selection().into_iter().map(|i| self.items[i].key.clone()).collect()
    }

    /// The area an item takes: its icon and its label.
    /// The icons as they would be drawn now ([`Shell::desk_paint`]).
    fn look(&self, focused: bool) -> Look {
        let items = (0..self.items.len().min(self.cells.len()))
            .map(|i| {
                let it = &self.items[i];
                let selected = self.selected.contains(&i);
                let focus = self.focus == Some(i);
                let cell = self.grid.rect(self.cells[i]);
                // A selected, focused name is drawn whole, down below its cell.
                let full = selected && focus;
                let area = Rect::new(cell.x - 6.0, cell.y - 6.0, cell.w + 12.0, if full { 100_000.0 } else { cell.h + 12.0 });
                ItemLook {
                    area,
                    name: it.name.clone(),
                    stamp: it.stamp.clone(),
                    drawn: self.bitmaps.contains_key(&it.stamp),
                    selected,
                    hover: self.hover == Some(i),
                    focus: focus && focused,
                    cut: self.cut.contains(&it.key.to_lowercase()),
                }
            })
            .collect();
        Look {
            shown: self.view.show_icons,
            focused,
            items,
            band: self.band.as_ref().map(|(a, b, _)| dk::band(*a, *b)),
            rename: self.rename.as_ref().map(|rn| rn.rect),
        }
    }

    pub fn item_rect(&self, i: usize) -> Rect {
        let size = self.view.size;
        let icon = self.grid.icon_rect(self.cells[i], size);
        let label = self.grid.label_rect(self.cells[i], size);
        let (w, h) = self.label_sizes.get(i).copied().unwrap_or((label.w, 16.0));
        let w = (w + 6.0).min(self.grid.cell_w - 2.0).max(icon.w);
        let cell = self.grid.rect(self.cells[i]);
        let x = cell.x + (cell.w - w) / 2.0;
        Rect::new(x, icon.y - 3.0, w, label.y - icon.y + h + 6.0)
    }

    pub fn hit(&self, p: Point) -> Option<usize> {
        if !self.view.show_icons {
            return None;
        }
        (0..self.items.len()).rev().find(|&i| self.item_rect(i).contains(p))
    }

    fn measure_labels(&mut self, gfx: &Gfx, theme: &Theme) {
        let style = label_style(theme);
        let line = gfx.measure("Ag", &style).1;
        let max_w = self.grid.cell_w - 6.0;
        self.label_sizes = self
            .items
            .iter()
            .map(|it| {
                let (w, h) = gfx.measure_wrapped(&it.name, &style, max_w);
                (w, h.min(line * 2.0 + 1.0))
            })
            .collect();
    }
}

impl Shell {
    fn desk_hwnd(&self) -> Option<HWND> {
        self.desktop.as_ref().map(|d| d.hwnd)
    }

    /// The desktop's scale and the primary monitor's work area in desktop-window DIPs.
    fn desk_area(&self) -> Option<(f32, Rect)> {
        let d = self.desktop.as_ref()?;
        // The clock and widgets take the top and the right.
        if let Some(w) = self.widget_layout() {
            return Some((d.scale(), w.icons));
        }
        let scale = d.scale();
        let origin = d.origin();
        let work = window::primary_monitor().map(|m| m.work).unwrap_or(origin);
        let r = Rect::new(
            (work.left - origin.left) as f32 / scale,
            (work.top - origin.top) as f32 / scale,
            work.width() as f32 / scale,
            work.height() as f32 / scale,
        );
        Some((scale, r))
    }

    /// Start showing desktop icons (shell mode only: next to explorer, it owns the desktop).
    pub fn desk_init(&mut self) {
        if self.mode != Mode::Shell || self.desktop.is_none() || self.desk.is_some() {
            return;
        }
        let state_path = match &self.opts.selftest {
            Some(dir) => dir.join("desktop.txt"),
            None => paths::state_dir().join("desktop.txt"),
        };
        let mut desk = DeskIcons::new(state_path);
        let hwnd = self.desk_hwnd().unwrap_or_default();
        desk._watcher = watch::start_dirs(deskitems::desktop_folders(), hwnd, WM_WEX_DESKCHANGED, false);
        unsafe {
            let _ = AddClipboardFormatListener(hwnd);
        }
        self.desk = Some(desk);
        self.desk_layout();
        self.desk_rescan();
    }

    /// Fit the grid to the work area and the icon size, and place the icons.
    pub fn desk_layout(&mut self) {
        let Some((scale, area)) = self.desk_area() else { return };
        let gfx = self.gfx.clone();
        let theme = self.cfg.theme.clone();
        let Some(desk) = &mut self.desk else { return };
        desk.grid = Grid::new(area, desk.view.size);
        desk.px = (desk.view.size.icon() * scale).round() as u32;
        let keys = desk.keys();
        desk.cells = dk::arrange(&keys, &desk.view.cells, &desk.grid, desk.view.auto_arrange);
        let cells: HashMap<String, Cell> = keys.into_iter().zip(desk.cells.iter().copied()).collect();
        if cells != desk.view.cells {
            desk.view.cells = cells;
            desk.save();
        }
        desk.measure_labels(&gfx, &theme);
        self.desk_invalidate_all();
    }

    /// Redraw the desktop window, icons or not.
    pub fn desk_invalidate_all(&self) {
        if let Some(d) = &self.desktop {
            shell::invalidate(d.hwnd);
            if let Some(desk) = &self.desk {
                let focused = unsafe { GetFocus() } == d.hwnd;
                desk.look.replace(Some(desk.look(focused)));
            }
        }
    }

    /// Redraw what changed about the icons since the last time: the icons
    /// whose look changed, the rubber band and the rename box.
    pub fn desk_invalidate(&self) {
        let Some(h) = self.desk_hwnd() else { return };
        let Some(desk) = &self.desk else {
            shell::invalidate(h);
            return;
        };
        let focused = unsafe { GetFocus() } == h;
        let now = desk.look(focused);
        let before = desk.look.replace(Some(now.clone()));
        let Some(before) = before else {
            shell::invalidate(h);
            return;
        };
        let scale = self.desktop.as_ref().map(|d| d.scale()).unwrap_or(1.0);
        for r in changed_areas(&before, &now) {
            let r = self.desk_flip_rect(r);
            let px = windows::Win32::Foundation::RECT {
                left: (r.x * scale).floor() as i32,
                top: (r.y * scale).floor() as i32,
                right: ((r.x + r.w) * scale).ceil() as i32,
                bottom: ((r.y + r.h) * scale).ceil() as i32,
            };
            unsafe {
                let _ = windows::Win32::Graphics::Gdi::InvalidateRect(Some(h), Some(&px), false);
            }
        }
    }

    /// Read the desktop again (icons that did not change are kept).
    pub fn desk_rescan(&mut self) {
        let Some(hwnd) = self.desk_hwnd() else { return };
        let Some(desk) = &mut self.desk else { return };
        if desk.scanning {
            desk.rescan = true;
            return;
        }
        desk.scanning = true;
        desk.generation += 1;
        desk.stats.scan_started.get_or_insert_with(Instant::now);
        let known: HashSet<String> = desk.bitmaps.keys().cloned().collect();
        deskitems::spawn_scan(hwnd, desk.generation, desk.px, known);
    }

    pub fn desk_scanned(&mut self, msg: DeskMsg) {
        let gfx = self.gfx.clone();
        let Some(desk) = &mut self.desk else { return };
        match msg {
            DeskMsg::Items { generation, items, ms } if generation == desk.generation => {
                desk.stats.last_scan_ms = ms;
                self.desk_apply_items(items);
            }
            DeskMsg::Icons { generation, px, icons } if generation == desk.generation && px == desk.px => {
                for (stamp, pixels) in icons {
                    let img = DecodedImage { width: px, height: px, stride: px * 4, pixels, source_size: (px, px) };
                    match gfx.bitmap_from_pixels(&img) {
                        Ok(b) => {
                            desk.bitmaps.insert(stamp, b);
                        }
                        Err(e) => log::warn(&format!("desktop icon upload failed: {e}")),
                    }
                }
                self.desk_invalidate();
            }
            DeskMsg::Done { generation, extracted, ms } if generation == desk.generation => {
                desk.scanning = false;
                desk.stats.scans += 1;
                desk.stats.last_icons_ms = ms;
                desk.stats.icons_extracted = extracted;
                if let Some(t) = desk.stats.scan_started.take() {
                    desk.stats.last_total_ms = t.elapsed().as_secs_f64() * 1000.0;
                }
                log::info(&format!(
                    "desktop: {} items listed in {:.1} ms, {} icons in {:.1} ms",
                    desk.items.len(),
                    desk.stats.last_scan_ms,
                    extracted,
                    ms
                ));
                if std::mem::take(&mut desk.rescan) {
                    self.desk_rescan();
                }
                self.desk_invalidate();
            }
            _ => {}
        }
    }

    /// New list of items: sort, place, and carry the selection over by key.
    fn desk_apply_items(&mut self, items: Vec<DeskItem>) {
        let Some(desk) = &mut self.desk else { return };
        let key_of = |d: &DeskIcons, i: Option<usize>| i.and_then(|i| d.items.get(i)).map(|it| it.key.to_lowercase());
        let mut want: HashSet<String> = desk.selected.iter().filter_map(|&i| desk.items.get(i)).map(|it| it.key.to_lowercase()).collect();
        let (focus, anchor) = (key_of(desk, desk.focus), key_of(desk, desk.anchor));
        let renaming = desk.rename.as_ref().map(|r| r.key.to_lowercase());
        let before: HashSet<String> = desk.items.iter().map(|i| i.key.to_lowercase()).collect();
        let fresh_select = !desk.select_after_scan.is_empty();
        if fresh_select {
            want = desk.select_after_scan.iter().cloned().collect();
        }

        let infos: Vec<SortInfo> = items
            .iter()
            .map(|it| SortInfo {
                name: it.name.clone(),
                system: it.system,
                folder: it.folder,
                size: it.size,
                modified: it.modified,
                kind: it.kind.clone(),
            })
            .collect();
        let order = dk::sort_order(&infos, desk.view.sort);
        let mut slots: Vec<Option<DeskItem>> = items.into_iter().map(Some).collect();
        desk.items = order.into_iter().filter_map(|i| slots[i].take()).collect();
        let live: HashSet<&String> = desk.items.iter().map(|i| &i.stamp).collect();
        desk.bitmaps.retain(|k, _| live.contains(k));

        let find = |d: &DeskIcons, k: &Option<String>| k.as_ref().and_then(|k| d.items.iter().position(|i| i.key.to_lowercase() == *k));
        desk.selected = desk.items.iter().enumerate().filter(|(_, it)| want.contains(&it.key.to_lowercase())).map(|(i, _)| i).collect();
        if fresh_select {
            let found = desk.selected.iter().copied().min();
            if found.is_some() {
                desk.select_after_scan.clear();
                desk.focus = found;
                desk.anchor = found;
            }
        } else {
            desk.focus = find(desk, &focus);
            desk.anchor = find(desk, &anchor);
        }
        desk.hover = None;
        if renaming.is_some() && find(desk, &renaming).is_none() {
            desk.rename = None;
        }
        desk.cut = fileops::cut_keys().into_iter().map(|k| k.to_lowercase()).collect();
        let new_folder = if desk.rename_new_folder && !before.is_empty() {
            desk.items.iter().position(|it| it.folder && !it.system && !before.contains(&it.key.to_lowercase()))
        } else {
            None
        };
        self.desk_layout();
        if let Some(i) = new_folder {
            if let Some(desk) = &mut self.desk {
                desk.rename_new_folder = false;
                desk.selected = HashSet::from([i]);
                desk.focus = Some(i);
                desk.anchor = Some(i);
            }
            self.desk_start_rename(i);
        }
    }

    /// Draw the icons on top of the wallpaper.
    pub fn desk_paint(desk: &mut DeskIcons, p: &mut Painter, theme: &Theme, caret_on: bool, focused: bool) {
        if !desk.view.show_icons {
            return;
        }
        let style = label_style(theme);
        let symbols_on = theme.app_icons == wex_core::config::AppIcons::Symbols;
        let shadow = Color::BLACK.with_alpha(0.62);
        let white = Color::parse("#FFFFFF").unwrap();
        // Names: white with a soft shadow, or on a bright wallpaper dark ink
        // with a soft light glow.
        let (ink, halo) = if theme.light_wallpaper && !theme.high_contrast {
            (Color::parse("#1A1B20").unwrap(), Color::WHITE.with_alpha(0.7))
        } else {
            (white, shadow)
        };
        let size = desk.view.size;
        let gfx = p.gfx;
        let line = gfx.measure("Ag", &style).1;
        for i in 0..desk.items.len() {
            let it = &desk.items[i];
            let icon = desk.grid.icon_rect(desk.cells[i], size);
            let r = desk.item_rect(i);
            let selected = desk.selected.contains(&i);
            let sel_r = wex_core::design::shape::CONTROL;
            if selected {
                let a = if focused { 0.30 } else { 0.18 };
                p.fill_round(r, sel_r, white.with_alpha(a * 0.8));
                p.stroke_round(r.inset(0.5, 0.5), sel_r - 0.5, white.with_alpha(if focused { 0.45 } else { 0.25 }), 1.0);
            } else if desk.hover == Some(i) {
                p.fill_round(r, sel_r, white.with_alpha(0.14));
            } else if desk.focus == Some(i) && focused {
                p.stroke_round(r.inset(0.5, 0.5), sel_r - 0.5, white.with_alpha(0.35), 1.0);
            }
            let faded = desk.cut.contains(&it.key.to_lowercase());
            let material = if symbols_on { desk_symbol(it, &theme.tokens) } else { None };
            if let Some((sym, bg, fg)) = material {
                // A line symbol on a quiet rounded square, like the rest of the shell.
                let a = if faded { 0.5 } else { 1.0 };
                let r = super::mat::scaled(icon, 0.86);
                let radius = (r.h * 0.28).round();
                p.fill_round(r, radius, bg.with_alpha(bg.a * a));
                if desk.hover == Some(i) {
                    p.fill_round(r, radius, fg.with_alpha(0.08));
                }
                p.text(&sym.to_string(), r, &super::mat::sym((r.h * 0.52).round()), fg.with_alpha(a));
            } else {
                match desk.bitmaps.get(&it.stamp) {
                    Some(b) => p.icon(b, icon, if faded { 0.5 } else { 1.0 }),
                    None => p.fill_round(icon.inset(icon.w * 0.12, icon.h * 0.12), 4.0, white.with_alpha(0.12)),
                }
            }
            if it.link && material.is_none() {
                let s = (icon.w * 0.34).max(11.0).round();
                let b = Rect::new(icon.x, icon.bottom() - s, s, s);
                p.fill_round(b, 2.0, white);
                let arrow = TextStyle::new("Segoe UI Symbol", s * 0.8).align(Align::Center);
                p.text("\u{2197}", b, &arrow, Color::parse("#1A5FB4").unwrap());
            }
            if desk.rename.as_ref().is_some_and(|rn| rn.key == it.key) {
                continue;
            }
            let label = desk.grid.label_rect(desk.cells[i], size);
            // Selected and focused: the whole name; otherwise two lines.
            let full = selected && desk.focus == Some(i);
            let max_h = if full { 1000.0 } else { line * 2.0 + 1.0 };
            let w = desk.grid.cell_w - 6.0;
            let x = desk.grid.rect(desk.cells[i]).x + 3.0;
            if let Ok(layout) = gfx.layout(&it.name, &style, w, max_h) {
                if full {
                    let mut m = windows::Win32::Graphics::DirectWrite::DWRITE_TEXT_METRICS::default();
                    unsafe {
                        let _ = layout.GetMetrics(&mut m);
                    }
                    if m.height > line * 2.0 + 1.0 {
                        let bg = Rect::new(x + (w - m.width) / 2.0 - 3.0, label.y - 1.0, m.width + 6.0, m.height + 2.0);
                        p.fill_round(bg, 6.0, if ink == white { Color::BLACK.with_alpha(0.45) } else { Color::WHITE.with_alpha(0.6) });
                    }
                } else {
                    p.push_clip(Rect::new(x - 2.0, label.y - 2.0, w + 4.0, max_h + 4.0));
                }
                // A soft halo all round the text, and a drop below it, keep
                // names readable on any wallpaper, busy or bright.
                for (dx, dy) in [(-1.0, 0.0), (1.0, 0.0), (0.0, -1.0), (0.0, 1.0), (-0.7, -0.7), (0.7, -0.7), (-0.7, 0.7), (0.7, 0.7)] {
                    p.text_layout(&layout, x + dx, label.y + dy, halo.with_alpha(halo.a * 0.42));
                }
                p.text_layout(&layout, x, label.y + 1.6, halo.with_alpha(halo.a * 0.8));
                p.text_layout(&layout, x, label.y, if faded { ink.with_alpha(0.6) } else { ink });
                if !full {
                    p.pop_clip();
                }
            }
        }
        if let Some((a, b, _)) = &desk.band {
            let r = dk::band(*a, *b);
            p.fill_rect(r, theme.accent.with_alpha(0.25));
            p.stroke_round(r, 0.0, theme.accent, 1.0);
        }
        if let Some(rn) = &mut desk.rename {
            let r = rn.rect;
            p.fill_round(r, 3.0, theme.tokens.solid(theme.tokens.flyout));
            rn.text.paint(p, r, theme, true, caret_on);
        }
    }

    /// The icons (and the item under the cursor) for the self-test, in screen pixels.
    pub fn desk_item_screen_center(&self, key: &str) -> Option<(i32, i32)> {
        let desk = self.desk.as_ref()?;
        let d = self.desktop.as_ref()?;
        let i = desk.index_of(key)?;
        let r = self.desk_flip_rect(desk.grid.icon_rect(desk.cells[i], desk.view.size));
        let (scale, origin) = (d.scale(), d.origin());
        Some((origin.left + ((r.x + r.w / 2.0) * scale) as i32, origin.top + ((r.y + r.h / 2.0) * scale) as i32))
    }

    pub fn desk_background_screen_point(&self) -> Option<(i32, i32)> {
        let desk = self.desk.as_ref()?;
        let d = self.desktop.as_ref()?;
        // A free cell far from the icons, near the middle of the work area
        // (the nearest free one when an icon sits there).
        let g = &desk.grid;
        let want = (g.cols * 2 / 3, g.rows / 2);
        let free = |c: &(u32, u32)| !desk.cells.contains(c);
        let dist = |c: &(u32, u32)| c.0.abs_diff(want.0) + c.1.abs_diff(want.1);
        let c = (0..g.cols).flat_map(|x| (0..g.rows).map(move |y| (x, y))).filter(free).min_by_key(dist)?;
        let r = self.desk_flip_rect(g.rect(c));
        let (scale, origin) = (d.scale(), d.origin());
        Some((origin.left + ((r.x + r.w / 2.0) * scale) as i32, origin.top + ((r.y + r.h / 2.0) * scale) as i32))
    }

    fn desk_point(&self, lp: LPARAM) -> Point {
        let scale = self.desktop.as_ref().map(|d| d.scale()).unwrap_or(1.0);
        // Where the icons have it (they are drawn mirrored right to left).
        self.desk_flip_point(Point::new(x_of(lp) as f32 / scale, y_of(lp) as f32 / scale))
    }

    /// A point where the icons have it, on screen.
    fn desk_to_screen(&self, p: Point) -> (i32, i32) {
        let p = self.desk_flip_point(p);
        match &self.desktop {
            Some(d) => (d.origin().left + (p.x * d.scale()) as i32, d.origin().top + (p.y * d.scale()) as i32),
            None => (0, 0),
        }
    }

    pub fn desk_message(&mut self, hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> Option<LRESULT> {
        self.desk.as_ref()?;
        match msg {
            deskitems::WM_WEX_DESKSCAN => {
                let m = unsafe { Box::from_raw(lp.0 as *mut DeskMsg) };
                self.desk_scanned(*m);
                Some(LRESULT(0))
            }
            WM_WEX_DESKCHANGED => {
                // Changes come in bursts (a copy touches a file many times).
                unsafe { SetTimer(Some(hwnd), TIMER_DESKSCAN, 150, None) };
                Some(LRESULT(0))
            }
            WM_TIMER if wp.0 == TIMER_DESKSCAN => {
                unsafe {
                    let _ = KillTimer(Some(hwnd), TIMER_DESKSCAN);
                }
                self.desk_rescan();
                Some(LRESULT(0))
            }
            fileops::WM_WEX_FILEOP => {
                let done = unsafe { Box::from_raw(lp.0 as *mut FileOpDone) };
                self.desk_fileop_done(*done);
                Some(LRESULT(0))
            }
            WM_CLIPBOARDUPDATE => {
                self.hub_clipboard_changed(hwnd);
                let cut: HashSet<String> = fileops::cut_keys().into_iter().map(|k| k.to_lowercase()).collect();
                if let Some(desk) = &mut self.desk {
                    if desk.cut != cut {
                        desk.cut = cut;
                        self.desk_invalidate();
                    }
                }
                Some(LRESULT(0))
            }
            WM_LBUTTONDOWN => {
                self.close_menu();
                self.desk_left_down(hwnd, self.desk_point(lp), wp, false);
                Some(LRESULT(0))
            }
            WM_LBUTTONDBLCLK => {
                let pt = self.desk_point(lp);
                let hit = self.desk.as_ref().and_then(|d| d.hit(pt));
                if hit.is_some() {
                    self.desk_open_selection();
                } else {
                    self.desk_left_down(hwnd, pt, wp, true);
                }
                Some(LRESULT(0))
            }
            WM_MOUSEMOVE => {
                self.desk_mouse_move(hwnd, self.desk_point(lp));
                Some(LRESULT(0))
            }
            WM_LBUTTONUP => {
                self.desk_left_up();
                Some(LRESULT(0))
            }
            WM_CAPTURECHANGED => {
                if let Some(desk) = &mut self.desk {
                    if desk.press.take().is_some() || desk.band.take().is_some() {
                        self.desk_invalidate();
                    }
                }
                Some(LRESULT(0))
            }
            WM_MOUSELEAVE => {
                if let Some(desk) = &mut self.desk {
                    desk.tracking_mouse = false;
                    if desk.hover.take().is_some() {
                        self.desk_invalidate();
                    }
                }
                Some(LRESULT(0))
            }
            WM_RBUTTONDOWN => {
                self.close_menu();
                self.desk_commit_rename();
                let pt = self.desk_point(lp);
                unsafe {
                    let _ = SetFocus(Some(hwnd));
                }
                let ctrl = wp.0 & 0x0008 != 0;
                if let Some(desk) = &mut self.desk {
                    match desk.hit(pt) {
                        Some(i) if !desk.selected.contains(&i) => {
                            desk.selected = HashSet::from([i]);
                            desk.focus = Some(i);
                            desk.anchor = Some(i);
                        }
                        Some(i) => desk.focus = Some(i),
                        None if !ctrl => desk.selected.clear(),
                        None => {}
                    }
                }
                self.desk_invalidate();
                Some(LRESULT(0))
            }
            WM_RBUTTONUP => {
                let pt = self.desk_point(lp);
                let on_item = self.desk.as_ref().is_some_and(|d| d.hit(pt).is_some() && !d.selected.is_empty());
                let at = self.desk_to_screen(pt);
                self.desk_menu(at, on_item);
                Some(LRESULT(0))
            }
            WM_KEYDOWN | WM_SYSKEYDOWN => {
                let handled = self.desk_key(hwnd, VIRTUAL_KEY(wp.0 as u16), msg == WM_SYSKEYDOWN);
                if handled {
                    Some(LRESULT(0))
                } else {
                    None
                }
            }
            WM_CHAR => {
                self.desk_char(wp.0 as u16);
                Some(LRESULT(0))
            }
            WM_SETFOCUS | WM_KILLFOCUS => {
                if msg == WM_KILLFOCUS {
                    self.desk_commit_rename();
                }
                self.desk_invalidate_all();
                None
            }
            _ => None,
        }
    }

    fn desk_left_down(&mut self, hwnd: HWND, pt: Point, wp: WPARAM, double: bool) {
        // A click inside the rename box edits; anywhere else ends the rename.
        if let Some(rn) = self.desk.as_mut().and_then(|d| d.rename.as_mut()) {
            if rn.rect.contains(pt) {
                let shift = wp.0 & 0x0004 != 0;
                rn.text.mouse_down(&self.gfx, pt, shift, double);
                self.desk_invalidate();
                return;
            }
        }
        self.desk_commit_rename();
        unsafe {
            let _ = SetFocus(Some(hwnd));
            SetCapture(hwnd);
        }
        let (ctrl, shift) = (wp.0 & 0x0008 != 0, wp.0 & 0x0004 != 0);
        let Some(desk) = &mut self.desk else { return };
        let hit = desk.hit(pt);
        let mut select_on_release = false;
        match hit {
            Some(i) => {
                if desk.selected.contains(&i) && !ctrl && !shift {
                    select_on_release = desk.selected.len() > 1;
                } else {
                    desk.selected = dk::click_select(&desk.selected, desk.anchor, i, ctrl, shift);
                }
                if !shift || desk.anchor.is_none() {
                    desk.anchor = Some(i);
                }
                desk.focus = Some(i);
            }
            None => {
                if !ctrl {
                    desk.selected.clear();
                }
                desk.band = Some((pt, pt, desk.selected.clone()));
            }
        }
        desk.press = Some(Press { pt, item: hit, moved: false, select_on_release });
        self.desk_invalidate();
    }

    fn desk_mouse_move(&mut self, hwnd: HWND, pt: Point) {
        let scale = self.desktop.as_ref().map(|d| d.scale()).unwrap_or(1.0);
        if let Some(rn) = self.desk.as_mut().and_then(|d| d.rename.as_mut()) {
            if rn.text.is_dragging() {
                rn.text.mouse_move(&self.gfx, pt);
                self.desk_invalidate();
                return;
            }
        }
        let Some(desk) = &mut self.desk else { return };
        if let Some(press) = &mut desk.press {
            let (dx, dy) = unsafe { (GetSystemMetrics(SM_CXDRAG) as f32 / scale, GetSystemMetrics(SM_CYDRAG) as f32 / scale) };
            if !press.moved && ((pt.x - press.pt.x).abs() > dx || (pt.y - press.pt.y).abs() > dy) {
                press.moved = true;
                if press.item.is_some() {
                    let start = press.pt;
                    desk.press = None;
                    unsafe {
                        let _ = ReleaseCapture();
                    }
                    self.desk_begin_drag(start);
                    return;
                }
            }
            if let Some((a, _, base)) = desk.band.take() {
                let rects: Vec<Rect> = (0..desk.items.len()).map(|i| desk.item_rect(i)).collect();
                let mut sel = base.clone();
                sel.extend(dk::in_band(&rects, dk::band(a, pt)));
                desk.selected = sel;
                desk.band = Some((a, pt, base));
                self.desk_invalidate();
            }
            return;
        }
        let hover = desk.hit(pt);
        if !desk.tracking_mouse {
            let mut tme = TRACKMOUSEEVENT {
                cbSize: std::mem::size_of::<TRACKMOUSEEVENT>() as u32,
                dwFlags: TME_LEAVE,
                hwndTrack: hwnd,
                dwHoverTime: 0,
            };
            unsafe {
                let _ = TrackMouseEvent(&mut tme);
            }
            desk.tracking_mouse = true;
        }
        if hover != desk.hover {
            desk.hover = hover;
            self.desk_invalidate();
        }
    }

    fn desk_left_up(&mut self) {
        if let Some(rn) = self.desk.as_mut().and_then(|d| d.rename.as_mut()) {
            if rn.text.is_dragging() {
                rn.text.mouse_up();
                return;
            }
        }
        let Some(desk) = &mut self.desk else { return };
        let press = desk.press.take();
        desk.band = None;
        if let Some(Press { item: Some(i), moved: false, select_on_release: true, .. }) = press {
            desk.selected = HashSet::from([i]);
        }
        unsafe {
            let _ = ReleaseCapture();
        }
        self.desk_invalidate();
    }

    fn desk_key(&mut self, hwnd: HWND, vk: VIRTUAL_KEY, sys: bool) -> bool {
        let down = |k: VIRTUAL_KEY| unsafe { GetKeyState(k.0 as i32) } < 0;
        let (ctrl, shift, alt) = (down(VK_CONTROL), down(VK_SHIFT), sys || down(VK_MENU));
        // Renaming: keys go to the text box.
        if let Some(rn) = self.desk.as_mut().and_then(|d| d.rename.as_mut()) {
            match rn.text.key(hwnd, vk) {
                TextInput::Submit => self.desk_commit_rename(),
                TextInput::Cancel => {
                    if let Some(d) = &mut self.desk {
                        d.rename = None;
                    }
                }
                _ => {}
            }
            self.desk_invalidate();
            return true;
        }
        if alt && vk == VK_RETURN {
            self.desk_command_on_selection(cmd::PROPERTIES);
            return true;
        }
        if alt {
            return false;
        }
        let Some(desk) = &mut self.desk else { return false };
        let n = desk.items.len();
        let dir = match vk {
            VK_LEFT => Some(Dir::Left),
            VK_RIGHT => Some(Dir::Right),
            VK_UP => Some(Dir::Up),
            VK_DOWN => Some(Dir::Down),
            _ => None,
        };
        if let Some(dir) = dir {
            if n == 0 {
                return true;
            }
            let target = match desk.focus {
                Some(f) if f < n => dk::navigate(&desk.cells, f, dir).unwrap_or(f),
                _ => (0..n).min_by_key(|&i| desk.grid.index(desk.cells[i])).unwrap_or(0),
            };
            self.desk_move_focus(target, ctrl, shift);
            return true;
        }
        match vk {
            VK_HOME | VK_END if n > 0 => {
                let by_pos = (0..n).map(|i| (desk.grid.index(desk.cells[i]), i));
                let target = if vk == VK_HOME { by_pos.min().map(|p| p.1) } else { by_pos.max().map(|p| p.1) };
                if let Some(t) = target {
                    self.desk_move_focus(t, ctrl, shift);
                }
            }
            VK_SPACE => {
                if let Some(f) = desk.focus {
                    // Ctrl+Space toggles; Space alone selects.
                    let was = ctrl && desk.selected.remove(&f);
                    if !was {
                        desk.selected.insert(f);
                    }
                    self.desk_invalidate();
                }
            }
            VK_RETURN => self.desk_open_selection(),
            VK_F2 => {
                if let Some(f) = desk.focus.filter(|f| desk.selected.contains(f)) {
                    self.desk_start_rename(f);
                }
            }
            VK_F5 => self.desk_rescan(),
            VK_DELETE => self.desk_delete(shift),
            VK_ESCAPE => {
                desk.selected.clear();
                self.desk_invalidate();
            }
            VK_APPS => self.desk_keyboard_menu(),
            VK_F10 if shift => self.desk_keyboard_menu(),
            _ if ctrl => match vk.0 {
                0x41 => {
                    desk.selected = (0..n).collect();
                    self.desk_invalidate();
                }
                0x43 => self.desk_clipboard(false),
                0x58 => self.desk_clipboard(true),
                0x56 => self.desk_paste(),
                _ => return false,
            },
            _ => return false,
        }
        true
    }

    fn desk_move_focus(&mut self, target: usize, ctrl: bool, shift: bool) {
        let Some(desk) = &mut self.desk else { return };
        desk.focus = Some(target);
        if shift {
            let anchor = desk.anchor.unwrap_or(target);
            // The range in display order, between the anchor and the target.
            let (a, b) = (desk.grid.index(desk.cells[anchor]), desk.grid.index(desk.cells[target]));
            let (lo, hi) = (a.min(b), a.max(b));
            let range = (0..desk.items.len()).filter(|&i| (lo..=hi).contains(&desk.grid.index(desk.cells[i])));
            if ctrl {
                desk.selected.extend(range);
            } else {
                desk.selected = range.collect();
            }
        } else if !ctrl {
            desk.selected = HashSet::from([target]);
            desk.anchor = Some(target);
        }
        if let Some(h) = self.desk_hwnd() {
            wex_win::uia::focus_changed(h, wex_core::a11y::id(1, target));
        }
        self.desk_invalidate();
    }

    pub fn desktop_a11y(&mut self) -> Option<wex_core::a11y::Tree> {
        use wex_core::a11y::{id, Node, Role, Tree};
        let (scale, origin) = self.desktop.as_ref().map(|d| (d.scale(), d.origin()))?;
        let mut t = Tree::new(Role::List, tr("Desktop"), origin);
        self.widget_a11y(&mut t, origin, scale);
        let Some(desk) = self.desk.as_ref() else { return Some(t) };
        if !desk.view.show_icons {
            return Some(t);
        }
        let has_focus = unsafe { windows::Win32::UI::Input::KeyboardAndMouse::GetFocus() } == self.desktop.as_ref()?.hwnd;
        for (i, item) in desk.items.iter().enumerate() {
            let r = super::a11y::to_px(origin, scale, self.desk_flip_rect(desk.item_rect(i)));
            let focused = has_focus && desk.focus == Some(i);
            t.add(
                0,
                Node::item(id(1, i), Role::ListItem, item.name.clone(), r).with_selected(desk.selected.contains(&i)).with_focus(focused),
            );
        }
        Some(t)
    }

    pub fn desktop_a11y_act(&mut self, node: u32, action: wex_core::a11y::Action) {
        use wex_core::a11y::Action;
        let (cat, i) = wex_core::a11y::split_id(node);
        if cat == super::widgets::A11Y {
            self.widget_a11y_act(i, action);
            return;
        }
        if cat != 1 || self.desk.as_ref().is_none_or(|d| i >= d.items.len()) {
            return;
        }
        match action {
            Action::Invoke => {
                self.desk_move_focus(i, false, false);
                self.desk_open_selection();
            }
            Action::Select | Action::Focus => self.desk_move_focus(i, false, false),
            _ => {}
        }
    }

    fn desk_char(&mut self, unit: u16) {
        if let Some(rn) = self.desk.as_mut().and_then(|d| d.rename.as_mut()) {
            rn.text.char(unit);
            self.desk_invalidate();
            return;
        }
        let Some(c) = char::from_u32(unit as u32).filter(|c| !c.is_control()) else { return };
        let Some(desk) = &mut self.desk else { return };
        // Type-to-find: letters typed in quick succession build one prefix.
        if desk.typed_at.is_none_or(|t| t.elapsed().as_millis() > 1000) {
            desk.typed.clear();
        }
        desk.typed_at = Some(Instant::now());
        desk.typed.push(c);
        let names: Vec<String> = desk.items.iter().map(|i| i.name.clone()).collect();
        if let Some(i) = dk::find_prefix(&names, &desk.typed, desk.focus) {
            self.desk_move_focus(i, false, false);
        }
    }

    pub fn desk_open_selection(&mut self) {
        let keys = self.desk.as_ref().map(|d| d.selected_keys()).unwrap_or_default();
        for k in keys {
            let file = if k.starts_with("::") { format!("shell:{k}") } else { k };
            self.launch_simple(&file, "", Origin::Menu);
        }
    }

    fn desk_start_rename(&mut self, i: usize) {
        let theme = self.cfg.theme.clone();
        let gfx = self.gfx.clone();
        let Some(desk) = &mut self.desk else { return };
        let Some(it) = desk.items.get(i) else { return };
        if !it.can_rename {
            return;
        }
        let mut text = TextBox::new(TextStyle::new(&theme.font_family, label_size(&theme)));
        text.edit.set_text(&it.edit_name);
        // Select the name without its extension, like Explorer.
        let stem = if it.folder || it.system {
            it.edit_name.len()
        } else {
            it.edit_name.rfind('.').filter(|&p| p > 0).unwrap_or(it.edit_name.len())
        };
        text.edit.move_to(0, false);
        text.edit.move_to(stem, true);
        let label = desk.grid.label_rect(desk.cells[i], desk.view.size);
        let cell = desk.grid.rect(desk.cells[i]);
        let w = (gfx.measure(&it.edit_name, &text.style).0 + 26.0).clamp(cell.w + 20.0, cell.w * 2.6);
        let rect = Rect::new(cell.x + (cell.w - w) / 2.0, label.y - 2.0, w, label_size(&theme) * 2.4);
        desk.rename = Some(Rename { key: it.key.clone(), original: it.edit_name.clone(), text, rect });
        self.desk_invalidate();
    }

    /// Finish an inline rename: rename the item if the name changed.
    pub fn desk_commit_rename(&mut self) {
        let Some(rn) = self.desk.as_mut().and_then(|d| d.rename.take()) else { return };
        let name = rn.text.edit.text().trim().to_owned();
        self.desk_invalidate();
        if name.is_empty() || name == rn.original {
            return;
        }
        if let Some(desk) = &mut self.desk {
            desk.select_after_scan.clear();
        }
        let name = wex_core::desktop::keep_hidden_extension(&rn.key, &rn.original, name);
        self.desk_fileop(FileOp::Rename { key: rn.key, name });
    }

    pub fn desk_fileop(&mut self, op: FileOp) {
        let Some(hwnd) = self.desk_hwnd() else { return };
        log::info(&format!("desktop {}: {op:?}", op.name()));
        fileops::spawn(op, hwnd, hwnd, if self.selftest.is_some() { fileops::Ui::Quiet } else { fileops::Ui::Normal });
    }

    fn desk_fileop_done(&mut self, done: FileOpDone) {
        log::info(&format!(
            "desktop {} {} in {:.1} ms{}",
            done.op.name(),
            if done.ok { "done" } else { "failed" },
            done.ms,
            done.error.as_deref().map(|e| format!(": {e}")).unwrap_or_default()
        ));
        if let Some(desk) = &mut self.desk {
            desk.stats.fileops += 1;
            desk.stats.last_fileop = Some((done.op.name().to_owned(), done.ok, done.ms));
            if !done.created.is_empty() {
                desk.select_after_scan = done.created.iter().map(|k| k.to_lowercase()).collect();
            }
        }
        self.desk_rescan();
    }

    fn desk_delete(&mut self, permanent: bool) {
        let Some(desk) = &self.desk else { return };
        let keys: Vec<String> =
            desk.selection().into_iter().filter(|&i| desk.items[i].can_delete).map(|i| desk.items[i].key.clone()).collect();
        if !keys.is_empty() {
            self.desk_fileop(FileOp::Delete { keys, permanent });
        }
    }

    fn desk_clipboard(&mut self, cut: bool) {
        let keys = self.desk.as_ref().map(|d| d.selected_keys()).unwrap_or_default();
        if keys.is_empty() {
            return;
        }
        match fileops::set_clipboard(&keys, cut) {
            Ok(()) => {
                if let Some(desk) = &mut self.desk {
                    desk.cut = if cut { keys.iter().map(|k| k.to_lowercase()).collect() } else { HashSet::new() };
                }
                self.desk_invalidate();
            }
            Err(e) => log::warn(&format!("clipboard: {e}")),
        }
    }

    fn desk_paste(&mut self) {
        if let Some(dest) = deskitems::user_desktop() {
            self.paste_checked(dest, super::conflict::PasteTo::Desktop);
        }
    }

    pub fn desk_new_folder(&mut self) {
        let Some(dest) = deskitems::user_desktop() else { return };
        let base = "New folder";
        let mut name = base.to_owned();
        let mut n = 2;
        while std::path::Path::new(&dest).join(&name).exists() {
            name = format!("{base} ({n})");
            n += 1;
        }
        if let Some(desk) = &mut self.desk {
            desk.rename_new_folder = true;
        }
        self.desk_fileop(FileOp::NewFolder { dest, name });
    }

    fn desk_keyboard_menu(&mut self) {
        let Some(desk) = &self.desk else { return };
        let on_item = desk.focus.filter(|f| desk.selected.contains(f));
        let at = match on_item {
            Some(i) => {
                let r = desk.grid.icon_rect(desk.cells[i], desk.view.size);
                self.desk_to_screen(Point::new(r.x + r.w / 2.0, r.y + r.h / 2.0))
            }
            None => {
                let mut p = POINT::default();
                unsafe {
                    let _ = GetCursorPos(&mut p);
                }
                (p.x, p.y)
            }
        };
        self.desk_menu(at, on_item.is_some());
    }

    /// Right-click menu of the selected icons, or of the desktop itself.
    pub fn desk_menu(&mut self, at: (i32, i32), on_item: bool) {
        use cmd::*;
        let Some(desk) = &self.desk else { return };
        if on_item {
            let sel = desk.selection();
            let keys: Vec<String> = sel.iter().map(|&i| desk.items[i].key.clone()).collect();
            let one = sel.len() == 1;
            let any = |f: fn(&DeskItem) -> bool| sel.iter().any(|&i| f(&desk.items[i]));
            let all = |f: fn(&DeskItem) -> bool| sel.iter().all(|&i| f(&desk.items[i]));
            let recycle = one && keys[0].eq_ignore_ascii_case(RECYCLE_BIN);
            let mut items = vec![MenuItem::action(OPEN, tr("&Open")), MenuItem::Separator];
            if !any(|i| i.system) {
                items.push(MenuItem::action(CUT, tr("Cu&t")).hint("Ctrl+X"));
                items.push(MenuItem::action(COPY, tr("&Copy")).hint("Ctrl+C"));
            }
            if all(|i| i.can_delete) {
                items.push(MenuItem::action(DELETE, tr("&Delete")).hint("Delete"));
            }
            if one && all(|i| i.can_rename) {
                items.push(MenuItem::action(RENAME, tr("Rena&me")).hint("F2"));
            }
            if recycle {
                items.push(MenuItem::Separator);
            }
            items.push(MenuItem::Separator);
            items.push(MenuItem::action(PROPERTIES, tr("P&roperties")).hint("Alt+Enter"));
            let builtin = wex_core::menu::tidy(items);
            self.open_context_menu(Purpose::DeskItems(keys.clone()), builtin, Some(Target::Items(keys)), at);
        } else {
            let v = &desk.view;
            let view = vec![
                MenuItem::action(SIZE_LARGE, tr("&Large icons")).checked(v.size == IconSize::Large),
                MenuItem::action(SIZE_MEDIUM, tr("&Medium icons")).checked(v.size == IconSize::Medium),
                MenuItem::action(SIZE_SMALL, tr("&Small icons")).checked(v.size == IconSize::Small),
                MenuItem::Separator,
                MenuItem::action(AUTO_ARRANGE, tr("&Auto arrange icons")).checked(v.auto_arrange),
                MenuItem::Separator,
                MenuItem::action(SHOW_ICONS, tr("Show &desktop icons")).checked(v.show_icons),
            ];
            let sort = vec![
                MenuItem::action(SORT_NAME, tr("&Name")).checked(v.sort == SortKey::Name),
                MenuItem::action(SORT_SIZE, tr("&Size")).checked(v.sort == SortKey::Size),
                MenuItem::action(SORT_TYPE, tr("Item &type")).checked(v.sort == SortKey::Type),
                MenuItem::action(SORT_MODIFIED, tr("&Date modified")).checked(v.sort == SortKey::Modified),
            ];
            let more = vec![
                MenuItem::action(ids::RUN, tr("&Run…")).hint("Win+R"),
                MenuItem::action(ids::TERMINAL, tr("Open &Command Prompt")),
                MenuItem::action(ids::FILE_EXPLORER, tr("File &Explorer")),
                MenuItem::action(ids::SETTINGS, tr("&Settings")),
                MenuItem::Separator,
                MenuItem::action(ids::EDIT_CONFIG, tr("Edit wexplorer &configuration")),
            ];
            let builtin = vec![
                MenuItem::submenu(tr("&View"), view),
                MenuItem::submenu(tr("S&ort by"), sort),
                MenuItem::action(ids::REFRESH, tr("R&efresh")),
                MenuItem::Separator,
                MenuItem::action(PASTE, tr("&Paste")).hint("Ctrl+V").enabled(fileops::can_paste()),
                MenuItem::Separator,
                MenuItem::action(DISPLAY, tr("Displa&y settings")),
                MenuItem::action(ids::PERSONALIZE, tr("Personali&ze")),
                self.desk_widget_menu(),
                MenuItem::Separator,
                MenuItem::submenu("&wexplorer", more),
            ];
            let target = deskitems::user_desktop().map(Target::Background);
            self.open_context_menu(Purpose::DeskBackground, builtin, target, at);
        }
    }

    fn desk_command_on_selection(&mut self, id: u32) {
        let keys = self.desk.as_ref().map(|d| d.selected_keys()).unwrap_or_default();
        if !keys.is_empty() {
            self.desk_command(&Purpose::DeskItems(keys), id);
        }
    }

    /// A built-in desktop command. Returns false if `id` is not one.
    pub fn desk_command(&mut self, purpose: &Purpose, id: u32) -> bool {
        use cmd::*;
        let set_view = |sh: &mut Shell, f: &dyn Fn(&mut DesktopView)| {
            if let Some(desk) = &mut sh.desk {
                let size = desk.view.size;
                f(&mut desk.view);
                if desk.view.size != size {
                    desk.bitmaps.clear();
                }
                desk.save();
            }
        };
        match id {
            OPEN => self.desk_open_selection(),
            CUT => self.desk_clipboard(true),
            COPY => self.desk_clipboard(false),
            PASTE => self.desk_paste(),
            DELETE => self.desk_delete(false),
            RENAME => {
                if let Some(i) = self.desk.as_ref().and_then(|d| d.selection().first().copied()) {
                    self.desk_start_rename(i);
                }
            }
            PROPERTIES => {
                let keys = match purpose {
                    Purpose::DeskItems(k) => k.clone(),
                    _ => return true,
                };
                self.show_properties(keys);
            }
            NEW_FOLDER => self.desk_new_folder(),
            super::fm::cmd::OPEN_NEW_WINDOW | super::fm::cmd::OPEN_NEW_TAB => {
                if let Purpose::DeskItems(keys) = purpose {
                    for k in keys.clone() {
                        if std::path::Path::new(&k).is_dir() || k.starts_with("::") {
                            self.open_folder_window(&k);
                        }
                    }
                }
            }
            SIZE_LARGE | SIZE_MEDIUM | SIZE_SMALL => {
                let size = match id {
                    SIZE_LARGE => IconSize::Large,
                    SIZE_SMALL => IconSize::Small,
                    _ => IconSize::Medium,
                };
                set_view(self, &|v| {
                    v.size = size;
                    v.cells.clear();
                });
                self.desk_layout();
                self.desk_rescan();
            }
            AUTO_ARRANGE => {
                set_view(self, &|v| v.auto_arrange = !v.auto_arrange);
                self.desk_resort();
            }
            SHOW_ICONS => {
                set_view(self, &|v| v.show_icons = !v.show_icons);
                if let Some(d) = &mut self.desk {
                    d.selected.clear();
                }
                self.desk_invalidate();
            }
            SORT_NAME | SORT_SIZE | SORT_TYPE | SORT_MODIFIED => {
                let key = match id {
                    SORT_SIZE => SortKey::Size,
                    SORT_TYPE => SortKey::Type,
                    SORT_MODIFIED => SortKey::Modified,
                    _ => SortKey::Name,
                };
                // Sorting puts every icon back in order, like Explorer.
                set_view(self, &|v| {
                    v.sort = key;
                    v.cells.clear();
                });
                self.desk_resort();
            }
            DISPLAY => self.launch_simple("ms-settings:display", "", Origin::Menu),
            _ => return false,
        }
        true
    }

    /// Sort and place the current items again.
    fn desk_resort(&mut self) {
        let Some(desk) = &mut self.desk else { return };
        let items = std::mem::take(&mut desk.items);
        let keep: HashSet<String> = desk.selected.iter().filter_map(|&i| items.get(i)).map(|it| it.key.to_lowercase()).collect();
        desk.select_after_scan = keep.into_iter().collect();
        desk.selected.clear();
        if desk.view.auto_arrange {
            desk.view.cells.clear();
        }
        self.desk_apply_items(items);
    }

    /// Move icons dropped back onto the desktop by `delta` (DIPs).
    pub fn desk_move_selection(&mut self, from: Point, to: Point) {
        let Some(desk) = &mut self.desk else { return };
        if desk.view.auto_arrange {
            return;
        }
        let g = desk.grid;
        let (c0, c1) = (g.cell_at(from), g.cell_at(to));
        let delta = (c1.0 as i32 - c0.0 as i32, c1.1 as i32 - c0.1 as i32);
        if delta == (0, 0) {
            return;
        }
        let moving = desk.selection();
        desk.cells = dk::move_icons(&desk.cells, &moving, delta, &g);
        desk.view.cells = desk.keys().into_iter().zip(desk.cells.iter().copied()).collect();
        desk.save();
        self.desk_invalidate();
    }
}

/// The parts of the desktop to draw again going from `a` to `b`: everything
/// when the icons were shown or hidden, added or taken away.
fn changed_areas(a: &Look, b: &Look) -> Vec<Rect> {
    const ALL: Rect = Rect { x: -100_000.0, y: -100_000.0, w: 200_000.0, h: 200_000.0 };
    if a.shown != b.shown || a.items.len() != b.items.len() {
        return vec![ALL];
    }
    if !b.shown {
        return Vec::new();
    }
    if a.focused != b.focused {
        // The selection's colour follows the window's focus.
        return vec![ALL];
    }
    let grow = |r: Rect| Rect::new(r.x - 2.0, r.y - 2.0, r.w + 4.0, r.h + 4.0);
    // A label's shadow and the hover's rim reach a little past the item.
    let spill = |r: Rect| Rect::new(r.x - 6.0, r.y - 6.0, r.w + 12.0, r.h + 12.0);
    let mut out = Vec::new();
    for (x, y) in a.items.iter().zip(&b.items) {
        if x != y {
            out.push(spill(x.area));
            if y.area != x.area {
                out.push(spill(y.area));
            }
        }
    }
    if a.band != b.band {
        out.extend(a.band.map(grow));
        out.extend(b.band.map(grow));
    }
    // The rename box redraws with every key and click while it is open.
    out.extend(a.rename.map(grow));
    if b.rename != a.rename {
        out.extend(b.rename.map(grow));
    }
    out
}
