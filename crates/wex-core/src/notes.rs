//! Notes and to-do lists for the widgets. Both are kept as Markdown, so
//! they open in any editor: a note is its text; a to-do list is a checklist
//! (`- [ ] buy milk`, `- [x] call Sam`).

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Todo {
    pub text: String,
    pub done: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct TodoList {
    pub items: Vec<Todo>,
}

impl TodoList {
    /// A list from its file. Lines that are not checklist items become
    /// items too (so a list typed by hand works); blank lines are skipped.
    pub fn parse(s: &str) -> TodoList {
        let items = s
            .lines()
            .map(str::trim)
            .filter(|l| !l.is_empty() && !l.starts_with('#'))
            .map(|l| {
                let l = l.strip_prefix("- ").or_else(|| l.strip_prefix("* ")).unwrap_or(l);
                let (done, text) = if let Some(t) = l.strip_prefix("[ ]") {
                    (false, t)
                } else if let Some(t) = l.strip_prefix("[x]").or_else(|| l.strip_prefix("[X]")) {
                    (true, t)
                } else {
                    (false, l)
                };
                Todo { text: text.trim().to_string(), done }
            })
            .filter(|t| !t.text.is_empty())
            .collect();
        TodoList { items }
    }

    pub fn to_markdown(&self) -> String {
        self.items.iter().map(|t| format!("- [{}] {}\n", if t.done { 'x' } else { ' ' }, t.text)).collect()
    }

    /// Adds an item at the end of the open ones. False for empty text.
    pub fn add(&mut self, text: &str) -> bool {
        let text = text.split_whitespace().collect::<Vec<_>>().join(" ");
        if text.is_empty() {
            return false;
        }
        let at = self.items.iter().position(|t| t.done).unwrap_or(self.items.len());
        self.items.insert(at, Todo { text, done: false });
        true
    }

    /// Ticks or unticks item `i`: a ticked item moves below the open ones,
    /// an unticked one back to the end of them.
    pub fn toggle(&mut self, i: usize) {
        if i >= self.items.len() {
            return;
        }
        let mut t = self.items.remove(i);
        t.done = !t.done;
        let at = if t.done { self.items.len() } else { self.items.iter().position(|t| t.done).unwrap_or(self.items.len()) };
        self.items.insert(at, t);
    }

    pub fn remove(&mut self, i: usize) {
        if i < self.items.len() {
            self.items.remove(i);
        }
    }

    pub fn clear_done(&mut self) {
        self.items.retain(|t| !t.done);
    }

    pub fn open(&self) -> usize {
        self.items.iter().filter(|t| !t.done).count()
    }

    /// The items shown (indices into `items`): all, or the open ones only.
    pub fn shown(&self, keep_done: bool) -> Vec<usize> {
        (0..self.items.len()).filter(|&i| keep_done || !self.items[i].done).collect()
    }

    /// "3 to do", "All done", "Nothing yet".
    pub fn summary(&self) -> String {
        match (self.items.len(), self.open()) {
            (0, _) => "Nothing yet".into(),
            (_, 0) => "All done".into(),
            (_, n) => format!("{n} to do"),
        }
    }
}

/// A note's first line, as its title.
pub fn note_title(text: &str) -> &str {
    text.lines().map(|l| l.trim().trim_start_matches('#').trim()).find(|l| !l.is_empty()).unwrap_or("")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn todo_round_trip() {
        let s = "# Groceries\n- [ ] milk\n- [x] bread\n\neggs\n* [X] jam\n- [ ]   \n";
        let l = TodoList::parse(s);
        assert_eq!(l.items.len(), 4);
        assert_eq!(l.items[2], Todo { text: "eggs".into(), done: false });
        assert!(l.items[3].done);
        assert_eq!(TodoList::parse(&l.to_markdown()), l);
    }

    #[test]
    fn ticking_moves_items() {
        let mut l = TodoList::default();
        assert_eq!(l.summary(), "Nothing yet");
        assert!(l.add("  milk  "));
        assert!(l.add("bread"));
        assert!(!l.add("   "));
        l.toggle(0); // milk done: to the end
        assert_eq!(l.items[0].text, "bread");
        assert!(l.items[1].done);
        assert!(l.add("eggs")); // before the done ones
        assert_eq!(l.items[1].text, "eggs");
        assert_eq!(l.summary(), "2 to do");
        assert_eq!(l.shown(false), vec![0, 1]);
        assert_eq!(l.shown(true).len(), 3);
        l.toggle(2); // milk back, at the end of the open ones
        assert_eq!(l.items[2].text, "milk");
        assert!(!l.items[2].done);
        l.toggle(0);
        l.toggle(0);
        l.toggle(0);
        assert_eq!(l.summary(), "All done");
        l.clear_done();
        assert!(l.items.is_empty());
        l.toggle(5);
        l.remove(5);
    }

    #[test]
    fn titles() {
        assert_eq!(note_title("\n\n# Ideas \nmore"), "Ideas");
        assert_eq!(note_title("   "), "");
    }
}
