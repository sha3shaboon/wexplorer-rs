//! The Win+V / Win+. panel: Windows' clipboard history, emoji, kaomoji and
//! symbols, in one Material panel by the text caret (or the mouse).
//!
//! It takes the keyboard while open (typing searches), remembers the window
//! that had it, and on a choice gives the keyboard back and types into that
//! window: emoji, kaomoji and symbols as Unicode keystrokes, a clipboard
//! item by putting it on the clipboard and pressing Ctrl+V.

use std::collections::HashMap;
use wex_core::i18n::tr;

use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, WPARAM};
use windows::Win32::Graphics::Direct2D::ID2D1Bitmap1;
use windows::Win32::Graphics::Gdi::MapWindowPoints;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetKeyState, ReleaseCapture, SetCapture, SetFocus, VIRTUAL_KEY, VK_BACK, VK_DELETE, VK_DOWN, VK_END, VK_ESCAPE, VK_HOME, VK_LEFT,
    VK_NEXT, VK_PRIOR, VK_RETURN, VK_RIGHT, VK_SHIFT, VK_TAB, VK_UP,
};
use windows::Win32::UI::WindowsAndMessaging::*;

use wex_core::clip::{self, Clip, ClipKind, Grid, Saved, Tab};
use wex_core::geom::PxRect;
use wex_core::{symbols, Color, Point, Rect};
use wex_win::gfx::{Align, DecodeFit, Surface, TextStyle, Weight};
use wex_win::textbox::{TextBox, TextInput};
use wex_win::util::{loword, x_of, y_of};
use wex_win::window::{self, CreateSpec};

use super::cliphistory::{ClipHistory, Reply, State};
use super::log;
use super::mat;
use super::shell::{self, Shell, CLASS_CLIP, TIMER_CARET};

const W: f32 = 380.0;
const H: f32 = 456.0;
const PAD: f32 = 12.0;
/// How many of the emoji panel's first emoji are drawn ahead: its first
/// screen and a little more.
const PRERENDER_EMOJI: usize = 96;
const EMOJI_FONT: &str = "Segoe UI Emoji";
/// Height of a clipboard card (with its gap).
const CARD_H: f32 = 84.0;
const CARD_GAP: f32 = 6.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Hit {
    Tab(Tab),
    Close,
    Tone,
    /// A group in the strip under the search box.
    Group(usize),
    Cell(usize),
    Pin(usize),
    Delete(usize),
    ClearAll,
    TurnOn,
    Search,
}

/// One thing in the grid.
#[derive(Debug, Clone, PartialEq)]
enum Item {
    Emoji(usize),
    /// Recently used: the text itself.
    Recent(String),
    Kaomoji(usize),
    Symbol(&'static str),
    Clip(usize),
}

pub struct ClipPanel {
    pub hwnd: HWND,
    surface: Surface,
    search: TextBox,
    tab: Tab,
    /// The symbol group shown.
    sym_group: usize,
    items: Vec<Item>,
    sel: usize,
    scroll: f32,
    hover: Option<Hit>,
    pressed: Option<Hit>,
    focused: bool,
    caret_on: bool,
    /// The window to type into.
    prev: HWND,
    /// Clipboard history as last read (with our pins), and its state:
    /// None while it is being read.
    clips: Vec<Clip>,
    state: Option<State>,
    pictures: HashMap<String, ID2D1Bitmap1>,
    /// A clipboard item is being put on the clipboard: paste once it is.
    pasting: bool,
}

/// What lives longer than the panel: the history reader, and pins, recent
/// items and the skin tone (saved).
#[derive(Default)]
pub struct ClipStore {
    history: Option<ClipHistory>,
    pub saved: Saved,
    loaded: bool,
    /// Pictures' bytes from the last read (for pinning one).
    picture_bytes: HashMap<String, Vec<u8>>,
    /// The text colour the first emoji were drawn ahead in.
    drawn_in: Option<wex_core::Color>,
}

fn saved_file() -> std::path::PathBuf {
    super::paths::state_dir().join("clipboard-panel.json")
}

fn pins_dir() -> std::path::PathBuf {
    super::paths::state_dir().join("pinned-clips")
}

fn tab_rect(i: usize) -> Rect {
    Rect::new(PAD + i as f32 * 48.0, PAD, 44.0, 36.0)
}

fn close_rect() -> Rect {
    Rect::new(W - PAD - 36.0, PAD, 36.0, 36.0)
}

fn tone_rect() -> Rect {
    Rect::new(W - PAD - 36.0 - 42.0, PAD, 36.0, 36.0)
}

fn search_rect(tab: Tab) -> Rect {
    let w = if tab == Tab::Clipboard { W - 2.0 * PAD - 96.0 } else { W - 2.0 * PAD };
    Rect::new(PAD, 58.0, w, 36.0)
}

fn clear_rect() -> Rect {
    Rect::new(W - PAD - 88.0, 58.0, 88.0, 36.0)
}

fn turn_on_rect() -> Rect {
    Rect::new((W - 140.0) / 2.0, 220.0, 140.0, 40.0)
}

/// Groups in the strip: recent and the nine emoji groups, or the symbol groups.
fn strip_len(tab: Tab) -> usize {
    match tab {
        Tab::Emoji => 1 + clip::Group::ALL.len(),
        Tab::Symbols => clip::SYMBOLS.len(),
        _ => 0,
    }
}

impl ClipPanel {
    fn has_strip(&self) -> bool {
        match self.tab {
            Tab::Emoji => self.search.edit.text().trim().is_empty(),
            Tab::Symbols => true,
            _ => false,
        }
    }

    fn strip_rect(&self, i: usize) -> Rect {
        let n = strip_len(self.tab).max(1);
        let w = (W - 2.0 * PAD) / n as f32;
        Rect::new(PAD + i as f32 * w, 102.0, w, 32.0)
    }

    fn content(&self) -> Rect {
        let top = if self.has_strip() { 142.0 } else { 104.0 };
        Rect::new(PAD, top, W - 2.0 * PAD, H - top - PAD)
    }

