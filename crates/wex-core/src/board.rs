//! Widget boards: the widgets on the desktop and in the Win+W panel.
//!
//! A board is a grid of square cells. Each widget takes one, two or four of
//! them (small, medium or large) and keeps its own options. Edits (add,
//! move, resize, remove) keep the widgets from overlapping and let them
//! float up into gaps, so the board stays tidy. Boards are saved as JSON.

use crate::i18n::tr;
use serde::{Deserialize, Serialize};

use crate::geom::Rect;
use crate::symbols;

/// A cell's side (DIPs), and the gap between cells.
pub const CELL: f32 = 110.0;
pub const GAP: f32 = 12.0;
/// The narrowest board: two columns, so every widget fits in its smallest size.
pub const MIN_COLS: u16 = 2;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Kind {
    /// The date and the weather through the day.
    Today,
    Battery,
    /// The focus timer.
    Focus,
    /// Processor, memory, GPU, disk and network.
    System,
    Notes,
    Todo,
    /// Events from Windows' calendars and calendar links.
    Agenda,
    /// World clocks.
    Clocks,
    /// What's playing.
    NowPlaying,
    /// A photo frame.
    Photos,
}

impl Kind {
    pub const ALL: [Kind; 10] = [
        Kind::Today,
        Kind::System,
        Kind::Agenda,
        Kind::Clocks,
        Kind::Notes,
        Kind::Todo,
        Kind::NowPlaying,
        Kind::Photos,
        Kind::Focus,
        Kind::Battery,
    ];

    pub fn name(self) -> &'static str {
        match self {
            Kind::Today => tr("Today"),
            Kind::Battery => tr("Battery"),
            Kind::Focus => tr("Focus timer"),
            Kind::System => tr("System monitor"),
            Kind::Notes => tr("Notes"),
            Kind::Todo => "To-do",
            Kind::Agenda => tr("Agenda"),
            Kind::Clocks => tr("World clocks"),
            Kind::NowPlaying => tr("Now playing"),
            Kind::Photos => tr("Photos"),
        }
    }

    /// One line for the gallery.
    pub fn blurb(self) -> &'static str {
        match self {
            Kind::Today => tr("The date and the weather through the day"),
            Kind::Battery => tr("Charge, and whether it is plugged in"),
            Kind::Focus => tr("A focus session with a countdown"),
            Kind::System => tr("Processor, memory, GPU, disks and network, live"),
            Kind::Notes => tr("A note you type right on it"),
            Kind::Todo => tr("A to-do list to tick off"),
            Kind::Agenda => tr("Coming events from your calendars"),
            Kind::Clocks => tr("The time in other cities"),
            Kind::NowPlaying => tr("What's playing, with its controls"),
            Kind::Photos => tr("Pictures from a folder, one after another"),
        }
    }

    pub fn icon(self) -> char {
        match self {
            Kind::Today => symbols::CALENDAR_TODAY,
            Kind::Battery => symbols::BATTERY_FULL,
            Kind::Focus => symbols::TIMER,
            Kind::System => symbols::MONITORING,
            Kind::Notes => symbols::STICKY_NOTE_2,
            Kind::Todo => symbols::CHECKLIST,
            Kind::Agenda => symbols::EVENT,
            Kind::Clocks => symbols::PUBLIC,
            Kind::NowPlaying => symbols::MUSIC_NOTE,
            Kind::Photos => symbols::PHOTO,
        }
    }

    /// The sizes it comes in, smallest first.
    pub fn sizes(self) -> &'static [Size] {
        match self {
            Kind::Battery | Kind::Focus => &[Size::Small],
            Kind::Today | Kind::Notes | Kind::Todo | Kind::Agenda | Kind::NowPlaying => &[Size::Medium, Size::Large],
            Kind::System | Kind::Clocks | Kind::Photos => &[Size::Small, Size::Medium, Size::Large],
        }
    }

    pub fn default_size(self) -> Size {
        match self {
            Kind::Agenda | Kind::Photos => Size::Large,
            Kind::Battery | Kind::Focus => Size::Small,
            _ => Size::Medium,
        }
    }

    /// Its name in files and on the command line.
    pub fn slug(self) -> &'static str {
        match self {
            Kind::Today => "today",
            Kind::Battery => "battery",
            Kind::Focus => "focus",
            Kind::System => "system",
            Kind::Notes => "notes",
            Kind::Todo => "todo",
            Kind::Agenda => "agenda",
            Kind::Clocks => "clocks",
            Kind::NowPlaying => "now-playing",
            Kind::Photos => "photos",
        }
    }

    pub fn from_slug(s: &str) -> Option<Kind> {
        Self::ALL.into_iter().find(|k| k.slug() == s.trim())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
#[serde(rename_all = "kebab-case")]
pub enum Size {
    /// One cell.
    Small,
    /// Two cells side by side.
    #[default]
    Medium,
    /// Two by two.
    Large,
}

impl Size {
    /// Columns and rows.
    pub fn cells(self) -> (u16, u16) {
        match self {
            Size::Small => (1, 1),
            Size::Medium => (2, 1),
            Size::Large => (2, 2),
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Size::Small => tr("Small"),
            Size::Medium => tr("Medium"),
            Size::Large => tr("Large"),
        }
    }
}

/// What the system monitor shows.
pub mod meter {
    pub const CPU: u8 = 1;
    pub const MEMORY: u8 = 2;
    pub const GPU: u8 = 4;
    pub const DISK: u8 = 8;
    pub const NETWORK: u8 = 16;
    pub const ALL: u8 = 31;
    pub const LIST: [(u8, &str); 5] = [(CPU, "Processor"), (MEMORY, "Memory"), (GPU, "GPU"), (DISK, "Disk"), (NETWORK, "Network")];
}

/// A widget's own options. Each kind reads the ones it has.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Opts {
    /// System monitor: [`meter`] flags.
    pub meters: u8,
    /// World clocks: a clock face on the small size, and beside the list.
    pub analog: bool,
    /// Agenda: how many days ahead.
    pub days: u8,
    /// Photos: minutes per picture.
    pub minutes: u16,
    /// To-do: ticked items stay in the list (struck through).
    pub keep_done: bool,
}

