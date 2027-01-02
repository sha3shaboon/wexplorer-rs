//! Start's styles (M34): Mosaic, Spotlight and Deck. Where each one's
//! parts go, Mosaic's live tiles and how they pack, app folders in a
//! grid, suggestions learned on this PC, and how search results are
//! grouped, filtered and acted on.
//!
//! Everything here is plain geometry and data, tested without Windows;
//! the shell paints it. Sizes are DIPs.

use crate::catalog::App;
use crate::config::StartStyle;
use crate::geom::{Point, Rect};
use crate::i18n::{tr, tr_fmt};
use crate::start::{Dir, Drop, StartLayout, StartState, CELL_H, FOOTER_H, PAD};

/// A pinned app's size in Mosaic, in grid cells.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Default)]
pub enum TileSize {
    /// 1 x 1: the icon and its name.
    #[default]
    Small,
    /// 2 x 1: the icon beside its name.
    Wide,
    /// 2 x 2: a big icon, the name under it.
    Large,
}

impl TileSize {
    pub const ALL: [TileSize; 3] = [TileSize::Small, TileSize::Wide, TileSize::Large];

    /// Columns and rows.
    pub fn cells(self) -> (usize, usize) {
        match self {
            TileSize::Small => (1, 1),
            TileSize::Wide => (2, 1),
            TileSize::Large => (2, 2),
        }
    }

    pub fn slug(self) -> &'static str {
        match self {
            TileSize::Small => "small",
            TileSize::Wide => "wide",
            TileSize::Large => "large",
        }
    }

    pub fn parse(s: &str) -> Option<TileSize> {
        Self::ALL.into_iter().find(|t| t.slug() == s.trim())
    }

    pub fn name(self) -> &'static str {
        match self {
            TileSize::Small => tr("Small"),
            TileSize::Wide => tr("Wide"),
            TileSize::Large => tr("Large"),
        }
    }
}

/// A live tile: it shows what it stands for and redraws only when that
/// changes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Widget {
    Weather,
    Calendar,
    Media,
    System,
}

impl Widget {
    pub const ALL: [Widget; 4] = [Widget::Weather, Widget::Calendar, Widget::Media, Widget::System];

    /// Columns and rows in Mosaic's Today group.
    pub fn cells(self) -> (usize, usize) {
        match self {
            Widget::Weather | Widget::Calendar => (2, 2),
            Widget::Media => (4, 1),
            Widget::System => (2, 1),
        }
    }

    pub fn slug(self) -> &'static str {
        match self {
            Widget::Weather => "weather",
            Widget::Calendar => "calendar",
            Widget::Media => "media",
            Widget::System => "system",
        }
    }

    pub fn parse(s: &str) -> Option<Widget> {
        Self::ALL.into_iter().find(|w| w.slug() == s.trim())
    }

    pub fn name(self) -> &'static str {
        match self {
            Widget::Weather => tr("Weather"),
            Widget::Calendar => tr("Calendar"),
            Widget::Media => tr("Now playing"),
            Widget::System => tr("System"),
        }
    }
}

/// Pack tiles of these sizes (columns, rows) into `cols` columns, each in
/// the first place it fits, top to bottom and left to right. Returns each
/// tile's column and row, and the rows used.
pub fn pack(sizes: &[(usize, usize)], cols: usize) -> (Vec<(usize, usize)>, usize) {
    let cols = cols.max(1);
    let mut taken: Vec<Vec<bool>> = Vec::new();
    let mut at = Vec::with_capacity(sizes.len());
    for &(w, h) in sizes {
        let (w, h) = (w.clamp(1, cols), h.max(1));
        let mut row = 0;
        let spot = loop {
            while taken.len() < row + h {
                taken.push(vec![false; cols]);
            }
            let fits = |c: usize| (row..row + h).all(|r| (c..c + w).all(|cc| !taken[r][cc]));
            if let Some(c) = (0..=cols - w).find(|&c| fits(c)) {
                break (c, row);
            }
            row += 1;
        };
        for row in taken.iter_mut().skip(spot.1).take(h) {
            for cell in row.iter_mut().skip(spot.0).take(w) {
                *cell = true;
            }
        }
        at.push(spot);
    }
    let rows = taken.iter().rposition(|r| r.iter().any(|&c| c)).map_or(0, |r| r + 1);
    (at, rows)
}

/// Mosaic: tile groups four cells wide, in bands across Start.
pub const BAND_COLS: usize = 4;
pub const TILE_GAP: f32 = 8.0;
pub const BAND_GAP: f32 = 24.0;
/// A group's title row.
pub const GROUP_HEAD: f32 = 30.0;
/// Between one group and the next in a band.
pub const GROUP_GAP: f32 = 16.0;
/// The smallest and largest cell.
pub const CELL_MIN: f32 = 64.0;
pub const CELL_MAX: f32 = 96.0;

/// Where Mosaic's groups and tiles go, from the top of the tile area.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Mosaic {
    /// One cell's side.
    pub cell: f32,
    pub bands: usize,
    /// Each group's title row.
    pub headers: Vec<Rect>,
    /// Each group's tiles.
    pub tiles: Vec<Vec<Rect>>,
    /// An empty group's drop area.
    pub empty: Vec<Option<Rect>>,
    /// The height of it all.
    pub height: f32,
}

impl Mosaic {
    /// The tile at `pt` (from the top of the tile area): group and index.
    pub fn tile_at(&self, pt: Point) -> Option<(usize, usize)> {
        self.tiles.iter().enumerate().find_map(|(g, ts)| ts.iter().position(|r| r.contains(pt)).map(|i| (g, i)))
    }
}

