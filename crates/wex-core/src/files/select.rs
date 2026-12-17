//! Selection over items in display order, sized for very large folders:
//! a bit per item, so checks are O(1) and select-all is one pass.

use std::collections::HashSet;

#[derive(Debug, Clone, PartialEq, Default)]
pub struct Selection {
    bits: Vec<bool>,
    count: usize,
    /// Where a Shift range starts.
    pub anchor: Option<usize>,
    /// The item with the focus rectangle (keyboard position).
    pub focus: Option<usize>,
}

impl Selection {
    pub fn new(len: usize) -> Selection {
        Selection { bits: vec![false; len], ..Default::default() }
    }

    pub fn len(&self) -> usize {
        self.bits.len()
    }

    pub fn is_empty(&self) -> bool {
        self.count == 0
    }

    /// How many are selected.
    pub fn count(&self) -> usize {
        self.count
    }

    pub fn contains(&self, i: usize) -> bool {
        self.bits.get(i).copied().unwrap_or(false)
    }

    pub fn iter(&self) -> impl Iterator<Item = usize> + '_ {
        self.bits.iter().enumerate().filter(|(_, &b)| b).map(|(i, _)| i)
    }

    pub fn first(&self) -> Option<usize> {
        self.iter().next()
    }

    fn set(&mut self, i: usize, on: bool) {
        if let Some(b) = self.bits.get_mut(i) {
            if *b != on {
                *b = on;
                if on {
                    self.count += 1;
                } else {
                    self.count -= 1;
                }
            }
        }
    }

    pub fn clear(&mut self) {
        if self.count > 0 {
            self.bits.iter_mut().for_each(|b| *b = false);
            self.count = 0;
        }
    }

    pub fn select_all(&mut self) {
        self.bits.iter_mut().for_each(|b| *b = true);
        self.count = self.bits.len();
    }

    pub fn invert(&mut self) {
        self.bits.iter_mut().for_each(|b| *b = !*b);
        self.count = self.bits.len() - self.count;
    }

    /// Select just `i`, which becomes the anchor and the focus.
    pub fn only(&mut self, i: usize) {
        self.clear();
        self.set(i, true);
        self.anchor = Some(i);
        self.focus = Some(i);
    }

    fn range(&mut self, a: usize, b: usize, on: bool) {
        for i in a.min(b)..=a.max(b) {
            self.set(i, on);
        }
    }

    /// A click on `i`: plain selects it alone, Ctrl toggles it, Shift selects
    /// from the anchor (Ctrl+Shift adds that range to what is selected).
    pub fn click(&mut self, i: usize, ctrl: bool, shift: bool) {
        if i >= self.len() {
            return;
        }
        match (shift, self.anchor) {
            (true, Some(a)) => {
                if !ctrl {
                    self.clear();
                }
                self.range(a, i, true);
                self.focus = Some(i);
            }
            _ if ctrl => {
                let on = !self.contains(i);
                self.set(i, on);
                self.anchor = Some(i);
                self.focus = Some(i);
            }
            _ => self.only(i),
        }
    }

    /// A press on an item that is already selected keeps the selection (the
    /// press may start a drag); the release then calls `click`.
    pub fn press_keeps(&self, i: usize, ctrl: bool, shift: bool) -> bool {
        !ctrl && !shift && self.contains(i)
    }

    /// The keyboard moved the focus to `to`: plain selects it alone, Shift
    /// extends from the anchor, Ctrl only moves the focus (Space then toggles).
    pub fn key_move(&mut self, to: usize, ctrl: bool, shift: bool) {
        if to >= self.len() {
            return;
        }
        match (shift, ctrl) {
            (true, _) => {
                let a = self.anchor.unwrap_or(to);
                if !ctrl {
                    self.clear();
                }
                self.range(a, to, true);
                self.anchor = Some(a);
                self.focus = Some(to);
            }
            (false, true) => self.focus = Some(to),
            (false, false) => self.only(to),
        }
    }

    /// Ctrl+Space: toggle the focused item.
    pub fn toggle_focus(&mut self) {
        if let Some(f) = self.focus {
            let on = !self.contains(f);
            self.set(f, on);
            self.anchor = Some(f);
        }
    }

    /// A rubber band now covers `hits`. With Ctrl it toggles items against
    /// the selection from when the band started (`base`), else it replaces it.
    pub fn band(&mut self, hits: &[usize], base: Option<&Selection>) {
        self.clear();
        if let Some(b) = base {
            for i in b.iter() {
                self.set(i, true);
            }
            for &i in hits {
                let on = !b.contains(i);
                self.set(i, on);
            }
        } else {
            for &i in hits {
                self.set(i, true);
            }
        }
        if let Some(&last) = hits.last() {
            self.focus = Some(last);
            if self.anchor.is_none() {
                self.anchor = hits.first().copied();
            }
        }
    }

    /// The keys of what is selected, focused and anchored: to carry the
    /// selection over a re-sort or a refresh.
    pub fn remember(&self, key: impl Fn(usize) -> String) -> Remembered {
        Remembered {
            selected: self.iter().map(|i| key(i).to_lowercase()).collect(),
            focus: self.focus.map(|i| key(i).to_lowercase()),
            anchor: self.anchor.map(|i| key(i).to_lowercase()),
        }
    }

    /// Rebuild over a new list of `len` items: those whose key was
    /// remembered are selected again.
    pub fn restore(len: usize, r: &Remembered, key: impl Fn(usize) -> String) -> Selection {
        let mut s = Selection::new(len);
        for i in 0..len {
            let k = key(i).to_lowercase();
            if r.selected.contains(&k) {
                s.set(i, true);
            }
            if r.focus.as_ref() == Some(&k) {
                s.focus = Some(i);
            }
            if r.anchor.as_ref() == Some(&k) {
                s.anchor = Some(i);
            }
        }
        s
    }
}