    fn grid(&self) -> Grid {
        let area = self.content();
        match self.tab {
            Tab::Emoji => Grid::new(area, 44.0, self.items.len()),
            Tab::Symbols => Grid::new(area, 40.0, self.items.len()),
            Tab::Kaomoji => Grid::rows_of(area, 112.0, 44.0, self.items.len()),
            Tab::Clipboard => Grid::rows_of(area, area.w, CARD_H, self.items.len()),
        }
    }

    /// A clipboard card's pin and delete buttons.
    fn card_buttons(card: Rect) -> (Rect, Rect) {
        let s = 30.0;
        let y = card.y + 6.0;
        (Rect::new(card.right() - 2.0 * s - 10.0, y, s, s), Rect::new(card.right() - s - 6.0, y, s, s))
    }

    fn hit(&self, pt: Point) -> Option<Hit> {
        for (i, t) in Tab::ALL.iter().enumerate() {
            if tab_rect(i).contains(pt) {
                return Some(Hit::Tab(*t));
            }
        }
        if close_rect().contains(pt) {
            return Some(Hit::Close);
        }
        if self.tab == Tab::Emoji && tone_rect().contains(pt) {
            return Some(Hit::Tone);
        }
        if self.tab == Tab::Clipboard {
            if clear_rect().contains(pt) {
                return Some(Hit::ClearAll);
            }
            let action = match self.state {
                Some(State::Off) => true,
                Some(State::Failed | State::Denied) => self.items.is_empty(),
                _ => false,
            };
            if action && turn_on_rect().contains(pt) {
                return Some(Hit::TurnOn);
            }
        }
        if search_rect(self.tab).contains(pt) {
            return Some(Hit::Search);
        }
        if self.has_strip() {
            for i in 0..strip_len(self.tab) {
                if self.strip_rect(i).contains(pt) {
                    return Some(Hit::Group(i));
                }
            }
        }
        let g = self.grid();
        let i = g.at(pt.x, pt.y, self.scroll)?;
        if self.tab == Tab::Clipboard {
            let card = self.card_rect(&g, i);
            let (pin, del) = Self::card_buttons(card);
            if pin.contains(pt) {
                return Some(Hit::Pin(i));
            }
            if del.contains(pt) {
                return Some(Hit::Delete(i));
            }
        }
        Some(Hit::Cell(i))
    }

    fn card_rect(&self, g: &Grid, i: usize) -> Rect {
        let r = g.rect(i, self.scroll);
        Rect::new(r.x, r.y, r.w, r.h - CARD_GAP)
    }
}

impl Shell {
    /// Win+V (`Tab::Clipboard`) or Win+. (`Tab::Emoji`): open the panel on
    /// that tab, or close it if it is already open there.
    pub fn toggle_clip(&mut self, tab: Tab) {
        if let Some(c) = &self.clip {
            if c.tab == tab {
                return self.close_clip();
            }
            self.clip_set_tab(tab);
            return;
        }
        self.open_clip(tab);
    }

    fn clip_store_ready(&mut self) {
        let s = &mut self.clip_store;
        if !s.loaded {
            s.loaded = true;
            s.saved = Saved::from_json(&std::fs::read_to_string(saved_file()).unwrap_or_default());
        }
        if s.history.is_none() {
            s.history = Some(ClipHistory::start(self.controller));
        }
    }

    fn clip_save(&self) {
        let _ = std::fs::create_dir_all(super::paths::state_dir());
        if let Err(e) = std::fs::write(saved_file(), self.clip_store.saved.to_json()) {
            log::warn(&format!("clipboard panel: cannot save: {e}"));
        }
    }

    /// Draw the emoji panel's first screen ahead, on a background thread a
    /// few seconds after startup, so the first Win+. opens at once: drawing
    /// its colour emoji took most of a second.
    pub(super) fn prerender_emoji(&mut self) {
        self.prerender_emoji_after(std::time::Duration::from_secs(6));
    }

    /// The colours changed (a new look, the wallpaper's colour): the emoji
    /// drawn ahead were drawn in the old text colour, so draw them again.
    pub(super) fn emoji_colour_changed(&mut self) {
        if self.clip_store.drawn_in.is_some_and(|c| c != self.cfg.theme.foreground) {
            self.prerender_emoji_after(std::time::Duration::from_secs(2));
        }
    }

    fn prerender_emoji_after(&mut self, delay: std::time::Duration) {
        wex_win::gfx::forget_prerendered();
        self.clip_store.drawn_in = Some(self.cfg.theme.foreground);
        let s = &mut self.clip_store;
        if !s.loaded {
            s.loaded = true;
            s.saved = Saved::from_json(&std::fs::read_to_string(saved_file()).unwrap_or_default());
        }
        let tone = s.saved.tone;
        let recent = s.saved.recent.items.clone();
        let Some(mon) = window::primary_monitor() else { return };
        let scale = wex_win::gfx::ui_scale(mon.dpi);
        let fg = self.cfg.theme.foreground;
        let style = |size: f32| TextStyle::new(EMOJI_FONT, size).align(Align::Center);
        // The grid as it opens: recent emoji, then the first groups.
        let top = 142.0;
        let grid = Grid::new(Rect::new(PAD, top, W - 2.0 * PAD, H - top - PAD), 44.0, 1);
        let first: Vec<String> = recent
            .into_iter()
            .filter(|s| s.chars().count() <= 3)
            .chain(clip::emoji().iter().map(|e| clip::with_tone(e, tone)))
            .take(PRERENDER_EMOJI)
            .collect();
        wex_win::gfx::prerender_glyphs(first, style(22.0), fg, (grid.cell_w, grid.cell_h), scale, delay);
        // The group strip and the skin tone button.
        let strip_w = (W - 2.0 * PAD) / strip_len(Tab::Emoji) as f32;
        let groups = clip::Group::ALL.iter().map(|g| g.icon().to_owned()).collect();
        wex_win::gfx::prerender_glyphs(groups, style(17.0), fg, (strip_w, 32.0), scale, delay);
        if let Some(hand) = clip::emoji().iter().find(|e| e.text == "✋") {
            let r = tone_rect();
            wex_win::gfx::prerender_glyphs(vec![clip::with_tone(hand, tone)], style(17.0), fg, (r.w, r.h), scale, delay);
        }
    }

