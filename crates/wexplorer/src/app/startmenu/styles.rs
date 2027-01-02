//! Start's styles (M34): Mosaic, Spotlight and Deck, in vivid glass.
//!
//! Classic is painted by the parent module; these three share its window,
//! search box, footer and lists, and add their own parts: live tiles in
//! groups (Mosaic), tabs of pins with suggestions and a live strip
//! (Spotlight), and a Now pane beside the apps (Deck). Search gets filter
//! chips and a preview with actions in all three.
//!
//! Icons sit on plates of one size per place: an app's own picture is
//! drawn at the size it was made, centred on a soft plate; a symbol or a
//! letter fills the same plate. So every icon in a row reads as the same
//! size and sits in the same middle.

use std::collections::HashMap;

use super::*;
use wex_core::config::StartStyle;
use wex_core::start::Drop as Place;
use wex_core::start::{PinGroup, PinItem, Slot, FULL_MAX_H, FULL_MAX_W, PAD};
use wex_core::startstyle::{self as ss, Action, Arranged, Filter, FolderView, Key, Opts, ResultKind, TileSize, Widget};
use wex_win::gfx::Painter;
use windows::Win32::UI::Input::KeyboardAndMouse::VK_TAB;

/// What sits in a cell of the pins: an app, a folder of apps, a live tile.
#[derive(Debug, Clone, PartialEq)]
pub enum Tile {
    App { app: usize, size: TileSize, slot: Slot },
    Folder { name: String, apps: Vec<usize>, slot: Slot },
    Widget(Widget),
}

impl Tile {
    fn cells(&self) -> (usize, usize) {
        match self {
            Tile::App { size, .. } => size.cells(),
            Tile::Folder { .. } => (1, 1),
            Tile::Widget(w) => w.cells(),
        }
    }

    pub fn slot(&self) -> Option<Slot> {
        match self {
            Tile::App { slot, .. } | Tile::Folder { slot, .. } => Some(*slot),
            Tile::Widget(_) => None,
        }
    }
}

/// Mosaic's tiles, their groups' titles (and groups), and sizes in cells.
type MosaicTiles = (Vec<Tile>, Vec<(String, Option<usize>)>, Vec<Vec<(usize, usize)>>);

/// A suggestion: an app (and why), or a file opened lately.
#[derive(Debug, Clone, PartialEq)]
pub enum Chip {
    App(usize, String),
    File(RecentFile),
}

/// What the search box is renaming instead of searching.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Rename {
    Folder(Slot),
    Group(usize),
}

/// A pin being dragged.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Drag {
    pub from: usize,
    pub start: Point,
    pub at: Point,
    /// Moved far enough to be a drag, not a click.
    pub live: bool,
}

/// Where a dragged pin would land.
#[derive(Debug, Clone, Copy, PartialEq)]
enum DropAt {
    Tile(usize, Place),
    /// A group, by its tab (Spotlight, Deck) or its title (Mosaic).
    Group(usize),
}

/// A right-click menu on something in Start that is not an app.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HomeMenu {
    Folder(Slot),
    Widget(Widget),
    /// A group's title; `None` is the live tiles' "Today".
    Group(Option<usize>),
}

/// The styles' own state in Start.
#[derive(Default)]
pub struct Styled {
    pub tiles: Vec<Tile>,
    /// Each tile's box: in Mosaic from the top of its scrolling area,
    /// otherwise in the window.
    pub rects: Vec<Rect>,
    /// Mosaic's group titles: the title, its box (like `rects`) and its
    /// group (`None` for the live tiles).
    pub heads: Vec<(String, Rect, Option<usize>)>,
    /// How tall Mosaic's tiles are in all.
    pub content_h: f32,
    pub tile_scroll: f32,
    /// The groups' names (Spotlight and Deck tabs) and the tab shown.
    pub groups: Vec<String>,
    pub tab: usize,
    pub tab_rects: Vec<Rect>,
    pub chips: Vec<Chip>,
    pub filter: Filter,
    pub filter_rects: Vec<Rect>,
    /// The tile whose folder is open.
    pub folder: Option<usize>,
    pub drag: Option<Drag>,
    pub rename: Option<Rename>,
}

/// The media controls on a card: previous, play or pause, next.
fn media_buttons(r: Rect) -> [Rect; 3] {
    let d = 36.0;
    if r.h >= 100.0 {
        let y = r.bottom() - 12.0 - d;
        let x0 = r.x + (r.w - 3.0 * d - 2.0 * 14.0) / 2.0;
        [0, 1, 2].map(|k| Rect::new(x0 + k as f32 * (d + 14.0), y, d, d))
    } else {
        let y = r.y + (r.h - d) / 2.0;
        let x0 = r.right() - 12.0 - 3.0 * d - 2.0 * 4.0;
        [0, 1, 2].map(|k| Rect::new(x0 + k as f32 * (d + 4.0), y, d, d))
    }
}

/// Where the preview's action buttons go: a column under the preview's
/// head (Mosaic, Deck), or a row at the bottom of the best match card
/// (Spotlight).
fn action_boxes(style: StartStyle, preview: Rect, n: usize) -> Vec<Rect> {
    if n == 0 || preview.w <= 0.0 {
        return Vec::new();
    }
    if style == StartStyle::Spotlight {
        let x0 = preview.x + 16.0 + 72.0 + 16.0;
        let row = Rect::new(x0, preview.bottom() - 16.0 - 34.0, (preview.right() - 16.0 - x0).max(0.0), 34.0);
        ss::across(row, n, 8.0)
    } else {
        let top = preview.y + 172.0;
        (0..n).map(|i| Rect::new(preview.x, top + i as f32 * 44.0, preview.w, 40.0)).filter(|r| r.bottom() <= preview.bottom()).collect()
    }
}

/// Pills of these widths in `row`, `gap` apart, from its right end
/// (`right`) or its left; those that don't fit are empty.
fn pills(row: Rect, widths: &[f32], gap: f32, right: bool) -> Vec<Rect> {
    if !right {
        return ss::row_of(row, widths, gap);
    }
    let total: f32 = widths.iter().sum::<f32>() + gap * widths.len().saturating_sub(1) as f32;
    let start = (row.right() - total).max(row.x);
    ss::row_of(Rect::new(start, row.y, row.right() - start, row.h), widths, gap)
}

fn kind_of(f: &Found, hits: &[wex_core::findex::proto::HitOut]) -> ResultKind {
    match f {
        Found::App(_) => ResultKind::App,
        Found::Setting(_) => ResultKind::Setting,
        Found::Run(_) => ResultKind::Command,
        Found::File(k) if hits.get(*k).is_some_and(|h| h.dir) => ResultKind::Folder,
        Found::File(_) => ResultKind::File,
    }
}

fn kind_name(k: ResultKind) -> &'static str {
    match k {
        ResultKind::App => tr("App"),
        ResultKind::Setting => tr("Settings"),
        ResultKind::File => tr("File"),
        ResultKind::Folder => tr("Folder"),
        ResultKind::Command => tr("Command"),
    }
}

/// What the live tiles and cards show.
#[derive(Default)]
struct Live {
    /// Degrees, word, outlook, symbol, range.
    weather: Option<(String, String, String, char, String)>,
    weekday: String,
    day: String,
    month: String,
    date: String,
    time: String,
    /// The next event: what and when.
    next: Option<(String, String)>,
    media: Option<super::super::island_paint::MediaView>,
    cpu: Option<f32>,
    mem: Option<f32>,
    cpu_line: Vec<f32>,
    mem_line: Vec<f32>,
    focus_label: String,
    focus_running: bool,
    dark: bool,
    awake: bool,
    greeting: &'static str,
    name: String,
}

/// The preview of the chosen result.
struct Preview {
    kind: ResultKind,
    name: String,
    detail: String,
    mark: Option<(mat::Mark, String)>,
    icon: char,
    actions: Vec<Action>,
}

/// Everything a frame needs, gathered before drawing.
struct Ctx<'a> {
    t: &'a wex_core::design::Tokens,
    family: &'a str,
    fs: f32,
    l: &'a StartLayout,
    view: View,
    hover: Option<Target>,
    sel_target: Option<Target>,
    sel_row: Option<usize>,
    keyboard: bool,
    tweens: &'a Tweens,
    now: f64,
    marks: &'a HashMap<usize, (mat::Mark, String)>,
    apps: &'a [wex_core::catalog::App],
    icon_dips: f32,
    live: &'a Live,
    now_unix: u64,
}

impl Ctx<'_> {
    fn get(&self, k: u32, d: f32) -> f32 {
        self.tweens.get(k, self.now, d)
    }

    fn lift(&self, tg: Target) -> f32 {
        tg.key().map_or(if self.hover == Some(tg) { 1.0 } else { 0.0 }, |k| self.get(LIFT + k, 0.0)).clamp(0.0, 1.0)
    }

    fn squeeze(&self, tg: Target) -> f32 {
        tg.key().map_or(0.0, |k| self.get(PRESS + k, 0.0)).clamp(0.0, 1.0)
    }

    fn chosen(&self, tg: Target) -> bool {
        self.keyboard && self.sel_target == Some(tg)
    }

    fn text(&self, size: f32, w: Weight) -> TextStyle {
        mat::text(self.family, size, w)
    }

    /// A glass card: a veil over the surface, lit along its top edge, with
    /// a wash of `tint` from the top when given.
    fn card(&self, p: &mut Painter, r: Rect, radius: f32, tint: Option<Color>, lift: f32) {
        let t = self.t;
        p.fill_round(r, radius, t.group);
        if let Some(c) = tint {
            let (a, b) = if t.dark { (0.34, 0.12) } else { (0.26, 0.08) };
            p.fill_round_gradient(r, radius, r.y, r.bottom(), c.with_alpha(a), c.with_alpha(b));
        }
        if t.sheen > 0.0 {
            let h = (r.h * 0.5).min(60.0);
            p.fill_round_gradient(r, radius, r.y, r.y + h, Color::WHITE.with_alpha(t.sheen * 0.6), Color::WHITE.with_alpha(0.0));
        }
        if lift > 0.0 {
            p.fill_round(r, radius, t.subtle_hover.with_alpha(t.subtle_hover.a * 1.3 * lift));
        }
        p.stroke_round_gradient(r.inset(0.5, 0.5), radius - 0.5, t.rim, t.stroke, 1.0);
    }

    /// The keyboard's ring.
    fn ring(&self, p: &mut Painter, r: Rect, radius: f32) {
        p.stroke_round(r.inset(-2.0, -2.0), radius + 2.0, self.t.focus, 2.0);
    }

    /// An app's icon on a plate `r` (square): its picture at the size it
    /// was made (never blown up), or its symbol or letter filling the same
    /// plate, so icons side by side look the same size.
    fn plate(&self, p: &mut Painter, r: Rect, key: &str, mark: &mat::Mark, alpha: f32) {
        let t = self.t;
        let s = r.h;
        let radius = (s * 0.28).round();
        let tint = mat::tint_of(t, key);
        match mark {
            mat::Mark::Picture(b) => {
                let veil = if t.dark { Color::WHITE.with_alpha(0.10) } else { Color::WHITE.with_alpha(0.62) };
                p.fill_round(r, radius, veil.with_alpha(veil.a * alpha));
                p.stroke_round(r.inset(0.5, 0.5), radius - 0.5, t.stroke.with_alpha(t.stroke.a * 0.6 * alpha), 1.0);
                // Its own size when the plate has room, else shrunk to fit.
                let size = if self.icon_dips <= s * 0.78 { self.icon_dips } else { (s * 0.72).round() };
                let ir = Rect::new(r.x + (s - size) / 2.0, r.y + (s - size) / 2.0, size, size);
                p.icon(b, ir, alpha);
            }
            mat::Mark::Symbol(c) => {
                p.fill_round(r, radius, tint.container.with_alpha(tint.container.a * alpha));
                p.text(&c.to_string(), r, &mat::sym((s * 0.56).round()), tint.on_container.with_alpha(alpha));
            }
            mat::Mark::Letter(l) => {
                p.fill_round(r, radius, tint.container.with_alpha(tint.container.a * alpha));
                let st = TextStyle::new(self.family, (s * 0.46).round()).align(Align::Center).weight(Weight::SemiBold);
                p.text(l, r, &st, tint.on_container.with_alpha(alpha));
            }
        }
    }

    /// A symbol on a tinted plate (settings, files, commands).
    fn glyph_plate(&self, p: &mut Painter, r: Rect, icon: char, tint: wex_core::material::Tint, alpha: f32) {
        let radius = (r.h * 0.28).round();
        p.fill_round(r, radius, tint.container.with_alpha(tint.container.a * alpha));
        p.text(&icon.to_string(), r, &mat::sym((r.h * 0.56).round()), tint.on_container.with_alpha(alpha));
    }

    fn app_plate(&self, p: &mut Painter, r: Rect, app: usize, alpha: f32) {
        if let Some((mark, key)) = self.marks.get(&app) {
            self.plate(p, r, key, mark, alpha);
        }
    }

    fn app_name(&self, app: usize) -> &str {
        self.apps.get(app).map(|a| a.name.as_str()).unwrap_or("")
    }
}

/// A plate of `size` centred in `r`, nudged up by `up`, on whole DIPs.
fn centred(r: Rect, size: f32, up: f32) -> Rect {
    Rect::new((r.x + (r.w - size) / 2.0).round(), (r.y + (r.h - size) / 2.0 - up).round(), size, size)
}

impl Shell {
    pub(super) fn start_styled(&self) -> bool {
        self.cfg.start.style != StartStyle::Classic
    }

    fn style_opts(&self) -> Opts {
        Opts {
            live: self.cfg.start.live_tiles,
            suggestions: self.cfg.start.suggestions,
            recent: self.cfg.start.show_recent,
            columns: self.cfg.start.columns as usize,
        }
    }

    /// Where the chosen style's parts go in a `w` x `h` Start.
    pub(super) fn styled_layout(&self, w: f32, h: f32) -> StartLayout {
        let style = self.cfg.start.style;
        let o = self.style_opts();
        let mut l = if self.start_full() {
            let (cw, ch) = (w.min(FULL_MAX_W), h.min(FULL_MAX_H));
            let mut l = ss::layout(style, cw, ch, o);
            l.offset(((w - cw) / 2.0).round(), ((h - ch) / 2.0).round());
            l.width = w;
            l.height = h;
            l.full = true;
            l
        } else {
            ss::layout(style, w, h, o)
        };
        // Deck's focus toggle is one of its toggles, not Classic's chip.
        l.focus_chip = Rect::default();
        l
    }

    fn group_tiles(&self, g: usize, group: &PinGroup) -> Vec<Tile> {
        group
            .items
            .iter()
            .enumerate()
            .filter_map(|(i, item)| match item {
                PinItem::App(id) => {
                    let app = self.catalog.index_of(id)?;
                    Some(Tile::App { app, size: self.start_state.size_of(id), slot: (g, i) })
                }
                PinItem::Folder(f) => {
                    let apps: Vec<usize> = f.apps.iter().filter_map(|id| self.catalog.index_of(id)).collect();
                    (!apps.is_empty()).then(|| Tile::Folder { name: f.name.clone(), apps, slot: (g, i) })
                }
            })
            .collect()
    }

    /// Mosaic's tiles, group by group: the live tiles ("Today") first,
    /// then each group of pins; with their titles and sizes in cells.
    fn mosaic_tiles(&self) -> MosaicTiles {
        let mut tiles = Vec::new();
        let mut heads = Vec::new();
        let mut sizes = Vec::new();
        if self.cfg.start.live_tiles {
            let live = self.start_state.tiles();
            if !live.is_empty() {
                heads.push((tr("Today").to_owned(), None));
                sizes.push(live.iter().map(|w| w.cells()).collect());
                tiles.extend(live.into_iter().map(Tile::Widget));
            }
        }
        for (g, group) in self.start_state.effective_groups(&self.catalog.apps).iter().enumerate() {
            let items = self.group_tiles(g, group);
            heads.push((group.title().to_owned(), Some(g)));
            sizes.push(items.iter().map(Tile::cells).collect());
            tiles.extend(items);
        }
        (tiles, heads, sizes)
    }

