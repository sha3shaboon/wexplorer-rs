//! Desktop icons: the grid they sit on, arranging and sorting, moving,
//! selection helpers, keyboard navigation, and the saved view state.
//!
//! Cells are counted in columns from the top-left, like Explorer: the
//! first icon goes top-left, the next one below it.

use std::cmp::Ordering;
use std::collections::{HashMap, HashSet};

use crate::geom::{Point, Rect};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum IconSize {
    Small,
    #[default]
    Medium,
    Large,
}

impl IconSize {
    pub fn parse(s: &str) -> Option<IconSize> {
        match s {
            "small" => Some(IconSize::Small),
            "medium" => Some(IconSize::Medium),
            "large" => Some(IconSize::Large),
            _ => None,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            IconSize::Small => "small",
            IconSize::Medium => "medium",
            IconSize::Large => "large",
        }
    }

    /// Icon edge in DIPs.
    pub fn icon(self) -> f32 {
        match self {
            IconSize::Small => 32.0,
            IconSize::Medium => 48.0,
            IconSize::Large => 96.0,
        }
    }

    /// Grid cell in DIPs (icon, padding and two lines of label).
    pub fn cell(self) -> (f32, f32) {
        match self {
            IconSize::Small => (76.0, 78.0),
            IconSize::Medium => (84.0, 96.0),
            IconSize::Large => (128.0, 146.0),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum SortKey {
    #[default]
    Name,
    Size,
    Type,
    Modified,
}

impl SortKey {
    pub fn parse(s: &str) -> Option<SortKey> {
        match s {
            "name" => Some(SortKey::Name),
            "size" => Some(SortKey::Size),
            "type" => Some(SortKey::Type),
            "modified" => Some(SortKey::Modified),
            _ => None,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            SortKey::Name => "name",
            SortKey::Size => "size",
            SortKey::Type => "type",
            SortKey::Modified => "modified",
        }
    }
}

/// What sorting needs to know about an icon.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct SortInfo {
    pub name: String,
    /// System items (This PC, Recycle Bin...) come first.
    pub system: bool,
    pub folder: bool,
    pub size: u64,
    /// Seconds since the Unix epoch.
    pub modified: u64,
    /// Lowercase extension, or a type name.
    pub kind: String,
}

/// Compare names like Explorer: case-insensitive, numbers by value ("file 2" < "file 10").
pub fn natural_cmp(a: &str, b: &str) -> Ordering {
    // No allocation: this runs a million times when a big folder is sorted.
    let (ab, bb) = (a.as_bytes(), b.as_bytes());
    let (mut i, mut j) = (0usize, 0usize);
    loop {
        match (a[i..].chars().next(), b[j..].chars().next()) {
            (None, None) => return a.cmp(b),
            (None, Some(_)) => return Ordering::Less,
            (Some(_), None) => return Ordering::Greater,
            (Some(c), Some(d)) if c.is_ascii_digit() && d.is_ascii_digit() => {
                let ei = i + ab[i..].iter().take_while(|x| x.is_ascii_digit()).count();
                let ej = j + bb[j..].iter().take_while(|x| x.is_ascii_digit()).count();
                let (n, m) = (&a[i..ei], &b[j..ej]);
                let (nt, mt) = (n.trim_start_matches('0'), m.trim_start_matches('0'));
                let ord = nt.len().cmp(&mt.len()).then_with(|| nt.cmp(mt)).then_with(|| n.len().cmp(&m.len()));
                if ord != Ordering::Equal {
                    return ord;
                }
                (i, j) = (ei, ej);
            }
            (Some(c), Some(d)) => {
                let (cl, dl) = if c.is_ascii() && d.is_ascii() {
                    (c.to_ascii_lowercase(), d.to_ascii_lowercase())
                } else {
                    (c.to_lowercase().next().unwrap_or(c), d.to_lowercase().next().unwrap_or(d))
                };
                if cl != dl {
                    return cl.cmp(&dl);
                }
                i += c.len_utf8();
                j += d.len_utf8();
            }
        }
    }
}

/// A byte string that sorts like `natural_cmp` (up to its last tie, which
/// falls back to comparing the names themselves). Made once per name, so
/// sorting a big folder compares bytes instead of walking characters.
///
/// Characters are lowercased and written as UTF-8 (which keeps code point
/// order). A run of digits becomes `'0'`, its length without leading zeros,
/// those digits, then its whole length: `'0'` sorts against other
/// characters as any digit would, and the rest orders runs by value, then
/// by leading zeros.
pub fn natural_key(name: &str) -> Vec<u8> {
    let b = name.as_bytes();
    let mut out = Vec::with_capacity(b.len() + 8);
    let mut i = 0;
    while let Some(c) = name[i..].chars().next() {
        if c.is_ascii_digit() {
            let end = i + b[i..].iter().take_while(|x| x.is_ascii_digit()).count();
            let run = &name[i..end];
            let trimmed = run.trim_start_matches('0');
            out.push(b'0');
            out.extend_from_slice(&(trimmed.len() as u32).to_be_bytes());
            out.extend_from_slice(trimmed.as_bytes());
            out.extend_from_slice(&(run.len() as u32).to_be_bytes());
            i = end;
        } else {
            let l = if c.is_ascii() { c.to_ascii_lowercase() } else { c.to_lowercase().next().unwrap_or(c) };
            let mut buf = [0u8; 4];
            out.extend_from_slice(l.encode_utf8(&mut buf).as_bytes());
            i += c.len_utf8();
        }
    }
    out
}

/// Order for `key`: system items first, then folders, then files; ties by name.
pub fn sort_order(items: &[SortInfo], key: SortKey) -> Vec<usize> {
    let mut idx: Vec<usize> = (0..items.len()).collect();
    idx.sort_by(|&i, &j| {
        let (a, b) = (&items[i], &items[j]);
        b.system
            .cmp(&a.system)
            .then_with(|| b.folder.cmp(&a.folder))
            .then_with(|| match key {
                SortKey::Name => Ordering::Equal,
                SortKey::Size => a.size.cmp(&b.size),
                SortKey::Type => a.kind.cmp(&b.kind),
                // Newest first, as in Explorer.
                SortKey::Modified => b.modified.cmp(&a.modified),
            })
            .then_with(|| natural_cmp(&a.name, &b.name))
    });
    idx
}

/// A cell: (column, row).
pub type Cell = (u32, u32);

/// The grid icons are placed on, inside the work area.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Grid {
    /// Top-left of the first cell (DIPs, in the desktop window).
    pub origin: Point,
    pub cell_w: f32,
    pub cell_h: f32,
    pub cols: u32,
    pub rows: u32,
}

pub const GRID_MARGIN: f32 = 4.0;

impl Grid {
    pub fn new(area: Rect, size: IconSize) -> Grid {
        let (cw, ch) = size.cell();
        let cols = (((area.w - 2.0 * GRID_MARGIN) / cw).floor() as u32).max(1);
        let rows = (((area.h - 2.0 * GRID_MARGIN) / ch).floor() as u32).max(1);
        Grid { origin: Point::new(area.x + GRID_MARGIN, area.y + GRID_MARGIN), cell_w: cw, cell_h: ch, cols, rows }
    }