    pub fn open_clip(&mut self, tab: Tab) {
        let t0 = std::time::Instant::now();
        self.close_menu();
        self.clip_store_ready();
        let prev = unsafe { GetForegroundWindow() };
        let near = caret_rect(prev).unwrap_or_else(|| {
            let mut p = POINT::default();
            unsafe {
                let _ = GetCursorPos(&mut p);
            }
            PxRect::new(p.x, p.y, p.x + 1, p.y + 1)
        });
        let mon = window::all_monitors().into_iter().find(|m| m.bounds.contains(near.left, near.top)).or_else(window::primary_monitor);
        let Some(mon) = mon else { return };
        let scale = wex_win::gfx::ui_scale(mon.dpi);
        let (w, h) = ((W * scale).round() as i32, (H * scale).round() as i32);
        let gap = (8.0 * scale).round() as i32;
        let work = mon.work;
        // Below the caret, or above it when there is no room.
        let mut y = near.bottom + gap;
        if y + h > work.bottom {
            y = near.top - gap - h;
        }
        let y = y.clamp(work.top, (work.bottom - h).max(work.top));
        let x = near.left.clamp(work.left, (work.right - w).max(work.left));
        let rect = PxRect::new(x, y, x + w, y + h);
        let hwnd = match window::create_window(&CreateSpec {
            class: CLASS_CLIP,
            title: tr("Clipboard and emoji"),
            style: WS_POPUP,
            ex_style: WS_EX_TOOLWINDOW | WS_EX_TOPMOST | WS_EX_NOREDIRECTIONBITMAP,
            rect,
            owner: None,
        }) {
            Ok(h) => h,
            Err(e) => return log::error(&format!("clipboard panel window: {e}")),
        };
        let surface = match Surface::new(&self.gfx, hwnd, w as u32, h as u32, mon.dpi) {
            Ok(mut s) => {
                s.set_label("clip_panel");
                s
            }
            Err(e) => {
                log::error(&format!("clipboard panel surface: {e}"));
                unsafe {
                    let _ = DestroyWindow(hwnd);
                }
                return;
            }
        };
        wex_win::backdrop::round_corners(hwnd, false);
        wex_win::backdrop::apply(hwnd, self.cfg.taskbar.backdrop, self.cfg.theme.menu_background, self.cfg.theme.tokens.dark);
        let mut search =
            TextBox::new(TextStyle::new(&self.cfg.theme.font_family, wex_core::design::ty::snap(self.cfg.theme.font_size + 1.0)));
        search.a11y = Some((hwnd, wex_core::a11y::id(2, 0)));
        self.clip = Some(ClipPanel {
            hwnd,
            surface,
            search,
            tab,
            sym_group: 0,
            items: Vec::new(),
            sel: 0,
            scroll: 0.0,
            hover: None,
            pressed: None,
            focused: true,
            caret_on: true,
            prev,
            clips: Vec::new(),
            state: None,
            pictures: HashMap::new(),
            pasting: false,
        });
        self.clip_set_tab(tab);
        self.paint_clip();
        unsafe {
            let _ = ShowWindow(hwnd, SW_SHOW);
        }
        super::startmenu::force_foreground(hwnd);
        unsafe {
            let _ = SetFocus(Some(hwnd));
            SetTimer(Some(hwnd), TIMER_CARET, GetCaretBlinkTime().max(200), None);
        }
        // Windows lets only the foreground program read the history.
        if let Some(h) = &self.clip_store.history {
            h.load();
        }
        let ms = t0.elapsed().as_secs_f64() * 1000.0;
        log::info(&format!("clipboard panel ({}) opened in {ms:.1} ms", tab.title()));
        wex_win::gfx::record_latency(wex_core::perf::lat::CLIP_OPEN, ms);
    }

    pub fn close_clip(&mut self) {
        if let Some(c) = self.clip.take() {
            unsafe {
                let _ = KillTimer(Some(c.hwnd), TIMER_CARET);
                let _ = DestroyWindow(c.hwnd);
            }
        }
    }

    fn clip_set_tab(&mut self, tab: Tab) {
        let Some(c) = &mut self.clip else { return };
        if c.tab != tab {
            c.search.edit.set_text("");
        }
        c.tab = tab;
        c.search.placeholder = match tab {
            Tab::Emoji => tr("Search emoji"),
            Tab::Kaomoji => tr("Search kaomoji"),
            Tab::Symbols => tr("Type to search emoji"),
            Tab::Clipboard => tr("Search clipboard"),
        }
        .into();
        c.sel = 0;
        c.scroll = 0.0;
        self.clip_refilter();
    }

    /// Rebuild the grid for the tab and the search text.
    fn clip_refilter(&mut self) {
        let recent = self.clip_store.saved.recent.items.clone();
        let Some(c) = &mut self.clip else { return };
        let q = c.search.edit.text().trim().to_owned();
        c.items = match c.tab {
            Tab::Emoji if q.is_empty() => recent.into_iter().map(Item::Recent).chain((0..clip::emoji().len()).map(Item::Emoji)).collect(),
            Tab::Emoji => clip::search_emoji(&q).into_iter().map(Item::Emoji).collect(),
            Tab::Kaomoji => clip::search_kaomoji(&q).into_iter().map(Item::Kaomoji).collect(),
            Tab::Symbols => {
                let group = clip::SYMBOLS[c.sym_group.min(clip::SYMBOLS.len() - 1)].0;
                clip::symbols().into_iter().filter(|(g, _)| *g == group).map(|(_, s)| Item::Symbol(s)).collect()
            }
            Tab::Clipboard => clip::filter_clips(&c.clips, &q).into_iter().map(Item::Clip).collect(),
        };
        c.sel = c.sel.min(c.items.len().saturating_sub(1));
        c.scroll = c.scroll.min(c.grid().max_scroll());
        shell::invalidate(c.hwnd);
    }

