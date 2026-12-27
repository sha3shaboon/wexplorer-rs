//! Spiral: each window takes part of what the one before it left, turning
//! a quarter each time, so they spiral inwards (or, dwindling, always to
//! the right and down).
//!
//! i3's keys mean the nearest thing: `split h` starts side by side,
//! `split v` starts one above the other, `toggle split` swaps spiral and
//! dwindle; tabbed and stacked show one window at a time.

use super::master::mono_arrange;
use super::{neighbour, split_rect, Arranged, Dir, Metrics, Placement, WinId};
use crate::geom::Rect;

#[derive(Debug, Clone, PartialEq)]
pub struct Spiral {
    wins: Vec<WinId>,
    /// Each split's share for the window it places (index i: window i).
    ratios: Vec<f32>,
    focus: usize,
    /// The first split puts windows one above the other.
    pub vertical_first: bool,
    /// Always right and down, rather than round.
    pub dwindle: bool,
    mono: Option<bool>,
}

impl Spiral {
    pub fn new(vertical_first: bool) -> Spiral {
        Spiral { wins: Vec::new(), ratios: Vec::new(), focus: 0, vertical_first, dwindle: false, mono: None }
    }

    pub fn windows(&self) -> Vec<WinId> {
        self.wins.clone()
    }

    pub fn focused(&self) -> Option<WinId> {
        self.wins.get(self.focus).copied()
    }

    pub fn add(&mut self, w: WinId) {
        let at = if self.wins.is_empty() { 0 } else { self.focus + 1 };
        self.wins.insert(at, w);
        self.ratios.insert(at, 0.5);
        self.focus = at;
    }

    pub fn remove(&mut self, w: WinId) -> bool {
        let Some(i) = self.wins.iter().position(|x| *x == w) else { return false };
        self.wins.remove(i);
        self.ratios.remove(i);
        if self.focus > i || self.focus >= self.wins.len() {
            self.focus = self.focus.saturating_sub(1);
        }
        true
    }

    pub fn focus(&mut self, w: WinId) -> bool {
        match self.wins.iter().position(|x| *x == w) {
            Some(i) => {
                self.focus = i;
                true
            }
            None => false,
        }
    }

    /// Whether split `i` sets windows side by side.
    fn across(&self, i: usize) -> bool {
        (i % 2 == 0) != self.vertical_first
    }

    fn rects(&self, area: Rect, m: &Metrics) -> Vec<Rect> {
        let n = self.wins.len();
        let mut out = Vec::with_capacity(n);
        let mut rest = area.inset(m.outer, m.outer);
        for i in 0..n {
            if i + 1 == n {
                out.push(rest);
                break;
            }
            let r = self.ratios[i];
            // Round: right, down, left, up; dwindling: right and down only.
            let first = self.dwindle || (i / 2) % 2 == 0;
            let across = self.across(i);
            let parts =
                if first { split_rect(rest, across, m.inner, &[r, 1.0 - r]) } else { split_rect(rest, across, m.inner, &[1.0 - r, r]) };
            let (mine, left) = if first { (parts[0], parts[1]) } else { (parts[1], parts[0]) };
            out.push(mine);
            rest = left;
        }
        out
    }

    pub fn focus_dir(&mut self, d: Dir, area: Rect, m: &Metrics) -> Option<WinId> {
        if let Some(stacked) = self.mono {
            let along = if stacked { !d.horizontal() } else { d.horizontal() };
            if !along {
                return None;
            }
            let next = if d.forward() { self.focus.checked_add(1) } else { self.focus.checked_sub(1) };
            self.focus = next.filter(|n| *n < self.wins.len())?;
            return self.focused();
        }
        let rects = self.rects(area, m);
        let from = *rects.get(self.focus)?;
        let all: Vec<(WinId, Rect)> = self.wins.iter().copied().zip(rects).collect();
        let w = neighbour(&all, from, d)?;
        self.focus(w);
        Some(w)
    }

    pub fn move_dir(&mut self, d: Dir, area: Rect, m: &Metrics) -> bool {
        if self.mono.is_some() {
            return false;
        }
        let rects = self.rects(area, m);
        let Some(&from) = rects.get(self.focus) else { return false };
        let all: Vec<(WinId, Rect)> = self.wins.iter().copied().zip(rects).collect();
        let Some(w) = neighbour(&all, from, d) else { return false };
        let j = self.wins.iter().position(|x| *x == w).expect("listed");
        self.wins.swap(self.focus, j);
        self.focus = j;
        true
    }

    /// Swap two windows' places (a drag onto another window).
    pub fn swap(&mut self, a: WinId, b: WinId) -> bool {
        super::swap_ids(&mut self.wins, a, b)
    }

    pub fn resize(&mut self, d: Dir, step: f32, _area: Rect, _m: &Metrics) -> bool {
        let n = self.wins.len();
        if n < 2 {
            return false;
        }
        let by = if d.forward() { step } else { -step };
        // The splits that bound the focused window, nearest first: its own
        // (unless it's the last), then those that made room for it.
        let own = self.focus.min(n - 2);
        for j in (0..=own).rev() {
            if self.across(j) == d.horizontal() {
                // Window j is the split's own part; later ones share the rest.
                let sign = if j == self.focus { 1.0 } else { -1.0 };
                let new = (self.ratios[j] + sign * by).clamp(0.1, 0.9);
                let changed = (new - self.ratios[j]).abs() > 1e-4;
                self.ratios[j] = new;
                return changed;
            }
        }
        false
    }

    pub fn split(&mut self, vertical: bool) {
        self.vertical_first = vertical;
    }

    pub fn tabbed(&mut self, stacked: bool) {
        self.mono = Some(stacked);
    }

    pub fn toggle_split(&mut self) {
        if self.mono.take().is_none() {
            self.dwindle = !self.dwindle;
        }
    }

    pub fn focus_parent(&mut self) -> bool {
        false
    }

    pub fn focused_group(&self) -> Vec<WinId> {
        self.focused().into_iter().collect()
    }

    pub fn arrange(&self, area: Rect, m: &Metrics) -> Arranged {
        match self.mono {
            Some(stacked) => mono_arrange(&self.wins, self.focused(), stacked, area, m),
            None => Arranged {
                places: self.wins.iter().zip(self.rects(area, m)).map(|(w, r)| Placement { win: *w, rect: r, shown: true }).collect(),
                decos: Vec::new(),
            },
        }
    }
}
