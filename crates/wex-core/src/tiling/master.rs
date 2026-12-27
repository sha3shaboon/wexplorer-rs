//! Main and stack: one large window, the others stacked beside it.
//!
//! i3's keys mean the nearest thing: `split h` puts the main window on
//! the left, `split v` on top, `toggle split` turns it round the screen;
//! tabbed and stacked show one window at a time. Focus and moves go to
//! the window that is there on screen.

use super::{neighbour, split_rect, Arranged, Deco, Dir, Metrics, Placement, Tab, WinId};
use crate::geom::Rect;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Side {
    Left,
    Top,
    Right,
    Bottom,
}

impl Side {
    fn next(self) -> Side {
        match self {
            Side::Left => Side::Top,
            Side::Top => Side::Right,
            Side::Right => Side::Bottom,
            Side::Bottom => Side::Left,
        }
    }

    fn across(self) -> bool {
        matches!(self, Side::Left | Side::Right)
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Master {
    wins: Vec<WinId>,
    /// Shares in the stack, by place (the first is unused: the main one).
    weights: Vec<f32>,
    focus: usize,
    /// The main window's share.
    pub ratio: f32,
    pub side: Side,
    mono: Option<bool>,
}

impl Master {
    pub fn new(ratio: f32, landscape: bool) -> Master {
        Master { wins: Vec::new(), weights: Vec::new(), focus: 0, ratio, side: if landscape { Side::Left } else { Side::Top }, mono: None }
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
        self.weights.insert(at, 1.0);
        self.focus = at;
    }

    pub fn remove(&mut self, w: WinId) -> bool {
        let Some(i) = self.wins.iter().position(|x| *x == w) else { return false };
        self.wins.remove(i);
        self.weights.remove(i);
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

    fn rects(&self, area: Rect, m: &Metrics) -> Vec<Rect> {
        let a = area.inset(m.outer, m.outer);
        let n = self.wins.len();
        if n == 0 {
            return Vec::new();
        }
        if n == 1 {
            return vec![a];
        }
        let across = self.side.across();
        let parts = split_rect(a, across, m.inner, &[self.ratio, 1.0 - self.ratio]);
        let (main, stack) = match self.side {
            Side::Left | Side::Top => (parts[0], parts[1]),
            Side::Right | Side::Bottom => {
                let p = split_rect(a, across, m.inner, &[1.0 - self.ratio, self.ratio]);
                (p[1], p[0])
            }
        };
        let mut out = vec![main];
        out.extend(split_rect(stack, !across, m.inner, &self.weights[1..]));
        out
    }

    fn mono_focus(&mut self, d: Dir, stacked: bool) -> Option<WinId> {
        let along = if stacked { !d.horizontal() } else { d.horizontal() };
        if !along {
            return None;
        }
        let next = if d.forward() { self.focus.checked_add(1) } else { self.focus.checked_sub(1) };
        self.focus = next.filter(|n| *n < self.wins.len())?;
        self.focused()
    }

    pub fn focus_dir(&mut self, d: Dir, area: Rect, m: &Metrics) -> Option<WinId> {
        if let Some(stacked) = self.mono {
            return self.mono_focus(d, stacked);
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
        if self.wins.len() < 2 {
            return false;
        }
        let by = if d.forward() { step } else { -step };
        if d.horizontal() == self.side.across() {
            // Across the split: the main window's share.
            let by = if self.focus == 0 { by } else { -by };
            let new = (self.ratio + by).clamp(0.1, 0.9);
            let changed = (new - self.ratio).abs() > 1e-4;
            self.ratio = new;
            changed
        } else if self.focus > 0 {
            super::reweigh(&mut self.weights[1..], self.focus - 1, by)
        } else {
            false
        }
    }

    pub fn split(&mut self, vertical: bool) {
        self.side = if vertical { Side::Top } else { Side::Left };
    }

    pub fn tabbed(&mut self, stacked: bool) {
        self.mono = Some(stacked);
    }

    pub fn toggle_split(&mut self) {
        if self.mono.take().is_none() {
            self.side = self.side.next();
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

/// One window at a time under a row of tabs (or a stack of title bars).
pub(crate) fn mono_arrange(wins: &[WinId], focused: Option<WinId>, stacked: bool, area: Rect, m: &Metrics) -> Arranged {
    let mut out = Arranged::default();
    let a = area.inset(m.outer, m.outer);
    let n = wins.len();
    if n == 0 {
        return out;
    }
    let bar_h = (if stacked { m.tab_h * n as f32 } else { m.tab_h }).min(a.h);
    let content = Rect::new(a.x, a.y + bar_h, a.w, (a.h - bar_h).max(0.0));
    if m.tab_h > 0.0 {
        let tabs = wins
            .iter()
            .enumerate()
            .map(|(i, w)| {
                let rect = if stacked {
                    Rect::new(a.x, a.y + m.tab_h * i as f32, a.w, m.tab_h)
                } else {
                    let tw = a.w / n as f32;
                    Rect::new(a.x + tw * i as f32, a.y, tw, m.tab_h)
                };
                Tab { win: *w, rect, focused: Some(*w) == focused }
            })
            .collect();
        out.decos.push(Deco { rect: Rect::new(a.x, a.y, a.w, bar_h), tabs, stacked, active: true });
    }
    for w in wins.iter().filter(|w| Some(**w) != focused) {
        out.places.push(Placement { win: *w, rect: content, shown: false });
    }
    if let Some(f) = focused {
        out.places.push(Placement { win: f, rect: content, shown: true });
    }
    out
}