    /// The worker's answer.
    pub fn clips_reply(&mut self, reply: Reply) {
        match reply {
            Reply::History { clips, pictures, state } => {
                let merged = self.clip_store.saved.pins.merge(clips);
                self.clip_store.picture_bytes = pictures.iter().cloned().collect();
                let gfx = self.gfx.clone();
                let Some(c) = &mut self.clip else { return };
                c.pictures.clear();
                c.clips = merged;
                for (id, bytes) in &pictures {
                    let Ok(img) = wex_win::gfx::decode_image_bytes(bytes, DecodeFit::Contain(640, 320)) else { continue };
                    let (w, h) = img.source_size;
                    if let Some(clip) = c.clips.iter_mut().find(|x| x.id == *id) {
                        clip.kind = ClipKind::Image { w, h };
                    }
                    if let Ok(b) = gfx.bitmap_from_pixels(&img) {
                        c.pictures.insert(id.clone(), b);
                    }
                }
                // Our pinned pictures that Windows forgot.
                for p in self.clip_store.saved.pins.pins.iter().enumerate() {
                    let (i, pin) = p;
                    let Some(file) = &pin.image else { continue };
                    let id = format!("pin:{i}");
                    if !c.clips.iter().any(|x| x.id == id) {
                        continue;
                    }
                    if let Ok(img) = wex_win::gfx::decode_image(file, DecodeFit::Contain(640, 320)) {
                        let (w, h) = img.source_size;
                        if let Some(clip) = c.clips.iter_mut().find(|x| x.id == id) {
                            clip.kind = ClipKind::Image { w, h };
                        }
                        if let Ok(b) = gfx.bitmap_from_pixels(&img) {
                            c.pictures.insert(id, b);
                        }
                    }
                }
                c.state = Some(state);
                self.clip_refilter();
            }
            Reply::Ready { ok } => {
                let Some(c) = &mut self.clip else { return };
                if !c.pasting {
                    return;
                }
                c.pasting = false;
                let prev = c.prev;
                self.close_clip();
                if ok {
                    give_back(prev);
                    super::winkey::send_paste();
                } else {
                    log::warn("clipboard panel: the item could not be put on the clipboard");
                }
            }
        }
    }

    /// Use the item: type it, or paste it.
    fn clip_choose(&mut self, i: usize) {
        let Some(c) = &self.clip else { return };
        let Some(item) = c.items.get(i).cloned() else { return };
        let tone = self.clip_store.saved.tone;
        let text = match &item {
            Item::Emoji(e) => clip::with_tone(&clip::emoji()[*e], tone),
            Item::Recent(s) => s.clone(),
            Item::Kaomoji(k) => clip::KAOMOJI[*k].0.to_owned(),
            Item::Symbol(s) => (*s).to_owned(),
            Item::Clip(k) => {
                let Some(clip) = c.clips.get(*k).cloned() else { return };
                return self.clip_paste(&clip);
            }
        };
        self.clip_store.saved.recent.used(&text);
        self.clip_save();
        let prev = c.prev;
        self.close_clip();
        give_back(prev);
        super::winkey::send_text(&text);
    }

    fn clip_paste(&mut self, clip: &Clip) {
        let Some(history) = &self.clip_store.history else { return };
        if let Some(i) = clip.id.strip_prefix("pin:").and_then(|n| n.parse::<usize>().ok()) {
            // Ours alone: put its content back ourselves.
            let Some(pin) = self.clip_store.saved.pins.pins.get(i) else { return };
            match (&pin.text, &pin.image, pin.files.is_empty()) {
                (Some(t), _, _) => history.use_text(t),
                (None, Some(file), _) => history.use_picture(file),
                (None, None, false) => {
                    let ok = super::fileops::set_clipboard(&pin.files, false).is_ok();
                    let prev = self.clip.as_ref().map(|c| c.prev).unwrap_or_default();
                    self.close_clip();
                    if ok {
                        give_back(prev);
                        super::winkey::send_paste();
                    }
                    return;
                }
                _ => return,
            }
        } else {
            history.use_item(&clip.id);
        }
        if let Some(c) = &mut self.clip {
            c.pasting = true;
        }
    }

    fn clip_toggle_pin(&mut self, i: usize) {
        let Some(c) = &self.clip else { return };
        let Some(Item::Clip(k)) = c.items.get(i) else { return };
        let Some(clip) = c.clips.get(*k).cloned() else { return };
        // A picture is kept as a file of its own.
        let mut image_file = None;
        if matches!(clip.kind, ClipKind::Image { .. }) && self.clip_store.saved.pins.find(&clip).is_none() {
            if let Some(bytes) = self.clip_store.picture_bytes.get(&clip.id) {
                let _ = std::fs::create_dir_all(pins_dir());
                let ext = if bytes.starts_with(b"\x89PNG") { "png" } else { "bmp" };
                let name = format!("{:016x}.{ext}", fnv(bytes));
                let path = pins_dir().join(name);
                if std::fs::write(&path, bytes).is_ok() {
                    image_file = Some(path.to_string_lossy().into_owned());
                }
            }
        }
        if !self.clip_store.saved.pins.toggle(&clip, image_file) {
            log::info("clipboard panel: no room for another pin");
            return;
        }
        self.clip_save();
        // Show it at once; the next read agrees.
        if let Some(h) = &self.clip_store.history {
            h.load();
        }
    }

    fn clip_delete(&mut self, i: usize) {
        let Some(c) = &self.clip else { return };
        let Some(Item::Clip(k)) = c.items.get(i) else { return };
        let Some(clip) = c.clips.get(*k).cloned() else { return };
        if self.clip_store.saved.pins.find(&clip).is_some() || clip.id.starts_with("pin:") {
            self.clip_store.saved.pins.toggle(&clip, None);
            self.clip_save();
        }
        if let Some(h) = &self.clip_store.history {
            if clip.id.starts_with("pin:") {
                h.load();
            } else {
                h.delete(&clip.id);
            }
        }
    }

