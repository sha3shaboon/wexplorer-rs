//! Where the desktop's Material layer goes: a big clock with the date and
//! chips at the top left, and a column of widgets (today, the battery, the
//! focus timer) at the top right of the main monitor's work area.

use crate::geom::Rect;

/// Narrower work areas get no widgets (the icons need the room).
pub const MIN_WIDTH: f32 = 800.0;
pub const MARGIN: f32 = 48.0;
pub const COLUMN_W: f32 = 232.0;
/// The round widgets' size (battery, focus).
pub const SMALL: f32 = 110.0;

#[derive(Debug, Clone, PartialEq, Default)]
pub struct WidgetLayout {
    pub clock: Rect,
    pub date: Rect,
    /// The row the weather and focus chips sit in.
    pub chips: Rect,
    /// Today: the date and the weather through the day.
    pub today: Rect,
    pub battery: Option<Rect>,
    pub focus: Rect,
    /// What is left for the desktop icons.
    pub icons: Rect,
    /// The right column (today, battery, focus) shows. It gives way when the
    /// desktop icons need its room.
    pub column: bool,
}

/// The layout in `work` (DIPs), or None when it is too small.
pub fn layout(work: Rect, battery: bool) -> Option<WidgetLayout> {
    if work.w < MIN_WIDTH || work.h < 480.0 {
        return None;
    }
    let x = work.x + MARGIN;
    let clock = Rect::new(x, work.y + 24.0, 480.0, 124.0);
    let date = Rect::new(x, clock.bottom(), 480.0, 34.0);
    let chips = Rect::new(x, date.bottom() + 16.0, 480.0, 36.0);
    let cx = work.right() - MARGIN - COLUMN_W;
    let today = Rect::new(cx, work.y + 40.0, COLUMN_W, 156.0);
    let y = today.bottom() + 12.0;
    let focus = Rect::new(cx + COLUMN_W - SMALL, y, SMALL, SMALL);
    let battery = battery.then(|| Rect::new(cx, y, SMALL, SMALL));
    let top = chips.bottom() + 20.0;
    let icons = Rect::new(work.x, top, (cx - 16.0 - work.x).max(0.0), (work.bottom() - top).max(0.0));
    Some(WidgetLayout { clock, date, chips, today, battery, focus, icons, column: true })
}

/// The layout that leaves the icons enough room (`fits` says whether a rect
/// holds them all): the whole layer, then the clock and chips alone (the
/// icons take the full width under them), then nothing, so icons never pile
/// up in one cell.
pub fn fitted(work: Rect, battery: bool, fits: impl Fn(Rect) -> bool) -> Option<WidgetLayout> {
    let mut l = layout(work, battery)?;
    if fits(l.icons) {
        return Some(l);
    }
    l.column = false;
    l.battery = None;
    l.icons = Rect::new(work.x, l.icons.y, work.w, l.icons.h);
    fits(l.icons).then_some(l)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn widgets_fit_and_leave_room() {
        let work = Rect::new(0.0, 0.0, 1280.0, 720.0);
        let l = layout(work, true).unwrap();
        assert!(l.clock.bottom() <= l.date.y && l.date.bottom() < l.chips.y);
        assert!(l.today.right() <= work.right() - MARGIN + 0.01);
        let b = l.battery.unwrap();
        assert!(b.y > l.today.bottom() && b.right() < l.focus.x && (l.focus.right() - l.today.right()).abs() < 0.01);
        // The icons stay below the chips and left of the column.
        assert!(l.icons.y > l.chips.bottom() && l.icons.right() < l.today.x);
        assert!(layout(work, false).unwrap().battery.is_none());
        assert!(layout(Rect::new(0.0, 0.0, 700.0, 720.0), true).is_none());
    }

    #[test]
    fn widgets_give_way_to_icons() {
        let work = Rect::new(0.0, 0.0, 1024.0, 720.0);
        let full = fitted(work, true, |_| true).unwrap();
        assert!(full.column && full.battery.is_some());
        // Too many icons for the room left of the column: the column goes.
        let narrow = full.icons.w;
        let l = fitted(work, true, |r| r.w > narrow).unwrap();
        assert!(!l.column && l.battery.is_none() && l.icons.w == work.w && l.icons.y == full.icons.y);
        // Still too many: no widgets at all.
        assert!(fitted(work, true, |r| r.h > work.h - 1.0).is_none());
    }
}