/// A selection by item key (case-insensitive), independent of order.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Remembered {
    pub selected: HashSet<String>,
    pub focus: Option<String>,
    pub anchor: Option<String>,
}

impl Remembered {
    /// Select these keys once they show up (after a paste or "New folder").
    pub fn keys<I: IntoIterator<Item = S>, S: AsRef<str>>(keys: I) -> Remembered {
        let selected: HashSet<String> = keys.into_iter().map(|k| k.as_ref().to_lowercase()).collect();
        let first = selected.iter().next().cloned();
        Remembered { selected, focus: first.clone(), anchor: first }
    }
}

/// Type-to-find over display names: the first item after `from` (wrapping)
/// that starts with `prefix`. Typing more letters of the same name stays on it.
pub fn find_prefix<'a>(names: impl Fn(usize) -> &'a str, len: usize, prefix: &str, from: Option<usize>) -> Option<usize> {
    let p = prefix.to_lowercase();
    if p.is_empty() || len == 0 {
        return None;
    }
    // Pressing the same letter over and over cycles through the names that start with it.
    let mut chars = p.chars();
    let first = chars.next()?;
    let repeated = chars.all(|c| c == first);
    let start = match from {
        Some(f) if p.chars().count() > 1 && !repeated => f,
        Some(f) => f + 1,
        None => 0,
    };
    let key: String = if repeated { first.to_string() } else { p };
    (0..len).map(|k| (start + k) % len).find(|&i| names(i).to_lowercase().starts_with(&key))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sel(s: &Selection) -> Vec<usize> {
        s.iter().collect()
    }

    #[test]
    fn clicks() {
        let mut s = Selection::new(10);
        s.click(3, false, false);
        assert_eq!(sel(&s), [3]);
        s.click(6, false, true);
        assert_eq!(sel(&s), [3, 4, 5, 6]);
        assert_eq!((s.anchor, s.focus), (Some(3), Some(6)));
        s.click(1, false, true);
        assert_eq!(sel(&s), [1, 2, 3]);
        s.click(8, true, false);
        assert_eq!(sel(&s), [1, 2, 3, 8]);
        s.click(2, true, false);
        assert_eq!(sel(&s), [1, 3, 8]);
        s.click(0, true, true);
        assert_eq!(sel(&s), [0, 1, 2, 3, 8], "Ctrl+Shift adds the range from the anchor (2)");
        assert_eq!(s.count(), 5);
        s.click(99, false, false);
        assert_eq!(s.count(), 5);
        assert!(s.press_keeps(8, false, false) && !s.press_keeps(4, false, false) && !s.press_keeps(8, true, false));
    }

    #[test]
    fn keys() {
        let mut s = Selection::new(10);
        s.key_move(2, false, false);
        s.key_move(5, false, true);
        assert_eq!(sel(&s), [2, 3, 4, 5]);
        s.key_move(1, false, true);
        assert_eq!(sel(&s), [1, 2]);
        s.key_move(7, true, false);
        assert_eq!((sel(&s), s.focus), (vec![1, 2], Some(7)));
        s.toggle_focus();
        assert_eq!(sel(&s), [1, 2, 7]);
        s.key_move(9, false, false);
        assert_eq!(sel(&s), [9]);
        s.select_all();
        assert_eq!(s.count(), 10);
        s.invert();
        assert!(s.is_empty());
        s.click(4, false, false);
        s.invert();
        assert_eq!(s.count(), 9);
        assert!(!s.contains(4));
    }

    #[test]
    fn bands() {
        let mut s = Selection::new(10);
        s.click(0, false, false);
        let base = s.clone();
        s.band(&[0, 1, 2], Some(&base));
        assert_eq!(sel(&s), [1, 2], "Ctrl band toggles against the start");
        s.band(&[4, 5], None);
        assert_eq!(sel(&s), [4, 5]);
        assert_eq!(s.focus, Some(5));
        s.band(&[], None);
        assert!(s.is_empty());
    }

    #[test]
    fn survives_a_resort() {
        let keys = ["a", "B", "c", "d"];
        let mut s = Selection::new(4);
        s.click(1, false, false);
        s.click(3, true, false);
        let r = s.remember(|i| keys[i].to_owned());
        let resorted = ["d", "c", "b", "a", "e"];
        let t = Selection::restore(5, &r, |i| resorted[i].to_owned());
        assert_eq!(sel(&t), [0, 2]);
        assert_eq!((t.focus, t.anchor), (Some(0), Some(0)));
        let n = Selection::restore(5, &Remembered::keys(["E"]), |i| resorted[i].to_owned());
        assert_eq!((sel(&n), n.focus), (vec![4], Some(4)));
    }

    #[test]
    fn type_to_find() {
        let names = ["apple", "Banana", "berry", "blue", "cherry"];
        let f = |p: &str, from| find_prefix(|i| names[i], names.len(), p, from);
        assert_eq!(f("b", None), Some(1));
        assert_eq!(f("b", Some(1)), Some(2));
        assert_eq!(f("bb", Some(2)), Some(3), "the same letter again cycles");
        assert_eq!(f("bl", Some(2)), Some(3));
        assert_eq!(f("be", Some(2)), Some(2), "more letters of the same name stay on it");
        assert_eq!(f("c", Some(4)), Some(4));
        assert_eq!(f("z", None), None);
        assert_eq!(f("", None), None);
    }
}
