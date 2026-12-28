//! Window switching: the most-recently-used order of windows, the Alt-Tab
//! switcher's card layout, Task View's grid, and moving the selection
//! between cards with the arrow keys.

use crate::geom::Rect;
use crate::keys::Arrow;
use crate::taskbar::WindowId;

/// Windows, most recently activated first.
#[derive(Debug, Default, Clone)]
pub struct Mru {
    order: Vec<WindowId>,
}

impl Mru {
    pub fn touch(&mut self, id: WindowId) {
        self.order.retain(|w| *w != id);
        self.order.insert(0, id);
    }

    pub fn remove(&mut self, id: WindowId) {
        self.order.retain(|w| *w != id);
    }

    /// `windows` (in z-order, front first) sorted by recent use; windows
    /// never activated keep their z-order after the known ones.
    pub fn sort(&self, windows: &[WindowId]) -> Vec<WindowId> {
        let mut known: Vec<(usize, WindowId)> = Vec::new();
        let mut unknown = Vec::new();
        for &w in windows {
            match self.order.iter().position(|o| *o == w) {
                Some(i) => known.push((i, w)),
                None => unknown.push(w),
            }
        }
        known.sort_by_key(|k| k.0);
        known.into_iter().map(|k| k.1).chain(unknown).collect()
    }

    pub fn len(&self) -> usize {
        self.order.len()
    }

    pub fn is_empty(&self) -> bool {
        self.order.is_empty()
    }
}

/// Where Alt-Tab starts: the previous window, or the last one backwards.
pub fn initial_selection(count: usize, back: bool) -> usize {
    match count {
        0 | 1 => 0,
        n if back => n - 1,
        _ => 1,
    }
}

/// One window's card: the whole card (title row and preview) and the
/// preview itself.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Card {
    pub frame: Rect,
    pub thumb: Rect,
}

/// Sizes of the Alt-Tab switcher, in DIPs.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SwitcherMetrics {
    pub thumb_h: f32,
    pub min_thumb_h: f32,
    pub title_h: f32,
    pub pad: f32,
    pub gap: f32,
    pub outer: f32,
}

impl Default for SwitcherMetrics {
    fn default() -> Self {
        SwitcherMetrics { thumb_h: 150.0, min_thumb_h: 56.0, title_h: 30.0, pad: 8.0, gap: 8.0, outer: 16.0 }
    }
}

/// A preview's width for its window's aspect ratio (width / height), kept
/// between portrait and wide.
fn thumb_w(aspect: f32, h: f32) -> f32 {
    let a = if aspect.is_finite() && aspect > 0.0 { aspect } else { 16.0 / 10.0 };
    (a * h).clamp(0.6 * h, 1.9 * h)
}

/// Lay out the switcher's cards, in rows centered in a box of at most
/// `max_w` x `max_h`; previews shrink until everything fits. Returns the
/// cards and the box size.
pub fn switcher_layout(aspects: &[f32], max_w: f32, max_h: f32, m: &SwitcherMetrics) -> (Vec<Card>, f32, f32) {
    if aspects.is_empty() {
        return (Vec::new(), 0.0, 0.0);
    }
    let inner_w = (max_w - 2.0 * m.outer).max(1.0);
    let mut h = m.thumb_h;
    loop {
        let card_h = m.title_h + h + 2.0 * m.pad;
        let widths: Vec<f32> = aspects.iter().map(|&a| (thumb_w(a, h) + 2.0 * m.pad).min(inner_w)).collect();
        let rows = flow(&widths, inner_w, m.gap);
        let total_h = rows.len() as f32 * card_h + (rows.len() as f32 - 1.0) * m.gap + 2.0 * m.outer;
        if total_h <= max_h || h <= m.min_thumb_h {
            let row_w = |r: &(usize, usize)| widths[r.0..r.1].iter().sum::<f32>() + (r.1 - r.0 - 1) as f32 * m.gap;
            let box_w = rows.iter().map(row_w).fold(0.0, f32::max) + 2.0 * m.outer;
            let mut cards = Vec::with_capacity(aspects.len());
            for (ri, r) in rows.iter().enumerate() {
                let y = m.outer + ri as f32 * (card_h + m.gap);
                let mut x = (box_w - row_w(r)) / 2.0;
                for &w in &widths[r.0..r.1] {
                    let frame = Rect::new(x, y, w, card_h);
                    let thumb = Rect::new(x + m.pad, y + m.title_h + m.pad, w - 2.0 * m.pad, h);
                    cards.push(Card { frame, thumb });
                    x += w + m.gap;
                }
            }
            return (cards, box_w, total_h);
        }
        h = (h - 8.0).max(m.min_thumb_h);
    }
}