/// Lay out groups of tiles (their sizes in cells) in a tile area `width`
/// wide: as many bands as fit, each group in the band that is shortest so
/// far, so they stack like bricks.
pub fn mosaic(width: f32, groups: &[Vec<(usize, usize)>]) -> Mosaic {
    let band_min = BAND_COLS as f32 * CELL_MIN + (BAND_COLS - 1) as f32 * TILE_GAP;
    let bands = (((width + BAND_GAP) / (band_min + BAND_GAP)) as usize).clamp(1, 4);
    let band_w = (width - (bands - 1) as f32 * BAND_GAP) / bands as f32;
    let cell = ((band_w - (BAND_COLS - 1) as f32 * TILE_GAP) / BAND_COLS as f32).clamp(CELL_MIN.min(band_w / 4.0), CELL_MAX);
    let step = cell + TILE_GAP;
    let mut heights = vec![0.0f32; bands];
    let mut m = Mosaic { cell, bands, ..Default::default() };
    for sizes in groups {
        let (at, rows) = pack(sizes, BAND_COLS);
        let b = (0..bands).min_by(|&a, &c| heights[a].total_cmp(&heights[c])).unwrap_or(0);
        let x = b as f32 * (band_w + BAND_GAP);
        let y = heights[b] + if heights[b] > 0.0 { GROUP_GAP } else { 0.0 };
        m.headers.push(Rect::new(x, y, band_w, GROUP_HEAD));
        let top = y + GROUP_HEAD;
        m.tiles.push(
            sizes
                .iter()
                .zip(&at)
                .map(|(&(w, h), &(c, r))| {
                    let (w, h) = (w.clamp(1, BAND_COLS), h.max(1));
                    Rect::new(x + c as f32 * step, top + r as f32 * step, w as f32 * step - TILE_GAP, h as f32 * step - TILE_GAP)
                })
                .collect(),
        );
        let body = if rows == 0 { cell } else { rows as f32 * step - TILE_GAP };
        m.empty.push((rows == 0).then(|| Rect::new(x, top, band_w, cell)));
        heights[b] = top + body;
    }
    m.height = heights.iter().copied().fold(0.0, f32::max);
    m
}

/// Lay boxes of these widths left to right in `row`, `gap` apart; those
/// that don't fit are left out (empty).
pub fn row_of(row: Rect, widths: &[f32], gap: f32) -> Vec<Rect> {
    let mut x = row.x;
    widths
        .iter()
        .map(|&w| {
            let r = if x + w <= row.right() + 0.5 { Rect::new(x, row.y, w, row.h) } else { Rect::default() };
            x += w + gap;
            r
        })
        .collect()
}

/// The box nearest `from` in direction `dir`, among `rects` (arrow keys
/// on a page of odd-sized things). Boxes straight ahead win over those off
/// to the side.
pub fn nearest(rects: &[Rect], from: usize, dir: Dir) -> Option<usize> {
    let a = *rects.get(from)?;
    let (ax, ay) = (a.x + a.w / 2.0, a.y + a.h / 2.0);
    rects
        .iter()
        .enumerate()
        .filter(|&(i, r)| i != from && r.w > 0.0)
        .filter_map(|(i, r)| {
            let (dx, dy) = (r.x + r.w / 2.0 - ax, r.y + r.h / 2.0 - ay);
            // Ahead by more than a sliver, along the direction.
            let (along, side, overlap) = match dir {
                Dir::Right => (dx, dy, r.y < a.bottom() && r.bottom() > a.y),
                Dir::Left => (-dx, dy, r.y < a.bottom() && r.bottom() > a.y),
                Dir::Down => (dy, dx, r.x < a.right() && r.right() > a.x),
                Dir::Up => (-dy, dx, r.x < a.right() && r.right() > a.x),
            };
            (along > 1.0).then(|| (i, along + side.abs() * if overlap { 0.5 } else { 3.0 }))
        })
        .min_by(|a, b| a.1.total_cmp(&b.1))
        .map(|(i, _)| i)
}

/// Where a pin dragged over `r` lands at `pt`: its left quarter before
/// it, its right quarter after it, the middle onto it (a folder).
pub fn drop_zone(r: Rect, pt: Point) -> Drop {
    let f = if r.w > 0.0 { (pt.x - r.x) / r.w } else { 0.5 };
    if f < 0.25 {
        Drop::Before
    } else if f > 0.75 {
        Drop::After
    } else {
        Drop::Onto
    }
}

/// An open app folder, over Start.
#[derive(Debug, Clone, PartialEq)]
pub struct FolderView {
    pub card: Rect,
    /// Its name (click to rename).
    pub title: Rect,
    pub cells: Vec<Rect>,
}

pub const FOLDER_CELL: f32 = 96.0;

/// An open folder of `n` apps, centred in `bounds`: four to a row.
pub fn folder_view(bounds: Rect, n: usize) -> FolderView {
    let cols = n.clamp(3, 4);
    let rows = n.div_ceil(cols).max(1);
    let (pad, head) = (20.0, 44.0);
    let w = (cols as f32 * FOLDER_CELL + 2.0 * pad).min(bounds.w - 24.0);
    let h = (head + rows as f32 * FOLDER_CELL + 2.0 * pad).min(bounds.h - 24.0);
    let card = Rect::new((bounds.x + (bounds.w - w) / 2.0).round(), (bounds.y + (bounds.h - h) / 2.0).round(), w, h);
    let title = Rect::new(card.x + pad, card.y + pad - 4.0, card.w - 2.0 * pad, head - 8.0);
    let cw = (card.w - 2.0 * pad) / cols as f32;
    let cells = (0..n)
        .map(|i| Rect::new(card.x + pad + (i % cols) as f32 * cw, card.y + pad + head + (i / cols) as f32 * FOLDER_CELL, cw, FOLDER_CELL))
        .collect();
    FolderView { card, title, cells }
}

// ---------------------------------------------------------------- layouts

/// What Start shows besides the pins, which changes its layout.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Opts {
    /// Live tiles and cards.
    pub live: bool,
    /// Suggestion chips.
    pub suggestions: bool,
    /// Recent files ("Jump back in").
    pub recent: bool,
    /// Pinned apps to a row (Spotlight and Deck grids).
    pub columns: usize,
}

impl Default for Opts {
    fn default() -> Self {
        Opts { live: true, suggestions: true, recent: true, columns: 6 }
    }
}