impl Default for Opts {
    fn default() -> Self {
        Opts { meters: meter::ALL, analog: true, days: 7, minutes: 5, keep_done: true }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Item {
    /// Unique on its board; notes and to-do lists keep their text in a file
    /// named by it.
    pub id: u32,
    pub kind: Kind,
    pub size: Size,
    pub col: u16,
    pub row: u16,
    #[serde(default)]
    pub opts: Opts,
}

impl Item {
    pub fn cells(&self) -> (u16, u16) {
        self.size.cells()
    }

    fn overlaps(&self, col: u16, row: u16, w: u16, h: u16) -> bool {
        let (iw, ih) = self.cells();
        col < self.col + iw && self.col < col + w && row < self.row + ih && self.row < row + h
    }
}

/// Which board.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Where {
    Desktop,
    Panel,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Board {
    pub cols: u16,
    pub items: Vec<Item>,
    /// The next id to hand out (ids are not reused, so a removed note's file
    /// is never picked up by a new one).
    #[serde(default)]
    pub next_id: u32,
}

impl Board {
    pub fn new(cols: u16) -> Board {
        Board { cols: cols.max(MIN_COLS), items: Vec::new(), next_id: 1 }
    }

    /// The desktop's widgets on first run: what the desktop showed before
    /// boards (today, the battery if there is one, the focus timer).
    pub fn desktop_default(battery: bool) -> Board {
        let mut b = Board::new(2);
        b.add(Kind::Today);
        if battery {
            b.add(Kind::Battery);
        }
        b.add(Kind::Focus);
        if !battery {
            b.add_sized(Kind::System, Size::Small);
        }
        b
    }

    /// The panel's widgets on first run: one of almost everything.
    pub fn panel_default() -> Board {
        let mut b = Board::new(4);
        for (k, s) in [
            (Kind::Today, Size::Medium),
            (Kind::Clocks, Size::Medium),
            (Kind::Agenda, Size::Large),
            (Kind::System, Size::Large),
            (Kind::NowPlaying, Size::Medium),
            (Kind::Todo, Size::Medium),
            (Kind::Notes, Size::Medium),
            (Kind::Photos, Size::Medium),
        ] {
            b.add_sized(k, s);
        }
        b
    }

    pub fn get(&self, id: u32) -> Option<&Item> {
        self.items.iter().find(|i| i.id == id)
    }

    pub fn get_mut(&mut self, id: u32) -> Option<&mut Item> {
        self.items.iter_mut().find(|i| i.id == id)
    }

    /// Rows in use.
    pub fn rows(&self) -> u16 {
        self.items.iter().map(|i| i.row + i.cells().1).max().unwrap_or(0)
    }

    /// Whether a `w`×`h` widget fits at `col`, `row` (ignoring `except`).
    pub fn free(&self, col: u16, row: u16, w: u16, h: u16, except: Option<u32>) -> bool {
        col + w <= self.cols && !self.items.iter().any(|i| Some(i.id) != except && i.overlaps(col, row, w, h))
    }

    /// The first free place for a `w`×`h` widget, row by row.
    pub fn first_free(&self, w: u16, h: u16, except: Option<u32>) -> (u16, u16) {
        let w = w.min(self.cols);
        for row in 0.. {
            for col in 0..=(self.cols - w) {
                if self.free(col, row, w, h, except) {
                    return (col, row);
                }
            }
        }
        unreachable!()
    }

    pub fn add(&mut self, kind: Kind) -> u32 {
        self.add_sized(kind, kind.default_size())
    }

    pub fn add_sized(&mut self, kind: Kind, size: Size) -> u32 {
        let size = fit_size(kind, size, self.cols);
        let (w, h) = size.cells();
        let (col, row) = self.first_free(w, h, None);
        let id = self.next_id.max(self.items.iter().map(|i| i.id + 1).max().unwrap_or(1));
        self.next_id = id + 1;
        self.items.push(Item { id, kind, size, col, row, opts: Opts::default() });
        id
    }

    pub fn remove(&mut self, id: u32) -> Option<Item> {
        let at = self.items.iter().position(|i| i.id == id)?;
        let item = self.items.remove(at);
        self.settle(None);
        Some(item)
    }

    /// The next size the widget comes in (round to the smallest).
    pub fn cycle_size(&mut self, id: u32) {
        let Some(i) = self.get(id) else { return };
        let sizes: Vec<Size> = i.kind.sizes().iter().copied().filter(|s| s.cells().0 <= self.cols).collect();
        if sizes.len() < 2 {
            return;
        }
        let at = sizes.iter().position(|s| *s == i.size).unwrap_or(0);
        let next = sizes[(at + 1) % sizes.len()];
        self.resize(id, next);
    }

    pub fn resize(&mut self, id: u32, size: Size) {
        let cols = self.cols;
        let Some(i) = self.get_mut(id) else { return };
        if !i.kind.sizes().contains(&size) || size.cells().0 > cols {
            return;
        }
        i.size = size;
        i.col = i.col.min(cols - size.cells().0);
        self.settle(Some(id));
    }

    /// Moves a widget to `col`, `row` (clamped to the board); the others
    /// make way.
    pub fn move_to(&mut self, id: u32, col: u16, row: u16) {
        let cols = self.cols;
        let Some(i) = self.get_mut(id) else { return };
        let (w, _) = i.cells();
        i.col = col.min(cols - w);
        i.row = row;
        self.settle(Some(id));
    }

    /// A different number of columns (the panel's or desktop's width
    /// changed): widgets too wide shrink, the rest settle.
    pub fn set_cols(&mut self, cols: u16) {
        let cols = cols.max(MIN_COLS);
        if cols == self.cols {
            return;
        }
        self.cols = cols;
        for i in &mut self.items {
            i.size = fit_size(i.kind, i.size, cols);
            i.col = i.col.min(cols - i.cells().0);
        }
        self.settle(None);
    }

    /// Puts every widget where it fits: `first` keeps its place, the others
    /// keep theirs if free or move down to the nearest free row, and then
    /// all float up into gaps.
    pub fn settle(&mut self, first: Option<u32>) {
        let mut order: Vec<Item> = std::mem::take(&mut self.items);
        order.sort_by_key(|i| (Some(i.id) != first, i.row, i.col, i.id));
        for mut item in order {
            let (w, h) = item.cells();
            item.col = item.col.min(self.cols.saturating_sub(w));
            let mut row = item.row;
            if Some(item.id) != first {
                while !self.free(item.col, row, w, h, None) {
                    row += 1;
                }
            }
            item.row = row;
            self.items.push(item);
        }
        // Float up: each in reading order rises while the cell above is free.
        let mut ids: Vec<(u16, u16, u32)> = self.items.iter().map(|i| (i.row, i.col, i.id)).collect();
        ids.sort();
        for (_, _, id) in ids {
            loop {
                let i = self.get(id).unwrap();
                let (w, h) = i.cells();
                if i.row == 0 || !self.free(i.col, i.row - 1, w, h, Some(id)) {
                    break;
                }
                self.get_mut(id).unwrap().row -= 1;
            }
        }
        self.items.sort_by_key(|i| (i.row, i.col, i.id));
    }

    pub fn to_json(&self) -> String {
        serde_json::to_string_pretty(self).unwrap_or_default()
    }

    /// A board from its file; widgets of unknown kinds (from a newer
    /// version) are dropped, and the rest are put where they fit.
    pub fn from_json(s: &str) -> Option<Board> {
        let v: serde_json::Value = serde_json::from_str(s).ok()?;
        let cols = v.get("cols")?.as_u64()?.clamp(MIN_COLS as u64, 12) as u16;
        let next_id = v.get("next_id").and_then(|n| n.as_u64()).unwrap_or(1) as u32;
        let items = v
            .get("items")?
            .as_array()?
            .iter()
            .filter_map(|i| serde_json::from_value::<Item>(i.clone()).ok())
            .filter(|i| i.kind.sizes().contains(&i.size))
            .collect();
        let mut b = Board { cols, items, next_id };
        let mut seen = std::collections::HashSet::new();
        b.items.retain(|i| seen.insert(i.id));
        b.settle(None);
        Some(b)
    }
}

/// The largest size of `kind` not wider than `cols`, at most `size`.
fn fit_size(kind: Kind, size: Size, cols: u16) -> Size {
    if size.cells().0 <= cols && kind.sizes().contains(&size) {
        return size;
    }
    kind.sizes().iter().rev().copied().find(|s| s.cells().0 <= cols).unwrap_or(kind.sizes()[0])
}

/// Where a board's cells are on screen.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Grid {
    /// The top left of cell (0, 0).
    pub x: f32,
    pub y: f32,
    pub cell: f32,
    pub gap: f32,
}

impl Grid {
    pub fn new(x: f32, y: f32) -> Grid {
        Grid { x, y, cell: CELL, gap: GAP }
    }