    fn clip_click(&mut self, hit: Hit) {
        match hit {
            Hit::Tab(t) => self.clip_set_tab(t),
            Hit::Close => self.close_clip(),
            Hit::Tone => {
                let t = &mut self.clip_store.saved.tone;
                *t = (*t + 1) % clip::TONES.len();
                self.clip_save();
                if let Some(c) = &self.clip {
                    shell::invalidate(c.hwnd);
                }
            }
            Hit::Group(g) => {
                let Some(c) = &mut self.clip else { return };
                match c.tab {
                    Tab::Symbols => {
                        c.sym_group = g;
                        c.sel = 0;
                        c.scroll = 0.0;
                        self.clip_refilter();
                    }
                    Tab::Emoji => {
                        let recent = c.items.iter().take_while(|i| matches!(i, Item::Recent(_))).count();
                        let target = if g == 0 {
                            0
                        } else {
                            let group = clip::Group::ALL[g - 1];
                            recent + clip::group_starts().iter().find(|(x, _)| *x == group).map(|(_, i)| *i).unwrap_or(0)
                        };
                        let grid = c.grid();
                        c.sel = target.min(c.items.len().saturating_sub(1));
                        c.scroll = ((target / grid.cols) as f32 * grid.cell_h).min(grid.max_scroll());
                        shell::invalidate(c.hwnd);
                    }
                    _ => {}
                }
            }
            Hit::Cell(i) => self.clip_choose(i),
            Hit::Pin(i) => self.clip_toggle_pin(i),
            Hit::Delete(i) => self.clip_delete(i),
            Hit::ClearAll => {
                if let Some(h) = &self.clip_store.history {
                    h.clear();
                }
            }
            Hit::TurnOn => {
                // Off: switch it on; couldn't read it: ask again.
                let off = self.clip.as_ref().is_some_and(|c| c.state == Some(State::Off));
                if let Some(h) = &self.clip_store.history {
                    if off {
                        h.turn_on();
                    } else {
                        h.load();
                    }
                }
            }
            Hit::Search => {}
        }
    }

    fn clip_move(&mut self, dx: i32, dy: i32) {
        let Some(c) = &mut self.clip else { return };
        let g = c.grid();
        c.sel = g.step(c.sel, dx, dy);
        c.scroll = g.scroll_to(c.sel, c.scroll);
        shell::invalidate(c.hwnd);
    }

    fn clip_key(&mut self, vk: VIRTUAL_KEY) {
        let shift = unsafe { GetKeyState(VK_SHIFT.0 as i32) } < 0;
        let Some(c) = &mut self.clip else { return };
        let empty = c.search.edit.text().is_empty();
        let (sel, len) = (c.sel as i32, c.items.len() as i32);
        let page = {
            let g = c.grid();
            ((g.area.h / g.cell_h).floor() as i32).max(1)
        };
        match vk {
            VK_ESCAPE => self.close_clip(),
            VK_RETURN => {
                let i = c.sel;
                self.clip_choose(i);
            }
            VK_TAB => {
                let i = Tab::ALL.iter().position(|t| *t == c.tab).unwrap_or(0);
                let n = Tab::ALL.len();
                let next = if shift { (i + n - 1) % n } else { (i + 1) % n };
                self.clip_set_tab(Tab::ALL[next]);
            }
            VK_LEFT => self.clip_move(-1, 0),
            VK_RIGHT => self.clip_move(1, 0),
            VK_UP => self.clip_move(0, -1),
            VK_DOWN => self.clip_move(0, 1),
            VK_PRIOR => self.clip_move(0, -page),
            VK_NEXT => self.clip_move(0, page),
            VK_HOME if empty => self.clip_move(-sel, 0),
            VK_END if empty => self.clip_move(len, 0),
            VK_DELETE if empty && c.tab == Tab::Clipboard => {
                let i = c.sel;
                self.clip_delete(i);
            }
            _ => {
                let hwnd = c.hwnd;
                let input = c.search.key(hwnd, vk);
                self.clip_text_input(input);
            }
        }
    }

    fn clip_text_input(&mut self, input: TextInput) {
        match input {
            TextInput::None => {}
            TextInput::Submit => {
                let i = self.clip.as_ref().map(|c| c.sel).unwrap_or(0);
                self.clip_choose(i);
            }
            TextInput::Cancel => self.close_clip(),
            TextInput::Changed => {
                // Typing on Symbols searches emoji (symbols have no names).
                if self.clip.as_ref().is_some_and(|c| c.tab == Tab::Symbols) {
                    let text = self.clip.as_ref().map(|c| c.search.edit.text().to_owned()).unwrap_or_default();
                    self.clip_set_tab(Tab::Emoji);
                    if let Some(c) = &mut self.clip {
                        c.search.edit.set_text(&text);
                    }
                }
                if let Some(c) = &mut self.clip {
                    c.sel = 0;
                    c.scroll = 0.0;
                }
                self.clip_refilter();
            }
            _ => {}
        }
        if let Some(c) = &mut self.clip {
            c.caret_on = true;
            shell::invalidate(c.hwnd);
        }
    }

