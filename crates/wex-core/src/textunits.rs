//! Text ranges for the UI Automation text pattern: positions are character
//! (Unicode scalar) offsets into a single-line text, moved by characters,
//! words or the whole text. Line, paragraph, page and format units cover
//! the whole text, as a single-line box has one of each.

/// A text unit (UIA `TextUnit`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Unit {
    Character,
    Format,
    Word,
    Line,
    Paragraph,
    Page,
    Document,
}

impl Unit {
    /// From UIA's `TextUnit` value (0 = character … 6 = document).
    pub fn from_uia(v: i32) -> Unit {
        match v {
            0 => Unit::Character,
            1 => Unit::Format,
            2 => Unit::Word,
            3 => Unit::Line,
            4 => Unit::Paragraph,
            5 => Unit::Page,
            _ => Unit::Document,
        }
    }
}

/// Characters in `text`.
pub fn len(text: &str) -> usize {
    text.chars().count()
}

/// The text between character offsets `start` and `end`.
pub fn slice(text: &str, start: usize, end: usize) -> String {
    text.chars().skip(start).take(end.saturating_sub(start)).collect()
}

/// Character offset to byte offset (clamped to the end).
pub fn byte_of(text: &str, pos: usize) -> usize {
    text.char_indices().nth(pos).map_or(text.len(), |(b, _)| b)
}

/// Byte offset to character offset.
pub fn char_of(text: &str, byte: usize) -> usize {
    text.char_indices().take_while(|(b, _)| *b < byte).count()
}

/// The positions where units of `unit` start, with the end of the text
/// last: every boundary, in order.
fn boundaries(text: &str, unit: Unit) -> Vec<usize> {
    let n = len(text);
    match unit {
        Unit::Character => (0..=n).collect(),
        Unit::Word => {
            let chars: Vec<char> = text.chars().collect();
            let mut b = vec![0];
            for i in 1..n {
                // A word starts after a space, and where letters meet
                // punctuation (as in Windows' edit controls).
                let (p, c) = (chars[i - 1], chars[i]);
                let class = |c: char| {
                    if c.is_whitespace() {
                        0
                    } else if c.is_alphanumeric() || c == '_' {
                        1
                    } else {
                        2
                    }
                };
                if class(c) != 0 && class(p) != class(c) {
                    b.push(i);
                }
            }
            if n > 0 {
                b.push(n);
            }
            b
        }
        _ => {
            if n > 0 {
                vec![0, n]
            } else {
                vec![0]
            }
        }
    }
}

/// The unit around `pos`: from the boundary at or before it to the next.
/// At the very end of a non-empty text, the last unit.
pub fn expand(text: &str, pos: usize, unit: Unit) -> (usize, usize) {
    let n = len(text);
    let b = boundaries(text, unit);
    let pos = pos.min(n);
    let pos = if pos == n && n > 0 { n - 1 } else { pos };
    let start = b.iter().copied().filter(|&x| x <= pos).max().unwrap_or(0);
    let end = b.iter().copied().find(|&x| x > start).unwrap_or(n);
    (start, end)
}

/// Moves one endpoint by `count` unit boundaries (negative: back). Returns
/// the new position and how many units it moved.
pub fn move_endpoint(text: &str, pos: usize, unit: Unit, count: i32) -> (usize, i32) {
    let b = boundaries(text, unit);
    let mut pos = pos.min(len(text));
    let mut moved = 0;
    while moved < count.abs() {
        let next = if count > 0 { b.iter().copied().find(|&x| x > pos) } else { b.iter().copied().rev().find(|&x| x < pos) };
        match next {
            Some(x) => {
                pos = x;
                moved += 1;
            }
            None => break,
        }
    }
    (pos, if count < 0 { -moved } else { moved })
}

/// UIA `Move`: the range goes `count` units on, keeping its kind: a
/// degenerate range (a caret) stays one, any other becomes the whole unit
/// it lands in. Returns the range and how many units it moved.
pub fn move_range(text: &str, range: (usize, usize), unit: Unit, count: i32) -> ((usize, usize), i32) {
    let degenerate = range.0 == range.1;
    // Start from the beginning of the unit the range starts in.
    let (start, _) = if degenerate && unit == Unit::Character { (range.0.min(len(text)), 0) } else { expand(text, range.0, unit) };
    let start = if degenerate && range.0 >= len(text) && count < 0 { len(text) } else { start };
    if count == 0 {
        return (range, 0);
    }
    let (mut pos, mut moved) = move_endpoint(text, start, unit, count);
    let n = len(text);
    if !degenerate && pos == n && n > 0 {
        // A whole unit cannot start at the end: one unit less.
        let back = moved - moved.signum();
        (pos, moved) = move_endpoint(text, start, unit, back);
        if moved == 0 {
            return (range, 0);
        }
    }
    if degenerate {
        ((pos, pos), moved)
    } else {
        (expand(text, pos, unit), moved)
    }
}