pub const SPOT_SEARCH_H: f32 = 56.0;
pub const MOSAIC_SEARCH_H: f32 = 48.0;
pub const CHIP_H: f32 = 36.0;
/// Spotlight's two-line suggestion cards.
pub const SUGGEST_H: f32 = 50.0;
pub const TAB_H: f32 = 32.0;
/// Spotlight's file cards: a page preview over the name.
pub const THUMB_H: f32 = 128.0;
pub const STRIP_H: f32 = 56.0;
/// Deck's Now pane.
pub const NOW_W: f32 = 300.0;
/// Deck's "Picked up from your day" cards.
pub const PICKED_H: f32 = 60.0;
/// The best match, large, above Spotlight's results.
pub const BEST_H: f32 = 156.0;
/// At most this many rows of pins in Spotlight and Deck.
pub const GRID_ROWS: usize = 4;

/// Split `r` into `n` boxes across, `gap` apart.
pub fn across(r: Rect, n: usize, gap: f32) -> Vec<Rect> {
    if n == 0 {
        return Vec::new();
    }
    let w = (r.w - gap * (n - 1) as f32) / n as f32;
    (0..n).map(|i| Rect::new(r.x + i as f32 * (w + gap), r.y, w, r.h)).collect()
}

/// A grid of pin cells, `cols` across and `rows` down, from `top`.
fn grid(x: f32, top: f32, w: f32, cols: usize, rows: usize) -> Vec<Rect> {
    let cw = w / cols as f32;
    (0..cols * rows).map(|i| Rect::new(x + (i % cols) as f32 * cw, top + (i / cols) as f32 * CELL_H, cw, CELL_H)).collect()
}

/// The footer: the user at the left; Settings, then lock | restart |
/// power at the right.
fn footer(l: &mut StartLayout, w: f32, h: f32) {
    l.footer = Rect::new(0.0, h - FOOTER_H, w, FOOTER_H);
    let (bw, bh) = (46.0, crate::start::BUTTON);
    let by = l.footer.y + (FOOTER_H - bh) / 2.0;
    l.power = Rect::new(w - PAD - bw, by, bw, bh);
    l.restart = Rect::new(l.power.x - bw - 2.0, by, bw, bh);
    l.lock = Rect::new(l.restart.x - bw - 2.0, by, bw, bh);
    l.settings = Rect::new(l.lock.x - 10.0 - bh, by, bh, bh);
    let ux = PAD - 8.0;
    l.user = Rect::new(ux, l.footer.y + (FOOTER_H - 48.0) / 2.0, (l.settings.x - 12.0 - ux).clamp(0.0, 300.0), 48.0);
}

/// Where everything goes for `style` in a `w` x `h` Start.
pub fn layout(style: StartStyle, w: f32, h: f32, o: Opts) -> StartLayout {
    match style {
        StartStyle::Mosaic => mosaic_layout(w, h, o),
        StartStyle::Spotlight => spotlight_layout(w, h, o),
        StartStyle::Deck => deck_layout(w, h, o),
        StartStyle::Classic => crate::start::layout(w, h, o.columns),
    }
}

/// Mosaic: search and All apps across the top, the suggestion chips under
/// them, then the tile groups, scrolling. Search puts the results at the
/// left and the preview at the right.
pub fn mosaic_layout(w: f32, h: f32, o: Opts) -> StartLayout {
    let mut l = StartLayout { style: StartStyle::Mosaic, width: w, height: h, columns: BAND_COLS, ..Default::default() };
    footer(&mut l, w, h);
    let all_w = 124.0;
    l.search = Rect::new(PAD, PAD, (w - 2.0 * PAD - all_w - 10.0).max(0.0), MOSAIC_SEARCH_H);
    l.header_button = Rect::new(l.search.right() + 10.0, PAD, all_w, MOSAIC_SEARCH_H);
    let row = Rect::new(PAD, l.search.bottom() + 14.0, w - 2.0 * PAD, CHIP_H);
    l.filters = row;
    let mut top = l.search.bottom() + 16.0;
    if o.suggestions {
        l.chips_label = Rect::new(row.x, row.y, 96.0, CHIP_H);
        l.chips = across(Rect::new(l.chips_label.right() + 4.0, row.y, row.right() - l.chips_label.right() - 4.0, CHIP_H), 3, 8.0);
        top = row.bottom() + 16.0;
    }
    let bottom = l.footer.y - 8.0;
    l.tiles = Rect::new(PAD, top, w - 2.0 * PAD, (bottom - top).max(0.0));
    l.apps_list = Rect::new(PAD - 8.0, top, w - 2.0 * PAD + 16.0, (bottom - top).max(0.0));
    // Search: the filters sit where the chips were, the list under them.
    let list_top = row.bottom() + 12.0;
    let list_w = ((w - 2.0 * PAD) * 0.52).round();
    l.results_list = Rect::new(PAD - 8.0, list_top, list_w + 8.0, (bottom - list_top).max(0.0));
    l.preview = Rect::new(PAD + list_w + 16.0, list_top, (w - PAD - (PAD + list_w + 16.0)).max(0.0), (bottom - list_top).max(0.0));
    l
}

/// Mosaic's height for a tile area `content` tall, no taller than needed.
pub fn mosaic_height(content: f32, o: Opts) -> f32 {
    let top = PAD + MOSAIC_SEARCH_H + 16.0 + if o.suggestions { CHIP_H + 14.0 } else { 0.0 };
    (top + content.max(CELL_MIN + GROUP_HEAD) + 8.0 + 8.0 + FOOTER_H).ceil()
}

