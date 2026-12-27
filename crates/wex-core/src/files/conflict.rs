//! Name conflicts before a paste: which pasted items already have a
//! namesake in the folder, and how the person wants them handled.

use super::entry::{size_short, DateTime};
use crate::i18n::{tr, tr_fmt};

/// What to do with every item whose name is taken.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Resolve {
    /// No conflicts were looked for (Windows asks, if any).
    #[default]
    Ask,
    /// The pasted item takes the place of the one there.
    Replace,
    /// The one there stays; the pasted item is left out.
    Skip,
    /// Both stay: the pasted one gets a new name (Windows chooses it: "a - Copy.txt").
    KeepBoth,
}

/// One side of a conflict.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Side {
    pub path: String,
    pub folder: bool,
    pub size: u64,
    /// FILETIME UTC (0: unknown).
    pub modified: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Conflict {
    pub name: String,
    /// What is pasted.
    pub from: Side,
    /// What is in the folder already.
    pub here: Side,
}

impl Conflict {
    /// Which side is newer: Some(true) when the pasted one is.
    pub fn pasted_newer(&self) -> Option<bool> {
        (self.from.modified != 0 && self.here.modified != 0 && self.from.modified != self.here.modified)
            .then_some(self.from.modified > self.here.modified)
    }

    /// Same size and time: most likely the same file.
    pub fn looks_same(&self) -> bool {
        !self.from.folder && !self.here.folder && self.from.size == self.here.size && self.from.modified == self.here.modified
    }
}

/// The last part of a path.
pub fn file_name(path: &str) -> &str {
    path.trim_end_matches('\\').rsplit('\\').next().unwrap_or(path)
}

fn parent(path: &str) -> &str {
    let t = path.trim_end_matches('\\');
    t.rfind('\\').map(|i| &t[..i]).unwrap_or("")
}

/// The pasted `sources` whose names are taken in `dest`. Items pasted
/// into their own folder are not conflicts (they become "name - Copy").
/// `look` gives a path's side if it exists.
pub fn find(sources: &[String], dest: &str, look: impl Fn(&str) -> Option<Side>) -> Vec<Conflict> {
    let dest = dest.trim_end_matches('\\');
    sources
        .iter()
        .filter(|s| !parent(s).eq_ignore_ascii_case(dest))
        .filter_map(|s| {
            let name = file_name(s);
            let here = look(&format!("{dest}\\{name}"))?;
            let from = look(s)?;
            Some(Conflict { name: name.to_owned(), from, here })
        })
        .collect()
}

/// The dialog's heading: "Replace or skip 1 file?" / "3 items are already in Downloads".
pub fn heading(n: usize, dest_name: &str) -> String {
    if n == 1 {
        tr_fmt("An item with this name is already in {dest}", &[("dest", &dest_name)])
    } else {
        tr_fmt("{n} items with these names are already in {dest}", &[("n", &n), ("dest", &dest_name)])
    }
}

/// "1.17 MB · 2026-12-01 09:05" (or "Folder · …").
pub fn side_line(s: &Side, when: Option<DateTime>) -> String {
    let what = if s.folder { tr("Folder").to_owned() } else { size_short(s.size) };
    match when {
        Some(d) => format!("{what} \u{b7} {}", super::entry::format_datetime(d)),
        None => what,
    }
}

/// The sources to paste once `r` is chosen: Skip leaves out the conflicts.
pub fn to_paste(sources: &[String], conflicts: &[Conflict], r: Resolve) -> Vec<String> {
    match r {
        Resolve::Skip => sources.iter().filter(|s| !conflicts.iter().any(|c| c.from.path.eq_ignore_ascii_case(s))).cloned().collect(),
        _ => sources.to_vec(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn side(path: &str, size: u64, modified: u64) -> Side {
        Side { path: path.into(), folder: false, size, modified }
    }

    #[test]
    fn finds_taken_names_only() {
        let have = [(r"C:\src\a.txt", 10, 5), (r"C:\src\b.txt", 20, 5), (r"C:\dst\a.txt", 11, 4), (r"C:\dst\c.txt", 1, 1)];
        let look = |p: &str| have.iter().find(|h| h.0.eq_ignore_ascii_case(p)).map(|h| side(h.0, h.1, h.2));
        let src = vec![r"C:\src\a.txt".to_owned(), r"C:\src\b.txt".to_owned(), r"C:\dst\c.txt".to_owned()];
        let c = find(&src, r"C:\dst\", look);
        assert_eq!(c.len(), 1);
        assert_eq!(c[0].name, "a.txt");
        assert_eq!(c[0].here.size, 11);
        assert_eq!(c[0].pasted_newer(), Some(true));
        assert!(!c[0].looks_same());
        assert_eq!(to_paste(&src, &c, Resolve::Skip), vec![r"C:\src\b.txt".to_owned(), r"C:\dst\c.txt".to_owned()]);
        assert_eq!(to_paste(&src, &c, Resolve::Replace).len(), 3);
    }

    #[test]
    fn words() {
        assert_eq!(heading(1, "Downloads"), "An item with this name is already in Downloads");
        assert_eq!(heading(3, "Downloads"), "3 items with these names are already in Downloads");
        assert_eq!(side_line(&side("x", 1_234_567, 0), None), "1.17 MB");
        let d = DateTime { year: 2026, month: 12, day: 1, hour: 9, minute: 5, second: 0 };
        assert_eq!(side_line(&Side { folder: true, ..Default::default() }, Some(d)), "Folder \u{b7} 2026-12-01 09:05");
        assert_eq!(file_name(r"C:\a\b\"), "b");
    }
}