    pub fn paint_clip(&mut self) {
        let tone = self.clip_store.saved.tone;
        let Some(c) = &mut self.clip else { return };
        shell::validate_paint(c.hwnd);
        let theme = &self.cfg.theme;
        let t = &theme.tokens;
        let title = TextStyle::new(&theme.font_family, wex_core::design::ty::snap(theme.font_size + 2.0))
            .weight(Weight::SemiBold)
            .align(Align::Center);
        let center = TextStyle::new(&theme.font_family, theme.font_size).align(Align::Center);
        let kao = TextStyle::new(&theme.font_family, wex_core::design::ty::snap(theme.font_size + 1.0)).align(Align::Center);
        let emoji_style = TextStyle::new(EMOJI_FONT, 22.0).align(Align::Center);
        let strip_emoji = TextStyle::new(EMOJI_FONT, 17.0).align(Align::Center);
        let symbol_style = TextStyle::new("Segoe UI", wex_core::design::ty::SUBTITLE).align(Align::Center);
        let wrapped = TextStyle::new(&theme.font_family, theme.font_size).wrapped();
        let (hover, pressed, focused, caret_on) = (c.hover, c.pressed, c.focused, c.caret_on);
        let tab = c.tab;
        let has_strip = c.has_strip();
        let strip_rects: Vec<Rect> = (0..strip_len(tab)).map(|i| c.strip_rect(i)).collect();
        let grid = c.grid();
        let card_rects: Vec<Rect> =
            if tab == Tab::Clipboard { grid.visible(c.scroll).map(|i| c.card_rect(&grid, i)).collect() } else { Vec::new() };
        let (sel, scroll, state, sym_group) = (c.sel, c.scroll, c.state, c.sym_group);
        // The emoji group the view is in, for the strip.
        let recent_n = c.items.iter().take_while(|i| matches!(i, Item::Recent(_))).count();
        let top_item = grid.visible(scroll).start;
        let shown_group = if tab != Tab::Emoji || top_item < recent_n && recent_n > 0 {
            0
        } else {
            let idx = top_item.saturating_sub(recent_n);
            clip::group_starts().iter().rposition(|(_, s)| *s <= idx).map(|g| g + 1).unwrap_or(1)
        };
        let items = &c.items;
        let clips = &c.clips;
        let pictures = &c.pictures;
        let search = &mut c.search;
        let result = c.surface.draw(|p| {
            let bounds = Rect::new(0.0, 0.0, W, H);
            p.glass(bounds, theme.corner_radius + 6.0, theme.menu_background, t.rim, theme.menu_border, t.sheen);
            let fill_for = |h: Hit, on: bool| -> Option<Color> {
                if pressed == Some(h) {
                    Some(t.subtle_pressed)
                } else if on {
                    Some(t.group_hover)
                } else if hover == Some(h) {
                    Some(t.subtle_hover)
                } else {
                    None
                }
            };
            // Tabs.
            for (i, tb) in Tab::ALL.iter().enumerate() {
                let r = tab_rect(i);
                let on = *tb == tab;
                if let Some(f) = fill_for(Hit::Tab(*tb), on) {
                    p.fill_round(r, wex_core::design::shape::CONTROL, f);
                }
                let fg = if on { t.text_accent } else { t.m.on_surface_variant };
                match tb {
                    Tab::Emoji => p.text(&symbols::MOOD.to_string(), r, &mat::sym(20.0), fg),
                    Tab::Kaomoji => p.text(";-)", r, &title, fg),
                    Tab::Symbols => p.text(&symbols::SPECIAL_CHARACTER.to_string(), r, &mat::sym(20.0), fg),
                    Tab::Clipboard => p.text(&symbols::CONTENT_PASTE.to_string(), r, &mat::sym(20.0), fg),
                }
            }
            if tab == Tab::Emoji {
                let r = tone_rect();
                if let Some(f) = fill_for(Hit::Tone, false) {
                    p.fill_round(r, wex_core::design::shape::CONTROL, f);
                }
                let hand = clip::emoji().iter().find(|e| e.text == "✋");
                if let Some(h) = hand {
                    p.glyph(&clip::with_tone(h, tone), r, &strip_emoji, theme.foreground);
                }
            }
            let r = close_rect();
            if let Some(f) = fill_for(Hit::Close, false) {
                p.fill_round(r, wex_core::design::shape::CONTROL, f);
            }
            p.text(&symbols::CLOSE.to_string(), r, &mat::sym(18.0), theme.foreground);
            // Search.
            search.paint(p, search_rect(tab), theme, focused, caret_on);
            if tab == Tab::Clipboard {
                let r = clear_rect();
                let st = wex_win::calm::State::new(hover == Some(Hit::ClearAll), pressed == Some(Hit::ClearAll));
                wex_win::calm::button(p, r, tr("Clear all"), &center, wex_win::calm::Kind::Secondary, st, t);
            }
            // Group strip.
            if has_strip {
                for (i, r) in strip_rects.iter().enumerate() {
                    let on = if tab == Tab::Symbols { i == sym_group } else { i == shown_group };
                    if let Some(f) = fill_for(Hit::Group(i), on) {
                        p.fill_round(*r, 10.0, f);
                    }
                    match tab {
                        Tab::Emoji if i == 0 => {
                            p.text(&symbols::HISTORY.to_string(), *r, &mat::sym(18.0), theme.foreground);
                        }
                        Tab::Emoji => p.glyph(clip::Group::ALL[i - 1].icon(), *r, &strip_emoji, theme.foreground),
                        _ => {
                            let first = clip::SYMBOLS[i].1.split(' ').next().unwrap_or("");
                            p.text(first, *r, &symbol_style, theme.foreground);
                        }
                    }
                }
            }
            // The grid.
            let area = grid.area;
            p.push_clip(area);
            if items.is_empty() {
                let msg = match (tab, state) {
                    (Tab::Clipboard, None) => tr("Reading clipboard history…"),
                    (Tab::Clipboard, Some(State::Off)) => tr("Clipboard history is off.\nTurn it on to keep what you copy."),
                    (Tab::Clipboard, Some(State::Denied)) => tr("Windows did not share clipboard history this time."),
                    (Tab::Clipboard, Some(State::Failed)) => tr("Clipboard history could not be read."),
                    (Tab::Clipboard, _) => tr("Nothing copied yet.\nWhat you copy shows here."),
                    _ => tr("No matches"),
                };
                p.text(msg, Rect::new(area.x, area.y + 40.0, area.w, 80.0), &center.clone().wrapped(), theme.foreground_dim);
            }
            let mut card_iter = card_rects.iter();
            for i in grid.visible(scroll) {
                let cell = grid.rect(i, scroll);
                let selected = i == sel;
                match &items[i] {
                    Item::Clip(k) => {
                        let Some(card) = card_iter.next().copied() else { continue };
                        let Some(clip) = clips.get(*k) else { continue };
                        // A veil with a hairline; the chosen one an accent ring over a faint accent veil.
                        wex_win::calm::card(p, card, 14.0, hover == Some(Hit::Cell(i)), t);
                        if selected {
                            p.fill_round(card, 14.0, wex_win::calm::accent_veil(t));
                            p.stroke_round(card.inset(0.75, 0.75), 13.25, t.accent, 1.5);
                        } else {
                            p.stroke_round(card.inset(0.5, 0.5), 13.5, t.stroke, 1.0);
                        }
                        let inner = Rect::new(card.x + 12.0, card.y + 8.0, card.w - 24.0 - 72.0, card.h - 16.0);
                        match (&clip.kind, pictures.get(&clip.id)) {
                            (ClipKind::Image { .. }, Some(b)) => {
                                let size = unsafe { b.GetSize() };
                                let s = (inner.h / size.height).min((card.w - 96.0) / size.width).min(1.0);
                                let dst = Rect::new(inner.x, inner.y, size.width * s, size.height * s);
                                p.picture(b, dst, 1.0);
                            }
                            _ => {
                                p.push_clip(inner);
                                p.text(&clip.preview(), inner, &wrapped, theme.foreground);
                                p.pop_clip();
                            }
                        }
                        let (pin, del) = ClipPanel::card_buttons(card);
                        let show = selected || hover.is_some_and(|h| matches!(h, Hit::Cell(x) | Hit::Pin(x) | Hit::Delete(x) if x == i));
                        if show || clip.pinned {
                            if let Some(f) = fill_for(Hit::Pin(i), false) {
                                p.fill_round(pin, wex_core::design::shape::SMALL, f);
                            }
                            let style = if clip.pinned { mat::sym_filled(18.0) } else { mat::sym(18.0) };
                            let fg = if clip.pinned { t.text_accent } else { theme.foreground_dim };
                            p.text(&symbols::KEEP.to_string(), pin, &style, fg);
                        }
                        if show {
                            if let Some(f) = fill_for(Hit::Delete(i), false) {
                                p.fill_round(del, wex_core::design::shape::SMALL, f);
                            }
                            p.text(&symbols::DELETE.to_string(), del, &mat::sym(18.0), theme.foreground_dim);
                        }
                    }
                    item => {
                        let inset = Rect::new(cell.x + 2.0, cell.y + 2.0, cell.w - 4.0, cell.h - 4.0);
                        let fill = if selected {
                            Some(wex_win::calm::accent_veil(t))
                        } else if hover == Some(Hit::Cell(i)) {
                            Some(t.subtle_hover)
                        } else {
                            None
                        };
                        if let Some(f) = fill {
                            p.fill_round(inset, 10.0, f);
                        }
                        match item {
                            Item::Emoji(e) => p.glyph(&clip::with_tone(&clip::emoji()[*e], tone), cell, &emoji_style, theme.foreground),
                            Item::Recent(s) if s.chars().count() > 3 => p.text(s, cell, &kao, theme.foreground),
                            Item::Recent(s) => p.glyph(s, cell, &emoji_style, theme.foreground),
                            Item::Kaomoji(k) => p.text(clip::KAOMOJI[*k].0, inset, &kao, theme.foreground),
                            Item::Symbol(s) => p.text(s, cell, &symbol_style, theme.foreground),
                            Item::Clip(_) => {}
                        }
                    }
                }
            }
            p.pop_clip();
            // Never a dead end: switch history on, or ask Windows again.
            let action = match state {
                Some(State::Off) if tab == Tab::Clipboard => Some(tr("Turn on")),
                Some(State::Failed | State::Denied) if tab == Tab::Clipboard && items.is_empty() => Some(tr("Try again")),
                _ => None,
            };
            if let Some(label) = action {
                let r = turn_on_rect();
                let st = wex_win::calm::State::new(hover == Some(Hit::TurnOn), pressed == Some(Hit::TurnOn));
                wex_win::calm::button(p, r, label, &center, wex_win::calm::Kind::Primary, st, t);
            }
        });
        if let Err(e) = result {
            self.render_failed("clipboard panel", &e);
        }
    }

