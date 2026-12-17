//! The item area of a folder window: details rows or an icon grid,
//! virtualized so that only the visible items are ever laid out or drawn.
//! Everything is in DIPs. Content coordinates start at the top-left of the
//! first item, before scrolling.

use std::ops::Range;

use super::entry::Column;
use crate::geom::{Point, Rect};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ViewMode {
    #[default]
    Details,
    /// Small icon left of the name and a second line (type, size).
    Tiles,
    MediumIcons,
    LargeIcons,
    ExtraLargeIcons,
}

impl ViewMode {
    pub const ALL: [ViewMode; 5] =
        [ViewMode::ExtraLargeIcons, ViewMode::LargeIcons, ViewMode::MediumIcons, ViewMode::Tiles, ViewMode::Details];

    pub fn parse(s: &str) -> Option<ViewMode> {
        match s {
            "details" => Some(ViewMode::Details),
            "tiles" => Some(ViewMode::Tiles),
            "medium" | "icons" => Some(ViewMode::MediumIcons),
            "large" => Some(ViewMode::LargeIcons),
            "extra-large" | "xl" => Some(ViewMode::ExtraLargeIcons),
            _ => None,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            ViewMode::Details => "details",
            ViewMode::Tiles => "tiles",
            ViewMode::MediumIcons => "medium",
            ViewMode::LargeIcons => "large",
            ViewMode::ExtraLargeIcons => "extra-large",
        }
    }

    pub fn title(self) -> &'static str {
        match self {
            ViewMode::Details => "Details",
            ViewMode::Tiles => "Tiles",
            ViewMode::MediumIcons => "Medium icons",
            ViewMode::LargeIcons => "Large icons",
            ViewMode::ExtraLargeIcons => "Extra large icons",
        }
    }

    /// Icon edge in DIPs.
    pub fn icon(self) -> f32 {
        match self {
            ViewMode::Details => 16.0,
            ViewMode::Tiles => 48.0,
            ViewMode::MediumIcons => 48.0,
            ViewMode::LargeIcons => 96.0,
            ViewMode::ExtraLargeIcons => 256.0,
        }
    }

    /// Big enough for a thumbnail rather than a file-type icon.
    pub fn thumbnails(self) -> bool {
        matches!(self, ViewMode::LargeIcons | ViewMode::ExtraLargeIcons)
    }

    /// Ctrl+wheel: up makes icons bigger.
    pub fn zoom(self, bigger: bool) -> ViewMode {
        let order = [ViewMode::Details, ViewMode::Tiles, ViewMode::MediumIcons, ViewMode::LargeIcons, ViewMode::ExtraLargeIcons];
        let i = order.iter().position(|&m| m == self).unwrap_or(0);
        let j = if bigger { (i + 1).min(order.len() - 1) } else { i.saturating_sub(1) };
        order[j]
    }

    fn grid(self) -> bool {
        self != ViewMode::Details
    }
}

// ---------------------------------------------------------------- columns

