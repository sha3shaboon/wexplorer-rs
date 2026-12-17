//! Tabs of a folder window: opening, closing, moving, and the strip layout.

/// The tabs, each holding a `T`, and which one is active.
#[derive(Debug, Clone, PartialEq)]
pub struct Tabs<T> {
    pub list: Vec<T>,
    pub active: usize,
}

impl<T> Tabs<T> {
    pub fn new(first: T) -> Self {
        Self { list: vec![first], active: 0 }
    }

    pub fn len(&self) -> usize {
        self.list.len()
    }

    pub fn is_empty(&self) -> bool {
        self.list.is_empty()
    }

    pub fn current(&self) -> &T {
        &self.list[self.active]
    }

    pub fn current_mut(&mut self) -> &mut T {
        &mut self.list[self.active]
    }

    /// Open a tab right after the active one; `activate` switches to it
    /// (Ctrl+T does, a middle-click on a folder does not).
    pub fn open(&mut self, t: T, activate: bool) -> usize {
        let at = (self.active + 1).min(self.list.len());
        self.list.insert(at, t);
        if activate {
            self.active = at;
        }
        at
    }

    /// Close tab `i` and return it. The tab to the right becomes active (the
    /// left one for the last tab). The last remaining tab cannot be closed
    /// here: closing it closes the window.
    pub fn close(&mut self, i: usize) -> Option<T> {
        if self.list.len() <= 1 || i >= self.list.len() {
            return None;
        }
        let t = self.list.remove(i);
        if i < self.active || (i == self.active && self.active == self.list.len()) {
            self.active -= 1;
        }
        Some(t)
    }

    /// Close every tab but `keep`.
    pub fn close_others(&mut self, keep: usize) {
        if keep < self.list.len() {
            let t = self.list.swap_remove(keep);
            self.list.clear();
            self.list.push(t);
            self.active = 0;
        }
    }

    /// Drag tab `from` to position `to`; the active tab stays active.
    pub fn move_tab(&mut self, from: usize, to: usize) {
        if from >= self.list.len() {
            return;
        }
        let to = to.min(self.list.len() - 1);
        let t = self.list.remove(from);
        self.list.insert(to, t);
        self.active = if self.active == from {
            to
        } else if from < self.active && to >= self.active {
            self.active - 1
        } else if from > self.active && to <= self.active {
            self.active + 1
        } else {
            self.active
        };
    }

    /// Ctrl+Tab / Ctrl+Shift+Tab.
    pub fn cycle(&mut self, forward: bool) {
        let n = self.list.len();
        self.active = if forward { (self.active + 1) % n } else { (self.active + n - 1) % n };
    }

    /// Ctrl+1..8 picks that tab, Ctrl+9 the last one.
    pub fn pick(&mut self, digit: u32) {
        let n = self.list.len();
        self.active = match digit {
            9 => n - 1,
            d @ 1..=8 if (d as usize) <= n => d as usize - 1,
            _ => self.active,
        };
    }
}

/// Tab width for `n` tabs in `avail` DIPs (the new-tab button already
/// taken off): shared evenly between `min` and `max`. Tabs that would be
/// narrower than `min` scroll.
pub fn tab_width(n: usize, avail: f32, min: f32, max: f32) -> f32 {
    if n == 0 {
        return max;
    }
    (avail / n as f32).clamp(min, max).floor()
}

/// The tab at strip x `x` (tabs start at 0 and are `w` wide, after scrolling by `scroll`).
pub fn tab_at(x: f32, n: usize, w: f32, scroll: f32) -> Option<usize> {
    let x = x + scroll;
    if x < 0.0 || w <= 0.0 {
        return None;
    }
    let i = (x / w) as usize;
    (i < n).then_some(i)
}

/// Where a dragged tab lands: the slot its centre is over.
pub fn drop_slot(center_x: f32, n: usize, w: f32, scroll: f32) -> usize {
    if n == 0 || w <= 0.0 {
        return 0;
    }
    (((center_x + scroll) / w).floor().max(0.0) as usize).min(n - 1)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn open_close() {
        let mut t = Tabs::new("a");
        assert_eq!(t.close(0), None, "the last tab stays");
        t.open("b", true);
        t.open("c", false);
        assert_eq!(t.list, ["a", "b", "c"]);
        assert_eq!(*t.current(), "b");
        t.active = 0;
        t.open("x", true);
        assert_eq!(t.list, ["a", "x", "b", "c"]);
        assert_eq!(t.close(1), Some("x"));
        assert_eq!(*t.current(), "b", "the tab to the right takes over");
        t.active = 2;
        t.close(2);
        assert_eq!(*t.current(), "b", "closing the last tab moves left");
        t.close(0);
        assert_eq!((t.list.clone(), t.active), (vec!["b"], 0));
        let mut u = Tabs::new(1);
        u.open(2, true);
        u.open(3, true);
        u.close(0);
        assert_eq!(*u.current(), 3);
        u.open(4, false);
        u.close_others(0);
        assert_eq!((u.list.clone(), u.active), (vec![2], 0));
    }

    #[test]
    fn moving_keeps_the_active_tab() {
        let mut t = Tabs { list: vec!['a', 'b', 'c', 'd'], active: 1 };
        t.move_tab(1, 3);
        assert_eq!((t.list.iter().collect::<String>(), *t.current()), ("acdb".into(), 'b'));
        t.move_tab(0, 2);
        assert_eq!((t.list.iter().collect::<String>(), *t.current()), ("cdab".into(), 'b'));
        t.move_tab(3, 0);
        assert_eq!((t.list.iter().collect::<String>(), *t.current()), ("bcda".into(), 'b'));
        t.move_tab(2, 0);
        assert_eq!((t.list.iter().collect::<String>(), *t.current()), ("dbca".into(), 'b'));
        t.move_tab(9, 0);
        assert_eq!(t.list.len(), 4);
    }

    #[test]
    fn keys() {
        let mut t = Tabs { list: vec![0, 1, 2], active: 0 };
        t.cycle(false);
        assert_eq!(t.active, 2);
        t.cycle(true);
        assert_eq!(t.active, 0);
        t.pick(9);
        assert_eq!(t.active, 2);
        t.pick(2);
        assert_eq!(t.active, 1);
        t.pick(5);
        assert_eq!(t.active, 1);
    }

    #[test]
    fn strip() {
        assert_eq!(tab_width(2, 1000.0, 80.0, 240.0), 240.0);
        assert_eq!(tab_width(10, 1000.0, 80.0, 240.0), 100.0);
        assert_eq!(tab_width(20, 1000.0, 80.0, 240.0), 80.0);
        assert_eq!(tab_at(250.0, 3, 100.0, 0.0), Some(2));
        assert_eq!(tab_at(250.0, 3, 100.0, 100.0), None);
        assert_eq!(tab_at(-1.0, 3, 100.0, 0.0), None);
        assert_eq!(drop_slot(-30.0, 3, 100.0, 0.0), 0);
        assert_eq!(drop_slot(150.0, 3, 100.0, 0.0), 1);
        assert_eq!(drop_slot(950.0, 3, 100.0, 0.0), 2);
    }
}
