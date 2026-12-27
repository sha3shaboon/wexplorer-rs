//! Text editing state for the shell's text boxes (Run box, Start search,
//! the address bar; multi-line for notes). Positions are byte offsets on
//! `char` boundaries; DirectWrite wants UTF-16 offsets, so conversions are
//! provided.

use std::ops::Range;

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct TextEdit {
    text: String,
    caret: usize,
    anchor: usize,
    /// Line breaks are kept (as `\n`) rather than turned into spaces.
    lines: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Class {
    Space,
    Word,
    Punct,
}

fn class(c: char) -> Class {
    if c.is_whitespace() {
        Class::Space
    } else if c.is_alphanumeric() || c == '_' {
        Class::Word
    } else {
        Class::Punct
    }
}

impl TextEdit {
    pub fn new(text: &str) -> Self {
        let mut t = Self::default();
        t.set_text(text);
        t
    }

    /// An empty multi-line text: line breaks and tabs are kept.
    pub fn multiline() -> Self {
        Self { lines: true, ..Self::default() }
    }

    pub fn text(&self) -> &str {
        &self.text
    }

    pub fn caret(&self) -> usize {
        self.caret
    }

    pub fn anchor(&self) -> usize {
        self.anchor
    }

    /// Replace everything and put the caret at the end, with the text selected
    /// when `select` is set (so typing replaces it).
    pub fn set_text_selected(&mut self, text: &str, select: bool) {
        self.text = sanitize(text, self.lines);
        self.caret = self.text.len();
        self.anchor = if select { 0 } else { self.caret };
    }

    /// Empty it, overwriting what it held first (a password).
    pub fn wipe(&mut self) {
        crate::lock::wipe_string(&mut self.text);
        self.caret = 0;
        self.anchor = 0;
    }

    pub fn set_text(&mut self, text: &str) {
        self.set_text_selected(text, false);
    }

    pub fn selection(&self) -> Range<usize> {
        self.caret.min(self.anchor)..self.caret.max(self.anchor)
    }

    pub fn has_selection(&self) -> bool {
        self.caret != self.anchor
    }

    pub fn selected_text(&self) -> &str {
        &self.text[self.selection()]
    }

    pub fn select_all(&mut self) {
        self.anchor = 0;
        self.caret = self.text.len();
    }

    fn delete_selection(&mut self) -> bool {
        if !self.has_selection() {
            return false;
        }
        let r = self.selection();
        self.text.replace_range(r.clone(), "");
        self.caret = r.start;
        self.anchor = r.start;
        true
    }

    /// Type or paste text. Line breaks become spaces (unless multi-line);
    /// other control characters are dropped.
    pub fn insert(&mut self, s: &str) {
        self.delete_selection();
        let s = sanitize(s, self.lines);
        self.text.insert_str(self.caret, &s);
        self.caret += s.len();
        self.anchor = self.caret;
    }

    pub fn backspace(&mut self, word: bool) {
        if self.delete_selection() || self.caret == 0 {
            return;
        }
        let start = if word { self.word_left(self.caret) } else { self.prev_char(self.caret) };
        self.text.replace_range(start..self.caret, "");
        self.caret = start;
        self.anchor = start;
    }

    pub fn delete(&mut self, word: bool) {
        if self.delete_selection() || self.caret == self.text.len() {
            return;
        }
        let end = if word { self.word_right(self.caret) } else { self.next_char(self.caret) };
        self.text.replace_range(self.caret..end, "");
    }

    pub fn left(&mut self, extend: bool, word: bool) {
        let to = if !extend && !word && self.has_selection() {
            self.selection().start
        } else if word {
            self.word_left(self.caret)
        } else {
            self.prev_char(self.caret)
        };
        self.move_to(to, extend);
    }

    pub fn right(&mut self, extend: bool, word: bool) {
        let to = if !extend && !word && self.has_selection() {
            self.selection().end
        } else if word {
            self.word_right(self.caret)
        } else {
            self.next_char(self.caret)
        };
        self.move_to(to, extend);
    }

    pub fn home(&mut self, extend: bool) {
        self.move_to(0, extend);
    }

    pub fn end(&mut self, extend: bool) {
        self.move_to(self.text.len(), extend);
    }

    /// Move the caret to byte offset `pos` (snapped to a char boundary).
    pub fn move_to(&mut self, pos: usize, extend: bool) {
        let mut pos = pos.min(self.text.len());
        while !self.text.is_char_boundary(pos) {
            pos -= 1;
        }
        self.caret = pos;
        if !extend {
            self.anchor = pos;
        }
    }

    /// Select the word around `pos` (double-click).
    pub fn select_word_at(&mut self, pos: usize) {
        self.move_to(pos, false);
        let c = self.text[self.caret..].chars().next().or_else(|| self.text[..self.caret].chars().next_back());
        let Some(c) = c else { return };
        let k = class(c);
        let mut start = self.caret;
        while let Some(p) = self.text[..start].chars().next_back() {
            if class(p) != k {
                break;
            }
            start -= p.len_utf8();
        }
        let mut end = self.caret;
        while let Some(n) = self.text[end..].chars().next() {
            if class(n) != k {
                break;
            }
            end += n.len_utf8();
        }
        self.anchor = start;
        self.caret = end;
    }

    fn prev_char(&self, i: usize) -> usize {
        self.text[..i].chars().next_back().map_or(0, |c| i - c.len_utf8())
    }

    fn next_char(&self, i: usize) -> usize {
        self.text[i..].chars().next().map_or(i, |c| i + c.len_utf8())
    }

    /// Start of the previous word: skip spaces, then one run of a single class.
    fn word_left(&self, mut i: usize) -> usize {
        let s = &self.text;
        while let Some(c) = s[..i].chars().next_back().filter(|c| class(*c) == Class::Space) {
            i -= c.len_utf8();
        }
        if let Some(k) = s[..i].chars().next_back().map(class) {
            while let Some(c) = s[..i].chars().next_back().filter(|c| class(*c) == k) {
                i -= c.len_utf8();
            }
        }
        i
    }

    /// Start of the next word: skip one run of a single class, then spaces.
    fn word_right(&self, mut i: usize) -> usize {
        let s = &self.text;
        if let Some(k) = s[i..].chars().next().map(class) {
            if k != Class::Space {
                while let Some(c) = s[i..].chars().next().filter(|c| class(*c) == k) {
                    i += c.len_utf8();
                }
            }
        }
        while let Some(c) = s[i..].chars().next().filter(|c| class(*c) == Class::Space) {
            i += c.len_utf8();
        }
        i
    }

    /// UTF-16 code-unit offset of byte offset `byte`.
    pub fn utf16_of(&self, byte: usize) -> usize {
        self.text[..byte.min(self.text.len())].encode_utf16().count()
    }

    /// Byte offset of UTF-16 offset `u16_pos` (clamped, snapped to a char boundary).
    pub fn byte_of_utf16(&self, u16_pos: usize) -> usize {
        let mut units = 0;
        for (b, c) in self.text.char_indices() {
            if units >= u16_pos {
                return b;
            }
            units += c.len_utf16();
        }
        self.text.len()
    }
}

fn sanitize(s: &str, lines: bool) -> String {
    let s = if lines { s.replace("\r\n", "\n").replace('\r', "\n") } else { s.to_owned() };
    s.chars()
        .filter_map(|c| match c {
            '\r' => None,
            '\n' | '\t' if lines => Some(c),
            '\n' | '\t' => Some(' '),
            c if c.is_control() => None,
            c => Some(c),
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn multiline_keeps_breaks() {
        let mut t = TextEdit::multiline();
        t.set_text("one\r\ntwo\rthree");
        assert_eq!(t.text(), "one\ntwo\nthree");
        t.insert("\n\tfour");
        assert_eq!(t.text(), "one\ntwo\nthree\n\tfour");
        let mut s = TextEdit::default();
        s.set_text("a\nb");
        assert_eq!(s.text(), "a b");
    }

    #[test]
    fn typing_and_backspace() {
        let mut t = TextEdit::default();
        t.insert("helo");
        t.left(false, false);
        t.insert("l");
        assert_eq!(t.text(), "hello");
        assert_eq!(t.caret(), 4);
        t.end(false);
        t.backspace(false);
        assert_eq!(t.text(), "hell");
        t.home(false);
        t.backspace(false);
        assert_eq!(t.text(), "hell", "backspace at start is a no-op");
        t.delete(false);
        assert_eq!(t.text(), "ell");
    }

    #[test]
    fn selection_replace() {
        let mut t = TextEdit::new("hello world");
        t.home(false);
        for _ in 0..5 {
            t.right(true, false);
        }
        assert_eq!(t.selected_text(), "hello");
        t.insert("bye");
        assert_eq!(t.text(), "bye world");
        t.select_all();
        t.backspace(false);
        assert_eq!(t.text(), "");
    }

    #[test]
    fn arrow_collapses_selection() {
        let mut t = TextEdit::new("abcdef");
        t.select_all();
        t.left(false, false);
        assert_eq!((t.caret(), t.has_selection()), (0, false));
        t.select_all();
        t.right(false, false);
        assert_eq!((t.caret(), t.has_selection()), (6, false));
    }

    #[test]
    fn word_movement() {
        let mut t = TextEdit::new("cmd /c  echo.hi");
        t.left(false, true);
        assert_eq!(&t.text()[t.caret()..], "hi");
        t.left(false, true);
        assert_eq!(&t.text()[t.caret()..], ".hi");
        t.left(false, true);
        assert_eq!(&t.text()[t.caret()..], "echo.hi");
        t.home(false);
        t.right(false, true);
        assert_eq!(&t.text()[t.caret()..], "/c  echo.hi");
        t.end(false);
        t.backspace(true);
        assert_eq!(t.text(), "cmd /c  echo.");
        t.home(false);
        t.delete(true);
        assert_eq!(t.text(), "/c  echo.");
    }

    #[test]
    fn unicode_boundaries() {
        let mut t = TextEdit::new("añ😀b");
        t.left(false, false);
        t.left(false, false);
        assert_eq!(&t.text()[t.caret()..], "😀b");
        assert_eq!(t.utf16_of(t.caret()), 2);
        t.backspace(false);
        assert_eq!(t.text(), "a😀b");
        assert_eq!(t.byte_of_utf16(1), 1);
        assert_eq!(t.byte_of_utf16(2), 5, "inside a surrogate pair snaps forward");
        assert_eq!(t.byte_of_utf16(3), 5);
        assert_eq!(t.byte_of_utf16(99), t.text().len());
        t.move_to(2, false);
        assert_eq!(t.caret(), 1, "move_to snaps back to a boundary");
    }

    #[test]
    fn paste_sanitizes() {
        let mut t = TextEdit::default();
        t.insert("a\r\nb\tc\u{7}");
        assert_eq!(t.text(), "a b c");
    }

    #[test]
    fn double_click_word() {
        let mut t = TextEdit::new("open C:\\Program Files");
        t.select_word_at(5);
        assert_eq!(t.selected_text(), "C");
        t.select_word_at(10);
        assert_eq!(t.selected_text(), "Program");
        t.select_word_at(t.text().len());
        assert_eq!(t.selected_text(), "Files");
    }
}