    /// The chosen style's height (DIPs) `w` wide: no taller than what it
    /// shows needs.
    pub(super) fn styled_height(&self, w: f32) -> f32 {
        let o = self.style_opts();
        let style = self.cfg.start.style;
        match style {
            StartStyle::Mosaic => {
                let (_, _, sizes) = self.mosaic_tiles();
                ss::mosaic_height(ss::mosaic(w - 2.0 * PAD, &sizes).height, o)
            }
            StartStyle::Spotlight | StartStyle::Deck => {
                let cols = ss::layout(style, w, 2000.0, o).columns.max(1);
                let groups = self.start_state.effective_groups(&self.catalog.apps);
                let most = groups.iter().enumerate().map(|(g, gr)| self.group_tiles(g, gr).len()).max().unwrap_or(0);
                let rows = most.div_ceil(cols).max(1);
                if style == StartStyle::Spotlight {
                    ss::spotlight_height(rows, o)
                } else {
                    ss::deck_height(rows, o)
                }
            }
            StartStyle::Classic => f32::MAX,
        }
    }

    /// Refresh what the styled home shows: tiles, tabs, suggestions and
    /// the files opened lately.
    pub(super) fn styled_home_items(&mut self) {
        let Some(st) = self.start.as_ref() else { return };
        let l = st.layout.clone();
        let style = l.style;
        let now = unix_now();
        let groups = self.start_state.effective_groups(&self.catalog.apps);
        let tab = st.sx.tab.min(groups.len().saturating_sub(1));
        let (tiles, rects, heads, content_h) = if style == StartStyle::Mosaic {
            let (tiles, heads, sizes) = self.mosaic_tiles();
            let m = ss::mosaic(l.tiles.w, &sizes);
            let rects: Vec<Rect> = m.tiles.iter().flatten().copied().collect();
            let heads = heads.into_iter().zip(&m.headers).map(|((n, g), r)| (n, *r, g)).collect();
            (tiles, rects, heads, m.height)
        } else {
            let mut tiles = groups.get(tab).map(|g| self.group_tiles(tab, g)).unwrap_or_default();
            tiles.truncate(l.pins.len());
            let rects = l.pins[..tiles.len()].to_vec();
            (tiles, rects, Vec::new(), 0.0)
        };
        let names: Vec<String> = groups.iter().map(|g| g.title().to_owned()).collect();
        let family = self.cfg.theme.font_family.clone();
        let fs = self.cfg.theme.font_size;
        let pill = mat::text(&family, fs - 1.5, Weight::Medium);
        let tab_w: Vec<f32> = names.iter().map(|n| self.gfx.measure(n, &pill).0.ceil() + 28.0).collect();
        let tab_rects = if l.tabs.w > 0.0 { pills(l.tabs, &tab_w, 6.0, false) } else { Vec::new() };
        let filter_w: Vec<f32> = Filter::ALL
            .iter()
            .map(|f| self.gfx.measure(f.name(), &pill).0.ceil() + if style == StartStyle::Spotlight { 20.0 } else { 28.0 })
            .collect();
        let filter_rects = match style {
            StartStyle::Spotlight => pills(l.filters, &filter_w, 4.0, true),
            _ => pills(l.filters, &filter_w, 6.0, false),
        };
        // Suggestions learned on this PC; Mosaic fills its row with files.
        let mut chips: Vec<Chip> = if self.cfg.start.suggestions {
            ss::suggest(&self.start_state, &self.catalog.apps, mat::local_hour(), now, l.chips.len())
                .into_iter()
                .filter_map(|s| Some(Chip::App(self.catalog.index_of(&s.id)?, s.reason(now))))
                .collect()
        } else {
            Vec::new()
        };
        let show_recent = self.cfg.start.show_recent;
        let Some(st) = self.start.as_mut() else { return };
        if style == StartStyle::Mosaic && show_recent {
            for f in st.files.iter() {
                if chips.len() >= l.chips.len() {
                    break;
                }
                chips.push(Chip::File(f.clone()));
            }
        }
        chips.truncate(l.chips.len());
        st.recent =
            if show_recent && style != StartStyle::Mosaic { st.files.iter().take(l.recent.len()).cloned().collect() } else { Vec::new() };
        st.pins.clear();
        let sx = &mut st.sx;
        sx.tiles = tiles;
        sx.rects = rects;
        sx.heads = heads;
        sx.content_h = content_h;
        sx.tile_scroll = sx.tile_scroll.clamp(0.0, (content_h - l.tiles.h).max(0.0));
        sx.groups = names;
        sx.tab = tab;
        sx.tab_rects = tab_rects;
        sx.filter_rects = filter_rects;
        sx.chips = chips;
        if sx.folder.is_some_and(|f| !matches!(sx.tiles.get(f), Some(Tile::Folder { .. }))) {
            sx.folder = None;
        }
    }

    /// A tile's box in the window (Mosaic's scrolled).
    fn tile_box(st: &StartMenu, i: usize) -> Option<Rect> {
        let r = *st.sx.rects.get(i)?;
        Some(if st.layout.style == StartStyle::Mosaic {
            Rect::new(st.layout.tiles.x + r.x, st.layout.tiles.y + r.y - st.sx.tile_scroll, r.w, r.h)
        } else {
            r
        })
    }

    fn head_box(st: &StartMenu, k: usize) -> Option<Rect> {
        let r = st.sx.heads.get(k)?.1;
        Some(Rect::new(st.layout.tiles.x + r.x, st.layout.tiles.y + r.y - st.sx.tile_scroll, r.w, r.h))
    }

    /// "All apps" (home) or "Back": Spotlight's moves over the list.
    fn header_box(st: &StartMenu) -> Rect {
        let l = &st.layout;
        if l.style == StartStyle::Spotlight && st.view != View::Home {
            Rect::new(l.search.right() - 104.0, l.search.bottom() + 16.0, 104.0, ss::TAB_H)
        } else {
            l.header_button
        }
    }

    /// The open folder's card and cells.
    fn folder_view(st: &StartMenu) -> Option<(usize, FolderView)> {
        let f = st.sx.folder?;
        let Some(Tile::Folder { apps, .. }) = st.sx.tiles.get(f) else { return None };
        Some((f, ss::folder_view(Rect::new(0.0, 0.0, st.layout.width, st.layout.height), apps.len())))
    }

    /// The result the preview shows: the chosen row, else the first.
    fn preview_row(st: &StartMenu) -> Option<usize> {
        st.sel.filter(|&s| matches!(st.rows.get(s), Some(Row::Item(_)))).or_else(|| st.rows.iter().position(|r| matches!(r, Row::Item(_))))
    }

    fn preview_actions(&self, st: &StartMenu) -> Vec<Action> {
        let Some(Some(Row::Item(found))) = Self::preview_row(st).map(|i| st.rows.get(i)) else { return Vec::new() };
        let pinned = match found {
            Found::App(a) => self.catalog.apps.get(*a).is_some_and(|a| self.start_state.is_pinned(&a.id, &self.catalog.apps)),
            _ => false,
        };
        ss::actions(kind_of(found, &st.file_hits), pinned)
    }

    /// Does the preview show (search, in a style with room for it)?
    fn preview_shows(st: &StartMenu) -> bool {
        st.view == View::Search && st.layout.preview.w > 0.0 && st.sx.rename.is_none()
    }

    /// What the keyboard moves between on the home view, in order.
    fn home_targets(st: &StartMenu) -> Vec<(Target, Rect)> {
        let l = &st.layout;
        let sx = &st.sx;
        let mut out = Vec::new();
        let chips =
            |out: &mut Vec<(Target, Rect)>| out.extend(l.chips.iter().take(sx.chips.len()).enumerate().map(|(k, r)| (Target::Chip(k), *r)));
        let recent = |out: &mut Vec<(Target, Rect)>| {
            out.extend(l.recent.iter().take(st.recent.len()).enumerate().map(|(k, r)| (Target::Recent(k), *r)))
        };
        let tiles =
            |out: &mut Vec<(Target, Rect)>| out.extend((0..sx.tiles.len()).filter_map(|i| Some((Target::Tile(i), Self::tile_box(st, i)?))));
        match l.style {
            StartStyle::Mosaic => {
                chips(&mut out);
                tiles(&mut out);
            }
            StartStyle::Spotlight => {
                recent(&mut out);
                chips(&mut out);
                tiles(&mut out);
                out.extend(l.strip.iter().enumerate().map(|(k, r)| (Target::Strip(k), *r)));
            }
            _ => {
                tiles(&mut out);
                recent(&mut out);
                if l.next.w > 0.0 {
                    out.push((Target::Next, l.next));
                }
                out.extend(l.toggles.iter().enumerate().map(|(k, r)| (Target::Toggle(k), *r)));
            }
        }
        out
    }

    /// What is under `pt` in a styled Start.
    pub(super) fn styled_target(&self, pt: Point) -> Option<Target> {
        let st = self.start.as_ref()?;
        let l = &st.layout;
        let sx = &st.sx;
        // An open folder covers everything.
        if let Some((_, fv)) = Self::folder_view(st) {
            if fv.title.contains(pt) {
                return Some(Target::FolderTitle);
            }
            if let Some(i) = fv.cells.iter().position(|r| r.contains(pt)) {
                return Some(Target::FolderApp(i));
            }
            return (!fv.card.contains(pt)).then_some(Target::Scrim);
        }
        if l.search.contains(pt) {
            if st.view == View::Search && l.style == StartStyle::Spotlight {
                if let Some(k) = sx.filter_rects.iter().position(|r| r.w > 0.0 && r.contains(pt)) {
                    return Some(Target::Filter(k));
                }
            }
            return Some(Target::Search);
        }
        for (t, r) in [
            (Target::User, l.user),
            (Target::Settings, l.settings),
            (Target::Lock, l.lock),
            (Target::Restart, l.restart),
            (Target::Power, l.power),
        ] {
            if r.w > 0.0 && r.contains(pt) {
                return Some(t);
            }
        }
        if st.view != View::Search && Self::header_box(st).w > 0.0 && Self::header_box(st).contains(pt) {
            return Some(Target::HeaderButton);
        }
        // Deck's Now pane, where search shows the preview instead.
        if l.style == StartStyle::Deck && st.view != View::Search && l.now.contains(pt) {
            if l.media.w > 0.0 {
                if let Some(k) = media_buttons(l.media).iter().position(|r| r.contains(pt)) {
                    return Some(Target::Media(k));
                }
            }
            if l.next.w > 0.0 && l.next.contains(pt) {
                return Some(Target::Next);
            }
            return l.toggles.iter().position(|r| r.contains(pt)).map(Target::Toggle);
        }
        match st.view {
            View::Home => {
                if let Some(k) = l.chips.iter().take(sx.chips.len()).position(|r| r.contains(pt)) {
                    return Some(Target::Chip(k));
                }
                if let Some(k) = sx.tab_rects.iter().position(|r| r.w > 0.0 && r.contains(pt)) {
                    return Some(Target::Tab(k));
                }
                if let Some(k) = l.recent.iter().take(st.recent.len()).position(|r| r.contains(pt)) {
                    return Some(Target::Recent(k));
                }
                if let Some(k) = l.strip.iter().position(|r| r.contains(pt)) {
                    return Some(Target::Strip(k));
                }
                if l.style == StartStyle::Mosaic && !l.tiles.contains(pt) {
                    return None;
                }
                for (i, tile) in sx.tiles.iter().enumerate() {
                    let Some(r) = Self::tile_box(st, i) else { continue };
                    if !r.contains(pt) {
                        continue;
                    }
                    if *tile == Tile::Widget(Widget::Media) {
                        if let Some(k) = media_buttons(r).iter().position(|b| b.contains(pt)) {
                            return Some(Target::Media(k));
                        }
                    }
                    return Some(Target::Tile(i));
                }
                (0..sx.heads.len()).find(|&k| Self::head_box(st, k).is_some_and(|r| r.contains(pt))).map(Target::Head)
            }
            View::AllApps | View::Search => {
                if st.view == View::Search {
                    if l.style != StartStyle::Spotlight {
                        if let Some(k) = sx.filter_rects.iter().position(|r| r.w > 0.0 && r.contains(pt)) {
                            return Some(Target::Filter(k));
                        }
                    }
                    if Self::preview_shows(st) {
                        let n = self.preview_actions(st).len();
                        if let Some(k) = action_boxes(l.style, l.preview, n).iter().position(|r| r.contains(pt)) {
                            return Some(Target::Action(k));
                        }
                    }
                }
                let lr = self.start_list_rect();
                if !lr.contains(pt) {
                    return None;
                }
                let i = st.list.row_at(pt.y - lr.y, st.scroll)?;
                matches!(st.rows.get(i), Some(Row::Item(_))).then_some(Target::Row(i))
            }
        }
    }

    /// A target's box in a styled Start (window DIPs).
    pub(super) fn styled_box(&self, t: Target) -> Option<Rect> {
        let st = self.start.as_ref()?;
        let l = &st.layout;
        let sx = &st.sx;
        Some(match t {
            Target::Tile(i) => Self::tile_box(st, i)?,
            Target::Head(k) => Self::head_box(st, k)?,
            Target::Chip(k) => *l.chips.get(k)?,
            Target::Tab(k) => *sx.tab_rects.get(k)?,
            Target::Filter(k) => *sx.filter_rects.get(k)?,
            Target::Action(k) => *action_boxes(l.style, l.preview, self.preview_actions(st).len()).get(k)?,
            Target::Toggle(k) => *l.toggles.get(k)?,
            Target::Strip(k) => *l.strip.get(k)?,
            Target::Next => l.next,
            Target::Media(k) => {
                let card = if l.style == StartStyle::Deck {
                    l.media
                } else {
                    let i = sx.tiles.iter().position(|w| *w == Tile::Widget(Widget::Media))?;
                    Self::tile_box(st, i)?
                };
                media_buttons(card)[k.min(2)]
            }
            Target::FolderApp(i) => *Self::folder_view(st)?.1.cells.get(i)?,
            Target::FolderTitle => Self::folder_view(st)?.1.title,
            Target::Scrim => Rect::new(0.0, 0.0, l.width, l.height),
            Target::Recent(i) => *l.recent.get(i)?,
            Target::Search => l.search,
            Target::HeaderButton => Self::header_box(st),
            Target::User => l.user,
            Target::Settings => l.settings,
            Target::Lock => l.lock,
            Target::Restart => l.restart,
            Target::Power => l.power,
            _ => return None,
        })
    }

    /// The node of a styled home target (screen readers).
    fn styled_node(t: Target) -> u32 {
        use wex_core::a11y::id;
        match t {
            Target::Tile(i) => id(ax::TILE, i),
            Target::Chip(k) => id(ax::CHIP, k),
            Target::Recent(k) => id(ax::RECENT, k),
            Target::Strip(k) => id(ax::STRIP, k),
            Target::Toggle(k) => id(ax::TOGGLE, k),
            Target::Next => id(ax::NEXT, 0),
            _ => id(ax::SEARCH, 0),
        }
    }

    pub(super) fn styled_sel_node(&self) -> u32 {
        use wex_core::a11y::id;
        let Some(st) = self.start.as_ref() else { return 0 };
        match (st.view, st.sel) {
            (View::Home, Some(s)) => Self::home_targets(st).get(s).map_or(id(ax::SEARCH, 0), |(t, _)| Self::styled_node(*t)),
            (_, Some(s)) => id(ax::ROW, s),
            (_, None) => id(ax::SEARCH, 0),
        }
    }