/// Spotlight: a big search box (with the filters in it), the files you
/// were in, suggested apps, the pins in tabs, and a strip of live cards.
pub fn spotlight_layout(w: f32, h: f32, o: Opts) -> StartLayout {
    let cols = o.columns.clamp(4, 8);
    let mut l = StartLayout { style: StartStyle::Spotlight, width: w, height: h, columns: cols, ..Default::default() };
    footer(&mut l, w, h);
    let cw = w - 2.0 * PAD;
    l.search = Rect::new(PAD, PAD, cw, SPOT_SEARCH_H);
    l.filters = Rect::new(l.search.right() - 14.0 - 232.0, l.search.y + 14.0, 232.0, 28.0);
    let mut y = l.search.bottom();
    if o.recent {
        l.recent_header = Rect::new(PAD, y + 20.0, cw, 24.0);
        l.recent = across(Rect::new(PAD, l.recent_header.bottom() + 8.0, cw, THUMB_H), 3, 12.0);
        y = l.recent_header.bottom() + 8.0 + THUMB_H;
    }
    if o.suggestions {
        l.chips_label = Rect::new(PAD, y + 18.0, cw, 24.0);
        l.chips = across(Rect::new(PAD, l.chips_label.bottom() + 8.0, cw, SUGGEST_H), 3, 10.0);
        y = l.chips_label.bottom() + 8.0 + SUGGEST_H;
    }
    l.tabs = Rect::new(PAD, y + 18.0, cw - 112.0, TAB_H);
    l.header_button = Rect::new(w - PAD - 104.0, l.tabs.y, 104.0, TAB_H);
    let grid_top = l.tabs.bottom() + 8.0;
    let mut bottom = l.footer.y - 10.0;
    if o.live {
        l.strip = across(Rect::new(PAD, l.footer.y - 12.0 - STRIP_H, cw, STRIP_H), 3, 10.0);
        bottom = l.footer.y - 12.0 - STRIP_H - 10.0;
    }
    let rows = (((bottom - grid_top) / CELL_H).max(0.0) as usize).clamp(1, GRID_ROWS);
    l.pins = grid(PAD, grid_top, cw, cols, rows);
    let below = l.search.bottom() + 16.0;
    let list_bottom = l.footer.y - 8.0;
    // All apps: a title row with Back at its right, the list under it.
    let apps_top = below + TAB_H + 8.0;
    l.apps_list = Rect::new(PAD - 8.0, apps_top, cw + 16.0, (list_bottom - apps_top).max(0.0));
    l.preview = Rect::new(PAD, below, cw, BEST_H);
    let rt = l.preview.bottom() + 10.0;
    l.results_list = Rect::new(PAD - 8.0, rt, cw + 16.0, (list_bottom - rt).max(0.0));
    l
}

/// Spotlight's height for `rows` rows of pins.
pub fn spotlight_height(rows: usize, o: Opts) -> f32 {
    let mut y = PAD + SPOT_SEARCH_H;
    if o.recent {
        y += 20.0 + 24.0 + 8.0 + THUMB_H;
    }
    if o.suggestions {
        y += 18.0 + 24.0 + 8.0 + SUGGEST_H;
    }
    y += 18.0 + TAB_H + 8.0 + rows.clamp(1, GRID_ROWS) as f32 * CELL_H + 10.0;
    if o.live {
        y += STRIP_H + 12.0;
    }
    (y + FOOTER_H + 2.0).ceil()
}

/// Deck: the Now pane at the left (the time, what plays, what is next and
/// quick toggles); search, the pins in tabs and the files you were in at
/// the right. Search turns the Now pane into the preview.
pub fn deck_layout(w: f32, h: f32, o: Opts) -> StartLayout {
    let cols = o.columns.clamp(4, 8);
    let mut l = StartLayout { style: StartStyle::Deck, width: w, height: h, columns: cols, ..Default::default() };
    footer(&mut l, w, h);
    let now_w = NOW_W.min(w * 0.4);
    l.now = Rect::new(0.0, 0.0, now_w, l.footer.y);
    l.side = l.now;
    let nw = now_w - 2.0 * PAD;
    l.greeting = Rect::new(PAD, PAD - 2.0, nw, 20.0);
    l.clock = Rect::new(PAD, l.greeting.bottom(), nw, 60.0);
    l.name = Rect::new(PAD, l.clock.bottom(), nw, 22.0);
    let mut y = l.name.bottom() + 16.0;
    if o.live {
        l.media = Rect::new(PAD, y, nw, 116.0);
        l.next = Rect::new(PAD, l.media.bottom() + 10.0, nw, 62.0);
        y = l.next.bottom() + 10.0;
    }
    l.toggles = across(Rect::new(PAD, y, nw, 56.0), 3, 8.0);
    l.focus_chip = l.toggles[0];
    l.preview = Rect::new(PAD, PAD, nw, (l.now.h - 2.0 * PAD).max(0.0));

    let x0 = now_w + PAD;
    let rw = (w - PAD - x0).max(0.0);
    l.search = Rect::new(x0, PAD, rw, crate::start::SEARCH_H);
    l.tabs = Rect::new(x0, l.search.bottom() + 16.0, (rw - 112.0).max(0.0), TAB_H);
    l.header_button = Rect::new(x0 + rw - 104.0, l.tabs.y, 104.0, TAB_H);
    l.filters = Rect::new(x0, l.tabs.y, rw, TAB_H);
    let grid_top = l.tabs.bottom() + 8.0;
    let mut bottom = l.footer.y - 10.0;
    if o.recent {
        let cy = l.footer.y - 14.0 - PICKED_H;
        l.recent_header = Rect::new(x0, cy - 8.0 - 24.0, rw, 24.0);
        l.recent = across(Rect::new(x0, cy, rw, PICKED_H), 3, 10.0);
        bottom = l.recent_header.y - 10.0;
    }
    let rows = (((bottom - grid_top) / CELL_H).max(0.0) as usize).clamp(1, GRID_ROWS);
    l.pins = grid(x0, grid_top, rw, cols, rows);
    let list_bottom = l.footer.y - 8.0;
    l.apps_list = Rect::new(x0 - 8.0, grid_top, rw + 16.0, (list_bottom - grid_top).max(0.0));
    l.results_list = l.apps_list;
    l
}

/// Deck's height for `rows` rows of pins: the taller of its two sides.
pub fn deck_height(rows: usize, o: Opts) -> f32 {
    let right = PAD
        + crate::start::SEARCH_H
        + 16.0
        + TAB_H
        + 8.0
        + rows.clamp(1, GRID_ROWS) as f32 * CELL_H
        + 10.0
        + if o.recent { 24.0 + 8.0 + PICKED_H + 14.0 } else { 0.0 };
    let left = PAD + 20.0 + 60.0 + 22.0 + 16.0 + if o.live { 116.0 + 10.0 + 62.0 + 10.0 } else { 0.0 } + 56.0 + 18.0;
    (right.max(left) + FOOTER_H).ceil()
}

// ---------------------------------------------------------------- search

/// What a search result is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ResultKind {
    App,
    Setting,
    File,
    Folder,
    /// Run what was typed.
    Command,
}