    /// The width of `cols` columns.
    pub fn width(cols: u16) -> f32 {
        cols as f32 * CELL + cols.saturating_sub(1) as f32 * GAP
    }

    /// How many columns fit in `w`.
    pub fn cols_in(w: f32) -> u16 {
        (((w + GAP) / (CELL + GAP)).floor() as i32).max(0) as u16
    }

    /// How many rows fit in `h`.
    pub fn rows_in(h: f32) -> u16 {
        Self::cols_in(h)
    }

    pub fn cell_rect(&self, col: u16, row: u16, w: u16, h: u16) -> Rect {
        let step = self.cell + self.gap;
        Rect::new(
            self.x + col as f32 * step,
            self.y + row as f32 * step,
            w as f32 * self.cell + w.saturating_sub(1) as f32 * self.gap,
            h as f32 * self.cell + h.saturating_sub(1) as f32 * self.gap,
        )
    }

    pub fn rect(&self, item: &Item) -> Rect {
        let (w, h) = item.cells();
        self.cell_rect(item.col, item.row, w, h)
    }

    /// The cell a `w`×`h` widget dragged with its top left at (`x`, `y`)
    /// would snap to.
    pub fn snap(&self, x: f32, y: f32, cols: u16, w: u16) -> (u16, u16) {
        let step = self.cell + self.gap;
        let col = ((x - self.x) / step).round().max(0.0) as u16;
        let row = ((y - self.y) / step).round().max(0.0) as u16;
        (col.min(cols.saturating_sub(w)), row)
    }