    /// Search results grouped under headings, for the chosen filter.
    pub(super) fn styled_rows(&self, found: &[Found], run: Found) -> Vec<Row> {
        let Some(st) = self.start.as_ref() else { return Vec::new() };
        let mut all = found.to_vec();
        all.push(run);
        let kinds: Vec<ResultKind> = all.iter().map(|f| kind_of(f, &st.file_hits)).collect();
        ss::arrange(&kinds, st.sx.filter)
            .into_iter()
            .map(|a| match a {
                Arranged::Header(s) => Row::Header(s.title().to_owned()),
                Arranged::Item(i) => Row::Item(all[i].clone()),
            })
            .collect()
    }

    /// Keys of the styled Start; `None` leaves the key to Classic's handler.
    pub(super) fn styled_key(&mut self, vk: VIRTUAL_KEY) -> Option<bool> {
        let st = self.start.as_mut()?;
        let has_text = !st.textbox.edit.text().is_empty();
        let ctrl = key_down(VK_CONTROL);
        let shift = key_down(VK_SHIFT);
        if let Some(r) = st.sx.rename {
            return match vk {
                VK_RETURN => {
                    let name = st.textbox.edit.text().to_owned();
                    st.sx.rename = None;
                    st.textbox.edit.set_text("");
                    let apps = &self.catalog.apps;
                    let changed = match r {
                        Rename::Folder(slot) => self.start_state.rename_folder(slot, &name, apps),
                        Rename::Group(g) => self.start_state.rename_group(g, &name, apps),
                    };
                    if changed {
                        self.save_start_state();
                    }
                    self.start_home_items();
                    self.start_invalidate();
                    Some(true)
                }
                VK_ESCAPE => {
                    st.sx.rename = None;
                    st.textbox.edit.set_text("");
                    self.start_invalidate();
                    Some(true)
                }
                _ => Some(false),
            };
        }
        if st.sx.folder.is_some() {
            if vk == VK_ESCAPE {
                st.sx.folder = None;
                self.start_invalidate();
                return Some(true);
            }
            return None;
        }
        let dir = match vk {
            VK_LEFT => Some(Dir::Left),
            VK_RIGHT => Some(Dir::Right),
            VK_UP => Some(Dir::Up),
            VK_DOWN => Some(Dir::Down),
            _ => None,
        };
        match st.view {
            View::Search => {
                if vk == VK_TAB {
                    st.sx.filter = st.sx.filter.next(shift);
                    self.start_search();
                    return Some(true);
                }
                let key = match vk {
                    VK_RETURN => Key::Enter,
                    v if ctrl && (v.0 == b'P' as u16 || v.0 == b'C' as u16) => Key::Char(v.0 as u8 as char),
                    _ => return None,
                };
                if vk == VK_RETURN && !ctrl && !shift {
                    return None;
                }
                let offered = self.preview_actions(self.start.as_ref()?);
                match ss::action_for(&offered, ctrl, shift, key) {
                    Some(a) => {
                        self.styled_run_action(a);
                        Some(true)
                    }
                    None => Some(vk == VK_RETURN),
                }
            }
            View::Home if dir.is_some() && !has_text => {
                let targets = Self::home_targets(st);
                if targets.is_empty() {
                    return Some(true);
                }
                let rects: Vec<Rect> = targets.iter().map(|t| t.1).collect();
                let next = match st.sel.filter(|&s| s < targets.len()) {
                    None => 0,
                    Some(s) => ss::nearest(&rects, s, dir.unwrap_or(Dir::Down)).unwrap_or(s),
                };
                st.sel = Some(next);
                st.keyboard = true;
                // Keep a tile in view in Mosaic's scrolling area.
                if let (StartStyle::Mosaic, Target::Tile(_)) = (st.layout.style, targets[next].0) {
                    let r = targets[next].1;
                    let area = st.layout.tiles;
                    if r.y < area.y {
                        st.sx.tile_scroll -= area.y - r.y + 8.0;
                    } else if r.bottom() > area.bottom() {
                        st.sx.tile_scroll += r.bottom() - area.bottom() + 8.0;
                    }
                    st.sx.tile_scroll = st.sx.tile_scroll.clamp(0.0, (st.sx.content_h - area.h).max(0.0));
                }
                shell::invalidate(st.hwnd);
                self.start_announce_sel();
                Some(true)
            }
            View::Home if matches!(vk, VK_RETURN | VK_APPS) || (vk == VK_F10 && shift) => {
                let targets = Self::home_targets(st);
                let target = st.sel.and_then(|s| targets.get(s).map(|t| t.0));
                if let Some(t) = target {
                    if vk == VK_RETURN {
                        self.start_activate(t, ctrl && shift);
                    } else {
                        let at = self.start_target_rect(t).map(|r| (r.left + 8, r.bottom)).unwrap_or((0, 0));
                        self.start_context_menu(t, at);
                    }
                }
                Some(true)
            }
            View::Home if matches!(vk, VK_PRIOR | VK_NEXT) && st.layout.style == StartStyle::Mosaic => {
                let h = st.layout.tiles.h;
                let d = if vk == VK_NEXT { h } else { -h };
                st.sx.tile_scroll = (st.sx.tile_scroll + d).clamp(0.0, (st.sx.content_h - h).max(0.0));
                shell::invalidate(st.hwnd);
                Some(true)
            }
            _ => None,
        }
    }

    pub fn start_invalidate(&self) {
        if let Some(st) = &self.start {
            shell::invalidate(st.hwnd);
        }
    }

    /// Run one of the preview's actions on the chosen result.
    fn styled_run_action(&mut self, a: Action) {
        use super::super::popup::ids::*;
        let Some(st) = self.start.as_ref() else { return };
        let Some(i) = Self::preview_row(st) else { return };
        let Some(Row::Item(found)) = st.rows.get(i).cloned() else { return };
        let hwnd = st.hwnd;
        let path = match &found {
            Found::File(k) => st.file_hits.get(*k).map(|h| h.path.clone()),
            _ => None,
        };
        let app_id = match &found {
            Found::App(a) => self.catalog.apps.get(*a).map(|a| a.id.clone()),
            _ => None,
        };
        match a {
            Action::Open => self.start_activate(Target::Row(i), false),
            Action::RunAsAdmin => self.start_activate(Target::Row(i), true),
            Action::OpenLocation => {
                if let Some(id) = app_id {
                    self.start_app_command(&id, START_LOCATION);
                } else if let Some(p) = path {
                    self.hide_start();
                    self.launch_simple("explorer.exe", &format!("/select,\"{p}\""), Origin::Start);
                }
            }
            Action::CopyPath => {
                if let Some(p) = path {
                    if wex_win::clipboard::set_text(hwnd, &p) {
                        self.show_osd(super::super::osd::OsdKind::Note(symbols::CONTENT_COPY, tr("Path copied").into()));
                    }
                }
            }
            Action::Pin | Action::Unpin => {
                if let Some(id) = app_id {
                    self.start_app_command(&id, if a == Action::Pin { START_PIN } else { START_UNPIN });
                    self.start_search();
                }
            }
        }
    }

    /// Click (or Enter) on a styled target. False: Classic handles it.
    pub(super) fn styled_activate(&mut self, t: Target, elevate: bool) -> bool {
        let Some(st) = self.start.as_mut() else { return false };
        match t {
            Target::Tile(i) => match st.sx.tiles.get(i).cloned() {
                Some(Tile::App { app, .. }) => self.start_launch_app(app, elevate),
                Some(Tile::Folder { .. }) => {
                    st.sx.folder = Some(i);
                    if self.animations {
                        st.tweens.set(FOLDER_IN, Tween::new(mat::now(), 0.0, 1.0, dur::CONTENT, Easing::EmphasizedDecelerate));
                    }
                    shell::invalidate(st.hwnd);
                }
                Some(Tile::Widget(w)) => self.styled_widget(w),
                None => {}
            },
            Target::FolderApp(k) => {
                let app = st.sx.folder.and_then(|f| match st.sx.tiles.get(f) {
                    Some(Tile::Folder { apps, .. }) => apps.get(k).copied(),
                    _ => None,
                });
                if let Some(a) = app {
                    st.sx.folder = None;
                    self.start_launch_app(a, elevate);
                }
            }
            Target::FolderTitle => {
                if let Some(Some(slot)) = st.sx.folder.map(|f| st.sx.tiles.get(f).and_then(Tile::slot)) {
                    self.styled_begin_rename(Rename::Folder(slot));
                }
            }
            Target::Scrim => {
                st.sx.folder = None;
                shell::invalidate(st.hwnd);
            }
            Target::Chip(k) => match st.sx.chips.get(k).cloned() {
                Some(Chip::App(a, _)) => self.start_launch_app(a, elevate),
                Some(Chip::File(f)) => {
                    unsafe {
                        let _ = AllowSetForegroundWindow(ASFW_ANY);
                    }
                    self.hide_start();
                    self.launch_simple(&f.link, "", Origin::Start);
                }
                None => {}
            },
            Target::Tab(k) => {
                if st.sx.tab != k {
                    st.sx.tab = k;
                    st.sel = None;
                    if self.animations {
                        entrance(&mut st.tweens, st.layout.pins.len(), 0);
                    }
                    self.start_home_items();
                    self.start_invalidate();
                }
            }
            Target::Filter(k) => {
                st.sx.filter = Filter::ALL[k.min(Filter::ALL.len() - 1)];
                self.start_search();
            }
            Target::Action(k) => {
                let offered = self.start.as_ref().map(|st| self.preview_actions(st)).unwrap_or_default();
                if let Some(&a) = offered.get(k) {
                    self.styled_run_action(a);
                }
            }
            Target::Toggle(k) => match k {
                0 => {
                    self.focus_timer.toggle();
                    self.focus_changed();
                    self.start_invalidate();
                }
                1 => {
                    let dark = self.cfg.theme.tokens.dark;
                    super::super::sysset::set_dark_mode(!dark);
                }
                _ => {
                    self.toggle_awake();
                    self.start_invalidate();
                }
            },
            Target::Strip(k) => match k {
                0 => self.styled_widget(Widget::Weather),
                1 => self.styled_widget(Widget::Calendar),
                _ => self.styled_media(1),
            },
            Target::Next => self.styled_widget(Widget::Calendar),
            Target::Media(k) => self.styled_media(k),
            Target::Head(k) => {
                // A group's title opens its menu (it has nothing else to do).
                let Some(r) = self.start_target_rect(t) else { return true };
                let _ = k;
                self.start_context_menu(t, (r.left, r.bottom));
            }
            _ => return false,
        }
        true
    }

    fn styled_media(&mut self, k: usize) {
        let cmd = match k {
            0 => super::super::media::MediaCmd::Prev,
            2 => super::super::media::MediaCmd::Next,
            _ => super::super::media::MediaCmd::TogglePlay,
        };
        if let Some(m) = self.quick.backends.as_ref().and_then(|b| b.media.as_ref()) {
            m.send(cmd);
        }
        self.start_invalidate();
    }

    /// A live tile was clicked: what it shows, larger.
    fn styled_widget(&mut self, w: Widget) {
        match w {
            Widget::Weather => {
                self.hide_start();
                self.open_weather_menu();
            }
            Widget::Calendar => {
                self.hide_start();
                self.open_center();
            }
            Widget::Media => self.styled_media(1),
            Widget::System => {
                self.hide_start();
                let ours = std::env::current_exe().ok().map(|p| p.with_file_name("wex-taskmgr.exe")).filter(|p| p.exists());
                match ours {
                    Some(p) => self.launch_simple(&p.to_string_lossy(), "--page performance", Origin::Start),
                    None => self.launch_simple("taskmgr.exe", "/7 /startup", Origin::Start),
                }
            }
        }
    }

    /// Rename a folder or a group in the search box.
    fn styled_begin_rename(&mut self, r: Rename) {
        let groups = self.start_state.effective_groups(&self.catalog.apps);
        let name = match r {
            Rename::Folder((g, i)) => match groups.get(g).and_then(|gr| gr.items.get(i)) {
                Some(PinItem::Folder(f)) => f.name.clone(),
                _ => return,
            },
            Rename::Group(g) => match groups.get(g) {
                Some(gr) if g > 0 => gr.name.clone(),
                _ => return,
            },
        };
        let Some(st) = self.start.as_mut() else { return };
        st.sx.rename = Some(r);
        st.textbox.edit.set_text(&name);
        let n = name.chars().count();
        st.textbox.select_chars(0, n);
        st.caret_on = true;
        st.focused = true;
        shell::invalidate(st.hwnd);
    }

    /// The app a styled target stands for.
    pub(super) fn styled_app_of(&self, t: Target) -> Option<usize> {
        let st = self.start.as_ref()?;
        match t {
            Target::Tile(i) => match st.sx.tiles.get(i)? {
                Tile::App { app, .. } => Some(*app),
                _ => None,
            },
            Target::FolderApp(k) => match st.sx.tiles.get(st.sx.folder?)? {
                Tile::Folder { apps, .. } => apps.get(k).copied(),
                _ => None,
            },
            Target::Chip(k) => match st.sx.chips.get(k)? {
                Chip::App(a, _) => Some(*a),
                Chip::File(_) => None,
            },
            _ => None,
        }
    }

    /// What the styles add to an app's menu: its size, its group, out of
    /// its folder.
    pub(super) fn styled_app_menu(&self, t: Target, id: &str, items: &mut Vec<MenuItem>) {
        use super::super::popup::ids::*;
        let Some(st) = self.start.as_ref() else { return };
        match t {
            Target::Tile(i) => {
                let Some(Tile::App { size, slot, .. }) = st.sx.tiles.get(i) else { return };
                let mut extra = Vec::new();
                if st.layout.style == StartStyle::Mosaic {
                    let sizes = TileSize::ALL
                        .iter()
                        .enumerate()
                        .map(|(k, s)| MenuItem::action(START_SIZE_BASE + k as u32, s.name()).checked(s == size))
                        .collect();
                    extra.push(MenuItem::submenu(tr("Resize"), sizes));
                }
                let groups = self.start_state.effective_groups(&self.catalog.apps);
                let mut moves: Vec<MenuItem> = groups
                    .iter()
                    .enumerate()
                    .filter(|&(g, _)| g != slot.0)
                    .map(|(g, gr)| MenuItem::action(START_GROUP_BASE + g as u32, gr.title()))
                    .collect();
                if !moves.is_empty() {
                    moves.push(MenuItem::Separator);
                }
                moves.push(MenuItem::action(START_NEW_GROUP, tr("New group")));
                extra.push(MenuItem::submenu(tr("Move to group"), moves));
                extra.push(MenuItem::Separator);
                let at =
                    items.iter().position(|m| matches!(m, MenuItem::Action { id, .. } if *id == START_UNINSTALL)).unwrap_or(items.len());
                for (k, m) in extra.into_iter().enumerate() {
                    items.insert(at + k, m);
                }
            }
            Target::FolderApp(_) => {
                items.insert(items.len().min(4), MenuItem::action(START_TAKE_OUT, tr("Take out of folder")));
            }
            _ => {}
        }
        let _ = id;
    }