pub const MIN_COLUMN: f32 = 40.0;
/// How close to a header divider (DIPs) a press resizes instead of sorting.
pub const DIVIDER_GRIP: f32 = 4.0;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ColumnSpec {
    pub column: Column,
    pub width: f32,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Columns {
    pub list: Vec<ColumnSpec>,
}

impl Default for Columns {
    fn default() -> Self {
        let w = [(Column::Name, 300.0), (Column::Modified, 150.0), (Column::Kind, 140.0), (Column::Size, 90.0)];
        Columns { list: w.iter().map(|&(column, width)| ColumnSpec { column, width }).collect() }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HeaderHit {
    /// On a header: click sorts, drag moves it.
    Column(usize),
    /// On the right edge of a header: drag resizes it.
    Divider(usize),
}

impl Columns {
    pub fn total(&self) -> f32 {
        self.list.iter().map(|c| c.width).sum()
    }

    /// Left edge of column `i` (content x).
    pub fn x(&self, i: usize) -> f32 {
        self.list.iter().take(i).map(|c| c.width).sum()
    }

    pub fn has(&self, c: Column) -> bool {
        self.list.iter().any(|s| s.column == c)
    }

    /// What is at content x `x` in the header.
    pub fn hit(&self, x: f32) -> Option<HeaderHit> {
        let mut left = 0.0;
        for (i, c) in self.list.iter().enumerate() {
            let right = left + c.width;
            if (x - right).abs() <= DIVIDER_GRIP {
                return Some(HeaderHit::Divider(i));
            }
            if x >= left && x < right {
                return Some(HeaderHit::Column(i));
            }
            left = right;
        }
        None
    }

    pub fn resize(&mut self, i: usize, width: f32) {
        if let Some(c) = self.list.get_mut(i) {
            c.width = width.max(MIN_COLUMN).round();
        }
    }

    /// Show or hide a column (Name always stays, first).
    pub fn toggle(&mut self, c: Column) {
        if c == Column::Name {
            return;
        }
        match self.list.iter().position(|s| s.column == c) {
            Some(i) => {
                self.list.remove(i);
            }
            None => self.list.push(ColumnSpec { column: c, width: 140.0 }),
        }
    }

    /// Move column `from` to `to` (Name stays first).
    pub fn reorder(&mut self, from: usize, to: usize) {
        if from == 0 || from >= self.list.len() {
            return;
        }
        let to = to.clamp(1, self.list.len() - 1);
        let c = self.list.remove(from);
        self.list.insert(to, c);
    }

    /// "name:300,modified:150" for the config file.
    pub fn to_text(&self) -> String {
        self.list.iter().map(|c| format!("{}:{}", c.column.as_str(), c.width.round() as i32)).collect::<Vec<_>>().join(",")
    }

    pub fn parse(text: &str) -> Option<Columns> {
        let mut list = Vec::new();
        for part in text.split(',').map(str::trim).filter(|p| !p.is_empty()) {
            let (name, w) = part.split_once(':').unwrap_or((part, "140"));
            let column = Column::parse(name.trim())?;
            if list.iter().any(|s: &ColumnSpec| s.column == column) {
                continue;
            }
            let width = w.trim().parse::<f32>().ok()?.max(MIN_COLUMN);
            list.push(ColumnSpec { column, width });
        }
        if list.is_empty() {
            return None;
        }
        match list.iter().position(|s| s.column == Column::Name) {
            Some(0) => {}
            Some(i) => {
                let n = list.remove(i);
                list.insert(0, n);
            }
            None => list.insert(0, ColumnSpec { column: Column::Name, width: 300.0 }),
        }
        Some(Columns { list })
    }
}

// ---------------------------------------------------------------- layout

/// Row height in details view.
pub const ROW_H: f32 = 28.0;
/// Padding around the item area.
pub const PAD: f32 = 4.0;

/// Where items go, for one view mode, item count and viewport.
#[derive(Debug, Clone, PartialEq)]
pub struct Layout {
    pub mode: ViewMode,
    pub count: usize,
    /// Size of the visible item area.
    pub view_w: f32,
    pub view_h: f32,
    /// Item cell.
    pub cell_w: f32,
    pub cell_h: f32,
    /// Items per row (1 in details view).
    pub cols: usize,
    /// Vertical and horizontal scroll offsets.
    pub scroll_y: f32,
    pub scroll_x: f32,
}

impl Layout {
    /// `row_w` is the details row width (the columns' total).
    pub fn new(mode: ViewMode, count: usize, view_w: f32, view_h: f32, row_w: f32) -> Layout {
        let (cell_w, cell_h) = match mode {
            ViewMode::Details => (row_w.max(view_w - 2.0 * PAD), ROW_H),
            ViewMode::Tiles => (260.0, 64.0),
            ViewMode::MediumIcons => (96.0, 104.0),
            ViewMode::LargeIcons => (140.0, 152.0),
            ViewMode::ExtraLargeIcons => (276.0, 312.0),
        };
        let cols = if mode.grid() { (((view_w - 2.0 * PAD) / cell_w).floor() as usize).max(1) } else { 1 };
        let mut l = Layout { mode, count, view_w, view_h, cell_w, cell_h, cols, scroll_y: 0.0, scroll_x: 0.0 };
        l.clamp_scroll();
        l
    }

    /// The same view with a new size or count, keeping the scroll where it can.
    pub fn resized(&self, count: usize, view_w: f32, view_h: f32, row_w: f32) -> Layout {
        let mut l = Layout::new(self.mode, count, view_w, view_h, row_w);
        l.scroll_y = self.scroll_y;
        l.scroll_x = self.scroll_x;
        l.clamp_scroll();
        l
    }

    pub fn rows(&self) -> usize {
        self.count.div_ceil(self.cols)
    }

    pub fn content_h(&self) -> f32 {
        self.rows() as f32 * self.cell_h + 2.0 * PAD
    }

    pub fn content_w(&self) -> f32 {
        if self.mode.grid() {
            self.view_w
        } else {
            self.cell_w + 2.0 * PAD
        }
    }

    pub fn max_scroll_y(&self) -> f32 {
        (self.content_h() - self.view_h).max(0.0)
    }

    pub fn max_scroll_x(&self) -> f32 {
        (self.content_w() - self.view_w).max(0.0)
    }

    pub fn clamp_scroll(&mut self) {
        self.scroll_y = self.scroll_y.clamp(0.0, self.max_scroll_y());
        self.scroll_x = self.scroll_x.clamp(0.0, self.max_scroll_x());
    }

    pub fn scroll_by(&mut self, dy: f32) {
        self.scroll_y += dy;
        self.clamp_scroll();
    }

    /// Full rows that fit in the view (at least one).
    pub fn page_rows(&self) -> usize {
        ((self.view_h / self.cell_h).floor() as usize).max(1)
    }

    /// Item `i` in content coordinates.
    pub fn content_rect(&self, i: usize) -> Rect {
        let (row, col) = (i / self.cols, i % self.cols);
        Rect::new(PAD + col as f32 * self.cell_w, PAD + row as f32 * self.cell_h, self.cell_w, self.cell_h)
    }

    /// Item `i` in view coordinates (after scrolling).
    pub fn rect(&self, i: usize) -> Rect {
        let r = self.content_rect(i);
        Rect::new(r.x - self.scroll_x, r.y - self.scroll_y, r.w, r.h)
    }

    /// The items at least partly visible: the only ones to draw.
    pub fn visible(&self) -> Range<usize> {
        if self.count == 0 {
            return 0..0;
        }
        let first_row = ((self.scroll_y - PAD).max(0.0) / self.cell_h).floor() as usize;
        let last_row = ((self.scroll_y + self.view_h - PAD).max(0.0) / self.cell_h).ceil() as usize;
        let start = (first_row * self.cols).min(self.count);
        let end = (last_row * self.cols).min(self.count);
        start..end.max(start)
    }

    /// The item at a point in view coordinates.
    pub fn hit(&self, p: Point) -> Option<usize> {
        let (x, y) = (p.x + self.scroll_x - PAD, p.y + self.scroll_y - PAD);
        if x < 0.0 || y < 0.0 {
            return None;
        }
        let (col, row) = ((x / self.cell_w) as usize, (y / self.cell_h) as usize);
        if col >= self.cols {
            return None;
        }
        let i = row * self.cols + col;
        (i < self.count).then_some(i)
    }

    /// Items touching a rubber band given in content coordinates.
    pub fn in_band(&self, band: Rect) -> Vec<usize> {
        if self.count == 0 || band.is_empty() {
            return Vec::new();
        }
        let row0 = ((band.y - PAD).max(0.0) / self.cell_h).floor() as usize;
        let row1 = ((band.bottom() - PAD).max(0.0) / self.cell_h).floor() as usize;
        let col0 = ((band.x - PAD).max(0.0) / self.cell_w).floor() as usize;
        let col1 = ((band.right() - PAD).max(0.0) / self.cell_w).floor() as usize;
        let mut out = Vec::new();
        for row in row0..=row1.min(self.rows().saturating_sub(1)) {
            for col in col0..=col1.min(self.cols - 1) {
                let i = row * self.cols + col;
                if i < self.count && self.content_rect(i).intersects(&band) {
                    out.push(i);
                }
            }
        }
        out
    }

    /// Scroll so that item `i` is fully visible, moving as little as possible.
    pub fn ensure_visible(&mut self, i: usize) {
        if i >= self.count {
            return;
        }
        let r = self.content_rect(i);
        if r.y - PAD < self.scroll_y {
            self.scroll_y = r.y - PAD;
        } else if r.bottom() + PAD > self.scroll_y + self.view_h {
            self.scroll_y = r.bottom() + PAD - self.view_h;
        }
        self.clamp_scroll();
    }

    /// Where an arrow or paging key goes from `from`.
    pub fn step(&self, from: Option<usize>, key: NavKey) -> Option<usize> {
        if self.count == 0 {
            return None;
        }
        let last = self.count - 1;
        let Some(f) = from else {
            return Some(match key {
                NavKey::End => last,
                _ => 0,
            });
        };
        let cols = self.cols;
        let page = self.page_rows() * cols;
        Some(match key {
            NavKey::Up => f.checked_sub(cols).unwrap_or(f),
            NavKey::Down if f + cols <= last => f + cols,
            // The last row may be short: Down from above it goes to the last item.
            NavKey::Down if f / cols < last / cols => last,
            NavKey::Down => f,
            NavKey::Left if self.mode.grid() => f.saturating_sub(1),
            NavKey::Right if self.mode.grid() => (f + 1).min(last),
            NavKey::Left | NavKey::Right => f,
            NavKey::PageUp => f.saturating_sub(page),
            NavKey::PageDown => (f + page).min(last),
            NavKey::Home => 0,
            NavKey::End => last,
        })
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NavKey {
    Up,
    Down,
    Left,
    Right,
    PageUp,
    PageDown,
    Home,
    End,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn modes() {
        for m in ViewMode::ALL {
            assert_eq!(ViewMode::parse(m.as_str()), Some(m));
        }
        assert_eq!(ViewMode::Details.zoom(false), ViewMode::Details);
        assert_eq!(ViewMode::Details.zoom(true), ViewMode::Tiles);
        assert_eq!(ViewMode::ExtraLargeIcons.zoom(true), ViewMode::ExtraLargeIcons);
        assert!(ViewMode::LargeIcons.thumbnails() && !ViewMode::Details.thumbnails());
    }

    #[test]
    fn columns() {
        let mut c = Columns::default();
        assert_eq!(c.total(), 680.0);
        assert_eq!(c.x(2), 450.0);
        assert_eq!(c.hit(10.0), Some(HeaderHit::Column(0)));
        assert_eq!(c.hit(302.0), Some(HeaderHit::Divider(0)));
        assert_eq!(c.hit(460.0), Some(HeaderHit::Column(2)));
        assert_eq!(c.hit(5000.0), None);
        c.resize(1, 10.0);
        assert_eq!(c.list[1].width, MIN_COLUMN);
        c.toggle(Column::Created);
        assert!(c.has(Column::Created));
        c.toggle(Column::Kind);
        c.toggle(Column::Name);
        assert_eq!(c.list.iter().map(|s| s.column).collect::<Vec<_>>(), [Column::Name, Column::Modified, Column::Size, Column::Created]);
        c.reorder(3, 0);
        assert_eq!(c.list[1].column, Column::Created);
        c.reorder(0, 2);
        assert_eq!(c.list[0].column, Column::Name);
        let text = c.to_text();
        assert_eq!(text, "name:300,created:140,modified:40,size:90");
        assert_eq!(Columns::parse(&text), Some(c));
        let p = Columns::parse("size:80, name:200,size:5").unwrap();
        assert_eq!(p.to_text(), "name:200,size:80");
        assert_eq!(Columns::parse("modified").unwrap().to_text(), "name:300,modified:140");
        assert_eq!(Columns::parse("bogus:3"), None);
    }

    #[test]
    fn details_virtualization() {
        let mut l = Layout::new(ViewMode::Details, 100_000, 800.0, 560.0, 680.0);
        assert_eq!(l.cols, 1);
        assert_eq!(l.cell_w, 792.0);
        assert_eq!(l.visible(), 0..20);
        assert_eq!(l.rect(1), Rect::new(PAD, PAD + ROW_H, 792.0, ROW_H));
        l.scroll_by(ROW_H * 50_000.0);
        let v = l.visible();
        assert!(v.len() <= 22 && v.start >= 49_999, "{v:?}");
        l.scroll_by(1e12);
        assert_eq!(l.scroll_y, l.max_scroll_y());
        assert_eq!(l.visible().end, 100_000);
        assert_eq!(l.hit(Point::new(10.0, 560.0 - PAD - 1.0)), Some(99_999));
        l.ensure_visible(0);
        assert_eq!(l.scroll_y, 0.0);
        l.ensure_visible(30);
        assert_eq!(l.rect(30).bottom() + PAD, 560.0);
    }

    #[test]
    fn wide_columns_scroll_sideways() {
        let mut l = Layout::new(ViewMode::Details, 10, 400.0, 300.0, 680.0);
        assert_eq!(l.max_scroll_x(), 288.0);
        l.scroll_x = 100.0;
        assert_eq!(l.rect(0).x, PAD - 100.0);
        assert_eq!(l.hit(Point::new(0.0, 10.0)), Some(0));
    }

    #[test]
    fn grid_layout_and_hits() {
        let l = Layout::new(ViewMode::MediumIcons, 10, 400.0, 300.0, 0.0);
        assert_eq!(l.cols, 4);
        assert_eq!(l.rows(), 3);
        assert_eq!(l.content_rect(5), Rect::new(PAD + 96.0, PAD + 104.0, 96.0, 104.0));
        assert_eq!(l.hit(Point::new(PAD + 100.0, PAD + 110.0)), Some(5));
        assert_eq!(l.hit(Point::new(PAD + 390.0, PAD + 10.0)), None);
        assert_eq!(l.hit(Point::new(PAD + 250.0, PAD + 220.0)), None, "past the last item");
        assert_eq!(l.visible(), 0..10);
        let band = Rect::new(PAD + 50.0, PAD + 50.0, 100.0, 100.0);
        assert_eq!(l.in_band(band), [0, 1, 4, 5]);
        assert!(l.in_band(Rect::new(0.0, 0.0, 0.0, 0.0)).is_empty());
        let narrow = Layout::new(ViewMode::ExtraLargeIcons, 3, 100.0, 300.0, 0.0);
        assert_eq!(narrow.cols, 1);
    }

    #[test]
    fn keyboard_steps() {
        let l = Layout::new(ViewMode::MediumIcons, 10, 400.0, 230.0, 0.0);
        assert_eq!(l.step(None, NavKey::Down), Some(0));
        assert_eq!(l.step(None, NavKey::End), Some(9));
        assert_eq!(l.step(Some(5), NavKey::Up), Some(1));
        assert_eq!(l.step(Some(1), NavKey::Up), Some(1));
        assert_eq!(l.step(Some(5), NavKey::Down), Some(9));
        assert_eq!(l.step(Some(7), NavKey::Down), Some(9), "short last row");
        assert_eq!(l.step(Some(9), NavKey::Down), Some(9));
        assert_eq!(l.step(Some(4), NavKey::Left), Some(3));
        assert_eq!(l.step(Some(9), NavKey::Right), Some(9));
        assert_eq!(l.page_rows(), 2);
        assert_eq!(l.step(Some(0), NavKey::PageDown), Some(8));
        assert_eq!(l.step(Some(9), NavKey::PageUp), Some(1));
        let d = Layout::new(ViewMode::Details, 3, 400.0, 300.0, 300.0);
        assert_eq!(d.step(Some(1), NavKey::Right), Some(1));
        assert_eq!(d.step(Some(1), NavKey::Down), Some(2));
        assert!(Layout::new(ViewMode::Details, 0, 1.0, 1.0, 1.0).step(None, NavKey::Down).is_none());
    }

    #[test]
    fn empty_columns_text_means_default() {
        assert_eq!(Columns::parse(""), None);
        assert_eq!(Columns::parse(" , "), None);
    }
}