    pub fn clip_message(&mut self, hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> Option<LRESULT> {
        if self.clip.as_ref().map(|c| c.hwnd) != Some(hwnd) {
            return None;
        }
        let scale = self.clip.as_ref().map(|c| c.surface.scale()).unwrap_or(1.0);
        let pt = Point::new(x_of(lp) as f32 / scale, y_of(lp) as f32 / scale);
        match msg {
            WM_PAINT => self.paint_clip(),
            WM_ACTIVATE => {
                let active = loword(wp) != WA_INACTIVE;
                if active {
                    unsafe {
                        let _ = SetFocus(Some(hwnd));
                    }
                } else if !self.clip.as_ref().is_some_and(|c| c.pasting) {
                    // Clicked elsewhere: gone, as Windows' panel goes.
                    self.close_clip();
                    return Some(LRESULT(0));
                }
                if let Some(c) = &mut self.clip {
                    c.focused = active;
                    shell::invalidate(hwnd);
                }
            }
            WM_TIMER if wp.0 == TIMER_CARET => {
                let c = self.clip.as_mut()?;
                c.caret_on = !c.caret_on;
                shell::invalidate(hwnd);
            }
            WM_KEYDOWN | WM_SYSKEYDOWN => self.clip_key(VIRTUAL_KEY(wp.0 as u16)),
            WM_CHAR => {
                let unit = wp.0 as u16;
                // Tab, Enter and Esc were handled as keys.
                if unit < 0x20 && unit != VK_BACK.0 {
                    return Some(LRESULT(0));
                }
                let input = self.clip.as_mut()?.search.char(unit);
                self.clip_text_input(input);
            }
            WM_MOUSEWHEEL => {
                let delta = ((wp.0 >> 16) & 0xFFFF) as u16 as i16 as f32;
                let c = self.clip.as_mut()?;
                let g = c.grid();
                c.scroll = (c.scroll - delta / 120.0 * g.cell_h * 1.5).clamp(0.0, g.max_scroll());
                shell::invalidate(hwnd);
            }
            WM_LBUTTONDOWN | WM_LBUTTONDBLCLK => {
                // Wheel points are on screen; clicks are in the window.
                let c = self.clip.as_mut()?;
                let hit = c.hit(pt);
                if hit == Some(Hit::Search) {
                    let shift = unsafe { GetKeyState(VK_SHIFT.0 as i32) } < 0;
                    let gfx = self.gfx.clone();
                    let c = self.clip.as_mut()?;
                    c.search.mouse_down(&gfx, pt, shift, msg == WM_LBUTTONDBLCLK);
                    c.caret_on = true;
                } else {
                    c.pressed = hit;
                    if let Some(Hit::Cell(i)) = hit {
                        c.sel = i;
                    }
                }
                unsafe { SetCapture(hwnd) };
                shell::invalidate(hwnd);
            }
            WM_MOUSEMOVE => {
                let gfx = self.gfx.clone();
                let c = self.clip.as_mut()?;
                let hover = c.hit(pt);
                let moved = c.search.mouse_move(&gfx, pt) != TextInput::None;
                if hover != c.hover || moved {
                    c.hover = hover;
                    shell::invalidate(hwnd);
                }
                let cursor = if hover == Some(Hit::Search) || c.search.is_dragging() { IDC_IBEAM } else { IDC_ARROW };
                unsafe {
                    if let Ok(cur) = LoadCursorW(None, cursor) {
                        SetCursor(Some(cur));
                    }
                }
            }
            WM_SETCURSOR => return Some(LRESULT(1)),
            WM_LBUTTONUP => {
                unsafe {
                    let _ = ReleaseCapture();
                }
                let c = self.clip.as_mut()?;
                c.search.mouse_up();
                let pressed = c.pressed.take();
                let now = c.hit(pt);
                shell::invalidate(hwnd);
                if let Some(h) = pressed.filter(|h| Some(*h) == now) {
                    self.clip_click(h);
                }
            }
            WM_CLOSE => self.close_clip(),
            _ => return None,
        }
        Some(LRESULT(0))
    }
}

/// Give the keyboard back to the window the panel was opened over.
fn give_back(prev: HWND) {
    if prev.0.is_null() {
        return;
    }
    unsafe {
        let _ = SetForegroundWindow(prev);
    }
}

/// The text caret of `hwnd`'s thread, on screen, if it has one.
fn caret_rect(hwnd: HWND) -> Option<PxRect> {
    if hwnd.0.is_null() {
        return None;
    }
    unsafe {
        let thread = GetWindowThreadProcessId(hwnd, None);
        let mut gti = GUITHREADINFO { cbSize: std::mem::size_of::<GUITHREADINFO>() as u32, ..Default::default() };
        GetGUIThreadInfo(thread, &mut gti).ok()?;
        if gti.hwndCaret.0.is_null() {
            return None;
        }
        let mut pts = [POINT { x: gti.rcCaret.left, y: gti.rcCaret.top }, POINT { x: gti.rcCaret.right, y: gti.rcCaret.bottom }];
        MapWindowPoints(Some(gti.hwndCaret), None, &mut pts);
        Some(PxRect::new(pts[0].x, pts[0].y, pts[1].x.max(pts[0].x + 1), pts[1].y.max(pts[0].y + 1)))
    }
}

/// A stable name for a pinned picture's file.
fn fnv(bytes: &[u8]) -> u64 {
    let mut h: u64 = 0xcbf29ce484222325;
    for b in bytes {
        h ^= *b as u64;
        h = h.wrapping_mul(0x100000001b3);
    }
    h
}

impl Shell {
    /// What the self-test looks at: the tab, Windows' answer and the
    /// clipboard items' text.
    pub fn clip_test_view(&self) -> Option<(Tab, Option<State>, Vec<String>)> {
        let c = self.clip.as_ref()?;
        Some((c.tab, c.state, c.clips.iter().map(|x| x.preview()).collect()))
    }