    /// The styles' own commands on an app (size, group, folder).
    pub(super) fn styled_app_command(&mut self, id: &str, cmd: u32) -> bool {
        use super::super::popup::ids::*;
        let apps = &self.catalog.apps;
        // The app's own place among the pins (not in a folder).
        let groups = self.start_state.effective_groups(apps);
        let slot =
            groups.iter().enumerate().find_map(|(g, gr)| gr.items.iter().position(|it| *it == PinItem::App(id.to_owned())).map(|i| (g, i)));
        let changed = match cmd {
            c if (START_SIZE_BASE..START_SIZE_BASE + 3).contains(&c) => {
                self.start_state.set_size(id, TileSize::ALL[(c - START_SIZE_BASE) as usize]);
                true
            }
            c if (START_GROUP_BASE..START_GROUP_BASE + 100).contains(&c) => {
                slot.is_some_and(|s| self.start_state.move_to_group(s, (c - START_GROUP_BASE) as usize, apps))
            }
            START_NEW_GROUP => match slot {
                Some(s) => {
                    let g = self.start_state.add_group("", apps);
                    self.start_state.move_to_group(s, g, &self.catalog.apps)
                }
                None => false,
            },
            START_TAKE_OUT => {
                let folder = self.start.as_ref().and_then(|st| st.sx.folder.and_then(|f| st.sx.tiles.get(f)).and_then(Tile::slot));
                let done = folder.is_some_and(|f| self.start_state.take_out(f, id, apps));
                if done {
                    if let Some(st) = self.start.as_mut() {
                        st.sx.folder = None;
                    }
                }
                done
            }
            _ => return false,
        };
        if changed {
            self.save_start_state();
            self.start_home_items();
        }
        self.start_invalidate();
        true
    }

    /// The menu of a folder, a live tile or a group's title.
    pub(super) fn styled_home_menu(&mut self, t: Target, at: (i32, i32)) -> bool {
        use super::super::popup::ids::*;
        let Some(st) = self.start.as_ref() else { return false };
        let (menu, items) = match t {
            Target::Tile(i) => match st.sx.tiles.get(i) {
                Some(Tile::Folder { slot, .. }) => (
                    HomeMenu::Folder(*slot),
                    vec![
                        MenuItem::action(START_OPEN, tr("&Open")),
                        MenuItem::action(START_RENAME, tr("&Rename")),
                        MenuItem::Separator,
                        MenuItem::action(START_UNPIN_FOLDER, tr("Unpin from &Start")),
                    ],
                ),
                Some(Tile::Widget(w)) => (HomeMenu::Widget(*w), vec![MenuItem::action(START_HIDE_TILE, tr("&Hide this tile"))]),
                _ => return false,
            },
            Target::Head(k) => match st.sx.heads.get(k).map(|h| h.2) {
                Some(None) => {
                    let shown = self.start_state.tiles();
                    let items = Widget::ALL
                        .iter()
                        .enumerate()
                        .map(|(n, w)| MenuItem::action(START_TILE_BASE + n as u32, w.name()).checked(shown.contains(w)))
                        .collect();
                    (HomeMenu::Group(None), items)
                }
                Some(Some(g)) => {
                    let mut items = vec![MenuItem::action(START_NEW_GROUP, tr("&New group"))];
                    if g > 0 {
                        items.push(MenuItem::action(START_RENAME, tr("&Rename group")));
                        items.push(MenuItem::action(START_REMOVE_GROUP, tr("Remo&ve group")));
                    }
                    (HomeMenu::Group(Some(g)), items)
                }
                None => return false,
            },
            Target::Tab(g) => {
                let mut items = vec![MenuItem::action(START_NEW_GROUP, tr("&New group"))];
                if g > 0 {
                    items.push(MenuItem::action(START_RENAME, tr("&Rename group")));
                    items.push(MenuItem::action(START_REMOVE_GROUP, tr("Remo&ve group")));
                }
                (HomeMenu::Group(Some(g)), items)
            }
            _ => return false,
        };
        self.show_menu(Purpose::StartHome(menu), items, at, AnchorKind::AtPoint);
        true
    }

    /// A command from a folder's, a live tile's or a group's menu.
    pub fn start_home_command(&mut self, menu: HomeMenu, cmd: u32) {
        use super::super::popup::ids::*;
        let apps = &self.catalog.apps;
        let changed = match (menu, cmd) {
            (HomeMenu::Folder(slot), START_OPEN) => {
                let i = self.start.as_ref().and_then(|st| st.sx.tiles.iter().position(|t| t.slot() == Some(slot)));
                if let Some(i) = i {
                    self.styled_activate(Target::Tile(i), false);
                }
                false
            }
            (HomeMenu::Folder(slot), START_RENAME) => {
                self.styled_begin_rename(Rename::Folder(slot));
                false
            }
            (HomeMenu::Folder((g, i)), START_UNPIN_FOLDER) => {
                let ids: Vec<String> = match self.start_state.effective_groups(apps).get(g).and_then(|gr| gr.items.get(i)) {
                    Some(PinItem::Folder(f)) => f.apps.clone(),
                    _ => Vec::new(),
                };
                let mut any = false;
                for id in ids {
                    any |= self.start_state.unpin(&id, &self.catalog.apps);
                }
                any
            }
            (HomeMenu::Widget(w), START_HIDE_TILE) => {
                self.start_state.show_tile(w, false);
                true
            }
            (HomeMenu::Group(None), c) if (START_TILE_BASE..START_TILE_BASE + Widget::ALL.len() as u32).contains(&c) => {
                let w = Widget::ALL[(c - START_TILE_BASE) as usize];
                let on = self.start_state.tiles().contains(&w);
                self.start_state.show_tile(w, !on);
                true
            }
            (HomeMenu::Group(_), START_NEW_GROUP) => {
                let g = self.start_state.add_group("", apps);
                if let Some(st) = self.start.as_mut() {
                    if st.layout.style != StartStyle::Mosaic {
                        st.sx.tab = g;
                    }
                }
                self.save_start_state();
                self.start_home_items();
                self.styled_begin_rename(Rename::Group(g));
                false
            }
            (HomeMenu::Group(Some(g)), START_RENAME) => {
                self.styled_begin_rename(Rename::Group(g));
                false
            }
            (HomeMenu::Group(Some(g)), START_REMOVE_GROUP) => {
                let done = self.start_state.remove_group(g, apps);
                if let Some(st) = self.start.as_mut() {
                    st.sx.tab = 0;
                }
                done
            }
            _ => false,
        };
        if changed {
            self.save_start_state();
            self.start_home_items();
        }
        self.start_invalidate();
    }

    /// Where a pin dragged to `pt` would land.
    fn drop_at(&self, pt: Point) -> Option<DropAt> {
        let st = self.start.as_ref()?;
        let d = st.sx.drag?;
        match self.styled_target(pt)? {
            Target::Tile(j) if j != d.from => {
                st.sx.tiles.get(j)?.slot()?;
                let r = Self::tile_box(st, j)?;
                Some(DropAt::Tile(j, ss::drop_zone(r, pt)))
            }
            Target::Tab(k) if k != st.sx.tab => Some(DropAt::Group(k)),
            Target::Head(k) => {
                let g = st.sx.heads.get(k)?.2?;
                (Some(g) != st.sx.tiles.get(d.from)?.slot().map(|s| s.0)).then_some(DropAt::Group(g))
            }
            _ => None,
        }
    }

    /// A press on a pin may start dragging it.
    pub(super) fn styled_press(&mut self, target: Option<Target>, pt: Point) {
        let Some(st) = self.start.as_mut() else { return };
        st.sx.drag = match target {
            Some(Target::Tile(i)) if st.view == View::Home && st.sx.tiles.get(i).and_then(Tile::slot).is_some() => {
                Some(Drag { from: i, start: pt, at: pt, live: false })
            }
            _ => None,
        };
    }

    /// The pointer moved with a pin held. True: it is a drag (no hover).
    pub(super) fn styled_drag_move(&mut self, pt: Point) -> bool {
        let Some(st) = self.start.as_mut() else { return false };
        let Some(d) = st.sx.drag.as_mut() else { return false };
        d.at = pt;
        if !d.live && ((pt.x - d.start.x).abs() > 6.0 || (pt.y - d.start.y).abs() > 6.0) {
            d.live = true;
        }
        if d.live {
            st.hover = None;
            shell::invalidate(st.hwnd);
        }
        d.live
    }

    /// The pin was let go. True: it was dragged (and dropped), not clicked.
    pub(super) fn styled_release(&mut self, pt: Point) -> bool {
        let target = self.drop_at(pt);
        let Some(st) = self.start.as_mut() else { return false };
        let Some(d) = st.sx.drag.take() else { return false };
        if !d.live {
            return false;
        }
        shell::invalidate(st.hwnd);
        let Some(from) = st.sx.tiles.get(d.from).and_then(Tile::slot) else { return true };
        let to = |j: usize| st.sx.tiles.get(j).and_then(Tile::slot);
        let apps = &self.catalog.apps;
        let changed = match target {
            Some(DropAt::Tile(j, how)) => to(j).is_some_and(|s| self.start_state.drop_pin(from, s, how, apps)),
            Some(DropAt::Group(g)) => self.start_state.move_to_group(from, g, apps),
            None => false,
        };
        if changed {
            log::info("start: moved a pin");
            self.save_start_state();
            self.start_home_items();
        }
        true
    }

    /// The wheel over a styled Start. True when it scrolled something.
    pub(super) fn styled_wheel(&mut self, delta: f32) -> bool {
        let Some(st) = self.start.as_mut() else { return false };
        if st.view != View::Home || st.layout.style != StartStyle::Mosaic {
            return false;
        }
        let max = (st.sx.content_h - st.layout.tiles.h).max(0.0);
        st.sx.tile_scroll = (st.sx.tile_scroll - delta * 3.0 * 40.0).clamp(0.0, max);
        st.hover = None;
        shell::invalidate(st.hwnd);
        true
    }

    /// Does the styled Start show a live tile or card of this kind?
    pub fn start_shows_live(&self, w: Widget) -> bool {
        let Some(st) = self.start.as_ref().filter(|s| s.visible) else { return false };
        if !self.cfg.start.live_tiles || st.layout.style == StartStyle::Classic {
            return false;
        }
        match st.layout.style {
            StartStyle::Mosaic => st.sx.tiles.contains(&Tile::Widget(w)),
            StartStyle::Spotlight => matches!(w, Widget::Weather | Widget::Calendar | Widget::Media),
            _ => matches!(w, Widget::Calendar | Widget::Media),
        }
    }

    /// Start's UI Automation nodes of the styled home view.
    pub(super) fn styled_a11y_home(&self, t: &mut wex_core::a11y::Tree, focus: u32) {
        use wex_core::a11y::{id, Node, Role};
        let Some(st) = self.start.as_ref() else { return };
        let to_px = |r: Rect| super::super::a11y::to_px(st.rect, st.surface.scale(), r);
        let targets = Self::home_targets(st);
        let sel = st.sel.and_then(|s| targets.get(s)).map(|t| t.0);
        let apps = &self.catalog.apps;
        let app = |a: usize| apps.get(a).map(|x| x.name.clone()).unwrap_or_default();
        for (k, r) in st.sx.tab_rects.iter().enumerate().filter(|(_, r)| r.w > 0.0) {
            let name = st.sx.groups.get(k).cloned().unwrap_or_default();
            t.add(0, Node::item(id(ax::TAB, k), Role::ListItem, name, to_px(*r)).with_selected(k == st.sx.tab));
        }
        for (target, r) in targets {
            let name = match target {
                Target::Tile(i) => match &st.sx.tiles[i] {
                    Tile::App { app: a, .. } => app(*a),
                    Tile::Folder { name, apps: a, .. } => tr_fmt("{name} (folder, {n} apps)", &[("name", name), ("n", &a.len())]),
                    Tile::Widget(w) => w.name().to_owned(),
                },
                Target::Chip(k) => match &st.sx.chips[k] {
                    Chip::App(a, why) => format!("{} ({why})", app(*a)),
                    Chip::File(f) => f.name.clone(),
                },
                Target::Recent(k) => st.recent[k].name.clone(),
                Target::Strip(k) => [tr("Weather"), tr("Next"), tr("Now playing")][k.min(2)].to_owned(),
                Target::Next => tr("Next").to_owned(),
                Target::Toggle(k) => [tr("Focus"), tr("Dark mode"), tr("Keep awake")][k.min(2)].to_owned(),
                _ => continue,
            };
            let nid = Self::styled_node(target);
            let node = match target {
                Target::Toggle(_) | Target::Strip(_) | Target::Next => Node::button(nid, name, to_px(r)),
                _ => Node::item(nid, Role::ListItem, name, to_px(r)).with_selected(sel == Some(target)),
            };
            t.add(0, node.with_focus(focus == nid));
        }
        if let Some((f, fv)) = Self::folder_view(st) {
            if let Tile::Folder { apps: a, name, .. } = &st.sx.tiles[f] {
                let g = t.add(0, Node::new(id(ax::SECTION, 3), Role::List, name.clone(), to_px(fv.card)));
                for (k, (&x, r)) in a.iter().zip(&fv.cells).enumerate() {
                    t.add(g, Node::item(id(ax::FOLDER_APP, k), Role::ListItem, app(x), to_px(*r)));
                }
            }
        }
    }

    /// The filters and actions of styled search, for screen readers.
    pub(super) fn styled_a11y_search(&self, t: &mut wex_core::a11y::Tree) {
        use wex_core::a11y::{id, Node, Role};
        let Some(st) = self.start.as_ref() else { return };
        let to_px = |r: Rect| super::super::a11y::to_px(st.rect, st.surface.scale(), r);
        for (k, r) in st.sx.filter_rects.iter().enumerate().filter(|(_, r)| r.w > 0.0) {
            let f = Filter::ALL[k];
            t.add(0, Node::item(id(ax::FILTER, k), Role::ListItem, f.name(), to_px(*r)).with_selected(f == st.sx.filter));
        }
        if Self::preview_shows(st) {
            let acts = self.preview_actions(st);
            for (k, (a, r)) in acts.iter().zip(action_boxes(st.layout.style, st.layout.preview, acts.len())).enumerate() {
                t.add(0, Node::button(id(ax::ACTION, k), format!("{} ({})", a.label(), a.keys()), to_px(r)));
            }
        }
    }

    /// How each app on screen is drawn.
    fn styled_marks(&mut self, wanted: Vec<usize>) -> HashMap<usize, (mat::Mark, String)> {
        let gfx = self.gfx.clone();
        let symbols_on = self.cfg.theme.app_icons == wex_core::config::AppIcons::Symbols;
        wanted
            .into_iter()
            .filter_map(|i| {
                let a = self.catalog.apps.get(i)?.clone();
                let target = a.target.clone().unwrap_or_else(|| a.id.clone());
                let symbol = symbols_on && symbols::for_app(&a.name, &target).is_some();
                let picture = if symbol { None } else { self.catalog.bitmap(&gfx, &a.id) };
                Some((i, (mat::mark(symbols_on, &a.name, &target, picture), a.name.to_lowercase())))
            })
            .collect()
    }

    fn styled_live(&mut self, l: &StartLayout, tiles: &[Tile]) -> Live {
        let time = super::super::taskbar::time_text(windows::Win32::Globalization::TIME_NOSECONDS);
        let h12 = time.contains("AM") || time.contains("PM") || time.contains("am") || time.contains("pm");
        let shows = |w: Widget| match l.style {
            StartStyle::Mosaic => tiles.contains(&Tile::Widget(w)),
            StartStyle::Spotlight => !l.strip.is_empty(),
            _ => l.media.w > 0.0,
        };
        let now = unix_now() as i64;
        let next = self.wdata.agenda.iter().find(|e| e.end > now).map(|e| {
            let when =
                if e.all_day { tr("All day").to_owned() } else { super::super::board::hm(super::super::wdata::utc_to_local(e.start), h12) };
            (e.summary.clone(), when)
        });
        let media = if shows(Widget::Media) { self.island_view().media } else { None };
        let m = &self.wdata.meters;
        let tail = |s: &wex_core::meters::Series| -> Vec<f32> {
            let v: Vec<f32> = s.values().collect();
            v[v.len().saturating_sub(30)..].to_vec()
        };
        Live {
            weather: self
                .weather
                .forecast
                .as_ref()
                .filter(|_| self.cfg.weather.enabled)
                .map(|f| (f.degrees(), f.word().to_owned(), f.outlook(), f.symbol(), f.range())),
            weekday: mat::date_as("dddd"),
            day: mat::date_as("d"),
            month: mat::date_as("MMMM"),
            date: mat::weekday_date(),
            time,
            next,
            media,
            cpu: m.cpu.last(),
            mem: m.mem.last(),
            cpu_line: tail(&m.cpu),
            mem_line: tail(&m.mem),
            focus_label: self.focus_timer.label(),
            focus_running: self.focus_timer.running(),
            dark: self.cfg.theme.tokens.dark,
            awake: self.awake_on(),
            greeting: wex_core::start::greeting(mat::local_hour()),
            name: first_name(),
        }
    }