    pub fn capacity(&self) -> usize {
        (self.cols * self.rows) as usize
    }

    pub fn rect(&self, c: Cell) -> Rect {
        Rect::new(self.origin.x + c.0 as f32 * self.cell_w, self.origin.y + c.1 as f32 * self.cell_h, self.cell_w, self.cell_h)
    }

    /// Cell under a point, clamped into the grid.
    pub fn cell_at(&self, p: Point) -> Cell {
        let c = ((p.x - self.origin.x) / self.cell_w).floor().clamp(0.0, (self.cols - 1) as f32) as u32;
        let r = ((p.y - self.origin.y) / self.cell_h).floor().clamp(0.0, (self.rows - 1) as f32) as u32;
        (c, r)
    }

    /// Column-major index of a cell (the order icons fill the grid).
    pub fn index(&self, c: Cell) -> usize {
        (c.0 * self.rows + c.1) as usize
    }

    /// Cell of a column-major index. Past the last cell, icons pile up in the last column.
    pub fn cell(&self, index: usize) -> Cell {
        let i = index as u32;
        let col = (i / self.rows).min(self.cols - 1);
        let row = if i / self.rows >= self.cols { self.rows - 1 } else { i % self.rows };
        (col, row)
    }

    pub fn contains(&self, c: Cell) -> bool {
        c.0 < self.cols && c.1 < self.rows
    }

    /// Where the icon and the label of an item in cell `c` go.
    pub fn icon_rect(&self, c: Cell, size: IconSize) -> Rect {
        let r = self.rect(c);
        let s = size.icon();
        Rect::new(r.x + (r.w - s) / 2.0, r.y + 6.0, s, s)
    }