/// The filter chips over the results.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Filter {
    #[default]
    All,
    Apps,
    Files,
    Settings,
}

impl Filter {
    pub const ALL: [Filter; 4] = [Filter::All, Filter::Apps, Filter::Files, Filter::Settings];

    pub fn name(self) -> &'static str {
        match self {
            Filter::All => tr("All"),
            Filter::Apps => tr("Apps"),
            Filter::Files => tr("Files"),
            Filter::Settings => tr("Settings"),
        }
    }

    pub fn keeps(self, k: ResultKind) -> bool {
        match self {
            Filter::All => true,
            Filter::Apps => k == ResultKind::App,
            Filter::Files => matches!(k, ResultKind::File | ResultKind::Folder),
            Filter::Settings => k == ResultKind::Setting,
        }
    }

    /// The next filter (Tab in search), round.
    pub fn next(self, back: bool) -> Filter {
        let i = Self::ALL.iter().position(|&f| f == self).unwrap_or(0);
        let n = Self::ALL.len();
        Self::ALL[if back { (i + n - 1) % n } else { (i + 1) % n }]
    }
}

/// A heading in the results.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Section {
    Best,
    Apps,
    Settings,
    Files,
    Command,
}

impl Section {
    pub fn title(self) -> &'static str {
        match self {
            Section::Best => tr("Best match"),
            Section::Apps => tr("Apps"),
            Section::Settings => tr("Settings"),
            Section::Files => tr("Files"),
            Section::Command => tr("Command"),
        }
    }
}

/// A row of the results: a heading, or the result at an index.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Arranged {
    Header(Section),
    Item(usize),
}

/// Group results (in rank order, of these kinds) under headings: with
/// every kind, the best match first, then apps, settings, files and the
/// command; with a filter, only that kind, more of it.
pub fn arrange(kinds: &[ResultKind], filter: Filter) -> Vec<Arranged> {
    let of = |want: &dyn Fn(ResultKind) -> bool, skip: Option<usize>, max: usize| -> Vec<usize> {
        kinds.iter().enumerate().filter(|&(i, &k)| Some(i) != skip && want(k)).map(|(i, _)| i).take(max).collect()
    };
    let mut out = Vec::new();
    let mut push = |section: Section, items: Vec<usize>| {
        if !items.is_empty() {
            out.push(Arranged::Header(section));
            out.extend(items.into_iter().map(Arranged::Item));
        }
    };
    match filter {
        Filter::All => {
            let best = kinds.iter().position(|&k| k != ResultKind::Command);
            if let Some(b) = best {
                push(Section::Best, vec![b]);
            }
            push(Section::Apps, of(&|k| k == ResultKind::App, best, 12));
            push(Section::Settings, of(&|k| k == ResultKind::Setting, best, 8));
            push(Section::Files, of(&|k| matches!(k, ResultKind::File | ResultKind::Folder), best, 8));
            push(Section::Command, of(&|k| k == ResultKind::Command, None, 2));
        }
        Filter::Apps => push(Section::Apps, of(&|k| k == ResultKind::App, None, 40)),
        Filter::Files => push(Section::Files, of(&|k| matches!(k, ResultKind::File | ResultKind::Folder), None, 40)),
        Filter::Settings => push(Section::Settings, of(&|k| k == ResultKind::Setting, None, 40)),
    }
    out
}

/// What the preview offers for a result.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Action {
    Open,
    RunAsAdmin,
    OpenLocation,
    CopyPath,
    Pin,
    Unpin,
}

/// A key that runs an action from the search box.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Key {
    Enter,
    Char(char),
}

impl Action {
    pub fn label(self) -> &'static str {
        match self {
            Action::Open => tr("Open"),
            Action::RunAsAdmin => tr("Run as administrator"),
            Action::OpenLocation => tr("Open file location"),
            Action::CopyPath => tr("Copy path"),
            Action::Pin => tr("Pin to Start"),
            Action::Unpin => tr("Unpin from Start"),
        }
    }

    /// Its shortcut, as shown: (Ctrl, Shift, key).
    pub fn shortcut(self) -> (bool, bool, Key) {
        match self {
            Action::Open => (false, false, Key::Enter),
            Action::RunAsAdmin => (true, true, Key::Enter),
            Action::OpenLocation => (true, false, Key::Enter),
            Action::CopyPath => (true, true, Key::Char('C')),
            Action::Pin | Action::Unpin => (true, false, Key::Char('P')),
        }
    }

    /// Its shortcut as text: "Ctrl+Shift+Enter".
    pub fn keys(self) -> String {
        let (ctrl, shift, key) = self.shortcut();
        let mut s = String::new();
        if ctrl {
            s.push_str(tr("Ctrl"));
            s.push('+');
        }
        if shift {
            s.push_str(tr("Shift"));
            s.push('+');
        }
        match key {
            Key::Enter => s.push_str(tr("Enter")),
            Key::Char(c) => s.push(c),
        }
        s
    }
}

/// The actions for a result of `kind` (`pinned`: an app already on Start).
pub fn actions(kind: ResultKind, pinned: bool) -> Vec<Action> {
    let pin = if pinned { Action::Unpin } else { Action::Pin };
    match kind {
        ResultKind::App => vec![Action::Open, Action::RunAsAdmin, Action::OpenLocation, pin],
        ResultKind::File => vec![Action::Open, Action::OpenLocation, Action::CopyPath],
        ResultKind::Folder => vec![Action::Open, Action::CopyPath],
        ResultKind::Setting => vec![Action::Open],
        ResultKind::Command => vec![Action::Open, Action::RunAsAdmin],
    }
}

/// The action among `offered` that this key press runs.
pub fn action_for(offered: &[Action], ctrl: bool, shift: bool, key: Key) -> Option<Action> {
    let key = match key {
        Key::Char(c) => Key::Char(c.to_ascii_uppercase()),
        k => k,
    };
    offered.iter().copied().find(|a| a.shortcut() == (ctrl, shift, key))
}

// ---------------------------------------------------------------- suggestions

/// Why an app is suggested.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Why {
    /// You open it around this time of day.
    Usual,
    /// Installed in the last week and not opened yet.
    New,
    /// Opened lately.
    Again,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Suggestion {
    pub id: String,
    pub why: Why,
    /// When it was last opened (for [`Why::Again`]).
    pub last: u64,
}