    pub(super) fn paint_styled(&mut self) {
        let t0 = Instant::now();
        let Some(st) = self.start.as_ref() else { return };
        shell::validate_paint(st.hwnd);
        let view = st.view;
        // The apps on screen.
        let mut wanted: Vec<usize> = Vec::new();
        if view == View::Home {
            for tile in &st.sx.tiles {
                match tile {
                    Tile::App { app, .. } => wanted.push(*app),
                    Tile::Folder { apps, .. } => wanted.extend(apps.iter().take(4)),
                    Tile::Widget(_) => {}
                }
            }
            wanted.extend(st.sx.chips.iter().filter_map(|c| if let Chip::App(a, _) = c { Some(*a) } else { None }));
        } else {
            let lr = self.start_list_rect();
            for (i, row) in st.rows.iter().enumerate() {
                let Some(&(top, h)) = st.list.rows.get(i) else { break };
                if top + h < st.scroll || top > st.scroll + lr.h {
                    continue;
                }
                if let Row::Item(Found::App(a)) = row {
                    wanted.push(*a);
                }
            }
            if let Some(Some(Row::Item(Found::App(a)))) = Self::preview_row(st).map(|i| st.rows.get(i)) {
                wanted.push(*a);
            }
        }
        if let Some((f, _)) = Self::folder_view(st) {
            if let Tile::Folder { apps, .. } = &st.sx.tiles[f] {
                wanted.extend(apps);
            }
        }
        let l = st.layout.clone();
        let tiles = st.sx.tiles.clone();
        let acts = self.preview_actions(st);
        let drop = st.sx.drag.filter(|d| d.live).and_then(|d| self.drop_at(d.at));
        let marks = self.styled_marks(wanted);
        let live = self.styled_live(&l, &tiles);
        let gfx = self.gfx.clone();
        let account = super::super::account::get();
        let user = user_name();
        let animations = self.animations;
        let now_unix = unix_now();
        let icon_dips = {
            let s = self.start.as_ref().map(|s| s.surface.scale()).unwrap_or(1.0).max(0.01);
            (self.catalog.icon_px as f32 / s).round()
        };
        let apps = &self.catalog.apps;
        let theme = &self.cfg.theme;
        let Some(st) = self.start.as_mut() else { return };
        if st.picture.is_none() {
            if let Some(img) = account.and_then(|a| a.picture.as_ref()) {
                st.picture = gfx.bitmap_from_pixels(img).ok();
            }
        }
        // The preview of the chosen result.
        let preview = if Self::preview_shows(st) {
            Self::preview_row(st).and_then(|i| match st.rows.get(i) {
                Some(Row::Item(f)) => Some(f.clone()),
                _ => None,
            })
        } else {
            None
        }
        .map(|f| {
            let kind = kind_of(&f, &st.file_hits);
            let (name, detail, icon) = match &f {
                Found::App(a) => {
                    let app = apps.get(*a);
                    let detail = match app {
                        Some(x) if x.packaged => tr("App from the Store").to_owned(),
                        Some(x) => x.target.clone().unwrap_or_default(),
                        None => String::new(),
                    };
                    (app.map(|x| x.name.clone()).unwrap_or_default(), detail, symbols::APPS)
                }
                Found::Setting(k) => (SETTINGS_PAGES[*k].name.to_owned(), tr("Settings page").to_owned(), symbols::SETTINGS),
                Found::Run(q) => (tr_fmt("Run \u{201C}{q}\u{201D}", &[("q", q)]), tr("Command").to_owned(), symbols::TERMINAL),
                Found::File(k) => {
                    let hit = st.file_hits.get(*k);
                    let name = hit.map(|h| h.name().to_owned()).unwrap_or_default();
                    let icon = if kind == ResultKind::Folder { symbols::FOLDER } else { file_symbol(&name) };
                    (name, hit.map(|h| h.folder().to_owned()).unwrap_or_default(), icon)
                }
            };
            let mark = if let Found::App(a) = f { marks.get(&a).cloned() } else { None };
            Preview { kind, name, detail, mark, icon, actions: acts.clone() }
        });

        // Hover lifts and presses squeeze, as in Classic.
        let now = mat::now();
        let (secs, ease, out) = mat::hover_motion(animations);
        if st.shown_hover != st.hover {
            if let Some(k) = st.shown_hover.and_then(Target::key) {
                st.tweens.toward(LIFT + k, now, 1.0, 0.0, secs, out);
            }
            if let Some(k) = st.hover.and_then(Target::key) {
                st.tweens.toward(LIFT + k, now, 0.0, 1.0, secs, ease);
            }
            st.shown_hover = st.hover;
        }
        if st.shown_pressed != st.pressed {
            if let Some(k) = st.shown_pressed.and_then(Target::key) {
                st.tweens.toward(PRESS + k, now, 1.0, 0.0, secs, ease);
            }
            if let Some(k) = st.pressed.and_then(Target::key) {
                st.tweens.toward(PRESS + k, now, 0.0, 1.0, secs * 0.6, out);
            }
            st.shown_pressed = st.pressed;
        }
        let home = if view == View::Home { Self::home_targets(st) } else { Vec::new() };
        let sel_target = st.sel.and_then(|s| home.get(s).map(|t| t.0));
        let folder = Self::folder_view(st);
        let header = Self::header_box(st);
        let picture = st.picture.clone();
        let (focused, caret_on, scroll, confirm) = (st.focused, st.caret_on, st.scroll, st.confirm_restart);
        let rows = st.rows.clone();
        let list = st.list.clone();
        let file_hits = if view == View::Search { st.file_hits.clone() } else { Vec::new() };
        let content_h = st.sx.content_h;
        let recent = st.recent.clone();
        let query = st.textbox.edit.text().trim().to_owned();
        let sx_chips = st.sx.chips.clone();
        let sx_heads = st.sx.heads.clone();
        let (tab, tab_rects, groups) = (st.sx.tab, st.sx.tab_rects.clone(), st.sx.groups.clone());
        let (filter, filter_rects) = (st.sx.filter, st.sx.filter_rects.clone());
        let (tile_scroll, rename, drag) = (st.sx.tile_scroll, st.sx.rename, st.sx.drag.filter(|d| d.live));
        let tile_rects: Vec<Rect> = (0..tiles.len()).filter_map(|i| Self::tile_box(st, i)).collect();
        let head_rects: Vec<Rect> = (0..sx_heads.len()).filter_map(|k| Self::head_box(st, k)).collect();
        let list_rect = if view == View::Search { l.results_list } else { l.apps_list };
        let catalog_ready = !apps.is_empty();
        let hover = st.hover;
        let sel_row = if view == View::Home { None } else { st.sel };
        let keyboard = st.keyboard;
        let tweens = &st.tweens;
        let tb = &mut st.textbox;
        let c = Ctx {
            t: &theme.tokens,
            family: theme.font_family.as_str(),
            fs: theme.font_size,
            l: &l,
            view,
            hover,
            sel_target,
            sel_row,
            keyboard,
            tweens,
            now,
            marks: &marks,
            apps,
            icon_dips,
            live: &live,
            now_unix,
        };

        let result = st.surface.draw(|p| {
            let t = c.t;
            let m = &t.m;
            let view_in = c.get(VIEW, 1.0);
            // The glass, its glows and rim stay put while Start is open:
            // drawn once, then copied (the glows cost most of a frame on a
            // machine without a GPU).
            let key = format!(
                "start|{:?}|{:?}|{:?}|{:?}|{:?}|{:?}|{}|{}|{}",
                l.style,
                (l.width, l.height),
                l.now,
                l.footer,
                t.flyout,
                (t.accent, t.tints[4].fill),
                t.dark,
                t.high_contrast,
                l.full
            );
            p.cached_layer(&key, Rect::new(0.0, 0.0, l.width, l.height), |p| background(&c, p));

            // The search box (a rename field while renaming).
            let sr = l.search;
            let big = l.style == StartStyle::Spotlight;
            let radius = if big { sr.h / 2.0 } else { wex_core::design::shape::CONTROL + 4.0 };
            p.fill_round(sr, radius, if focused { t.control_hover } else { t.control });
            if c.lift(Target::Search) > 0.0 {
                p.fill_round(sr, radius, t.subtle_hover.with_alpha(t.subtle_hover.a * c.lift(Target::Search)));
            }
            p.stroke_round(sr.inset(0.5, 0.5), radius - 0.5, if focused { t.accent.with_alpha(0.8) } else { t.control_stroke }, 1.0);
            let icon = if rename.is_some() { symbols::EDIT } else { symbols::SEARCH };
            let isz = if big { 24.0 } else { 20.0 };
            p.text(&icon.to_string(), Rect::new(sr.x + 10.0, sr.y, isz + 16.0, sr.h), &mat::sym(isz), m.on_surface_variant);
            let text_right = if big && view == View::Search { l.filters.x - 8.0 } else { sr.right() - 14.0 };
            let tx = sr.x + isz + 30.0;
            tb.paint_text(p, Rect::new(tx, sr.y, (text_right - tx).max(0.0), sr.h), theme, focused, caret_on);
            if let Some(r) = rename {
                let hint = match r {
                    Rename::Folder(_) => tr("Name this folder, then press Enter"),
                    Rename::Group(_) => tr("Name this group, then press Enter"),
                };
                let hr = Rect::new(sr.x, sr.bottom() + 2.0, sr.w, 16.0);
                p.text(hint, hr, &c.text(wex_core::design::ty::CAPTION, Weight::Normal).align(Align::Trailing), t.text_accent);
            }

            // "All apps" or "Back" beside the search or over the grid.
            if view != View::Search && header.w > 0.0 {
                let hb = mat::scaled(header, 1.0 - 0.05 * c.squeeze(Target::HeaderButton));
                let lf = c.lift(Target::HeaderButton);
                let home = view == View::Home;
                c.card(p, hb, hb.h / 2.0, if home { Some(t.accent) } else { None }, lf);
                let (label, icon) = if home { (tr("All apps"), symbols::APPS) } else { (tr("Back"), symbols::CHEVRON_LEFT) };
                let st = c.text(c.fs - 1.0, Weight::Medium);
                let w = p.gfx.measure(label, &st).0 + 24.0;
                let x = hb.x + (hb.w - w) / 2.0;
                p.text(&icon.to_string(), Rect::new(x, hb.y, 18.0, hb.h), &mat::sym(17.0), m.on_surface);
                p.text(label, Rect::new(x + 24.0, hb.y, w, hb.h), &st, m.on_surface);
            }

            let vdy = (1.0 - view_in) * 16.0;
            match view {
                View::Home => {
                    if l.style == StartStyle::Deck || l.now.w > 0.0 {
                        now_pane(&c, p);
                    }
                    chips(&c, p, &sx_chips);
                    tabs(&c, p, &groups, &tab_rects, tab, drop);
                    recent_cards(&c, p, &recent);
                    strip(&c, p);
                    if l.style == StartStyle::Mosaic {
                        p.push_clip(l.tiles);
                        for (k, (head, r)) in sx_heads.iter().zip(&head_rects).enumerate() {
                            if r.bottom() < l.tiles.y || r.y > l.tiles.bottom() {
                                continue;
                            }
                            let lit = c.hover == Some(Target::Head(k)) || drop == head.2.map(DropAt::Group);
                            let st = c.text(c.fs, Weight::SemiBold);
                            let color = if lit { t.text_accent } else { m.on_surface };
                            p.text(&head.0, Rect::new(r.x + 2.0, r.y, r.w, r.h - 6.0), &st, color.with_alpha(view_in));
                        }
                    }
                    if tiles.is_empty() {
                        let msg = if catalog_ready { tr("Pin apps from All apps or search results.") } else { tr("Finding your apps…") };
                        let area = if l.style == StartStyle::Mosaic { l.tiles } else { l.pins.first().copied().unwrap_or(l.tiles) };
                        p.text(
                            msg,
                            Rect::new(area.x, area.y + 8.0, l.width - 2.0 * PAD, 40.0),
                            &c.text(c.fs, Weight::Normal),
                            m.on_surface_variant,
                        );
                    }
                    for (i, (tile, r)) in tiles.iter().zip(&tile_rects).enumerate() {
                        if l.style == StartStyle::Mosaic && (r.bottom() < l.tiles.y || r.y > l.tiles.bottom()) {
                            continue;
                        }
                        if drag.is_some_and(|d| d.from == i) {
                            // The dragged pin leaves a soft outline where it was.
                            p.stroke_round(r.inset(1.0, 1.0), wex_core::design::shape::CARD, t.stroke, 1.0);
                            continue;
                        }
                        let pop = c.get(POP + i as u32, 1.0);
                        if pop <= 0.001 {
                            continue;
                        }
                        let r = Rect::new(r.x, r.y + vdy, r.w, r.h);
                        let k = pop * (1.0 + 0.02 * c.lift(Target::Tile(i)) - 0.05 * c.squeeze(Target::Tile(i)));
                        paint_tile(&c, p, i, tile, mat::scaled(r, k), pop.min(1.0) * view_in);
                        match drop {
                            Some(DropAt::Tile(j, how)) if j == i => drop_mark(&c, p, r, how),
                            _ => {}
                        }
                    }
                    if l.style == StartStyle::Mosaic {
                        p.pop_clip();
                        scroll_bar(&c, p, l.tiles, tile_scroll, content_h);
                    }
                }
                View::AllApps | View::Search => {
                    if view == View::AllApps {
                        if l.style == StartStyle::Deck {
                            now_pane(&c, p);
                        }
                        let h = Rect::new(list_rect.x + 8.0, list_rect.y - 30.0, 200.0, 24.0);
                        if l.style != StartStyle::Mosaic {
                            p.text(tr("All apps"), h, &c.text(c.fs, Weight::SemiBold), m.on_surface.with_alpha(view_in));
                        }
                    } else {
                        filters(&c, p, &filter_rects, filter);
                        if let Some(pv) = &preview {
                            preview_pane(&c, p, pv);
                        }
                    }
                    result_rows(&c, p, &rows, &list, &file_hits, list_rect, scroll, vdy, view_in, &query);
                }
            }

            footer(&c, p, &user, account.map(|a| a.subtitle.as_str()), picture.as_ref(), confirm);

            if let Some((f, fv)) = &folder {
                if let Some(Tile::Folder { name, apps: fa, .. }) = tiles.get(*f) {
                    let title = if matches!(rename, Some(Rename::Folder(_))) { query.as_str() } else { name.as_str() };
                    folder_overlay(&c, p, fv, title, fa);
                }
            }
            if let Some(d) = drag {
                if let (Some(tile), Some(r)) = (tiles.get(d.from), tile_rects.get(d.from)) {
                    let r = Rect::new(r.x + d.at.x - d.start.x, r.y + d.at.y - d.start.y, r.w, r.h);
                    mat::shadow(p, r, wex_core::design::shape::CARD, t.dark, 1.0);
                    paint_tile(&c, p, d.from, tile, mat::scaled(r, 1.04), 0.92);
                }
            }
        });
        let moving = st.tweens.running(now);
        let hwnd = st.hwnd;
        if let Err(e) = result {
            self.render_failed("start", &e);
        } else {
            self.record_paint(t0);
            if moving {
                shell::invalidate(hwnd);
            }
        }
    }
}

