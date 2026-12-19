//! The play queue: what plays now and next, with shuffle and repeat, and
//! the edits a "Now playing" list allows (play next, add, remove, move).

/// What happens at the end of a song.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Repeat {
    #[default]
    Off,
    /// Start the queue again after the last song.
    All,
    /// Play the same song again.
    One,
}

impl Repeat {
    /// Off → All → One → Off, as the repeat button cycles.
    pub fn cycle(self) -> Repeat {
        match self {
            Repeat::Off => Repeat::All,
            Repeat::All => Repeat::One,
            Repeat::One => Repeat::Off,
        }
    }
}

/// A queue of `T` (paths, usually) played in `order`.
#[derive(Debug, Clone)]
pub struct Queue<T> {
    items: Vec<T>,
    /// Play order: indices into `items`.
    order: Vec<usize>,
    /// Where in `order` playback is.
    pos: usize,
    shuffle: bool,
    pub repeat: Repeat,
    seed: u64,
}

impl<T: Clone + PartialEq> Default for Queue<T> {
    fn default() -> Self {
        Queue::new()
    }
}

impl<T: Clone + PartialEq> Queue<T> {
    pub fn new() -> Self {
        Queue { items: Vec::new(), order: Vec::new(), pos: 0, shuffle: false, repeat: Repeat::Off, seed: 0x9e37_79b9_7f4a_7c15 }
    }

    /// Seeds the shuffle (the app uses the clock; tests a constant).
    pub fn with_seed(mut self, seed: u64) -> Self {
        self.seed = seed | 1;
        self
    }

    /// Replaces the queue with `items`, playing `start` first. With
    /// shuffle on, the rest follow in a random order.
    pub fn set(&mut self, items: Vec<T>, start: usize) {
        self.items = items;
        self.order = (0..self.items.len()).collect();
        self.pos = start.min(self.items.len().saturating_sub(1));
        if self.shuffle {
            self.reshuffle();
        }
    }

    pub fn len(&self) -> usize {
        self.items.len()
    }

    pub fn is_empty(&self) -> bool {
        self.items.is_empty()
    }

    pub fn shuffled(&self) -> bool {
        self.shuffle
    }

    /// Where playback is in play order.
    pub fn position(&self) -> usize {
        self.pos
    }

    pub fn current(&self) -> Option<&T> {
        self.order.get(self.pos).map(|&i| &self.items[i])
    }

    /// The queue in play order.
    pub fn in_order(&self) -> impl Iterator<Item = &T> {
        self.order.iter().map(|&i| &self.items[i])
    }

    /// Moves on. `ended` says the song finished by itself (repeat-one
    /// plays it again then; the Next button always moves). None at the end
    /// of the queue with repeat off.
    pub fn next(&mut self, ended: bool) -> Option<&T> {
        if self.items.is_empty() {
            return None;
        }
        if ended && self.repeat == Repeat::One {
            return self.current();
        }
        if self.pos + 1 < self.order.len() {
            self.pos += 1;
        } else if self.repeat != Repeat::Off {
            self.pos = 0;
            if self.shuffle {
                self.reshuffle_all();
            }
        } else {
            return None;
        }
        self.current()
    }

    /// Steps back one song (to the last with repeat-all at the start).
    pub fn prev(&mut self) -> Option<&T> {
        if self.items.is_empty() {
            return None;
        }
        if self.pos > 0 {
            self.pos -= 1;
        } else if self.repeat == Repeat::All {
            self.pos = self.order.len() - 1;
        }
        self.current()
    }

    /// Plays the song at play-order index `at`.
    pub fn jump(&mut self, at: usize) -> Option<&T> {
        if at < self.order.len() {
            self.pos = at;
        }
        self.current()
    }

    /// Turns shuffle on (the songs after the current one in random order,
    /// the current one staying) or off (back to the original order).
    pub fn set_shuffle(&mut self, on: bool) {
        if on == self.shuffle {
            return;
        }
        self.shuffle = on;
        if on {
            self.reshuffle();
        } else if let Some(&cur) = self.order.get(self.pos) {
            self.order = (0..self.items.len()).collect();
            self.pos = cur;
        }
    }

    /// Puts `item` right after the current song.
    pub fn play_next(&mut self, item: T) {
        self.items.push(item);
        let i = self.items.len() - 1;
        let at = if self.order.is_empty() { 0 } else { self.pos + 1 };
        self.order.insert(at, i);
    }

    /// Puts `item` at the end of the queue.
    pub fn add(&mut self, item: T) {
        self.items.push(item);
        self.order.push(self.items.len() - 1);
    }

    /// Takes the song at play-order index `at` out. Removing the current
    /// song makes the next one current.
    pub fn remove(&mut self, at: usize) {
        if at >= self.order.len() {
            return;
        }
        let i = self.order.remove(at);
        self.items.remove(i);
        for o in &mut self.order {
            if *o > i {
                *o -= 1;
            }
        }
        if at < self.pos || (self.pos >= self.order.len() && self.pos > 0) {
            self.pos -= 1;
        }
    }

