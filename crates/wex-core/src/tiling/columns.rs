//! Scrolling columns: windows in columns on a strip that can be wider than
//! the screen. Opening a window adds a column and never squeezes the
//! others; the view scrolls to whichever column has the focus.
//!
//! i3's keys mean the nearest thing: a move past a one-window column
//! swaps, into a column of several joins it, and out of a column of
//! several makes a new column; `split v` makes the column take the next
//! window too; `focus parent` takes the whole column; tabbed and stacked
//! show one window at a time; `toggle split` cycles the column's width.

use super::{split_rect, Arranged, Dir, Metrics, Placement, WinId};
use crate::geom::Rect;

/// Widths `toggle split` cycles through.
pub const PRESETS: [f32; 4] = [1.0 / 3.0, 0.5, 2.0 / 3.0, 1.0];

#[derive(Debug, Clone, PartialEq)]
pub struct Column {
    pub wins: Vec<WinId>,
    weights: Vec<f32>,
    focus: usize,
    /// Its share of the screen's width.
    pub width: f32,
    /// After `split v`: new and moved windows join it.
    pub stacking: bool,
}

impl Column {
    fn new(w: WinId, width: f32) -> Column {
        Column { wins: vec![w], weights: vec![1.0], focus: 0, width, stacking: false }
    }

    /// Takes windows moved in from the side.
    fn is_container(&self) -> bool {
        self.wins.len() > 1 || self.stacking
    }

    fn insert(&mut self, at: usize, w: WinId) {
        let mean = self.weights.iter().sum::<f32>() / self.weights.len().max(1) as f32;
        let at = at.min(self.wins.len());
        self.wins.insert(at, w);
        self.weights.insert(at, if mean > 0.0 { mean } else { 1.0 });
        self.focus = at;
    }