// ---------------------------------------------------------------- painting

/// The surface: glass, with two soft washes of colour behind it all.
fn background(c: &Ctx, p: &mut Painter) {
    let t = c.t;
    let l = c.l;
    let bounds = Rect::new(0.0, 0.0, l.width, l.height);
    let big = if l.full { 0.0 } else { wex_core::design::shape::SURFACE };
    let tint = if p.backdrop(bounds, big) { t.flyout } else { t.solid(t.flyout) };
    p.fill_round(bounds, big, tint);
    if !t.high_contrast {
        let a = if t.dark { 0.20 } else { 0.12 };
        p.fill_glow(l.width * 0.12, l.height * 0.08, l.width * 0.55, l.height * 0.45, t.accent.with_alpha(a));
        p.fill_glow(l.width * 0.92, l.height * 0.86, l.width * 0.5, l.height * 0.4, t.tints[4].fill.with_alpha(a * 0.8));
    }
    if l.style == StartStyle::Deck && l.now.w > 0.0 {
        // The Now pane: a deeper layer of glass at the left.
        let r = l.now;
        p.fill_rect(Rect::new(r.x, r.y, r.w, r.h), t.group);
        p.line(r.right() - 0.5, r.y + 16.0, r.right() - 0.5, r.bottom() - 8.0, t.divider, 1.0);
    }
    p.line(l.footer.x + 16.0, l.footer.y + 0.5, l.footer.right() - 16.0, l.footer.y + 0.5, t.divider, 1.0);
    if !l.full {
        p.stroke_round_gradient(bounds.inset(0.5, 0.5), big - 0.5, t.rim, t.stroke, 1.0);
    }
}

/// A pin, a folder or a live tile in its box.
fn paint_tile(c: &Ctx, p: &mut Painter, i: usize, tile: &Tile, r: Rect, a: f32) {
    let t = c.t;
    let m = &t.m;
    let target = Target::Tile(i);
    let lf = c.lift(target);
    let radius = wex_core::design::shape::CARD;
    let grid = c.l.style != StartStyle::Mosaic;
    match tile {
        Tile::App { app, size, .. } => {
            let name = c.app_name(*app);
            let key = c.marks.get(app).map(|m| m.1.as_str()).unwrap_or("");
            if grid {
                // Spotlight and Deck: an icon over its name, the cell lit on hover.
                if lf > 0.01 || c.chosen(target) {
                    p.fill_round(
                        r.inset(4.0, 2.0),
                        radius,
                        t.subtle_hover.with_alpha(t.subtle_hover.a * (lf + if c.chosen(target) { 0.8 } else { 0.0 })),
                    );
                }
                let plate = centred(Rect::new(r.x, r.y + 8.0, r.w, 44.0), 44.0, 0.0);
                c.app_plate(p, mat::scaled(plate, 1.0 + 0.05 * lf), *app, a);
                let label = c.text(c.fs - 1.5, Weight::Normal).align(Align::Center);
                p.text(name, Rect::new(r.x + 4.0, r.y + 58.0, r.w - 8.0, 20.0), &label, m.on_surface.with_alpha(a));
                if c.chosen(target) {
                    c.ring(p, r.inset(4.0, 2.0), radius);
                }
                return;
            }
            let tint = mat::tint_of(t, key).fill;
            c.card(p, r, radius, Some(tint), lf);
            match size {
                TileSize::Small => {
                    let s = if r.h >= 80.0 { 40.0 } else { 34.0 };
                    let named = r.h >= 76.0;
                    let plate = centred(r, s, if named { 9.0 } else { 0.0 });
                    c.app_plate(p, plate, *app, a);
                    if named {
                        let label = c.text(wex_core::design::ty::CAPTION, Weight::Normal).align(Align::Center);
                        p.text(name, Rect::new(r.x + 4.0, r.bottom() - 22.0, r.w - 8.0, 16.0), &label, m.on_surface.with_alpha(a));
                    }
                }
                TileSize::Wide => {
                    let s = 44.0;
                    let plate = Rect::new((r.x + 14.0).round(), (r.y + (r.h - s) / 2.0).round(), s, s);
                    c.app_plate(p, plate, *app, a);
                    let tx = plate.right() + 12.0;
                    let st = c.text(c.fs, Weight::SemiBold).wrapped();
                    p.text(name, Rect::new(tx, r.y + 8.0, r.right() - tx - 10.0, r.h - 16.0), &st, m.on_surface.with_alpha(a));
                }
                TileSize::Large => {
                    let s = 48.0;
                    let plate = Rect::new((r.x + 16.0).round(), (r.y + 16.0).round(), s, s);
                    c.app_plate(p, plate, *app, a);
                    let st = c.text(wex_core::design::ty::BODY_LARGE, Weight::SemiBold).wrapped();
                    p.text(name, Rect::new(r.x + 16.0, r.bottom() - 58.0, r.w - 32.0, 44.0), &st, m.on_surface.with_alpha(a));
                }
            }
        }
        Tile::Folder { name, apps, .. } => {
            if grid {
                if lf > 0.01 || c.chosen(target) {
                    p.fill_round(
                        r.inset(4.0, 2.0),
                        radius,
                        t.subtle_hover.with_alpha(t.subtle_hover.a * (lf + if c.chosen(target) { 0.8 } else { 0.0 })),
                    );
                }
                let box_ = centred(Rect::new(r.x, r.y + 8.0, r.w, 44.0), 44.0, 0.0);
                folder_face(c, p, box_, apps, a);
                let label = c.text(c.fs - 1.5, Weight::Normal).align(Align::Center);
                p.text(name, Rect::new(r.x + 4.0, r.y + 58.0, r.w - 8.0, 20.0), &label, m.on_surface.with_alpha(a));
            } else {
                c.card(p, r, radius, None, lf);
                let named = r.h >= 76.0;
                let s = if named { (r.h * 0.56).round() } else { (r.h * 0.7).round() };
                folder_face(c, p, centred(r, s, if named { 9.0 } else { 0.0 }), apps, a);
                if named {
                    let label = c.text(wex_core::design::ty::CAPTION, Weight::Normal).align(Align::Center);
                    p.text(name, Rect::new(r.x + 4.0, r.bottom() - 22.0, r.w - 8.0, 16.0), &label, m.on_surface.with_alpha(a));
                }
            }
        }
        Tile::Widget(w) => widget(c, p, *w, r, lf, a),
    }
    if c.chosen(target) {
        c.ring(p, r, radius);
    }
}

/// A folder's face: up to four of its apps, two by two, on one plate.
fn folder_face(c: &Ctx, p: &mut Painter, r: Rect, apps: &[usize], a: f32) {
    let t = c.t;
    p.fill_round(r, (r.h * 0.28).round(), t.group_hover.with_alpha(t.group_hover.a * a));
    let gap = (r.w * 0.08).round().max(2.0);
    let cell = ((r.w - 3.0 * gap) / 2.0).floor();
    for (k, &app) in apps.iter().take(4).enumerate() {
        let x = r.x + gap + (k % 2) as f32 * (cell + gap);
        let y = r.y + gap + (k / 2) as f32 * (cell + gap);
        if let Some((mark, key)) = c.marks.get(&app) {
            // Small icons: the plate is the icon itself.
            match mark {
                mat::Mark::Picture(b) => p.icon(b, Rect::new(x.round(), y.round(), cell, cell), a),
                _ => c.plate(p, Rect::new(x.round(), y.round(), cell, cell), key, mark, a),
            }
        }
    }
}

/// A live tile.
fn widget(c: &Ctx, p: &mut Painter, w: Widget, r: Rect, lf: f32, a: f32) {
    let t = c.t;
    let m = &t.m;
    let lv = c.live;
    let radius = wex_core::design::shape::CARD;
    let on = m.on_surface.with_alpha(a);
    let quiet = m.on_surface_variant.with_alpha(a);
    let small = c.text(wex_core::design::ty::CAPTION, Weight::Normal);
    match w {
        Widget::Weather => {
            c.card(p, r, radius, Some(t.warm), lf);
            let inner = r.inset(16.0, 14.0);
            match &lv.weather {
                Some((deg, word, outlook, sym, range)) => {
                    p.text(
                        &sym.to_string(),
                        Rect::new(inner.right() - 40.0, inner.y, 40.0, 40.0),
                        &mat::sym_filled(34.0),
                        t.warm.with_alpha(a),
                    );
                    let big = TextStyle::new(c.family, 40.0).weight(Weight::SemiBold);
                    p.big_text(deg, Rect::new(inner.x, inner.y, inner.w - 44.0, 48.0), &big, on);
                    p.text(word, Rect::new(inner.x, inner.y + 50.0, inner.w, 20.0), &c.text(c.fs, Weight::Medium), on);
                    // The outlook is the range when there is no forecast by the hour: once.
                    if outlook != range {
                        p.text(outlook, Rect::new(inner.x, inner.bottom() - 36.0, inner.w, 18.0), &small, quiet);
                    }
                    p.text(range, Rect::new(inner.x, inner.bottom() - 18.0, inner.w, 18.0), &small, quiet);
                }
                None => {
                    p.text(&symbols::PARTLY_CLOUDY_DAY.to_string(), Rect::new(inner.x, inner.y, 40.0, 40.0), &mat::sym(32.0), quiet);
                    p.text(
                        tr("Weather is off"),
                        Rect::new(inner.x, inner.bottom() - 40.0, inner.w, 20.0),
                        &c.text(c.fs, Weight::Medium),
                        on,
                    );
                    p.text(tr("Turn it on in Settings"), Rect::new(inner.x, inner.bottom() - 20.0, inner.w, 18.0), &small, quiet);
                }
            }
        }
        Widget::Calendar => {
            c.card(p, r, radius, Some(t.tints[2].fill), lf);
            let inner = r.inset(16.0, 14.0);
            p.text(
                &lv.weekday,
                Rect::new(inner.x, inner.y, inner.w, 18.0),
                &c.text(c.fs - 1.5, Weight::SemiBold),
                t.tints[2].fill.mix(m.on_surface, 0.35).with_alpha(a),
            );
            let big = TextStyle::new(c.family, 40.0).weight(Weight::SemiBold);
            p.big_text(&lv.day, Rect::new(inner.x, inner.y + 18.0, inner.w, 48.0), &big, on);
            p.text(&lv.month, Rect::new(inner.x, inner.y + 64.0, inner.w, 18.0), &small, quiet);
            let (what, when) = match &lv.next {
                Some((w, when)) => (w.as_str(), when.as_str()),
                None => (tr("Nothing next"), ""),
            };
            p.text(what, Rect::new(inner.x, inner.bottom() - 36.0, inner.w, 18.0), &c.text(c.fs - 1.5, Weight::Medium), on);
            p.text(when, Rect::new(inner.x, inner.bottom() - 18.0, inner.w, 18.0), &small, quiet);
        }
        Widget::Media => {
            c.card(p, r, radius, Some(t.tints[1].fill), lf);
            media_card(c, p, r, a);
        }
        Widget::System => {
            c.card(p, r, radius, Some(t.tints[3].fill), lf);
            let inner = r.inset(14.0, 12.0);
            let halves = ss::across(inner, 2, 12.0);
            for (k, half) in halves.iter().enumerate() {
                let (label, value, line, tint) = if k == 0 {
                    (tr("CPU"), lv.cpu, &lv.cpu_line, t.tints[3].fill)
                } else {
                    (tr("Memory"), lv.mem, &lv.mem_line, t.tints[1].fill)
                };
                p.text(label, Rect::new(half.x, half.y, half.w, 16.0), &small, quiet);
                let v = value.map_or("–".to_owned(), |v| format!("{}%", v.round() as i32));
                p.text(&v, Rect::new(half.x, half.y + 16.0, half.w, 24.0), &c.text(wex_core::design::ty::SUBTITLE, Weight::SemiBold), on);
                sparkline(p, Rect::new(half.x, half.bottom() - 18.0, half.w, 18.0), line, tint.with_alpha(a));
            }
        }
    }
}

/// A line of the last values (0 to 100), filled below.
fn sparkline(p: &mut Painter, r: Rect, v: &[f32], c: Color) {
    if v.len() < 2 {
        p.line(r.x, r.bottom() - 1.0, r.right(), r.bottom() - 1.0, c.with_alpha(c.a * 0.4), 1.0);
        return;
    }
    let step = r.w / (v.len() - 1) as f32;
    let pts: Vec<(f32, f32)> =
        v.iter().enumerate().map(|(i, &x)| (r.x + i as f32 * step, r.bottom() - 1.0 - (x / 100.0).clamp(0.0, 1.0) * (r.h - 2.0))).collect();
    let mut area = pts.clone();
    area.push((r.right(), r.bottom()));
    area.push((r.x, r.bottom()));
    p.fill_polygon_gradient(&area, r.y, r.bottom(), c.with_alpha(c.a * 0.35), c.with_alpha(0.0));
    p.polyline(&pts, c, 1.5);
}

/// What plays: the art, the title and the artist, and its controls.
fn media_card(c: &Ctx, p: &mut Painter, r: Rect, a: f32) {
    let t = c.t;
    let m = &t.m;
    let tall = r.h >= 100.0;
    let buttons = media_buttons(r);
    let art_s = if tall { 52.0 } else { (r.h - 24.0).max(0.0) };
    let art = Rect::new((r.x + 12.0).round(), (r.y + 12.0).round(), art_s, art_s);
    match &c.live.media {
        Some(mv) => {
            match &mv.art {
                Some(b) if p.push_round_clip(art, wex_core::design::shape::SMALL + 2.0, a) => {
                    p.bitmap_cover(b, art, 1.0);
                    p.pop_layer();
                }
                _ => c.glyph_plate(p, art, symbols::MUSIC_NOTE, t.tints[1], a),
            }
            let tx = art.right() + 12.0;
            let tr_ = if tall { r.right() - 12.0 } else { buttons[0].x - 8.0 };
            let title = if mv.title.is_empty() { mv.app.as_str() } else { mv.title.as_str() };
            p.text(
                title,
                Rect::new(tx, art.y + 4.0, (tr_ - tx).max(0.0), 20.0),
                &c.text(c.fs, Weight::SemiBold),
                m.on_surface.with_alpha(a),
            );
            let by = if mv.artist.is_empty() { mv.app.as_str() } else { mv.artist.as_str() };
            p.text(
                by,
                Rect::new(tx, art.y + 24.0, (tr_ - tx).max(0.0), 18.0),
                &c.text(wex_core::design::ty::CAPTION, Weight::Normal),
                m.on_surface_variant.with_alpha(a),
            );
            for (k, b) in buttons.iter().enumerate() {
                let tg = Target::Media(k);
                let enabled = match k {
                    0 => mv.can_prev,
                    2 => mv.can_next,
                    _ => true,
                };
                let lf = c.lift(tg);
                let b = mat::scaled(*b, 1.0 - 0.08 * c.squeeze(tg));
                let icon = match k {
                    0 => symbols::SKIP_PREVIOUS,
                    2 => symbols::SKIP_NEXT,
                    _ if mv.playing => symbols::PAUSE,
                    _ => symbols::PLAY_ARROW,
                };
                let (bg, fg) =
                    if k == 1 { (t.accent, t.text_on_accent) } else { (t.subtle_hover.with_alpha(t.subtle_hover.a * lf), m.on_surface) };
                p.fill_circle(b.x + b.w / 2.0, b.y + b.h / 2.0, b.w / 2.0, bg.with_alpha(bg.a * a));
                let alpha = if enabled { a } else { a * 0.38 };
                p.text(&icon.to_string(), b, &mat::sym_filled(20.0), fg.with_alpha(alpha));
            }
        }
        None => {
            c.glyph_plate(p, art, symbols::MUSIC_NOTE, t.tints[1], a * 0.8);
            let tx = art.right() + 12.0;
            p.text(
                tr("Nothing playing"),
                Rect::new(tx, art.y, r.right() - tx - 12.0, art.h),
                &c.text(c.fs, Weight::Medium),
                m.on_surface_variant.with_alpha(a),
            );
        }
    }
}

