//! Hover previews: hovering a taskbar button shows its windows as live
//! thumbnails rising from it, each with its title, a close button and the
//! app's own thumbnail toolbar buttons (`ITaskbarList3::ThumbBarAddButtons`,
//! e.g. a player's previous, play and next). Too many to fit become a list
//! of titles. Pure layout and hit-testing; the shell draws it and DWM
//! fills in the thumbnails.

use crate::geom::Rect;

/// The box each thumbnail is fitted into, in DIPs.
pub const THUMB_W: f32 = 200.0;
pub const THUMB_H: f32 = 116.0;
pub const PAD: f32 = 8.0;
pub const TITLE_H: f32 = 28.0;
pub const BUTTON_W: f32 = 34.0;
pub const BUTTON_H: f32 = 28.0;
pub const GAP: f32 = 6.0;
/// A row of the list shown when the thumbnails don't fit.
pub const ROW_H: f32 = 36.0;
pub const LIST_W: f32 = 300.0;
/// Space kept at each end of the screen.
const MARGIN: f32 = 16.0;

/// One window to preview.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Card {
    /// Width over height of the window, when DWM knows it.
    pub aspect: Option<f32>,
    /// Its shown thumbnail toolbar buttons.
    pub buttons: usize,
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct CardRects {
    pub frame: Rect,
    pub title: Rect,
    pub close: Rect,
    /// Where DWM draws the window, fitted to its shape.
    pub thumb: Rect,
    pub buttons: Vec<Rect>,
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct Layout {
    pub w: f32,
    pub h: f32,
    pub cards: Vec<CardRects>,
    /// Titles only: too many windows for thumbnails.
    pub list: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Part {
    Card(usize),
    Close(usize),
    Button(usize, usize),
}

/// `aspect` fitted inside `box_`, centred.
pub fn fit(box_: Rect, aspect: Option<f32>) -> Rect {
    let Some(a) = aspect.filter(|a| a.is_finite() && *a > 0.0) else { return box_ };
    let (mut w, mut h) = (box_.w, box_.w / a);
    if h > box_.h {
        h = box_.h;
        w = h * a;
    }
    Rect::new((box_.x + (box_.w - w) / 2.0).round(), (box_.y + (box_.h - h) / 2.0).round(), w.round(), h.round())
}

/// Lay out `cards` along the taskbar (`vertical` for a taskbar on a side),
/// with `room` DIPs of screen along it.
pub fn layout(cards: &[Card], vertical: bool, room: f32) -> Layout {
    let any_buttons = cards.iter().any(|c| c.buttons > 0);
    let card_w = THUMB_W + 2.0 * PAD;
    let card_h = TITLE_H + THUMB_H + PAD + if any_buttons { BUTTON_H + GAP } else { 0.0 };
    let n = cards.len();
    let along = |count: usize| {
        let one = if vertical { card_h } else { card_w };
        count as f32 * one + (count.saturating_sub(1)) as f32 * GAP + 2.0 * PAD
    };
    if n == 0 {
        return Layout::default();
    }
    if along(n) > room - 2.0 * MARGIN {
        // A list of titles, as many rows as fit.
        let rows = n.min((((room - 2.0 * MARGIN - 2.0 * PAD) / ROW_H).floor() as usize).max(1));
        let cards = (0..rows)
            .map(|i| {
                let frame = Rect::new(PAD, PAD + i as f32 * ROW_H, LIST_W - 2.0 * PAD, ROW_H);
                CardRects {
                    frame,
                    title: Rect::new(frame.x + 36.0, frame.y, frame.w - 36.0 - 34.0, frame.h),
                    close: Rect::new(frame.right() - 32.0, frame.y + 4.0, 28.0, 28.0),
                    thumb: Rect::default(),
                    buttons: Vec::new(),
                }
            })
            .collect();
        return Layout { w: LIST_W, h: rows as f32 * ROW_H + 2.0 * PAD, cards, list: true };
    }
    let mut out = Vec::with_capacity(n);
    for (i, c) in cards.iter().enumerate() {
        let (x, y) = if vertical { (PAD, PAD + i as f32 * (card_h + GAP)) } else { (PAD + i as f32 * (card_w + GAP), PAD) };
        let frame = Rect::new(x, y, card_w, card_h);
        let title = Rect::new(x + PAD, y, card_w - 2.0 * PAD - 26.0, TITLE_H);
        let close = Rect::new(frame.right() - PAD - 24.0, y + 2.0, 24.0, 24.0);
        let thumb = fit(Rect::new(x + PAD, y + TITLE_H, THUMB_W, THUMB_H), c.aspect);
        let row_y = y + TITLE_H + THUMB_H + GAP;
        let total = c.buttons as f32 * BUTTON_W + c.buttons.saturating_sub(1) as f32 * 2.0;
        let bx = x + (card_w - total) / 2.0;
        let buttons = (0..c.buttons).map(|j| Rect::new((bx + j as f32 * (BUTTON_W + 2.0)).round(), row_y, BUTTON_W, BUTTON_H)).collect();
        out.push(CardRects { frame, title, close, thumb, buttons });
    }
    let (w, h) = if vertical { (card_w + 2.0 * PAD, along(n)) } else { (along(n), card_h + 2.0 * PAD) };
    Layout { w, h, cards: out, list: false }
}

impl Layout {
    pub fn hit(&self, p: crate::geom::Point) -> Option<Part> {
        for (i, c) in self.cards.iter().enumerate() {
            if c.close.contains(p) {
                return Some(Part::Close(i));
            }
            if let Some(j) = c.buttons.iter().position(|b| b.contains(p)) {
                return Some(Part::Button(i, j));
            }
            if c.frame.contains(p) {
                return Some(Part::Card(i));
            }
        }
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::geom::Point;

    #[test]
    fn fitting_keeps_the_shape() {
        let b = Rect::new(0.0, 0.0, 200.0, 116.0);
        let wide = fit(b, Some(2.0));
        assert_eq!((wide.w, wide.h), (200.0, 100.0));
        let tall = fit(b, Some(0.5));
        assert_eq!((tall.w, tall.h), (58.0, 116.0));
        assert_eq!(tall.x, 71.0);
        assert_eq!(fit(b, None), b);
        assert_eq!(fit(b, Some(0.0)), b);
    }

    #[test]
    fn a_row_along_a_horizontal_taskbar() {
        let l = layout(&[Card { aspect: Some(1.6), buttons: 0 }, Card { aspect: Some(1.6), buttons: 3 }], false, 1920.0);
        assert!(!l.list);
        assert_eq!(l.cards.len(), 2);
        assert!(l.cards[1].frame.x > l.cards[0].frame.right());
        assert_eq!(l.cards[1].buttons.len(), 3);
        // All cards are as tall as the one with buttons.
        assert_eq!(l.cards[0].frame.h, l.cards[1].frame.h);
        assert_eq!(l.w, l.cards[1].frame.right() + PAD);
        // The buttons sit centred under the thumbnail.
        let c = &l.cards[1];
        let mid = (c.buttons[0].x + c.buttons[2].right()) / 2.0;
        assert!((mid - (c.frame.x + c.frame.w / 2.0)).abs() <= 1.0);
        assert!(c.buttons[0].y >= c.thumb.bottom());
    }

    #[test]
    fn a_column_down_a_side_taskbar() {
        let l = layout(&[Card::default(), Card::default()], true, 1080.0);
        assert!(!l.list);
        assert!(l.cards[1].frame.y > l.cards[0].frame.bottom());
        assert_eq!(l.cards[0].frame.x, l.cards[1].frame.x);
    }

    #[test]
    fn too_many_become_a_list() {
        let many = vec![Card::default(); 12];
        let l = layout(&many, false, 1280.0);
        assert!(l.list);
        assert_eq!(l.cards.len(), 12);
        assert_eq!(l.w, LIST_W);
        // A short screen shows as many rows as fit.
        let l = layout(&many, true, 300.0);
        assert!(l.list && l.cards.len() < 12 && l.h <= 300.0);
        assert_eq!(layout(&[], false, 1000.0), Layout::default());
    }

    #[test]
    fn hits() {
        let l = layout(&[Card { aspect: None, buttons: 2 }], false, 1920.0);
        let c = &l.cards[0];
        let mid = |r: Rect| Point::new(r.x + r.w / 2.0, r.y + r.h / 2.0);
        assert_eq!(l.hit(mid(c.close)), Some(Part::Close(0)));
        assert_eq!(l.hit(mid(c.buttons[1])), Some(Part::Button(0, 1)));
        assert_eq!(l.hit(mid(c.thumb)), Some(Part::Card(0)));
        assert_eq!(l.hit(Point::new(1.0, 1.0)), None);
    }
}