    /// The widget at a point.
    pub fn hit<'a>(&self, board: &'a Board, x: f32, y: f32) -> Option<&'a Item> {
        board.items.iter().find(|i| self.rect(i).contains(crate::Point::new(x, y)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn no_overlaps(b: &Board) {
        for (n, a) in b.items.iter().enumerate() {
            let (w, h) = a.cells();
            assert!(a.col + w <= b.cols, "{a:?} past the edge");
            for c in &b.items[n + 1..] {
                assert!(!c.overlaps(a.col, a.row, w, h), "{a:?} overlaps {c:?}");
            }
        }
    }

    #[test]
    fn add_fills_row_by_row() {
        let mut b = Board::new(2);
        let t = b.add(Kind::Today);
        let x = b.add(Kind::Battery);
        let f = b.add(Kind::Focus);
        assert_eq!((b.get(t).unwrap().col, b.get(t).unwrap().row), (0, 0));
        assert_eq!((b.get(x).unwrap().col, b.get(x).unwrap().row), (0, 1));
        assert_eq!((b.get(f).unwrap().col, b.get(f).unwrap().row), (1, 1));
        assert_eq!(b.rows(), 2);
        no_overlaps(&b);
        // Ids are never reused.
        b.remove(f);
        assert!(b.add(Kind::Focus) > f);
    }

    #[test]
    fn removing_lets_the_rest_float_up() {
        let mut b = Board::new(2);
        let t = b.add(Kind::Today);
        let s = b.add_sized(Kind::System, Size::Large);
        assert_eq!(b.get(s).unwrap().row, 1);
        b.remove(t);
        assert_eq!(b.get(s).unwrap().row, 0);
        assert_eq!(b.rows(), 2);
    }

    #[test]
    fn moving_pushes_others_down() {
        let mut b = Board::new(2);
        let a = b.add(Kind::Today); // 0,0 2x1
        let c = b.add(Kind::Notes); // 0,1 2x1
        b.move_to(c, 0, 0);
        no_overlaps(&b);
        assert_eq!(b.get(c).unwrap().row, 0);
        assert_eq!(b.get(a).unwrap().row, 1);
        // Clamped to the board.
        let s = b.add(Kind::Focus);
        b.move_to(s, 9, 0);
        assert_eq!(b.get(s).unwrap().col, 1);
        no_overlaps(&b);
    }

    #[test]
    fn resizing_cycles_and_settles() {
        let mut b = Board::new(2);
        let s = b.add_sized(Kind::System, Size::Small);
        let f = b.add(Kind::Focus);
        assert_eq!((b.get(f).unwrap().col, b.get(f).unwrap().row), (1, 0));
        b.cycle_size(s);
        assert_eq!(b.get(s).unwrap().size, Size::Medium);
        assert_eq!(b.get(f).unwrap().row, 1);
        b.cycle_size(s);
        assert_eq!(b.get(s).unwrap().size, Size::Large);
        assert_eq!(b.get(f).unwrap().row, 2);
        b.cycle_size(s);
        assert_eq!(b.get(s).unwrap().size, Size::Small);
        no_overlaps(&b);
        // Sizes a kind does not come in are refused.
        b.resize(f, Size::Large);
        assert_eq!(b.get(f).unwrap().size, Size::Small);
    }

    #[test]
    fn narrow_boards_keep_widgets_inside() {
        let mut b = Board::panel_default();
        no_overlaps(&b);
        b.set_cols(1);
        assert_eq!(b.cols, MIN_COLS);
        no_overlaps(&b);
        let mut one = Board::new(1);
        let n = one.add(Kind::Notes);
        assert_eq!((one.get(n).unwrap().col, one.get(n).unwrap().size), (0, Size::Medium));
    }

    #[test]
    fn saved_and_loaded() {
        let mut b = Board::desktop_default(true);
        b.get_mut(1).unwrap().opts.meters = meter::CPU;
        let back = Board::from_json(&b.to_json()).unwrap();
        assert_eq!(back, b);
        // Unknown kinds and bad sizes are dropped; overlaps are sorted out.
        let s = r#"{"cols":2,"items":[
            {"id":1,"kind":"today","size":"medium","col":0,"row":0},
            {"id":2,"kind":"hologram","size":"small","col":0,"row":1},
            {"id":3,"kind":"battery","size":"large","col":0,"row":1},
            {"id":4,"kind":"notes","size":"medium","col":0,"row":0}],"next_id":5}"#;
        let b = Board::from_json(s).unwrap();
        assert_eq!(b.items.len(), 2);
        no_overlaps(&b);
        assert_eq!(b.get(4).unwrap().opts, Opts::default());
        assert!(Board::from_json("nonsense").is_none());
    }

    #[test]
    fn grid_geometry() {
        let g = Grid::new(100.0, 50.0);
        assert_eq!(Grid::width(2), 232.0);
        assert_eq!(Grid::cols_in(232.0), 2);
        assert_eq!(Grid::cols_in(231.0), 1);
        let r = g.cell_rect(1, 1, 2, 2);
        assert_eq!((r.x, r.y, r.w, r.h), (222.0, 172.0, 232.0, 232.0));
        assert_eq!(g.snap(222.0 + 40.0, 172.0 - 50.0, 4, 2), (1, 1));
        assert_eq!(g.snap(9_999.0, -40.0, 4, 2), (2, 0));
        let mut b = Board::new(2);
        let t = b.add(Kind::Today);
        assert_eq!(g.hit(&b, 300.0, 100.0).map(|i| i.id), Some(t));
        assert!(g.hit(&b, 300.0, 200.0).is_none());
        for k in Kind::ALL {
            assert_eq!(Kind::from_slug(k.slug()), Some(k));
            assert!(k.sizes().contains(&k.default_size()));
        }
    }
}