/// The drop's mark on the pin under a dragged one: a ring (into a
/// folder) or a bar at the side it goes.
fn drop_mark(c: &Ctx, p: &mut Painter, r: Rect, how: Place) {
    let t = c.t;
    match how {
        Place::Onto => {
            p.fill_round(r, wex_core::design::shape::CARD, t.accent.with_alpha(0.14));
            p.stroke_round(r.inset(-2.0, -2.0), wex_core::design::shape::CARD + 2.0, t.accent, 2.0);
        }
        Place::Before => p.fill_round(Rect::new(r.x - 5.0, r.y + 4.0, 3.0, r.h - 8.0), 1.5, t.accent),
        Place::After => p.fill_round(Rect::new(r.right() + 2.0, r.y + 4.0, 3.0, r.h - 8.0), 1.5, t.accent),
    }
}

fn scroll_bar(c: &Ctx, p: &mut Painter, area: Rect, scroll: f32, total: f32) {
    if total <= area.h + 0.5 {
        return;
    }
    let bar_h = (area.h * area.h / total).max(24.0);
    let y = area.y + (scroll / (total - area.h)).clamp(0.0, 1.0) * (area.h - bar_h);
    p.fill_round(Rect::new(area.right() + 8.0, y, 3.0, bar_h), 1.5, c.t.m.on_surface_variant.with_alpha(0.35));
}

/// The suggestions: pills in Mosaic, two-line cards in Spotlight.
fn chips(c: &Ctx, p: &mut Painter, chips: &[Chip]) {
    let l = c.l;
    if l.chips.is_empty() {
        return;
    }
    let t = c.t;
    let m = &t.m;
    let spot = l.style == StartStyle::Spotlight;
    if l.chips_label.w > 0.0 {
        let (label, st) = if spot {
            (tr("Suggested now"), c.text(c.fs, Weight::SemiBold))
        } else {
            (tr("For you"), c.text(c.fs - 1.5, Weight::SemiBold))
        };
        let lr = if spot { l.chips_label } else { Rect::new(l.chips_label.x, l.chips_label.y, l.chips_label.w, l.chips_label.h) };
        p.text(label, lr, &st, if spot { m.on_surface } else { t.text_accent });
    }
    if chips.is_empty() {
        let r = l.chips[0];
        let hint = tr("Suggestions appear as you use your apps.");
        p.text(hint, Rect::new(r.x + 4.0, r.y, l.width - r.x - PAD, r.h), &c.text(c.fs - 1.5, Weight::Normal), m.on_surface_variant);
        return;
    }
    for (k, (chip, r)) in chips.iter().zip(&l.chips).enumerate() {
        let tg = Target::Chip(k);
        let lf = c.lift(tg);
        let a = c.get(RECENT_IN + k as u32, 1.0);
        let r = mat::scaled(Rect::new(r.x, r.y + (1.0 - a) * 8.0, r.w, r.h), 1.0 - 0.04 * c.squeeze(tg));
        let radius = if spot { wex_core::design::shape::CARD } else { r.h / 2.0 };
        let tint = match chip {
            Chip::App(app, _) => c.marks.get(app).map(|m| mat::tint_of(t, &m.1).fill),
            Chip::File(f) => Some(mat::tint_of(t, &f.ext().to_lowercase()).fill),
        };
        c.card(p, r, radius, tint, lf);
        let s = if spot { 32.0 } else { 24.0 };
        let plate = Rect::new((r.x + if spot { 10.0 } else { 6.0 }).round(), (r.y + (r.h - s) / 2.0).round(), s, s);
        let (name, why) = match chip {
            Chip::App(app, why) => {
                c.app_plate(p, plate, *app, a);
                (c.app_name(*app).to_owned(), why.clone())
            }
            Chip::File(f) => {
                c.glyph_plate(p, plate, symbols::for_file(f.ext()), mat::tint_of(t, &f.ext().to_lowercase()), a);
                (f.name.clone(), wex_core::start::ago(c.now_unix.saturating_sub(f.opened)))
            }
        };
        let tx = plate.right() + 10.0;
        let tw = (r.right() - tx - 10.0).max(0.0);
        if spot {
            p.text(&name, Rect::new(tx, r.y + 7.0, tw, 20.0), &c.text(c.fs - 0.5, Weight::Medium), m.on_surface.with_alpha(a));
            p.text(
                &why,
                Rect::new(tx, r.y + 26.0, tw, 16.0),
                &c.text(wex_core::design::ty::CAPTION, Weight::Normal),
                m.on_surface_variant.with_alpha(a),
            );
        } else {
            p.text(&name, Rect::new(tx, r.y, tw, r.h), &c.text(c.fs - 1.5, Weight::Medium), m.on_surface.with_alpha(a));
        }
        if c.chosen(tg) {
            c.ring(p, r, radius);
        }
    }
}

/// The groups as tabs (Spotlight, Deck).
fn tabs(c: &Ctx, p: &mut Painter, names: &[String], rects: &[Rect], tab: usize, drop: Option<DropAt>) {
    let t = c.t;
    let m = &t.m;
    if c.l.tabs.w <= 0.0 {
        return;
    }
    let st = c.text(c.fs - 1.5, Weight::Medium).align(Align::Center);
    for (k, (name, r)) in names.iter().zip(rects).enumerate() {
        if r.w <= 0.0 {
            continue;
        }
        let tg = Target::Tab(k);
        let lf = c.lift(tg);
        let on = k == tab;
        let target = drop == Some(DropAt::Group(k));
        if on {
            p.fill_round(*r, r.h / 2.0, wex_win::calm::accent_veil(t));
        } else if lf > 0.0 || target {
            p.fill_round(*r, r.h / 2.0, t.subtle_hover.with_alpha(t.subtle_hover.a * (lf + if target { 1.0 } else { 0.0 })));
        }
        if target {
            p.stroke_round(r.inset(0.5, 0.5), r.h / 2.0 - 0.5, t.accent, 1.5);
        }
        p.text(name, *r, &st, if on { wex_win::calm::on_accent_veil(t) } else { m.on_surface_variant });
    }
}

/// The files opened lately: page cards (Spotlight), small cards (Deck).
fn recent_cards(c: &Ctx, p: &mut Painter, files: &[RecentFile]) {
    let l = c.l;
    if l.recent_header.w <= 0.0 {
        return;
    }
    let t = c.t;
    let m = &t.m;
    let title = if l.style == StartStyle::Deck { tr("Picked up from your day") } else { tr("Jump back in") };
    p.text(title, l.recent_header, &c.text(c.fs, Weight::SemiBold), m.on_surface);
    if files.is_empty() {
        let r = l.recent.first().copied().unwrap_or(l.recent_header);
        p.text(
            tr("Files you open show up here."),
            Rect::new(r.x, r.y, l.recent_header.w, 24.0),
            &c.text(c.fs - 1.5, Weight::Normal),
            m.on_surface_variant,
        );
        return;
    }
    for (k, (f, r)) in files.iter().zip(&l.recent).enumerate() {
        let tg = Target::Recent(k);
        let lf = c.lift(tg);
        let a = c.get(RECENT_IN + k as u32, 1.0);
        let r = mat::scaled(Rect::new(r.x, r.y + (1.0 - a) * 10.0, r.w, r.h), 1.0 - 0.03 * c.squeeze(tg));
        let tint = mat::tint_of(t, &f.ext().to_lowercase());
        let ago = wex_core::start::ago(c.now_unix.saturating_sub(f.opened));
        if l.style == StartStyle::Spotlight {
            c.card(p, r, wex_core::design::shape::CARD, None, lf);
            // A page: its kind's colour, its symbol large.
            let page = Rect::new(r.x + 8.0, r.y + 8.0, r.w - 16.0, r.h - 56.0);
            p.fill_round_gradient(
                page,
                wex_core::design::shape::SMALL + 2.0,
                page.y,
                page.bottom(),
                tint.container.with_alpha(0.95 * a),
                tint.container.with_alpha(0.55 * a),
            );
            p.text(&symbols::for_file(f.ext()).to_string(), page, &mat::sym(36.0), tint.on_container.with_alpha(a));
            p.text(
                &f.name,
                Rect::new(r.x + 12.0, r.bottom() - 44.0, r.w - 24.0, 20.0),
                &c.text(c.fs - 1.0, Weight::Medium),
                m.on_surface.with_alpha(a),
            );
            p.text(
                &ago,
                Rect::new(r.x + 12.0, r.bottom() - 24.0, r.w - 24.0, 16.0),
                &c.text(wex_core::design::ty::CAPTION, Weight::Normal),
                m.on_surface_variant.with_alpha(a),
            );
        } else {
            c.card(p, r, wex_core::design::shape::CARD, Some(tint.fill), lf);
            let plate = Rect::new((r.x + 10.0).round(), (r.y + (r.h - 36.0) / 2.0).round(), 36.0, 36.0);
            c.glyph_plate(p, plate, symbols::for_file(f.ext()), tint, a);
            let tx = plate.right() + 10.0;
            let tw = (r.right() - tx - 8.0).max(0.0);
            p.text(&f.name, Rect::new(tx, r.y + 11.0, tw, 20.0), &c.text(c.fs - 1.0, Weight::Medium), m.on_surface.with_alpha(a));
            p.text(
                &ago,
                Rect::new(tx, r.y + 31.0, tw, 16.0),
                &c.text(wex_core::design::ty::CAPTION, Weight::Normal),
                m.on_surface_variant.with_alpha(a),
            );
        }
        if c.chosen(tg) {
            c.ring(p, r, wex_core::design::shape::CARD);
        }
    }
}

/// Spotlight's strip: the weather, what is next, what plays.
fn strip(c: &Ctx, p: &mut Painter) {
    let l = c.l;
    if l.strip.len() < 3 {
        return;
    }
    let t = c.t;
    let m = &t.m;
    let lv = c.live;
    let small = c.text(wex_core::design::ty::CAPTION, Weight::Normal);
    let body = c.text(c.fs - 0.5, Weight::Medium);
    for (k, r) in l.strip.iter().enumerate() {
        let tg = Target::Strip(k);
        let lf = c.lift(tg);
        let r = mat::scaled(*r, 1.0 - 0.03 * c.squeeze(tg));
        let (tint, icon, line1, line2): (Color, char, String, String) = match k {
            0 => match &lv.weather {
                Some((deg, word, _, sym, _)) => (t.warm, *sym, format!("{deg} {word}"), lv.date.clone()),
                None => (t.warm, symbols::CALENDAR_TODAY, lv.date.clone(), String::new()),
            },
            1 => match &lv.next {
                Some((w, when)) => (t.tints[2].fill, symbols::EVENT, w.clone(), when.clone()),
                None => (t.tints[2].fill, symbols::EVENT, tr("Nothing next").to_owned(), lv.weekday.clone()),
            },
            _ => match &lv.media {
                Some(mv) => {
                    (t.tints[1].fill, if mv.playing { symbols::PAUSE } else { symbols::PLAY_ARROW }, mv.title.clone(), mv.artist.clone())
                }
                None => (t.tints[1].fill, symbols::MUSIC_NOTE, tr("Nothing playing").to_owned(), String::new()),
            },
        };
        c.card(p, r, wex_core::design::shape::CARD, Some(tint), lf);
        let plate = Rect::new((r.x + 10.0).round(), (r.y + (r.h - 36.0) / 2.0).round(), 36.0, 36.0);
        p.fill_round(plate, 10.0, tint.with_alpha(0.22));
        p.text(&icon.to_string(), plate, &mat::sym_filled(20.0), tint.mix(m.on_surface, 0.3));
        let tx = plate.right() + 10.0;
        let tw = (r.right() - tx - 8.0).max(0.0);
        if line2.is_empty() {
            p.text(&line1, Rect::new(tx, r.y, tw, r.h), &body, m.on_surface);
        } else {
            p.text(&line1, Rect::new(tx, r.y + 9.0, tw, 20.0), &body, m.on_surface);
            p.text(&line2, Rect::new(tx, r.y + 29.0, tw, 16.0), &small, m.on_surface_variant);
        }
        if c.chosen(tg) {
            c.ring(p, r, wex_core::design::shape::CARD);
        }
    }
}

/// Deck's Now pane: the greeting, the time, what plays, what is next and
/// three toggles.
fn now_pane(c: &Ctx, p: &mut Painter) {
    let l = c.l;
    if l.now.w <= 0.0 {
        return;
    }
    let t = c.t;
    let m = &t.m;
    let lv = c.live;
    let head = c.get(HEAD, 1.0);
    let dy = (1.0 - head) * 10.0;
    let hello = format!("{}, {}", lv.greeting.trim_end_matches(','), lv.name);
    p.text(
        &hello,
        Rect::new(l.greeting.x, l.greeting.y + dy, l.greeting.w, l.greeting.h),
        &c.text(c.fs, Weight::Normal),
        m.on_surface_variant.with_alpha(head),
    );
    let clock = TextStyle::new(c.family, 52.0).weight(Weight::Light);
    p.big_text(&lv.time, Rect::new(l.clock.x - 2.0, l.clock.y + dy, l.clock.w, l.clock.h), &clock, m.on_surface.with_alpha(head));
    p.text(&lv.date, Rect::new(l.name.x, l.name.y + dy, l.name.w, l.name.h), &c.text(c.fs, Weight::Medium), m.on_surface.with_alpha(head));
    if l.media.w > 0.0 {
        c.card(p, l.media, wex_core::design::shape::CARD, Some(t.tints[1].fill), 0.0);
        media_card(c, p, l.media, 1.0);
    }
    if l.next.w > 0.0 {
        let lf = c.lift(Target::Next);
        let r = mat::scaled(l.next, 1.0 - 0.03 * c.squeeze(Target::Next));
        c.card(p, r, wex_core::design::shape::CARD, Some(t.tints[2].fill), lf);
        let plate = Rect::new((r.x + 12.0).round(), (r.y + (r.h - 38.0) / 2.0).round(), 38.0, 38.0);
        p.fill_round(plate, 10.0, t.tints[2].container);
        p.text(&lv.day, plate, &c.text(c.fs + 2.0, Weight::SemiBold).align(Align::Center), t.tints[2].on_container);
        let tx = plate.right() + 12.0;
        let tw = (r.right() - tx - 10.0).max(0.0);
        let (what, when) = match &lv.next {
            Some((w, when)) => (w.as_str(), when.as_str()),
            None => (tr("Nothing next"), lv.weekday.as_str()),
        };
        p.text(tr("Next"), Rect::new(tx, r.y + 8.0, tw, 16.0), &c.text(wex_core::design::ty::CAPTION, Weight::SemiBold), t.text_accent);
        p.text(what, Rect::new(tx, r.y + 23.0, tw, 20.0), &c.text(c.fs - 0.5, Weight::Medium), m.on_surface);
        p.text(when, Rect::new(tx, r.y + 41.0, tw, 16.0), &c.text(wex_core::design::ty::CAPTION, Weight::Normal), m.on_surface_variant);
        if c.chosen(Target::Next) {
            c.ring(p, r, wex_core::design::shape::CARD);
        }
    }
    let toggles = [
        (symbols::TIMER, if lv.focus_running { lv.focus_label.clone() } else { tr("Focus").to_owned() }, lv.focus_running),
        (symbols::DARK_MODE, tr("Dark").to_owned(), lv.dark),
        (symbols::COFFEE, tr("Awake").to_owned(), lv.awake),
    ];
    for (k, ((icon, label, on), r)) in toggles.iter().zip(&l.toggles).enumerate() {
        let tg = Target::Toggle(k);
        let lf = c.lift(tg);
        let r = mat::scaled(*r, 1.0 - 0.05 * c.squeeze(tg));
        let radius = wex_core::design::shape::CARD;
        if *on {
            p.fill_round(r, radius, t.accent);
            if lf > 0.0 {
                p.fill_round(r, radius, t.text_on_accent.with_alpha(0.1 * lf));
            }
        } else {
            c.card(p, r, radius, None, lf);
        }
        let fg = if *on { t.text_on_accent } else { m.on_surface };
        let glyph = if *on { mat::sym_filled(20.0) } else { mat::sym(20.0) };
        p.text(&icon.to_string(), Rect::new(r.x, r.y + 6.0, r.w, 24.0), &glyph, fg);
        p.text(
            label,
            Rect::new(r.x + 4.0, r.y + 30.0, r.w - 8.0, 18.0),
            &c.text(wex_core::design::ty::CAPTION, Weight::Medium).align(Align::Center),
            fg,
        );
        if c.chosen(tg) {
            c.ring(p, r, radius);
        }
    }
}