/// Split widths into rows of at most `max_w`: (start, end) index ranges.
fn flow(widths: &[f32], max_w: f32, gap: f32) -> Vec<(usize, usize)> {
    let mut rows = Vec::new();
    let (mut start, mut x) = (0, 0.0);
    for (i, &w) in widths.iter().enumerate() {
        let need = if i == start { w } else { x + gap + w };
        if i > start && need > max_w {
            rows.push((start, i));
            start = i;
            x = w;
        } else {
            x = need;
        }
    }
    rows.push((start, widths.len()));
    rows
}

/// Task View: previews as large as possible in `area`, in centered rows.
/// `title_h` is the room for each card's title above its preview.
pub fn grid_layout(aspects: &[f32], area: Rect, title_h: f32, gap: f32, max_thumb_h: f32) -> Vec<Card> {
    let n = aspects.len();
    if n == 0 || area.w <= 0.0 || area.h <= 0.0 {
        return Vec::new();
    }
    // Try every row count; keep the one giving the tallest previews.
    let mut best: Option<(f32, usize)> = None;
    for rows in 1..=n {
        let per_row = n.div_ceil(rows);
        let mut h = ((area.h - (rows as f32 - 1.0) * gap) / rows as f32 - title_h).min(max_thumb_h);
        for chunk in aspects.chunks(per_row) {
            let total_aspect: f32 = chunk.iter().map(|&a| thumb_w(a, 1.0)).sum();
            let avail = area.w - (chunk.len() as f32 - 1.0) * gap;
            h = h.min(avail / total_aspect);
        }
        if h > 0.0 && best.is_none_or(|(bh, _)| h > bh + 0.5) {
            best = Some((h, rows));
        }
    }
    let Some((h, rows)) = best else { return Vec::new() };
    let per_row = n.div_ceil(rows);
    let used_rows = n.div_ceil(per_row);
    let card_h = title_h + h;
    let total_h = used_rows as f32 * card_h + (used_rows as f32 - 1.0) * gap;
    let mut y = area.y + (area.h - total_h) / 2.0;
    let mut cards = Vec::with_capacity(n);
    for chunk in aspects.chunks(per_row) {
        let widths: Vec<f32> = chunk.iter().map(|&a| thumb_w(a, h)).collect();
        let row_w = widths.iter().sum::<f32>() + (widths.len() as f32 - 1.0) * gap;
        let mut x = area.x + (area.w - row_w) / 2.0;
        for w in widths {
            cards.push(Card { frame: Rect::new(x, y, w, card_h), thumb: Rect::new(x, y + title_h, w, h) });
            x += w + gap;
        }
        y += card_h + gap;
    }
    cards
}

/// The card the arrow keys move to from `cur`: left and right go through
/// the list in order (wrapping); up and down go to the nearest card in the
/// row above or below.
pub fn navigate(cards: &[Card], cur: usize, arrow: Arrow) -> usize {
    let n = cards.len();
    if n == 0 {
        return 0;
    }
    let cur = cur.min(n - 1);
    match arrow {
        Arrow::Right => (cur + 1) % n,
        Arrow::Left => (cur + n - 1) % n,
        Arrow::Up | Arrow::Down => {
            let here = cards[cur].frame;
            let cx = here.x + here.w / 2.0;
            let row_y = |c: &Card| c.frame.y;
            let target_y = cards.iter().map(row_y).filter(|&y| if arrow == Arrow::Up { y < here.y - 0.5 } else { y > here.y + 0.5 }).fold(
                None,
                |acc: Option<f32>, y| match acc {
                    None => Some(y),
                    Some(a) if (arrow == Arrow::Up && y > a) || (arrow == Arrow::Down && y < a) => Some(y),
                    a => a,
                },
            );
            let Some(ty) = target_y else { return cur };
            cards
                .iter()
                .enumerate()
                .filter(|(_, c)| (c.frame.y - ty).abs() < 0.5)
                .min_by(|a, b| {
                    let da = (a.1.frame.x + a.1.frame.w / 2.0 - cx).abs();
                    let db = (b.1.frame.x + b.1.frame.w / 2.0 - cx).abs();
                    da.total_cmp(&db)
                })
                .map(|(i, _)| i)
                .unwrap_or(cur)
        }
    }
}

/// The card under a point.
pub fn card_at(cards: &[Card], x: f32, y: f32) -> Option<usize> {
    cards.iter().position(|c| c.frame.contains(crate::geom::Point::new(x, y)))
}

/// How quick this person's quick Alt+Tabs are, to wait no longer than
/// they need before drawing the switcher. A quick Alt+Tab (one Tab, Alt
/// let go soon after) should never show it; a held Alt should show it as
/// soon as possible. Each quick one's hold is kept, the ones the switcher
/// flashed during included, so a wait learned too short grows again.
#[derive(Debug, Default, Clone)]
pub struct QuickTaps {
    holds: std::collections::VecDeque<f32>,
}

