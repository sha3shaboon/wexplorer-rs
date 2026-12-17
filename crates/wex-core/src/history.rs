//! Most-recently-used command history (Run box), newest first, de-duplicated.

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct History {
    entries: Vec<String>,
    cap: usize,
    /// Browsing position for Up/Down; `None` = editing a new line.
    cursor: Option<usize>,
}

impl History {
    pub fn new(cap: usize) -> Self {
        Self { entries: Vec::new(), cap: cap.max(1), cursor: None }
    }

    pub fn from_lines(text: &str, cap: usize) -> Self {
        let mut h = Self::new(cap);
        for line in text.lines().rev() {
            h.push(line);
        }
        h.cursor = None;
        h
    }

    pub fn to_lines(&self) -> String {
        let mut s = self.entries.join("\n");
        s.push('\n');
        s
    }

    pub fn entries(&self) -> &[String] {
        &self.entries
    }

    pub fn push(&mut self, cmd: &str) {
        let cmd = cmd.trim();
        if cmd.is_empty() {
            return;
        }
        self.entries.retain(|e| !e.eq_ignore_ascii_case(cmd));
        self.entries.insert(0, cmd.to_owned());
        self.entries.truncate(self.cap);
        self.cursor = None;
    }

    /// Up arrow: the next older entry.
    pub fn older(&mut self) -> Option<&str> {
        if self.entries.is_empty() {
            return None;
        }
        let next = self.cursor.map_or(0, |c| (c + 1).min(self.entries.len() - 1));
        self.cursor = Some(next);
        Some(&self.entries[next])
    }

    /// Down arrow: the next newer entry, or `None` past the newest.
    pub fn newer(&mut self) -> Option<&str> {
        match self.cursor {
            Some(0) | None => {
                self.cursor = None;
                None
            }
            Some(c) => {
                self.cursor = Some(c - 1);
                Some(&self.entries[c - 1])
            }
        }
    }

    pub fn reset_cursor(&mut self) {
        self.cursor = None;
    }

    /// First entry starting with `prefix` (case-insensitive), for inline completion.
    pub fn complete(&self, prefix: &str) -> Option<&str> {
        if prefix.is_empty() {
            return None;
        }
        let p = prefix.to_lowercase();
        self.entries.iter().map(String::as_str).find(|e| e.len() > prefix.len() && e.to_lowercase().starts_with(&p))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mru_order_dedup_cap() {
        let mut h = History::new(3);
        for c in ["a", "b", "c", "B", "d", "  "] {
            h.push(c);
        }
        assert_eq!(h.entries(), &["d", "B", "c"]);
    }

    #[test]
    fn browse() {
        let mut h = History::new(10);
        h.push("one");
        h.push("two");
        assert_eq!(h.older(), Some("two"));
        assert_eq!(h.older(), Some("one"));
        assert_eq!(h.older(), Some("one"), "stops at the oldest");
        assert_eq!(h.newer(), Some("two"));
        assert_eq!(h.newer(), None);
        assert_eq!(h.newer(), None);
    }

    #[test]
    fn persist_roundtrip() {
        let mut h = History::new(10);
        h.push("notepad");
        h.push("cmd /k dir");
        let back = History::from_lines(&h.to_lines(), 10);
        assert_eq!(back.entries(), h.entries());
    }

    #[test]
    fn completion() {
        let mut h = History::new(10);
        h.push("notepad C:\\x.txt");
        h.push("cmd");
        assert_eq!(h.complete("NOTE"), Some("notepad C:\\x.txt"));
        assert_eq!(h.complete("cmd"), None, "exact match is not a completion");
        assert_eq!(h.complete(""), None);
    }
}