/// The filter chips over the results (in Spotlight's search box).
fn filters(c: &Ctx, p: &mut Painter, rects: &[Rect], on: Filter) {
    let t = c.t;
    let m = &t.m;
    let st = c.text(c.fs - 1.5, Weight::Medium).align(Align::Center);
    for (k, r) in rects.iter().enumerate() {
        if r.w <= 0.0 {
            continue;
        }
        let f = Filter::ALL[k];
        let tg = Target::Filter(k);
        let lf = c.lift(tg);
        if f == on {
            p.fill_round(*r, r.h / 2.0, wex_win::calm::accent_veil(t));
        } else {
            p.fill_round(*r, r.h / 2.0, t.group);
            if lf > 0.0 {
                p.fill_round(*r, r.h / 2.0, t.subtle_hover.with_alpha(t.subtle_hover.a * lf));
            }
            p.stroke_round(r.inset(0.5, 0.5), r.h / 2.0 - 0.5, t.stroke, 1.0);
        }
        p.text(f.name(), *r, &st, if f == on { wex_win::calm::on_accent_veil(t) } else { m.on_surface_variant });
    }
}

/// The chosen result, large, with what can be done with it.
fn preview_pane(c: &Ctx, p: &mut Painter, pv: &Preview) {
    let l = c.l;
    let t = c.t;
    let m = &t.m;
    let r = l.preview;
    let spot = l.style == StartStyle::Spotlight;
    let key = pv.mark.as_ref().map(|x| x.1.clone()).unwrap_or_else(|| pv.name.to_lowercase());
    let tint = mat::tint_of(t, &key);
    c.card(p, r, wex_core::design::shape::CARD + 2.0, Some(tint.fill), 0.0);
    let (plate, tx, ty) = if spot {
        let pl = Rect::new((r.x + 16.0).round(), (r.y + 16.0).round(), 72.0, 72.0);
        (pl, pl.right() + 16.0, r.y + 20.0)
    } else {
        let pl = centred(Rect::new(r.x, r.y + 20.0, r.w, 72.0), 72.0, 0.0);
        (pl, r.x + 16.0, pl.bottom() + 12.0)
    };
    match &pv.mark {
        Some((mark, key)) => c.plate(p, plate, key, mark, 1.0),
        None => c.glyph_plate(p, plate, pv.icon, tint, 1.0),
    }
    let tw = (r.right() - tx - 16.0).max(0.0);
    let align = if spot { Align::Leading } else { Align::Center };
    p.text(&pv.name, Rect::new(tx, ty, tw, 26.0), &c.text(wex_core::design::ty::BODY_LARGE, Weight::SemiBold).align(align), m.on_surface);
    let kind = kind_name(pv.kind);
    p.text(kind, Rect::new(tx, ty + 26.0, tw, 18.0), &c.text(c.fs - 1.5, Weight::Medium).align(align), t.text_accent);
    if !pv.detail.is_empty() {
        p.text(
            &pv.detail,
            Rect::new(tx, ty + 44.0, tw, 18.0),
            &c.text(wex_core::design::ty::CAPTION, Weight::Normal).align(align),
            m.on_surface_variant,
        );
    }
    let boxes = action_boxes(l.style, r, pv.actions.len());
    for (k, (a, b)) in pv.actions.iter().zip(&boxes).enumerate() {
        let tg = Target::Action(k);
        let lf = c.lift(tg);
        let b = mat::scaled(*b, 1.0 - 0.03 * c.squeeze(tg));
        let first = k == 0;
        let radius = wex_core::design::shape::CONTROL;
        if first {
            p.fill_round(b, radius, t.accent);
            if lf > 0.0 {
                p.fill_round(b, radius, t.text_on_accent.with_alpha(0.1 * lf));
            }
        } else {
            p.fill_round(b, radius, t.group);
            if lf > 0.0 {
                p.fill_round(b, radius, t.subtle_hover.with_alpha(t.subtle_hover.a * lf));
            }
        }
        let fg = if first { t.text_on_accent } else { m.on_surface };
        if spot {
            p.text(a.label(), b, &c.text(c.fs - 1.5, Weight::Medium).align(Align::Center), fg);
        } else {
            p.text(a.label(), Rect::new(b.x + 14.0, b.y, b.w - 110.0, b.h), &c.text(c.fs - 1.0, Weight::Medium), fg);
            let keys = c.text(wex_core::design::ty::CAPTION, Weight::Normal).align(Align::Trailing);
            p.text(&a.keys(), Rect::new(b.right() - 110.0, b.y, 96.0, b.h), &keys, fg.with_alpha(0.7));
        }
    }
}

/// The result rows (search) or every app (All apps).
#[allow(clippy::too_many_arguments)]
fn result_rows(
    c: &Ctx,
    p: &mut Painter,
    rows: &[Row],
    list: &ListLayout,
    files: &[wex_core::findex::proto::HitOut],
    lr: Rect,
    scroll: f32,
    vdy: f32,
    va: f32,
    query: &str,
) {
    let t = c.t;
    let m = &t.m;
    let all_apps = c.view == View::AllApps;
    let body = c.text(c.fs, Weight::Normal);
    let small = c.text(c.fs - 1.5, Weight::Normal);
    p.push_clip(lr);
    for (i, row) in rows.iter().enumerate() {
        let Some(&(top, h)) = list.rows.get(i) else { break };
        let y = lr.y + top - scroll + vdy;
        if y + h < lr.y || y > lr.bottom() {
            continue;
        }
        let r = Rect::new(lr.x, y, lr.w, h);
        match row {
            Row::Header(text) => {
                let (st, color) = if all_apps {
                    (c.text(c.fs, Weight::SemiBold), t.text_accent)
                } else {
                    (c.text(c.fs - 1.5, Weight::Medium), m.on_surface_variant)
                };
                p.text(text, Rect::new(r.x + 12.0, r.y + 4.0, r.w - 24.0, r.h - 4.0), &st, color.with_alpha(va));
            }
            Row::Item(found) => {
                let chosen = c.keyboard && c.sel_row == Some(i) || (!all_apps && c.sel_row == Some(i));
                let rr = wex_core::design::shape::CONTROL;
                if chosen {
                    p.fill_round(r.inset(2.0, 1.0), rr, wex_win::calm::chosen_veil(t));
                } else if c.hover == Some(Target::Row(i)) {
                    p.fill_round(r.inset(2.0, 1.0), rr, t.subtle_hover);
                }
                let plate = Rect::new((r.x + 10.0).round(), (r.y + (r.h - 30.0) / 2.0).round(), 30.0, 30.0);
                let name = match found {
                    Found::App(a) => {
                        c.app_plate(p, plate, *a, va);
                        c.app_name(*a).to_owned()
                    }
                    Found::Setting(k) => {
                        c.glyph_plate(p, plate, symbols::SETTINGS, t.tints[1], va);
                        SETTINGS_PAGES[*k].name.to_owned()
                    }
                    Found::Run(q) => {
                        c.glyph_plate(p, plate, symbols::TERMINAL, t.tints[4], va);
                        tr_fmt("Run \u{201C}{q}\u{201D}", &[("q", q)])
                    }
                    Found::File(k) => {
                        let hit = files.get(*k);
                        let dir = hit.is_some_and(|h| h.dir);
                        let fname = hit.map(|h| h.name()).unwrap_or("");
                        let icon = if dir { symbols::FOLDER } else { file_symbol(fname) };
                        c.glyph_plate(p, plate, icon, mat::tint_of(t, if dir { "folder" } else { fname }), va);
                        fname.to_owned()
                    }
                };
                let right = if all_apps { 12.0 } else { 90.0 };
                p.text(&name, Rect::new(r.x + 52.0, r.y, r.w - 52.0 - right, r.h), &body, m.on_surface.with_alpha(va));
            }
        }
    }
    p.pop_clip();
    if list.total > lr.h {
        let bar_h = (lr.h * lr.h / list.total).max(24.0);
        let y = lr.y + (scroll / (list.total - lr.h)) * (lr.h - bar_h);
        p.fill_round(Rect::new(lr.right() - 4.0, y, 3.0, bar_h), 1.5, m.on_surface_variant.with_alpha(0.35));
    }
    if !all_apps && rows.len() <= 2 && !query.is_empty() {
        let r = Rect::new(lr.x + 12.0, lr.y + list.total + 8.0, lr.w - 24.0, 24.0);
        p.text(tr("No apps, settings or files match."), r, &small, m.on_surface_variant);
    }
}

/// The user, Settings, then lock | restart | power.
fn footer(
    c: &Ctx,
    p: &mut Painter,
    user: &str,
    subtitle: Option<&str>,
    picture: Option<&windows::Win32::Graphics::Direct2D::ID2D1Bitmap1>,
    confirm: bool,
) {
    let l = c.l;
    let t = c.t;
    let m = &t.m;
    let ul = c.lift(Target::User);
    if ul > 0.0 {
        p.fill_round(l.user, wex_core::design::shape::CONTROL, t.subtle_hover.with_alpha(t.subtle_hover.a * ul));
    }
    let d = 36.0;
    let (cx, cy) = (l.user.x + 8.0 + d / 2.0, l.user.y + l.user.h / 2.0);
    let pic = Rect::new(cx - d / 2.0, cy - d / 2.0, d, d);
    match picture {
        Some(b) => p.bitmap(b, pic, 1.0),
        None => {
            p.fill_circle(cx, cy, d / 2.0, wex_win::calm::accent_veil(t));
            let ini = c.text(wex_core::design::ty::BODY, Weight::SemiBold).align(Align::Center);
            p.text(&initials(user), pic, &ini, wex_win::calm::on_accent_veil(t));
        }
    }
    let tx = pic.right() + 12.0;
    let tw = (l.user.right() - tx - 4.0).max(0.0);
    let name_style = c.text(c.fs, Weight::Medium);
    let small = c.text(c.fs - 1.5, Weight::Normal);
    if confirm {
        p.text(tr("Click restart again to restart now"), Rect::new(tx, l.user.y, tw, l.user.h), &small.clone().wrapped(), m.error);
    } else {
        match subtitle {
            Some(sub) => {
                p.text(user, Rect::new(tx, cy - 19.0, tw, 20.0), &name_style, m.on_surface);
                p.text(sub, Rect::new(tx, cy + 1.0, tw, 18.0), &small, m.on_surface_variant);
            }
            None => p.text(user, Rect::new(tx, l.user.y, tw, l.user.h), &name_style, m.on_surface),
        }
    }
    let seg = |p: &mut Painter, tg: Target, r: Rect, icon: char, bg: Color, fg: Color| {
        if r.w <= 0.0 {
            return;
        }
        let (lf, sq) = (c.lift(tg), c.squeeze(tg));
        let r = Rect::new(r.x + r.w * 0.04 * sq, r.y, r.w * (1.0 - 0.08 * sq), r.h);
        let radius = wex_core::design::shape::CONTROL;
        p.fill_round(r, radius, bg);
        if lf > 0.0 {
            p.fill_round(r, radius, t.subtle_hover.with_alpha(t.subtle_hover.a * 1.4 * lf));
        }
        p.text(&icon.to_string(), r, &mat::sym(19.0), fg);
    };
    seg(p, Target::Settings, l.settings, symbols::SETTINGS, Color::TRANSPARENT, m.on_surface);
    seg(p, Target::Lock, l.lock, symbols::LOCK, Color::TRANSPARENT, m.on_surface);
    let (rb, rf) = if confirm { (m.error, m.on_error) } else { (Color::TRANSPARENT, m.on_surface) };
    seg(p, Target::Restart, l.restart, symbols::RESTART_ALT, rb, rf);
    seg(p, Target::Power, l.power, symbols::POWER_SETTINGS_NEW, t.group, m.on_surface);
}

/// An open folder: Start dims, the folder's apps on a card in the middle.
fn folder_overlay(c: &Ctx, p: &mut Painter, fv: &FolderView, title: &str, apps: &[usize]) {
    let t = c.t;
    let m = &t.m;
    let a = c.get(FOLDER_IN, 1.0);
    let l = c.l;
    let big = if l.full { 0.0 } else { wex_core::design::shape::SURFACE };
    p.fill_round(Rect::new(0.0, 0.0, l.width, l.height), big, t.smoke.with_alpha(t.smoke.a * a));
    let card = mat::scaled(fv.card, mat::lerp(0.92, 1.0, a));
    mat::shadow(p, card, wex_core::design::shape::SURFACE, t.dark, a);
    p.fill_round(card, wex_core::design::shape::SURFACE, t.solid(t.flyout).with_alpha(a));
    p.fill_glow(card.x + card.w * 0.2, card.y, card.w * 0.6, card.h * 0.5, t.accent.with_alpha(0.10 * a));
    p.stroke_round_gradient(card.inset(0.5, 0.5), wex_core::design::shape::SURFACE - 0.5, t.rim, t.stroke, 1.0);
    let tl = c.lift(Target::FolderTitle);
    if tl > 0.0 {
        p.fill_round(fv.title, wex_core::design::shape::CONTROL, t.subtle_hover.with_alpha(t.subtle_hover.a * tl));
    }
    let st = c.text(wex_core::design::ty::SUBTITLE, Weight::SemiBold).align(Align::Center);
    p.text(title, fv.title, &st, m.on_surface.with_alpha(a));
    if tl > 0.0 {
        let w = p.gfx.measure(title, &st).0;
        let x = fv.title.x + (fv.title.w + w) / 2.0 + 6.0;
        p.text(&symbols::EDIT.to_string(), Rect::new(x, fv.title.y, 20.0, fv.title.h), &mat::sym(16.0), m.on_surface_variant.with_alpha(a));
    }
    let label = c.text(c.fs - 1.5, Weight::Normal).align(Align::Center);
    for (k, (&app, r)) in apps.iter().zip(&fv.cells).enumerate() {
        let tg = Target::FolderApp(k);
        let lf = c.lift(tg);
        if lf > 0.0 {
            p.fill_round(r.inset(6.0, 4.0), wex_core::design::shape::CARD, t.subtle_hover.with_alpha(t.subtle_hover.a * lf));
        }
        let plate = centred(Rect::new(r.x, r.y + 10.0, r.w, 48.0), 48.0, 0.0);
        c.app_plate(p, mat::scaled(plate, 1.0 + 0.05 * lf - 0.08 * c.squeeze(tg)), app, a);
        p.text(c.app_name(app), Rect::new(r.x + 4.0, r.y + 64.0, r.w - 8.0, 20.0), &label, m.on_surface.with_alpha(a));
    }
}

/// Where target `t` is among the home view's keyboard stops.
pub(super) fn home_index(st: &StartMenu, t: Target) -> Option<usize> {
    Shell::home_targets(st).iter().position(|(x, _)| *x == t)
}