impl QuickTaps {
    /// Holds kept: the latest ones.
    pub const KEEP: usize = 24;
    /// Fewer than this and the configured wait stands.
    pub const ENOUGH: usize = 8;
    /// Longer than this and it was no quick tap: the person looked.
    pub const LOOKED_MS: f32 = 400.0;
    /// Above the slowest quick tap (of nine in ten): room to spare.
    pub const MARGIN_MS: f32 = 30.0;
    /// Never shorter than this.
    pub const FLOOR_MS: u64 = 60;

    /// An Alt+Tab ended `hold_ms` after the Tab, with `tabs` Tab presses
    /// (or arrows) in all.
    pub fn ended(&mut self, hold_ms: f32, tabs: u32) {
        if tabs != 1 || !(0.0..Self::LOOKED_MS).contains(&hold_ms) {
            return;
        }
        if self.holds.len() == Self::KEEP {
            self.holds.pop_front();
        }
        self.holds.push_back(hold_ms);
    }

    /// The wait before drawing the switcher: `configured` until enough
    /// quick taps are known, then just past nine in ten of them, never
    /// longer than `configured` nor shorter than [`Self::FLOOR_MS`]. A
    /// `configured` of 0 (draw at once) stays 0.
    pub fn wait_ms(&self, configured: u64) -> u64 {
        if configured == 0 || self.holds.len() < Self::ENOUGH {
            return configured;
        }
        let mut h: Vec<f32> = self.holds.iter().copied().collect();
        h.sort_by(f32::total_cmp);
        let p90 = h[((h.len() - 1) as f32 * 0.9).round() as usize];
        ((p90 + Self::MARGIN_MS).ceil() as u64).clamp(Self::FLOOR_MS.min(configured), configured)
    }