impl Suggestion {
    /// "You open it around now", "New", "Opened 2 h ago".
    pub fn reason(&self, now: u64) -> String {
        match self.why {
            Why::Usual => tr("You open it around now").into(),
            Why::New => tr("New").into(),
            Why::Again => tr_fmt("Opened {ago}", &[("ago", &crate::start::ago(now.saturating_sub(self.last)).to_lowercase())]),
        }
    }
}

/// How often `hours` says an app is opened around `hour`: the hour
/// itself counts double, the ones beside it once.
fn around(hours: &[u8; 24], hour: u32) -> u32 {
    let h = (hour % 24) as usize;
    hours[(h + 23) % 24] as u32 + 2 * hours[h] as u32 + hours[(h + 1) % 24] as u32
}

/// Up to `n` apps to suggest now, from what this PC saw: the apps opened
/// around this hour, then an app new this week, then the apps opened in
/// the last three days. Nothing leaves the PC.
pub fn suggest(st: &StartState, apps: &[App], hour: u32, now: u64, n: usize) -> Vec<Suggestion> {
    let installed = |id: &str| apps.iter().any(|a| a.id == id);
    let mut usual: Vec<(&String, u32)> = st
        .usage
        .iter()
        .filter(|(id, _)| installed(id))
        .map(|(id, u)| (id, around(&u.hours, hour)))
        .filter(|&(_, score)| score >= 4)
        .collect();
    usual.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(b.0)));
    let week = 7 * 24 * 3600;
    let mut new: Vec<(&String, u64)> = st
        .seen
        .iter()
        .filter(|&(id, &t)| t > 0 && now.saturating_sub(t) < week && installed(id) && st.usage.get(id).is_none_or(|u| u.count == 0))
        .map(|(id, &t)| (id, t))
        .collect();
    new.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(b.0)));
    let mut again: Vec<(&String, u64)> = st
        .usage
        .iter()
        .filter(|(id, u)| u.count > 0 && now.saturating_sub(u.last) < 3 * 24 * 3600 && installed(id))
        .map(|(id, u)| (id, u.last))
        .collect();
    again.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(b.0)));

    let last_of = |id: &str| st.usage.get(id).map_or(0, |u| u.last);
    let mut out: Vec<Suggestion> = Vec::new();
    let mut add = |id: &String, why: Why| {
        if out.len() < n && !out.iter().any(|s| &s.id == id) {
            out.push(Suggestion { id: id.clone(), why, last: last_of(id) });
        }
    };
    let mut usual_it = usual.iter();
    if let Some((id, _)) = usual_it.next() {
        add(id, Why::Usual);
    }
    if let Some((id, _)) = new.first() {
        add(id, Why::New);
    }
    for (id, _) in usual_it {
        add(id, Why::Usual);
    }
    for (id, _) in &again {
        add(id, Why::Again);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::start::{PinItem, Usage};

    fn app(id: &str) -> App {
        App { id: id.into(), name: id.to_uppercase(), target: None, packaged: false }
    }

    #[test]
    fn tiles_pack_densely() {
        // A 2x2, a 2x2, a 4x1 and a 2x1: two rows, then a row, then a row.
        let (at, rows) = pack(&[(2, 2), (2, 2), (4, 1), (2, 1)], 4);
        assert_eq!(at, [(0, 0), (2, 0), (0, 2), (0, 3)]);
        assert_eq!(rows, 4);
        // Small tiles fill the gap beside a large one.
        let (at, rows) = pack(&[(2, 2), (1, 1), (1, 1), (1, 1), (1, 1), (1, 1)], 4);
        assert_eq!(at, [(0, 0), (2, 0), (3, 0), (2, 1), (3, 1), (0, 2)]);
        assert_eq!(rows, 3);
        // Too wide for the columns: clamped, still placed.
        assert_eq!(pack(&[(6, 1)], 4), (vec![(0, 0)], 1));
        assert_eq!(pack(&[], 4), (vec![], 0));
    }

    #[test]
    fn groups_stack_like_bricks() {
        let today = vec![(2, 2), (2, 2), (4, 1), (2, 1)];
        let pinned = vec![(1, 1); 12];
        let work = vec![(2, 1), (1, 1)];
        let m = mosaic(732.0, &[today, pinned, work]);
        assert_eq!(m.bands, 2);
        assert!(m.cell >= CELL_MIN && m.cell <= CELL_MAX, "{}", m.cell);
        // Today in the first band, Pinned in the second, Work under the
        // shorter of the two (Pinned: three rows against Today's four).
        assert_eq!(m.headers[0].x, 0.0);
        assert!(m.headers[1].x > 300.0);
        assert_eq!(m.headers[2].x, m.headers[1].x);
        assert!(m.headers[2].y > m.tiles[1].last().unwrap().bottom());
        // Nothing overlaps, everything is inside the width.
        let all: Vec<Rect> = m.tiles.iter().flatten().copied().collect();
        for (i, a) in all.iter().enumerate() {
            assert!(a.right() <= 732.5, "{a:?}");
            for b in &all[i + 1..] {
                assert!(!(a.x < b.right() && b.x < a.right() && a.y < b.bottom() && b.y < a.bottom()), "{a:?} {b:?}");
            }
        }
        assert!(m.height >= m.headers[0].bottom() + 4.0 * m.cell);
        assert_eq!(m.tile_at(Point::new(m.tiles[1][0].x + 2.0, m.tiles[1][0].y + 2.0)), Some((1, 0)));
        // An empty group keeps a drop area.
        let m = mosaic(400.0, &[vec![]]);
        assert_eq!(m.bands, 1);
        assert!(m.empty[0].is_some());
    }

    #[test]
    fn rows_and_arrows() {
        let r = row_of(Rect::new(10.0, 0.0, 200.0, 30.0), &[80.0, 80.0, 80.0], 8.0);
        assert_eq!(r[0].x, 10.0);
        assert_eq!(r[1].x, 98.0);
        assert!(r[2].is_empty(), "the third doesn't fit");
        // A large tile at the left, two small ones stacked at its right.
        let rects = [Rect::new(0.0, 0.0, 100.0, 100.0), Rect::new(110.0, 0.0, 45.0, 45.0), Rect::new(110.0, 55.0, 45.0, 45.0)];
        assert_eq!(nearest(&rects, 0, Dir::Right), Some(1));
        assert_eq!(nearest(&rects, 1, Dir::Down), Some(2));
        assert_eq!(nearest(&rects, 2, Dir::Left), Some(0));
        assert_eq!(nearest(&rects, 0, Dir::Left), None);
        let r = Rect::new(0.0, 0.0, 100.0, 80.0);
        assert_eq!(drop_zone(r, Point::new(10.0, 40.0)), Drop::Before);
        assert_eq!(drop_zone(r, Point::new(50.0, 40.0)), Drop::Onto);
        assert_eq!(drop_zone(r, Point::new(90.0, 40.0)), Drop::After);
    }

    #[test]
    fn folders_open_in_the_middle() {
        let b = Rect::new(0.0, 0.0, 800.0, 700.0);
        let f = folder_view(b, 6);
        assert_eq!(f.cells.len(), 6);
        assert!((f.card.x + f.card.w / 2.0 - 400.0).abs() <= 1.0);
        assert!(f.cells.iter().all(|c| c.x >= f.card.x && c.right() <= f.card.right() + 0.5 && c.bottom() <= f.card.bottom() + 0.5));
        assert_eq!(f.cells[4].y, f.cells[0].y + FOLDER_CELL);
    }

    fn no_overlap(rects: &[Rect]) {
        let rects: Vec<&Rect> = rects.iter().filter(|r| r.w > 0.0 && r.h > 0.0).collect();
        for (i, a) in rects.iter().enumerate() {
            for b in &rects[i + 1..] {
                assert!(
                    !(a.x < b.right() - 0.5 && b.x < a.right() - 0.5 && a.y < b.bottom() - 0.5 && b.y < a.bottom() - 0.5),
                    "{a:?} overlaps {b:?}"
                );
            }
        }
    }

    fn parts(l: &StartLayout) -> Vec<Rect> {
        let mut v = vec![
            l.search,
            l.header_button,
            l.tabs,
            l.tiles,
            l.recent_header,
            l.chips_label,
            l.user,
            l.settings,
            l.lock,
            l.restart,
            l.power,
        ];
        v.extend(&l.chips);
        v.extend(&l.recent);
        v.extend(&l.strip);
        v.extend(&l.pins);
        v.extend(&l.toggles);
        v.extend([l.clock, l.media, l.next, l.greeting, l.name]);
        v
    }

    #[test]
    fn every_style_fits_without_overlaps() {
        let o = Opts::default();
        for (style, w, h) in [
            (StartStyle::Mosaic, 780.0, mosaic_height(420.0, o)),
            (StartStyle::Spotlight, 640.0, spotlight_height(2, o)),
            (StartStyle::Deck, 920.0, deck_height(3, o)),
        ] {
            let l = layout(style, w, h, o);
            assert_eq!(l.style, style);
            no_overlap(&parts(&l));
            for r in parts(&l).iter().filter(|r| r.w > 0.0) {
                assert!(r.x >= -0.5 && r.right() <= w + 0.5 && r.y >= -0.5 && r.bottom() <= h + 0.5, "{style:?}: {r:?} outside {w}x{h}");
            }
            assert!(l.search.w > 200.0, "{style:?}");
            assert!(l.results_list.h > 150.0, "{style:?}: {:?}", l.results_list);
            assert!(l.footer.y > l.search.bottom());
        }
        // Spotlight's natural height holds the rows asked for; Deck's too.
        assert_eq!(spotlight_layout(640.0, spotlight_height(2, o), o).pins.len(), 2 * 6);
        assert_eq!(deck_layout(920.0, deck_height(3, o), o).pins.len(), 3 * 6);
        // Without live cards and suggestions there is more room for pins.
        let bare = Opts { live: false, suggestions: false, ..o };
        let l = spotlight_layout(640.0, 700.0, bare);
        assert!(l.strip.is_empty() && l.chips.is_empty());
        assert!(l.pins.len() > spotlight_layout(640.0, 700.0, o).pins.len());
        assert!(deck_layout(920.0, 560.0, bare).media.is_empty());
        // Mosaic's search: the list at the left, the preview at the right.
        let m = mosaic_layout(780.0, 700.0, o);
        assert!(m.preview.x > m.results_list.right() && m.preview.right() <= 780.0 - PAD + 0.5);
        // Spotlight's filters are inside its search box.
        let s = spotlight_layout(640.0, 700.0, o);
        assert!(s.filters.x > s.search.x && s.filters.right() < s.search.right() && s.filters.bottom() < s.search.bottom());
    }

    #[test]
    fn full_screen_moves_every_part() {
        let mut l = deck_layout(920.0, 600.0, Opts::default());
        let before = l.clone();
        l.offset(100.0, 50.0);
        assert_eq!(l.now.x, before.now.x + 100.0);
        assert_eq!(l.toggles[2].y, before.toggles[2].y + 50.0);
        assert_eq!(l.preview.x, before.preview.x + 100.0);
    }

    #[test]
    fn results_are_grouped_and_filtered() {
        use Arranged::*;
        use ResultKind::*;
        let kinds = [App, Setting, App, File, Folder, Setting, Command];
        assert_eq!(
            arrange(&kinds, Filter::All),
            [
                Header(Section::Best),
                Item(0),
                Header(Section::Apps),
                Item(2),
                Header(Section::Settings),
                Item(1),
                Item(5),
                Header(Section::Files),
                Item(3),
                Item(4),
                Header(Section::Command),
                Item(6)
            ]
        );
        assert_eq!(arrange(&kinds, Filter::Apps), [Header(Section::Apps), Item(0), Item(2)]);
        assert_eq!(arrange(&kinds, Filter::Files), [Header(Section::Files), Item(3), Item(4)]);
        assert_eq!(arrange(&[Command], Filter::All), [Header(Section::Command), Item(0)]);
        assert!(arrange(&[Command], Filter::Settings).is_empty());
        assert_eq!(Filter::All.next(false), Filter::Apps);
        assert_eq!(Filter::All.next(true), Filter::Settings);
    }

    #[test]
    fn actions_and_their_keys() {
        let a = actions(ResultKind::App, false);
        assert_eq!(a, [Action::Open, Action::RunAsAdmin, Action::OpenLocation, Action::Pin]);
        assert!(actions(ResultKind::App, true).contains(&Action::Unpin));
        assert_eq!(action_for(&a, false, false, Key::Enter), Some(Action::Open));
        assert_eq!(action_for(&a, true, true, Key::Enter), Some(Action::RunAsAdmin));
        assert_eq!(action_for(&a, true, false, Key::Char('p')), Some(Action::Pin));
        assert_eq!(action_for(&a, true, true, Key::Char('c')), None, "apps have no path to copy here");
        let f = actions(ResultKind::File, false);
        assert_eq!(action_for(&f, true, true, Key::Char('c')), Some(Action::CopyPath));
        assert_eq!(Action::RunAsAdmin.keys(), "Ctrl+Shift+Enter");
    }

    #[test]
    fn suggestions_come_from_local_habits() {
        let apps: Vec<App> = ["mail", "code", "music", "games", "gone"].iter().map(|i| app(i)).collect();
        let mut st = StartState::default();
        let day = 24 * 3600;
        let now = 100 * day;
        // Mail every morning at 9.
        for k in 0..6 {
            st.record_launch_at("mail", now - (10 - k) * day, Some(9));
        }
        // Code in the evening.
        for k in 0..6 {
            st.record_launch_at("code", now - (10 - k) * day, Some(20));
        }
        // Music yesterday.
        st.record_launch_at("music", now - day, Some(14));
        // Games arrived two days ago; the rest were there from the start.
        assert!(st.note_apps(&apps[..4].iter().filter(|a| a.id != "games").cloned().collect::<Vec<_>>(), now - 50 * day));
        assert!(st.note_apps(&apps, now - 2 * day));
        assert!(!st.note_apps(&apps, now));
        assert_eq!(st.seen["mail"], 0);

        let s = suggest(&st, &apps, 9, now, 3);
        assert_eq!(s[0], Suggestion { id: "mail".into(), why: Why::Usual, last: st.usage["mail"].last });
        assert_eq!(s[1].id, "games");
        assert_eq!(s[1].why, Why::New);
        assert_eq!(s[2], Suggestion { id: "music".into(), why: Why::Again, last: now - day });
        assert!(s[2].reason(now).contains("yesterday"), "{}", s[2].reason(now));
        // In the evening, Code leads.
        assert_eq!(suggest(&st, &apps, 21, now, 1)[0].id, "code");
        // An app no longer installed is never suggested.
        st.record_launch_at("zzz", now, Some(9));
        assert!(suggest(&st, &apps, 9, now, 5).iter().all(|s| s.id != "zzz"));
        // Habits fade: a full hour halves every hour.
        let mut u = Usage::default();
        u.hours[3] = 255;
        u.hours[4] = 10;
        st.usage.insert("x".into(), u);
        st.record_launch_at("x", now, Some(3));
        assert_eq!((st.usage["x"].hours[3], st.usage["x"].hours[4]), (128, 5));
    }

    #[test]
    fn folders_and_groups() {
        let apps: Vec<App> = ["a", "b", "c", "d"].iter().map(|i| app(i)).collect();
        let mut st = StartState::default();
        for id in ["a", "b", "c", "d"] {
            st.pin(id, &apps);
        }
        // Drop b onto a: a folder of a and b, where a was.
        assert!(st.drop_pin((0, 1), (0, 0), Drop::Onto, &apps));
        assert!(matches!(&st.groups[0].items[0], PinItem::Folder(f) if f.apps == ["a", "b"]));
        assert_eq!(st.groups[0].items.len(), 3);
        // d joins the folder.
        assert!(st.drop_pin((0, 2), (0, 0), Drop::Onto, &apps));
        assert_eq!(st.groups[0].items[0].apps(), ["a", "b", "d"]);
        assert_eq!(st.effective_pins(&apps), ["a", "b", "d", "c"]);
        // Reorder: c before the folder.
        assert!(st.drop_pin((0, 1), (0, 0), Drop::Before, &apps));
        assert_eq!(st.groups[0].items[0], PinItem::App("c".into()));
        // A second group; the folder moves there.
        let g = st.add_group("Work", &apps);
        assert_eq!(g, 1);
        assert!(st.move_to_group((0, 1), 1, &apps));
        assert_eq!(st.groups[1].items[0].apps(), ["a", "b", "d"]);
        assert!(st.rename_folder((1, 0), "Tools", &apps));
        // Take b out: it lands after the folder.
        assert!(st.take_out((1, 0), "b", &apps));
        assert_eq!(st.groups[1].items[1], PinItem::App("b".into()));
        // Unpin d: the folder keeps a alone, so it becomes a.
        assert!(st.unpin("d", &apps));
        assert_eq!(st.groups[1].items[0], PinItem::App("a".into()));
        // Round trip, with a folder, a group, sizes and a hidden tile.
        assert!(st.drop_pin((1, 1), (1, 0), Drop::Onto, &apps));
        st.set_size("c", TileSize::Large);
        st.show_tile(Widget::System, false);
        let back = StartState::parse(&st.to_text());
        assert_eq!(back, st);
        assert_eq!(back.groups[1].title(), "Work");
        assert_eq!(back.groups[0].title(), "Pinned");
        assert_eq!(back.size_of("c"), TileSize::Large);
        assert_eq!(back.size_of("a"), TileSize::Small);
        assert_eq!(back.tiles(), [Widget::Weather, Widget::Calendar, Widget::Media]);
        // Removing a group moves its pins to "Pinned"; "Pinned" stays.
        assert!(!st.remove_group(0, &apps));
        assert!(st.remove_group(1, &apps));
        assert_eq!(st.groups.len(), 1);
        assert!(st.is_pinned("a", &apps) && st.is_pinned("b", &apps));
        // Old files (no groups) still read.
        let old = StartState::parse("custom\t1\npin\tx\npin\ty\nuse\tx\t3\t9\n");
        assert_eq!(old.effective_pins(&apps), ["x", "y"]);
        assert_eq!(old.usage["x"].count, 3);
    }
}