    /// Moves the song at play-order index `from` to `to`; the current song
    /// stays current.
    pub fn move_item(&mut self, from: usize, to: usize) {
        if from >= self.order.len() || to >= self.order.len() || from == to {
            return;
        }
        let cur = self.order[self.pos];
        let v = self.order.remove(from);
        self.order.insert(to, v);
        self.pos = self.order.iter().position(|&o| o == cur).unwrap_or(0);
    }

    /// Removes every song but the current one.
    pub fn clear_others(&mut self) {
        if let Some(cur) = self.current().cloned() {
            self.set(vec![cur], 0);
        } else {
            self.set(Vec::new(), 0);
        }
    }

    fn rand(&mut self) -> u64 {
        // xorshift64*
        let mut x = self.seed;
        x ^= x >> 12;
        x ^= x << 25;
        x ^= x >> 27;
        self.seed = x;
        x.wrapping_mul(0x2545_f491_4f6c_dd1d)
    }

    /// Shuffles everything after the current song, which moves to the front.
    fn reshuffle(&mut self) {
        if self.order.is_empty() {
            return;
        }
        let cur = self.order[self.pos];
        let mut rest: Vec<usize> = (0..self.items.len()).filter(|&i| i != cur).collect();
        self.fisher_yates(&mut rest);
        self.order = std::iter::once(cur).chain(rest).collect();
        self.pos = 0;
    }

    fn reshuffle_all(&mut self) {
        let mut all: Vec<usize> = (0..self.items.len()).collect();
        self.fisher_yates(&mut all);
        self.order = all;
    }

    fn fisher_yates(&mut self, v: &mut [usize]) {
        for i in (1..v.len()).rev() {
            let j = (self.rand() % (i as u64 + 1)) as usize;
            v.swap(i, j);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn q(n: usize) -> Queue<usize> {
        let mut q = Queue::new().with_seed(42);
        q.set((0..n).collect(), 0);
        q
    }

    #[test]
    fn plays_in_order_and_stops() {
        let mut q = q(3);
        assert_eq!(q.current(), Some(&0));
        assert_eq!(q.next(true), Some(&1));
        assert_eq!(q.next(true), Some(&2));
        assert_eq!(q.next(true), None);
        assert_eq!(q.current(), Some(&2));
        assert_eq!(q.prev(), Some(&1));
    }

    #[test]
    fn repeat_modes() {
        let mut q = q(2);
        q.repeat = Repeat::One;
        assert_eq!(q.next(true), Some(&0));
        assert_eq!(q.next(false), Some(&1));
        q.repeat = Repeat::All;
        assert_eq!(q.next(true), Some(&0));
        assert_eq!(q.prev(), Some(&1));
        assert_eq!(Repeat::Off.cycle().cycle().cycle(), Repeat::Off);
    }

    #[test]
    fn shuffle_keeps_current_and_everything() {
        let mut q = q(10);
        q.jump(4);
        q.set_shuffle(true);
        assert_eq!(q.current(), Some(&4));
        assert_eq!(q.position(), 0);
        let mut all: Vec<usize> = q.in_order().copied().collect();
        assert_ne!(all, (0..10).collect::<Vec<_>>());
        all.sort();
        assert_eq!(all, (0..10).collect::<Vec<_>>());
        q.next(false);
        let now = *q.current().unwrap();
        q.set_shuffle(false);
        assert_eq!(q.current(), Some(&now));
        assert_eq!(q.position(), now);
    }

    #[test]
    fn edits() {
        let mut q = q(3); // 0 1 2, at 0
        q.play_next(9); // 0 9 1 2
        assert_eq!(q.in_order().copied().collect::<Vec<_>>(), vec![0, 9, 1, 2]);
        q.add(7); // 0 9 1 2 7
        q.next(false); // at 9
        q.remove(0); // 9 1 2 7, still at 9
        assert_eq!(q.current(), Some(&9));
        q.remove(0); // removing current: 1 becomes current
        assert_eq!(q.current(), Some(&1));
        q.move_item(2, 0); // 7 1 2
        assert_eq!(q.in_order().copied().collect::<Vec<_>>(), vec![7, 1, 2]);
        assert_eq!(q.current(), Some(&1));
        q.jump(2);
        q.remove(2); // removing the last, current: back one
        assert_eq!(q.current(), Some(&1));
        q.clear_others();
        assert_eq!(q.len(), 1);
    }

    #[test]
    fn empty_queue() {
        let mut q: Queue<u8> = Queue::new();
        assert!(q.next(false).is_none());
        assert!(q.prev().is_none());
        q.play_next(1);
        assert_eq!(q.current(), Some(&1));
    }
}
