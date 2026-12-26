//! Where the desktop's widget layer goes: a big clock with the date and
//! chips at the top left, and the widget board (see [`crate::board`]) at
//! the top right of the main monitor's work area.

use crate::board::{Grid, MIN_COLS};
use crate::geom::Rect;

/// Narrower work areas get no widgets (the icons need the room).
pub const MIN_WIDTH: f32 = 800.0;
pub const MARGIN: f32 = 48.0;

/// The board's place on the desktop.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct BoardArea {
    pub grid: Grid,
    pub cols: u16,
    /// Rows that fit above the work area's bottom margin (widgets below
    /// them do not show).
    pub rows: u16,
}

impl BoardArea {
    pub fn rect(&self) -> Rect {
        let w = Grid::width(self.cols);
        let h = Grid::width(self.rows);
        Rect::new(self.grid.x, self.grid.y, w, h)
    }
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct WidgetLayout {
    pub clock: Rect,
    pub date: Rect,
    /// The row the weather and focus chips sit in.
    pub chips: Rect,
    /// The widget board, unless the desktop icons need its room.
    pub board: Option<BoardArea>,
    /// What is left for the desktop icons.
    pub icons: Rect,
}

impl WidgetLayout {
    /// The board shows.
    pub fn column(&self) -> bool {
        self.board.is_some()
    }
}

fn area(work: Rect, cols: u16) -> BoardArea {
    let x = work.right() - MARGIN - Grid::width(cols);
    let y = work.y + 40.0;
    let rows = Grid::rows_in(work.bottom() - 24.0 - y);
    BoardArea { grid: Grid::new(x, y), cols, rows }
}

/// The layout in `work` (DIPs) with a board of `cols` columns, or None when
/// it is too small.
pub fn layout(work: Rect, cols: u16) -> Option<WidgetLayout> {
    if work.w < MIN_WIDTH || work.h < 480.0 {
        return None;
    }
    let x = work.x + MARGIN;
    let clock = Rect::new(x, work.y + 24.0, 480.0, 124.0);
    let date = Rect::new(x, clock.bottom(), 480.0, 34.0);
    let chips = Rect::new(x, date.bottom() + 16.0, 480.0, 36.0);
    let board = area(work, cols.max(MIN_COLS));
    let top = chips.bottom() + 20.0;
    let icons = Rect::new(work.x, top, (board.grid.x - 16.0 - work.x).max(0.0), (work.bottom() - top).max(0.0));
    Some(WidgetLayout { clock, date, chips, board: Some(board), icons })
}

/// The layout that leaves the icons enough room (`fits` says whether a rect
/// holds them all): the board at `cols` columns, then narrower boards,
/// then the clock and chips alone (the icons take the full width under
/// them), then nothing, so icons never pile up in one cell.
pub fn fitted(work: Rect, cols: u16, fits: impl Fn(Rect) -> bool) -> Option<WidgetLayout> {
    let mut l = layout(work, cols)?;
    let top = l.icons.y;
    for c in (MIN_COLS..=cols.max(MIN_COLS)).rev() {
        let b = area(work, c);
        let icons = Rect::new(work.x, top, (b.grid.x - 16.0 - work.x).max(0.0), l.icons.h);
        if fits(icons) {
            l.board = Some(b);
            l.icons = icons;
            return Some(l);
        }
    }
    l.board = None;
    l.icons = Rect::new(work.x, top, work.w, l.icons.h);
    fits(l.icons).then_some(l)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn widgets_fit_and_leave_room() {
        let work = Rect::new(0.0, 0.0, 1280.0, 720.0);
        let l = layout(work, 2).unwrap();
        assert!(l.clock.bottom() <= l.date.y && l.date.bottom() < l.chips.y);
        let b = l.board.unwrap();
        assert_eq!(b.cols, 2);
        assert!((b.rect().right() - (work.right() - MARGIN)).abs() < 0.01);
        assert!(b.rect().bottom() <= work.bottom());
        assert!(b.rows >= 4);
        // The icons stay below the chips and left of the board.
        assert!(l.icons.y > l.chips.bottom() && l.icons.right() < b.grid.x);
        assert!(layout(Rect::new(0.0, 0.0, 700.0, 720.0), 2).is_none());
        // Columns below the minimum are raised to it.
        assert_eq!(layout(work, 1).unwrap().board.unwrap().cols, MIN_COLS);
    }

    #[test]
    fn widgets_give_way_to_icons() {
        let work = Rect::new(0.0, 0.0, 1280.0, 720.0);
        let full = fitted(work, 4, |_| true).unwrap();
        assert_eq!(full.board.unwrap().cols, 4);
        // A little more room needed: the board narrows first.
        let narrow = full.icons.w;
        let l = fitted(work, 4, |r| r.w > narrow + 1.0).unwrap();
        assert!(l.board.unwrap().cols < 4 && l.icons.w > narrow);
        // Far more: the board goes and the icons take the full width.
        let l = fitted(work, 4, |r| r.w > work.w - 1.0).unwrap();
        assert!(l.board.is_none() && l.icons.w == work.w && l.icons.y == full.icons.y);
        // Still too many: no widgets at all.
        assert!(fitted(work, 4, |r| r.h > work.h - 1.0).is_none());
    }
}