    pub fn known(&self) -> usize {
        self.holds.len()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mru_orders_by_recent_use_then_z_order() {
        let mut m = Mru::default();
        m.touch(1);
        m.touch(2);
        m.touch(3);
        m.touch(2);
        // z-order: 5 (never activated), 1, 3, 2, 4 (never activated)
        assert_eq!(m.sort(&[5, 1, 3, 2, 4]), vec![2, 3, 1, 5, 4]);
        m.remove(3);
        assert_eq!(m.sort(&[1, 3, 2]), vec![2, 1, 3]);
        assert_eq!(m.len(), 2);
    }

    #[test]
    fn selection_starts_at_previous_window() {
        assert_eq!(initial_selection(0, false), 0);
        assert_eq!(initial_selection(1, false), 0);
        assert_eq!(initial_selection(4, false), 1);
        assert_eq!(initial_selection(4, true), 3);
    }

    #[test]
    fn switcher_fits_one_row_when_it_can() {
        let m = SwitcherMetrics::default();
        let (cards, w, h) = switcher_layout(&[1.6, 1.6, 0.5], 1600.0, 900.0, &m);
        assert_eq!(cards.len(), 3);
        // One row: same y, thumb heights at the full size.
        assert!(cards.iter().all(|c| c.frame.y == cards[0].frame.y));
        assert!(cards.iter().all(|c| c.thumb.h == m.thumb_h));
        // The portrait window is clamped to 0.6 of the height.
        assert!((cards[2].thumb.w - 0.6 * m.thumb_h).abs() < 0.01);
        // Centered with outer padding.
        assert!((cards[0].frame.x - m.outer).abs() < 0.01);
        assert!((w - (cards[2].frame.right() + m.outer)).abs() < 0.01);
        assert!((h - (m.title_h + m.thumb_h + 2.0 * m.pad + 2.0 * m.outer)).abs() < 0.01);
        // Thumbs sit inside their frames.
        for c in &cards {
            assert!(c.thumb.x >= c.frame.x && c.thumb.right() <= c.frame.right() + 0.01);
            assert!(c.thumb.bottom() <= c.frame.bottom() + 0.01);
        }
    }

    #[test]
    fn switcher_wraps_and_shrinks() {
        let m = SwitcherMetrics::default();
        let aspects = vec![1.6; 30];
        let (cards, w, h) = switcher_layout(&aspects, 1200.0, 700.0, &m);
        assert_eq!(cards.len(), 30);
        assert!(w <= 1200.0 + 0.01);
        assert!(h <= 700.0 + 0.01, "{h}");
        assert!(cards[0].thumb.h < m.thumb_h);
        let rows: std::collections::BTreeSet<i32> = cards.iter().map(|c| c.frame.y as i32).collect();
        assert!(rows.len() > 1);
        // No overlaps.
        for (i, a) in cards.iter().enumerate() {
            for b in &cards[i + 1..] {
                assert!(!a.frame.intersects(&b.frame) || a.frame.right() <= b.frame.x + 0.01 || b.frame.right() <= a.frame.x + 0.01);
            }
        }
    }

    #[test]
    fn switcher_with_no_windows_is_empty() {
        assert_eq!(switcher_layout(&[], 1000.0, 800.0, &SwitcherMetrics::default()).0.len(), 0);
    }

    #[test]
    fn grid_uses_the_space() {
        let area = Rect::new(0.0, 0.0, 1600.0, 800.0);
        let one = grid_layout(&[1.6], area, 30.0, 20.0, 1000.0);
        assert_eq!(one.len(), 1);
        // A single window: limited by the height (800 - 30).
        assert!((one[0].thumb.h - 770.0).abs() < 0.5, "{:?}", one[0]);
        assert!((one[0].frame.x + one[0].frame.w / 2.0 - 800.0).abs() < 0.5);
        let four = grid_layout(&[1.6; 4], area, 30.0, 20.0, 1000.0);
        let rows: std::collections::BTreeSet<i32> = four.iter().map(|c| c.frame.y as i32).collect();
        assert_eq!(rows.len(), 2, "{four:?}");
        for c in &four {
            assert!(c.frame.x >= -0.01 && c.frame.right() <= 1600.01 && c.frame.y >= -0.01 && c.frame.bottom() <= 800.01);
        }
        // Capped preview height.
        let capped = grid_layout(&[1.0], area, 30.0, 20.0, 300.0);
        assert!((capped[0].thumb.h - 300.0).abs() < 0.01);
        assert!(grid_layout(&[], area, 30.0, 20.0, 300.0).is_empty());
    }

    #[test]
    fn arrows_move_between_rows() {
        let m = SwitcherMetrics::default();
        let (cards, _, _) = switcher_layout(&[1.6; 7], 900.0, 2000.0, &m);
        let rows: Vec<f32> = cards.iter().map(|c| c.frame.y).collect();
        let first_row = rows.iter().filter(|&&y| y == rows[0]).count();
        assert!(first_row < 7);
        assert_eq!(navigate(&cards, 0, Arrow::Right), 1);
        assert_eq!(navigate(&cards, 0, Arrow::Left), 6);
        assert_eq!(navigate(&cards, 6, Arrow::Right), 0);
        let down = navigate(&cards, 0, Arrow::Down);
        assert!(cards[down].frame.y > cards[0].frame.y);
        assert_eq!(navigate(&cards, down, Arrow::Up) / first_row, 0);
        // Nothing above the first row.
        assert_eq!(navigate(&cards, 0, Arrow::Up), 0);
        assert_eq!(card_at(&cards, cards[3].frame.x + 1.0, cards[3].frame.y + 1.0), Some(3));
        assert_eq!(card_at(&cards, -5.0, -5.0), None);
    }

    #[test]
    fn quick_taps_learn_the_wait() {
        let mut q = QuickTaps::default();
        assert_eq!(q.wait_ms(120), 120);
        for _ in 0..7 {
            q.ended(50.0, 1);
        }
        // Not enough yet.
        assert_eq!(q.wait_ms(120), 120);
        q.ended(50.0, 1);
        assert_eq!(q.wait_ms(120), 80);
        // Never longer than set, never shorter than the floor, 0 stays 0.
        assert_eq!(q.wait_ms(70), 70);
        assert_eq!(q.wait_ms(0), 0);
        let mut fast = QuickTaps::default();
        for _ in 0..10 {
            fast.ended(5.0, 1);
        }
        assert_eq!(fast.wait_ms(120), QuickTaps::FLOOR_MS);
        assert_eq!(fast.wait_ms(40), 40);
    }

    #[test]
    fn quick_taps_ignore_looking_and_choosing() {
        let mut q = QuickTaps::default();
        for _ in 0..10 {
            q.ended(50.0, 2);
            q.ended(900.0, 1);
        }
        assert_eq!(q.known(), 0);
        assert_eq!(q.wait_ms(120), 120);
    }

    #[test]
    fn quick_taps_grow_again_after_a_flash() {
        let mut q = QuickTaps::default();
        for _ in 0..QuickTaps::KEEP {
            q.ended(40.0, 1);
        }
        assert_eq!(q.wait_ms(120), 70);
        // Slower taps now (the switcher flashed during them): they count,
        // and the wait grows with them.
        for _ in 0..QuickTaps::KEEP {
            q.ended(85.0, 1);
        }
        assert_eq!(q.wait_ms(120), 115);
        assert_eq!(q.known(), QuickTaps::KEEP);
    }
}