/// Finds `needle` inside `start..end`, first or (`backward`) last.
pub fn find(text: &str, start: usize, end: usize, needle: &str, backward: bool, ignore_case: bool) -> Option<(usize, usize)> {
    if needle.is_empty() {
        return None;
    }
    let fold = |s: &str| -> Vec<char> {
        if ignore_case {
            s.chars().flat_map(char::to_lowercase).collect()
        } else {
            s.chars().collect()
        }
    };
    // Lowercasing can change lengths (rare): only fold where it does not.
    let hay: Vec<char> = text.chars().skip(start).take(end.saturating_sub(start)).collect();
    let folded: Vec<char> = hay.iter().map(|&c| if ignore_case { c.to_lowercase().next().unwrap_or(c) } else { c }).collect();
    let pat = fold(needle);
    if pat.len() > folded.len() {
        return None;
    }
    let at = |i: usize| folded[i..i + pat.len()] == pat[..];
    let found =
        if backward { (0..=folded.len() - pat.len()).rev().find(|&i| at(i)) } else { (0..=folded.len() - pat.len()).find(|&i| at(i)) };
    found.map(|i| (start + i, start + i + pat.len()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn offsets() {
        let t = "añb c";
        assert_eq!(len(t), 5);
        assert_eq!(slice(t, 1, 3), "ñb");
        assert_eq!(byte_of(t, 2), 3);
        assert_eq!(byte_of(t, 99), t.len());
        assert_eq!(char_of(t, 3), 2);
        assert_eq!(slice(t, 4, 2), "");
    }

    #[test]
    fn expanding() {
        let t = "hello big.world";
        assert_eq!(expand(t, 1, Unit::Word), (0, 6));
        assert_eq!(expand(t, 6, Unit::Word), (6, 9));
        assert_eq!(expand(t, 9, Unit::Word), (9, 10));
        assert_eq!(expand(t, 12, Unit::Word), (10, 15));
        assert_eq!(expand(t, 15, Unit::Word), (10, 15));
        assert_eq!(expand(t, 3, Unit::Character), (3, 4));
        assert_eq!(expand(t, 15, Unit::Character), (14, 15));
        assert_eq!(expand(t, 4, Unit::Line), (0, 15));
        assert_eq!(expand("", 0, Unit::Word), (0, 0));
        assert_eq!(expand("", 0, Unit::Document), (0, 0));
    }

    #[test]
    fn moving() {
        let t = "one two three";
        assert_eq!(move_endpoint(t, 0, Unit::Word, 1), (4, 1));
        assert_eq!(move_endpoint(t, 0, Unit::Word, 5), (13, 3));
        assert_eq!(move_endpoint(t, 13, Unit::Word, -2), (4, -2));
        assert_eq!(move_endpoint(t, 2, Unit::Character, -5), (0, -2));
        assert_eq!(move_endpoint(t, 2, Unit::Document, 1), (13, 1));
        assert_eq!(move_endpoint(t, 13, Unit::Document, 1), (13, 0));
        // A caret moves by characters and stays a caret.
        assert_eq!(move_range(t, (2, 2), Unit::Character, 3), ((5, 5), 3));
        assert_eq!(move_range(t, (2, 2), Unit::Word, 1), ((4, 4), 1));
        assert_eq!(move_range(t, (13, 13), Unit::Character, -1), ((12, 12), -1));
        // A range becomes the next whole word.
        assert_eq!(move_range(t, (0, 3), Unit::Word, 1), ((4, 8), 1));
        assert_eq!(move_range(t, (4, 8), Unit::Word, 1), ((8, 13), 1));
        assert_eq!(move_range(t, (8, 13), Unit::Word, 1), ((8, 13), 0));
        assert_eq!(move_range(t, (8, 13), Unit::Word, -2), ((0, 4), -2));
        assert_eq!(move_range(t, (0, 13), Unit::Document, 1), ((0, 13), 0));
        assert_eq!(move_range(t, (1, 2), Unit::Character, 0), ((1, 2), 0));
        assert_eq!(move_range("", (0, 0), Unit::Word, 1), ((0, 0), 0));
    }

    #[test]
    fn finding() {
        let t = "Report report REPORT";
        assert_eq!(find(t, 0, 20, "report", false, false), Some((7, 13)));
        assert_eq!(find(t, 0, 20, "report", false, true), Some((0, 6)));
        assert_eq!(find(t, 0, 20, "report", true, true), Some((14, 20)));
        assert_eq!(find(t, 1, 12, "report", true, true), None);
        assert_eq!(find(t, 0, 20, "", false, true), None);
        assert_eq!(find("ab", 0, 2, "abc", false, true), None);
    }
}