    fn take(&mut self, i: usize) -> WinId {
        self.weights.remove(i);
        let w = self.wins.remove(i);
        if self.focus >= self.wins.len() || self.focus > i {
            self.focus = self.focus.saturating_sub(1);
        }
        w
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Columns {
    pub cols: Vec<Column>,
    focus: usize,
    /// How far the strip is scrolled, in pixels.
    scroll: f32,
    /// `focus parent`: the whole column is selected.
    whole: bool,
    /// Tabbed or stacked: one window at a time (true: stacked).
    mono: Option<bool>,
    width: f32,
}

impl Columns {
    pub fn new(width: f32) -> Columns {
        Columns { cols: Vec::new(), focus: 0, scroll: 0.0, whole: false, mono: None, width }
    }

    pub fn scroll(&self) -> f32 {
        self.scroll
    }

    pub fn focused_column(&self) -> Option<usize> {
        (!self.cols.is_empty()).then_some(self.focus)
    }

    pub fn windows(&self) -> Vec<WinId> {
        self.cols.iter().flat_map(|c| c.wins.iter().copied()).collect()
    }

    pub fn focused(&self) -> Option<WinId> {
        let c = self.cols.get(self.focus)?;
        c.wins.get(c.focus).copied()
    }

    fn find(&self, w: WinId) -> Option<(usize, usize)> {
        self.cols.iter().enumerate().find_map(|(ci, c)| c.wins.iter().position(|x| *x == w).map(|i| (ci, i)))
    }

    pub fn add(&mut self, w: WinId) {
        self.whole = false;
        if self.cols.is_empty() {
            self.cols.push(Column::new(w, self.width));
            self.focus = 0;
            return;
        }
        let c = &mut self.cols[self.focus];
        if c.stacking {
            let at = c.focus + 1;
            c.insert(at, w);
        } else {
            self.focus += 1;
            self.cols.insert(self.focus, Column::new(w, self.width));
        }
    }

    pub fn remove(&mut self, w: WinId) -> bool {
        let Some((ci, i)) = self.find(w) else { return false };
        self.cols[ci].take(i);
        if self.cols[ci].wins.is_empty() {
            self.cols.remove(ci);
            if self.focus > ci || self.focus >= self.cols.len() {
                self.focus = self.focus.saturating_sub(1);
            }
            self.whole = false;
        }
        true
    }

    pub fn focus(&mut self, w: WinId) -> bool {
        let Some((ci, i)) = self.find(w) else { return false };
        self.focus = ci;
        self.cols[ci].focus = i;
        self.whole = false;
        true
    }

    pub fn focus_dir(&mut self, d: Dir, _area: Rect, _m: &Metrics) -> Option<WinId> {
        if self.cols.is_empty() {
            return None;
        }
        if let Some(stacked) = self.mono {
            // One window at a time: the tabs run across, the stack down.
            let all = self.windows();
            let at = all.iter().position(|w| Some(*w) == self.focused())?;
            let along = if stacked { !d.horizontal() } else { d.horizontal() };
            if !along {
                return None;
            }
            let next = if d.forward() { at.checked_add(1) } else { at.checked_sub(1) };
            let w = *next.and_then(|n| all.get(n))?;
            self.focus(w);
            return Some(w);
        }
        if d.horizontal() {
            let next = if d.forward() { self.focus.checked_add(1) } else { self.focus.checked_sub(1) };
            let n = next.filter(|n| *n < self.cols.len())?;
            self.focus = n;
        } else {
            let c = &mut self.cols[self.focus];
            let next = if d.forward() { c.focus.checked_add(1) } else { c.focus.checked_sub(1) };
            c.focus = next.filter(|n| *n < c.wins.len())?;
            self.whole = false;
        }
        self.focused()
    }

    pub fn move_dir(&mut self, d: Dir, _area: Rect, _m: &Metrics) -> bool {
        if self.cols.is_empty() {
            return false;
        }
        let f = self.focus;
        if !d.horizontal() {
            if self.whole {
                return false;
            }
            let c = &mut self.cols[f];
            let i = c.focus;
            let j = if d.forward() { i.checked_add(1) } else { i.checked_sub(1) };
            let Some(j) = j.filter(|j| *j < c.wins.len()) else { return false };
            c.wins.swap(i, j);
            c.weights.swap(i, j);
            c.focus = j;
            return true;
        }
        let side = if d.forward() { f.checked_add(1) } else { f.checked_sub(1) };
        let side = side.filter(|s| *s < self.cols.len());
        let alone = self.cols[f].wins.len() == 1;
        if self.whole || alone {
            let Some(s) = side else { return false };
            if !self.whole && self.cols[s].is_container() {
                // Into the column beside it.
                let w = self.cols[f].take(0);
                self.cols.remove(f);
                let s = if s > f { s - 1 } else { s };
                let at = self.cols[s].focus + 1;
                self.cols[s].insert(at, w);
                self.focus = s;
            } else {
                self.cols.swap(f, s);
                self.focus = s;
            }
            return true;
        }
        // Out of a column of several, into a new one on that side.
        let c = &mut self.cols[f];
        let i = c.focus;
        let w = c.take(i);
        let width = self.width;
        let at = if d.forward() { f + 1 } else { f };
        self.cols.insert(at, Column::new(w, width));
        self.focus = at;
        true
    }

    /// Swap two windows' places (a drag onto another window).
    pub fn swap(&mut self, a: WinId, b: WinId) -> bool {
        let at = |w: WinId| self.cols.iter().enumerate().find_map(|(ci, c)| c.wins.iter().position(|x| *x == w).map(|wi| (ci, wi)));
        let (Some((ca, ia)), Some((cb, ib))) = (at(a), at(b)) else { return false };
        if (ca, ia) == (cb, ib) {
            return false;
        }
        self.cols[ca].wins[ia] = b;
        self.cols[cb].wins[ib] = a;
        true
    }

    pub fn resize(&mut self, d: Dir, step: f32, _area: Rect, _m: &Metrics) -> bool {
        let Some(c) = self.cols.get_mut(self.focus) else { return false };
        let by = if d.forward() { step } else { -step };
        if d.horizontal() {
            let new = (c.width + by).clamp(0.1, 1.0);
            let changed = (new - c.width).abs() > 1e-4;
            c.width = new;
            changed
        } else {
            let i = c.focus;
            super::reweigh(&mut c.weights, i, by)
        }
    }

    pub fn split(&mut self, vertical: bool) {
        if let Some(c) = self.cols.get_mut(self.focus) {
            c.stacking = vertical;
        }
    }

    pub fn tabbed(&mut self, stacked: bool) {
        self.mono = Some(stacked);
    }

    pub fn toggle_split(&mut self) {
        if self.mono.take().is_some() {
            return;
        }
        if let Some(c) = self.cols.get_mut(self.focus) {
            c.width = PRESETS.iter().copied().find(|p| *p > c.width + 0.01).unwrap_or(PRESETS[0]);
        }
    }

    pub fn focus_parent(&mut self) -> bool {
        let was = self.whole;
        self.whole = !self.cols.is_empty();
        !was && self.whole
    }

    pub fn focused_group(&self) -> Vec<WinId> {
        match self.cols.get(self.focus) {
            Some(c) if self.whole => c.wins.clone(),
            _ => self.focused().into_iter().collect(),
        }
    }

    /// Each column's start on the strip and its width, and the strip's
    /// whole length.
    fn strip(&self, area: Rect, m: &Metrics) -> (Vec<(f32, f32)>, f32, Rect) {
        let a = area.inset(m.outer, m.outer);
        let mut x = 0.0;
        let mut out = Vec::with_capacity(self.cols.len());
        for c in &self.cols {
            // n columns of 1/n fill the area exactly, gaps between.
            let w = (c.width * (a.w + m.inner) - m.inner).max(1.0);
            out.push((x, w));
            x += w + m.inner;
        }
        (out, (x - m.inner).max(0.0), a)
    }

    /// Scroll so the focused column is wholly in view.
    pub fn settle(&mut self, area: Rect, m: &Metrics) {
        let (strip, total, a) = self.strip(area, m);
        if let Some(&(x, w)) = strip.get(self.focus) {
            if x < self.scroll {
                self.scroll = x;
            } else if x + w > self.scroll + a.w {
                self.scroll = x + w - a.w;
            }
        }
        self.scroll = self.scroll.clamp(0.0, (total - a.w).max(0.0));
    }

    /// Scroll by hand (a touchpad or wheel); the focus follows into view.
    pub fn scroll_by(&mut self, dx: f32, area: Rect, m: &Metrics) {
        let (strip, total, a) = self.strip(area, m);
        self.scroll = (self.scroll + dx).clamp(0.0, (total - a.w).max(0.0));
        let in_view = |&(x, w): &(f32, f32)| x >= self.scroll - 0.5 && x + w <= self.scroll + a.w + 0.5;
        if !strip.get(self.focus).is_some_and(in_view) {
            let pick = if dx > 0.0 { strip.iter().position(in_view) } else { strip.iter().rposition(in_view) };
            if let Some(p) = pick {
                self.focus = p;
                self.whole = false;
            }
        }
    }

    pub fn arrange(&self, area: Rect, m: &Metrics) -> Arranged {
        let mut out = Arranged::default();
        if self.cols.is_empty() {
            return out;
        }
        if let Some(stacked) = self.mono {
            return super::master::mono_arrange(&self.windows(), self.focused(), stacked, area, m);
        }
        let (strip, _, a) = self.strip(area, m);
        let rects: Vec<Rect> = strip.iter().map(|&(x, w)| Rect::new(a.x + x - self.scroll, a.y, w, a.h)).collect();
        let visible: Vec<bool> = rects.iter().map(|r| r.x >= a.x - 0.5 && r.right() <= a.right() + 0.5).collect();
        let first = visible.iter().position(|v| *v);
        let last = visible.iter().rposition(|v| *v);
        let mut hidden = Vec::new();
        let mut shown = Vec::new();
        for (ci, c) in self.cols.iter().enumerate() {
            // Out of view: behind the nearest column in view on its side.
            let (r, vis) = if visible[ci] {
                (rects[ci], true)
            } else {
                let near = if first.is_some_and(|f| ci < f) { first } else { last };
                (near.map(|n| rects[n]).unwrap_or(rects[ci]), false)
            };
            for (w, wr) in c.wins.iter().zip(split_rect(r, false, m.inner, &c.weights)) {
                let p = Placement { win: *w, rect: wr, shown: vis };
                if vis {
                    shown.push(p)
                } else {
                    hidden.push(p)
                }
            }
        }
        out.places = hidden;
        out.places.extend(shown);
        out
    }
}