    pub fn clip_a11y(&mut self) -> Option<wex_core::a11y::Tree> {
        use wex_core::a11y::{id, Node, Role, Tree};
        let c = self.clip.as_ref()?;
        let origin = window::window_rect(c.hwnd);
        let scale = c.surface.scale();
        let px = |x: Rect| super::a11y::to_px(origin, scale, x);
        let mut t = Tree::new(Role::Window, tr("Clipboard and emoji"), origin);
        let tabs = t.add(0, Node::new(id(1, 0), Role::Tab, tr("Kinds"), px(Rect::new(PAD, PAD, 4.0 * 48.0, 36.0))));
        for (i, tb) in Tab::ALL.iter().enumerate() {
            t.add(tabs, Node::new(id(1, 1 + i), Role::TabItem, tb.title(), px(tab_rect(i))).with_selected(*tb == c.tab));
        }
        t.add(
            0,
            Node::new(id(2, 0), Role::Edit, c.search.placeholder.clone(), px(search_rect(c.tab)))
                .with_text(c.search.edit.text(), true, c.search.sel_chars())
                .with_focus(c.focused),
        );
        if c.tab == Tab::Clipboard {
            t.add(0, Node::button(id(3, 0), tr("Clear all"), px(clear_rect())));
        }
        t.add(0, Node::button(id(3, 1), tr("Close"), px(close_rect())));
        let list = t.add(0, Node::new(id(4, 0), Role::List, c.tab.title(), px(c.content())));
        let g = c.grid();
        for i in g.visible(c.scroll) {
            let name = match &c.items[i] {
                Item::Emoji(e) => clip::emoji()[*e].name.to_owned(),
                Item::Recent(s) => s.clone(),
                Item::Kaomoji(k) => clip::KAOMOJI[*k].0.to_owned(),
                Item::Symbol(s) => (*s).to_owned(),
                Item::Clip(k) => c.clips.get(*k).map(|x| x.preview()).unwrap_or_default(),
            };
            let r = g.rect(i, c.scroll);
            if r.bottom() < g.area.y || r.y > g.area.bottom() {
                continue;
            }
            t.add(list, Node::new(id(5, i), Role::ListItem, name, px(r)).with_selected(i == c.sel));
        }
        Some(t)
    }

    pub fn clip_a11y_act(&mut self, node: u32, action: wex_core::a11y::Action) {
        use wex_core::a11y::Action;
        match (wex_core::a11y::split_id(node), action) {
            ((1, n), Action::Invoke | Action::Select) if n >= 1 => {
                if let Some(t) = Tab::ALL.get(n - 1) {
                    self.clip_set_tab(*t);
                }
            }
            ((2, _), Action::SetValue(text)) => {
                if let Some(c) = self.clip.as_mut() {
                    c.search.edit.set_text(&text);
                }
                self.clip_text_input(TextInput::Changed);
            }
            ((3, 0), Action::Invoke) => self.clip_click(Hit::ClearAll),
            ((3, 1), Action::Invoke) => self.close_clip(),
            ((5, i), Action::Invoke) => self.clip_choose(i),
            ((5, i), Action::Select) => {
                if let Some(c) = self.clip.as_mut() {
                    c.sel = i;
                    shell::invalidate(c.hwnd);
                }
            }
            _ => {}
        }
    }
}