    pub fn label_rect(&self, c: Cell, size: IconSize) -> Rect {
        let r = self.rect(c);
        let top = r.y + 6.0 + size.icon() + 4.0;
        Rect::new(r.x + 2.0, top, r.w - 4.0, r.bottom() - top - 2.0)
    }
}

/// Place `keys` (in display order) on the grid. Saved cells are kept when
/// they are free and inside the grid; everything else fills the first free
/// cells in order. With `auto_arrange`, saved cells are ignored.
pub fn arrange(keys: &[String], saved: &HashMap<String, Cell>, grid: &Grid, auto_arrange: bool) -> Vec<Cell> {
    let mut taken: HashSet<Cell> = HashSet::new();
    let mut out: Vec<Option<Cell>> = vec![None; keys.len()];
    if !auto_arrange {
        for (i, k) in keys.iter().enumerate() {
            if let Some(&c) = saved.get(k) {
                if grid.contains(c) && taken.insert(c) {
                    out[i] = Some(c);
                }
            }
        }
    }
    let mut next = 0usize;
    for slot in out.iter_mut() {
        if slot.is_none() {
            // Grid full: overflow icons share the last cell rather than vanish.
            while next < grid.capacity() && taken.contains(&grid.cell(next)) {
                next += 1;
            }
            let c = grid.cell(next.min(grid.capacity().saturating_sub(1)));
            taken.insert(c);
            *slot = Some(c);
            next += 1;
        }
    }
    out.into_iter().map(|c| c.unwrap_or((0, 0))).collect()
}

/// Move the icons `moving` (indices into `cells`) by `delta` cells, like a
/// drag: each lands on its target cell, or the next free one after it.
pub fn move_icons(cells: &[Cell], moving: &[usize], delta: (i32, i32), grid: &Grid) -> Vec<Cell> {
    let mut out = cells.to_vec();
    let moving_set: HashSet<usize> = moving.iter().copied().collect();
    let mut taken: HashSet<Cell> = cells.iter().enumerate().filter(|(i, _)| !moving_set.contains(i)).map(|(_, c)| *c).collect();
    // Place in the order of their targets, so a group keeps its shape.
    let mut order: Vec<usize> = moving.to_vec();
    order.sort_by_key(|&i| grid.index(cells[i]));
    for i in order {
        let (c, r) = cells[i];
        let target =
            ((c as i32 + delta.0).clamp(0, grid.cols as i32 - 1) as u32, (r as i32 + delta.1).clamp(0, grid.rows as i32 - 1) as u32);
        let start = grid.index(target);
        let free = (0..grid.capacity()).map(|k| grid.cell((start + k) % grid.capacity())).find(|c| !taken.contains(c));
        let cell = free.unwrap_or(target);
        taken.insert(cell);
        out[i] = cell;
    }
    out
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Dir {
    Left,
    Right,
    Up,
    Down,
}

/// The icon to go to from `from` with an arrow key: the nearest one in that
/// direction, preferring the same row or column.
pub fn navigate(cells: &[Cell], from: usize, dir: Dir) -> Option<usize> {
    let (fc, fr) = cells.get(from).map(|&(c, r)| (c as i64, r as i64))?;
    cells
        .iter()
        .enumerate()
        .filter(|&(i, _)| i != from)
        .filter_map(|(i, &(c, r))| {
            let (dc, dr) = (c as i64 - fc, r as i64 - fr);
            let (along, across) = match dir {
                Dir::Left => (-dc, dr),
                Dir::Right => (dc, dr),
                Dir::Up => (-dr, dc),
                Dir::Down => (dr, dc),
            };
            (along > 0).then_some((i, along * along + 4 * across * across, along))
        })
        .min_by_key(|&(i, score, along)| (score, along, i))
        .map(|(i, _, _)| i)
}

/// First item after `from` (wrapping) whose name starts with `prefix`,
/// case-insensitively: type-to-find.
pub fn find_prefix(names: &[String], prefix: &str, from: Option<usize>) -> Option<usize> {
    let p = prefix.to_lowercase();
    if p.is_empty() || names.is_empty() {
        return None;
    }
    let n = names.len();
    // Typing more letters of the same name stays on it; a fresh letter moves on.
    let start = match from {
        Some(f) if p.chars().count() > 1 => f,
        Some(f) => f + 1,
        None => 0,
    };
    (0..n).map(|k| (start + k) % n).find(|&i| names[i].to_lowercase().starts_with(&p))
}

/// Indices whose rects touch `band`.
pub fn in_band(rects: &[Rect], band: Rect) -> Vec<usize> {
    rects.iter().enumerate().filter(|(_, r)| r.intersects(&band)).map(|(i, _)| i).collect()
}

/// Rect spanned by two points.
pub fn band(a: Point, b: Point) -> Rect {
    Rect::new(a.x.min(b.x), a.y.min(b.y), (a.x - b.x).abs(), (a.y - b.y).abs())
}

/// Click handling: plain click selects one, Ctrl toggles, Shift selects the
/// range from the anchor (in display order).
pub fn click_select(selected: &HashSet<usize>, anchor: Option<usize>, hit: usize, ctrl: bool, shift: bool) -> HashSet<usize> {
    match (shift, ctrl, anchor) {
        (true, _, Some(a)) => {
            let mut s = if ctrl { selected.clone() } else { HashSet::new() };
            s.extend(a.min(hit)..=a.max(hit));
            s
        }
        (_, true, _) => {
            let mut s = selected.clone();
            if !s.remove(&hit) {
                s.insert(hit);
            }
            s
        }
        _ => HashSet::from([hit]),
    }
}

/// How the desktop shows its icons, saved between sessions.
#[derive(Debug, Clone, PartialEq)]
pub struct DesktopView {
    pub show_icons: bool,
    pub size: IconSize,
    pub auto_arrange: bool,
    pub sort: SortKey,
    /// Where each icon was put, by its parsing name.
    pub cells: HashMap<String, Cell>,
}

impl Default for DesktopView {
    fn default() -> Self {
        Self { show_icons: true, size: IconSize::Medium, auto_arrange: false, sort: SortKey::Name, cells: HashMap::new() }
    }
}

impl DesktopView {
    /// Lines of `key\tvalue...`; unknown lines are skipped.
    pub fn parse(text: &str) -> DesktopView {
        let mut v = DesktopView::default();
        for line in text.lines() {
            let f: Vec<&str> = line.split('\t').collect();
            match f.as_slice() {
                ["icons", x] => v.show_icons = *x == "1",
                ["size", x] => v.size = IconSize::parse(x).unwrap_or_default(),
                ["auto", x] => v.auto_arrange = *x == "1",
                ["sort", x] => v.sort = SortKey::parse(x).unwrap_or_default(),
                ["cell", c, r, key] => {
                    if let (Ok(c), Ok(r)) = (c.parse(), r.parse()) {
                        v.cells.insert((*key).to_owned(), (c, r));
                    }
                }
                _ => {}
            }
        }
        v
    }

    pub fn to_text(&self) -> String {
        let mut s = format!(
            "icons\t{}\nsize\t{}\nauto\t{}\nsort\t{}\n",
            self.show_icons as u8,
            self.size.as_str(),
            self.auto_arrange as u8,
            self.sort.as_str()
        );
        let mut cells: Vec<_> = self.cells.iter().filter(|(k, _)| !k.contains(['\t', '\n'])).collect();
        cells.sort_by(|a, b| a.0.cmp(b.0));
        for (k, (c, r)) in cells {
            s.push_str(&format!("cell\t{c}\t{r}\t{k}\n"));
        }
        s
    }
}

/// When extensions are hidden, a renamed item's edited name has none: keep
/// the file's own, as Explorer does ("a.txt" renamed to "b" becomes "b.txt").
/// `key` is the item's path, `edited` the name the edit started from.
pub fn keep_hidden_extension(key: &str, edited: &str, name: String) -> String {
    if key.starts_with("::") {
        return name;
    }
    let file = key.rsplit(['\\', '/']).next().unwrap_or(key);
    match file.strip_prefix(edited) {
        Some(ext) if ext.len() > 1 && ext.starts_with('.') && !ext[1..].contains('.') => format!("{name}{ext}"),
        _ => name,
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn rename_keeps_hidden_extension() {
        use super::keep_hidden_extension as k;
        let key = r"C:\Users\u\Desktop\report.txt";
        assert_eq!(k(key, "report", "notes".into()), "notes.txt");
        // Extensions shown: the edit had it, nothing is added.
        assert_eq!(k(key, "report.txt", "notes.md".into()), "notes.md");
        assert_eq!(k(r"C:\Desktop\folder", "folder", "box".into()), "box");
        assert_eq!(k("::{645FF040-5081-101B-9F08-00AA002F954E}", "Recycle Bin", "Bin".into()), "Bin");
        // A display name that is not the file name (a shortcut's .lnk is always hidden).
        assert_eq!(k(r"C:\Desktop\Edge.lnk", "Edge", "Browser".into()), "Browser.lnk");
        assert_eq!(k(r"C:\Desktop\a.tar.gz", "a", "b".into()), "b");
    }

    use super::*;

    fn grid() -> Grid {
        // 3 columns x 4 rows of medium cells.
        Grid::new(Rect::new(0.0, 0.0, 3.0 * 84.0 + 8.0, 4.0 * 96.0 + 8.0), IconSize::Medium)
    }

    fn keys(n: usize) -> Vec<String> {
        (0..n).map(|i| format!("k{i}")).collect()
    }

    #[test]
    fn natural_order() {
        assert_eq!(natural_cmp("file 2", "file 10"), Ordering::Less);
        assert_eq!(natural_cmp("File", "file"), Ordering::Less, "ties fall back to a stable order");
        assert_eq!(natural_cmp("a", "B"), Ordering::Less);
        assert_eq!(natural_cmp("x01", "x1"), Ordering::Greater);
        assert_eq!(natural_cmp("abc", "abcd"), Ordering::Less);
        let names = [
            "file 2",
            "file 10",
            "File",
            "file",
            "a",
            "B",
            "x01",
            "x1",
            "abc",
            "abcd",
            "a-1",
            "a1",
            "a 1",
            "ä",
            "Ä",
            "z",
            "10",
            "9",
            "007",
            "7",
            "a0b",
            "a00b",
            "",
            "-",
            "a.txt",
            "a~",
            "Ωmega",
            "ωmega",
            "file-00001.txt",
            "file-00010.txt",
            "file-0001.txt",
        ];
        for a in names {
            for b in names {
                let want = natural_cmp(a, b);
                let got = natural_key(a).cmp(&natural_key(b)).then_with(|| a.cmp(b));
                assert_eq!(got, want, "{a:?} vs {b:?}");
            }
        }
    }

    #[test]
    fn sort_puts_system_then_folders_first() {
        let it = |name: &str, system, folder, size, modified| SortInfo {
            name: name.into(),
            system,
            folder,
            size,
            modified,
            kind: name.rsplit('.').next().unwrap_or("").into(),
        };
        let items = vec![
            it("b.txt", false, false, 10, 5),
            it("Recycle Bin", true, false, 0, 0),
            it("Docs", false, true, 0, 1),
            it("a.png", false, false, 99, 9),
        ];
        assert_eq!(sort_order(&items, SortKey::Name), vec![1, 2, 3, 0]);
        assert_eq!(sort_order(&items, SortKey::Size), vec![1, 2, 0, 3]);
        assert_eq!(sort_order(&items, SortKey::Modified), vec![1, 2, 3, 0]);
        assert_eq!(sort_order(&items, SortKey::Type), vec![1, 2, 3, 0]);
    }

    #[test]
    fn grid_is_column_major() {
        let g = grid();
        assert_eq!((g.cols, g.rows), (3, 4));
        assert_eq!(g.cell(0), (0, 0));
        assert_eq!(g.cell(1), (0, 1));
        assert_eq!(g.cell(4), (1, 0));
        assert_eq!(g.index((1, 0)), 4);
        assert_eq!(g.cell(100), (2, 3), "overflow piles into the last cell");
        assert_eq!(g.cell_at(Point::new(90.0, 200.0)), (1, 2));
        assert_eq!(g.cell_at(Point::new(-5.0, 9999.0)), (0, 3));
    }

    #[test]
    fn arrange_keeps_saved_cells_and_fills_gaps() {
        let g = grid();
        let saved = HashMap::from([("k1".to_owned(), (2, 3)), ("k2".to_owned(), (2, 3)), ("k3".to_owned(), (9, 9))]);
        let cells = arrange(&keys(4), &saved, &g, false);
        assert_eq!(cells[1], (2, 3), "saved cell kept");
        assert_eq!(cells[0], (0, 0));
        assert_eq!(cells[2], (0, 1), "collision: next free cell");
        assert_eq!(cells[3], (0, 2), "outside the grid: next free cell");
        let auto = arrange(&keys(4), &saved, &g, true);
        assert_eq!(auto, vec![(0, 0), (0, 1), (0, 2), (0, 3)]);
    }

    #[test]
    fn moving_icons_avoids_others() {
        let g = grid();
        let cells = vec![(0, 0), (0, 1), (1, 0)];
        // Drag icon 0 one column right: (1, 0) is taken, so it goes to the next free cell.
        assert_eq!(move_icons(&cells, &[0], (1, 0), &g)[0], (1, 1));
        // Dragging two icons together keeps them apart.
        let moved = move_icons(&cells, &[0, 1], (2, 0), &g);
        assert_eq!((moved[0], moved[1]), ((2, 0), (2, 1)));
        assert_eq!(moved[2], (1, 0));
        // Clamped at the edges.
        assert_eq!(move_icons(&cells, &[1], (-5, 9), &g)[1], (0, 3));
    }

    #[test]
    fn arrow_keys() {
        let cells = vec![(0, 0), (0, 1), (1, 0), (1, 2), (2, 1)];
        assert_eq!(navigate(&cells, 0, Dir::Down), Some(1));
        assert_eq!(navigate(&cells, 0, Dir::Right), Some(2));
        assert_eq!(navigate(&cells, 1, Dir::Right), Some(4), "the same row wins over the next column");
        assert_eq!(navigate(&cells, 2, Dir::Down), Some(3));
        assert_eq!(navigate(&cells, 0, Dir::Up), None);
        assert_eq!(navigate(&cells, 4, Dir::Left), Some(1));
    }

    #[test]
    fn type_to_find() {
        let names: Vec<String> = ["Recycle Bin", "report.docx", "Photos", "readme"].iter().map(|s| s.to_string()).collect();
        assert_eq!(find_prefix(&names, "r", None), Some(0));
        assert_eq!(find_prefix(&names, "r", Some(0)), Some(1), "same letter again moves on");
        assert_eq!(find_prefix(&names, "re", Some(1)), Some(1), "more letters stay");
        assert_eq!(find_prefix(&names, "rea", Some(1)), Some(3));
        assert_eq!(find_prefix(&names, "R", Some(3)), Some(0), "wraps");
        assert_eq!(find_prefix(&names, "z", None), None);
    }

    #[test]
    fn selection_clicks() {
        let none = HashSet::new();
        assert_eq!(click_select(&none, None, 3, false, false), HashSet::from([3]));
        let s = HashSet::from([1, 3]);
        assert_eq!(click_select(&s, Some(1), 3, true, false), HashSet::from([1]));
        assert_eq!(click_select(&s, Some(1), 4, true, false), HashSet::from([1, 3, 4]));
        assert_eq!(click_select(&s, Some(1), 4, false, true), HashSet::from([1, 2, 3, 4]));
        assert_eq!(click_select(&s, Some(5), 7, true, true), HashSet::from([1, 3, 5, 6, 7]));
    }

    #[test]
    fn rubber_band() {
        let rects = vec![Rect::new(0.0, 0.0, 10.0, 10.0), Rect::new(20.0, 0.0, 10.0, 10.0), Rect::new(0.0, 20.0, 10.0, 10.0)];
        let b = band(Point::new(25.0, 5.0), Point::new(5.0, 8.0));
        assert_eq!(b, Rect::new(5.0, 5.0, 20.0, 3.0));
        assert_eq!(in_band(&rects, b), vec![0, 1]);
    }

    #[test]
    fn view_state_round_trips() {
        let mut v = DesktopView { size: IconSize::Large, auto_arrange: true, sort: SortKey::Modified, ..Default::default() };
        v.cells.insert(r"C:\Users\me\Desktop\a b.txt".into(), (1, 2));
        v.cells.insert("::{645FF040-5081-101B-9F08-00AA002F954E}".into(), (0, 0));
        v.cells.insert("bad\tkey".into(), (3, 3));
        let back = DesktopView::parse(&v.to_text());
        assert_eq!(back.size, IconSize::Large);
        assert!(back.auto_arrange);
        assert_eq!(back.sort, SortKey::Modified);
        assert_eq!(back.cells.len(), 2, "keys that cannot be stored are dropped");
        assert_eq!(back.cells[r"C:\Users\me\Desktop\a b.txt"], (1, 2));
        assert_eq!(DesktopView::parse("junk\nicons\t0"), DesktopView { show_icons: false, ..Default::default() });
    }
}
