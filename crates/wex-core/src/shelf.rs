//! The drop shelf's logic, independent of Windows (M22): what it holds,
//! how text, links and pictures become small files, the shake that opens
//! it while dragging, and where its pieces go.
//!
//! Files and folders stay where they are: the shelf only points to them,
//! so dragging one out moves or copies it like any other drag. Text, links
//! and pictures dragged from apps have no file of their own, so the shelf
//! keeps each as a small file in its own folder.

use serde::{Deserialize, Serialize};

use crate::Rect;

/// The most items the shelf holds; the oldest go first.
pub const MAX_ITEMS: usize = 60;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ItemKind {
    File,
    Folder,
    Text,
    Link,
    Picture,
}

impl ItemKind {
    /// Kept in the shelf's own folder (and deleted with the item).
    pub fn is_kept(self) -> bool {
        matches!(self, ItemKind::Text | ItemKind::Link | ItemKind::Picture)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ShelfItem {
    pub id: u64,
    pub kind: ItemKind,
    /// The file or folder: the original for files and folders, the kept
    /// copy for text, links and pictures.
    pub path: String,
    /// What the shelf shows: a name, the start of the text, a site.
    pub label: String,
    /// For links: the address.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub url: String,
    /// Seconds since 1970.
    pub added: u64,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Shelf {
    #[serde(default)]
    pub items: Vec<ShelfItem>,
    #[serde(default)]
    pub next_id: u64,
}

/// The last part of a Windows path.
pub fn file_name(path: &str) -> &str {
    let p = path.trim_end_matches(['\\', '/']);
    p.rsplit(['\\', '/']).next().unwrap_or(p)
}

fn same_path(a: &str, b: &str) -> bool {
    a.trim_end_matches(['\\', '/']).eq_ignore_ascii_case(b.trim_end_matches(['\\', '/']))
}

impl Shelf {
    pub fn parse(text: &str) -> Shelf {
        toml::from_str(text).unwrap_or_default()
    }

    pub fn to_toml(&self) -> String {
        toml::to_string(self).unwrap_or_default()
    }

    fn take_id(&mut self) -> u64 {
        self.next_id += 1;
        self.next_id
    }

    /// Kept files of items pushed out by the limit (for the caller to delete).
    fn trim(&mut self) -> Vec<String> {
        let mut gone = Vec::new();
        while self.items.len() > MAX_ITEMS {
            let it = self.items.remove(0);
            if it.kind.is_kept() {
                gone.push(it.path);
            }
        }
        gone
    }

    /// Files and folders by path (`is_dir` says which). One already on the
    /// shelf moves to the end. Returns the kept files that fell off.
    pub fn add_paths(&mut self, paths: &[(String, bool)], now: u64) -> Vec<String> {
        for (p, dir) in paths {
            if p.is_empty() {
                continue;
            }
            self.items.retain(|i| !same_path(&i.path, p));
            let id = self.take_id();
            let kind = if *dir { ItemKind::Folder } else { ItemKind::File };
            self.items.push(ShelfItem { id, kind, path: p.clone(), label: file_name(p).to_owned(), url: String::new(), added: now });
        }
        self.trim()
    }

    /// A kept item (text, link or picture) whose file the caller wrote at
    /// `path`. Returns the kept files that fell off.
    pub fn add_kept(&mut self, kind: ItemKind, path: String, label: String, url: String, now: u64) -> Vec<String> {
        let id = self.take_id();
        self.items.push(ShelfItem { id, kind, path, label, url, added: now });
        self.trim()
    }

    pub fn find(&self, id: u64) -> Option<&ShelfItem> {
        self.items.iter().find(|i| i.id == id)
    }

    /// Take items off. Returns the kept files to delete.
    pub fn remove(&mut self, ids: &[u64]) -> Vec<String> {
        let mut gone = Vec::new();
        self.items.retain(|i| {
            let keep = !ids.contains(&i.id);
            if !keep && i.kind.is_kept() {
                gone.push(i.path.clone());
            }
            keep
        });
        gone
    }

    /// Everything off. Returns the kept files to delete.
    pub fn clear(&mut self) -> Vec<String> {
        let ids: Vec<u64> = self.items.iter().map(|i| i.id).collect();
        self.remove(&ids)
    }

    /// Drop items whose file is gone (`exists` asks the disk). True if any went.
    pub fn prune(&mut self, exists: impl Fn(&str) -> bool) -> bool {
        let n = self.items.len();
        self.items.retain(|i| exists(&i.path));
        self.items.len() != n
    }

    /// A file moved or was renamed (by Files): follow it, and anything
    /// inside a folder that moved.
    pub fn renamed(&mut self, from: &str, to: &str) -> bool {
        let mut any = false;
        for it in self.items.iter_mut().filter(|i| !i.kind.is_kept()) {
            if let Some(rest) = under(&it.path, from) {
                it.path = format!("{}{rest}", to.trim_end_matches(['\\', '/']));
                it.label = file_name(&it.path).to_owned();
                any = true;
            }
        }
        any
    }
}

/// `path` relative to `root` (with its leading backslash, or empty when
/// they are the same), if it is `root` or inside it.
pub fn under<'a>(path: &'a str, root: &str) -> Option<&'a str> {
    let root = root.trim_end_matches(['\\', '/']);
    if path.len() < root.len() || !path.is_char_boundary(root.len()) {
        return None;
    }
    let (head, rest) = path.split_at(root.len());
    (head.eq_ignore_ascii_case(root) && (rest.is_empty() || rest.starts_with(['\\', '/']))).then_some(rest)
}

// ---- Kept text and links ----

/// Characters Windows won't take in a file name.
fn clean_name(s: &str, max: usize) -> String {
    let mut out: String = s
        .chars()
        .map(|c| if c.is_control() || "<>:\"/\\|?*".contains(c) { ' ' } else { c })
        .collect::<String>()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ");
    if out.chars().count() > max {
        out = out.chars().take(max).collect::<String>().trim_end().to_owned();
    }
    let out = out.trim_end_matches(['.', ' ']).to_owned();
    if out.is_empty() {
        "Untitled".into()
    } else {
        out
    }
}

/// The label for text: its first line, shortened.
pub fn text_label(text: &str) -> String {
    let first = text.lines().map(str::trim).find(|l| !l.is_empty()).unwrap_or("");
    let mut s: String = first.chars().take(60).collect();
    if first.chars().count() > 60 {
        s.push('\u{2026}');
    }
    s
}

/// A file name for kept text: "Text - first words.txt".
pub fn text_file_name(text: &str) -> String {
    let first = text.lines().map(str::trim).find(|l| !l.is_empty()).unwrap_or("");
    format!("Text - {}.txt", clean_name(first, 40))
}

/// Whether dragged text is really one web address.
pub fn as_url(text: &str) -> Option<String> {
    let t = text.trim();
    let one_word = !t.is_empty() && !t.contains(char::is_whitespace);
    let web = ["http://", "https://"].iter().any(|p| t.len() > p.len() && t[..p.len()].eq_ignore_ascii_case(p));
    (one_word && web).then(|| t.to_owned())
}

/// The site of a web address, without "www.": "github.com".
pub fn host_of(url: &str) -> Option<String> {
    let rest = url.split_once("://").map(|(_, r)| r).unwrap_or(url);
    let host = rest.split(['/', '?', '#']).next()?;
    let host = host.rsplit('@').next()?;
    let host = host.split(':').next()?.trim().to_ascii_lowercase();
    let host = host.strip_prefix("www.").unwrap_or(&host).to_owned();
    (!host.is_empty() && host.contains('.')).then_some(host)
}

/// The label for a link: its title if it has one, else its site.
pub fn link_label(url: &str, title: &str) -> String {
    let t = title.trim();
    if !t.is_empty() && !t.eq_ignore_ascii_case(url.trim()) {
        return text_label(t);
    }
    host_of(url).unwrap_or_else(|| text_label(url))
}

/// A file name for a link: "github.com - title.url".
pub fn link_file_name(url: &str, title: &str) -> String {
    let host = host_of(url).unwrap_or_else(|| "Link".into());
    let t = title.trim();
    if t.is_empty() || t.eq_ignore_ascii_case(url.trim()) {
        format!("{}.url", clean_name(&host, 60))
    } else {
        format!("{} - {}.url", clean_name(&host, 30), clean_name(t, 40))
    }
}

/// An Internet shortcut that opens `url`.
pub fn link_file(url: &str) -> String {
    let one_line: String = url.chars().filter(|c| !c.is_control()).collect();
    format!("[InternetShortcut]\r\nURL={one_line}\r\n")
}

/// A name in `taken` (compared ignoring case) gets " (2)", " (3)"…
pub fn unique_name(name: &str, taken: &[String]) -> String {
    let free = |n: &str| !taken.iter().any(|t| t.eq_ignore_ascii_case(n));
    if free(name) {
        return name.to_owned();
    }
    let (stem, ext) = match name.rfind('.') {
        Some(i) if i > 0 => (&name[..i], &name[i..]),
        _ => (name, ""),
    };
    (2..).map(|n| format!("{stem} ({n}){ext}")).find(|n| free(n)).unwrap_or_else(|| name.to_owned())
}

// ---- Shaking while dragging ----

/// Each swing must cover this many pixels.
pub const SHAKE_SWING: i32 = 36;
/// This many turns…
pub const SHAKE_TURNS: usize = 4;
/// …within this many milliseconds.
pub const SHAKE_MS: u32 = 900;
/// No second shake this soon after one.
pub const SHAKE_REST_MS: u32 = 1500;

/// Spots a quick left-right shake of the pointer while a button is held:
/// four turns, each swing at least 36 px, within 0.9 s.
#[derive(Debug, Clone, Default)]
pub struct Shake {
    /// Where the current swing turned, and which way it goes (-1 or 1).
    anchor: Option<(i32, u32)>,
    dir: i32,
    /// The furthest point of the current swing.
    peak: i32,
    turns: Vec<u32>,
    last_fired: Option<u32>,
}

impl Shake {
    /// The button went up (or down): start over.
    pub fn reset(&mut self) {
        self.anchor = None;
        self.dir = 0;
        self.turns.clear();
    }

    /// The pointer moved to `x` at `t` ms with the button held. True when
    /// that completes a shake.
    pub fn moved(&mut self, x: i32, t: u32) -> bool {
        let Some((start, _)) = self.anchor else {
            self.anchor = Some((x, t));
            self.peak = x;
            return false;
        };
        if self.dir == 0 {
            if (x - start).abs() >= SHAKE_SWING {
                self.dir = (x - start).signum();
                self.peak = x;
            }
            return false;
        }
        // Still going the same way: the swing grows.
        if (x - self.peak).signum() == self.dir || x == self.peak {
            self.peak = x;
            return false;
        }
        // Turned: counts once it has come back a full swing from the peak.
        if (self.peak - x).abs() < SHAKE_SWING {
            return false;
        }
        self.dir = -self.dir;
        self.anchor = Some((self.peak, t));
        self.peak = x;
        self.turns.push(t);
        self.turns.retain(|&at| t.wrapping_sub(at) <= SHAKE_MS);
        let rested = self.last_fired.is_none_or(|f| t.wrapping_sub(f) >= SHAKE_REST_MS);
        if self.turns.len() >= SHAKE_TURNS && rested {
            self.last_fired = Some(t);
            self.turns.clear();
            return true;
        }
        false
    }
}

// ---- Layout ----

pub const WIDTH: f32 = 300.0;
pub const HEADER: f32 = 48.0;
pub const ROW: f32 = 52.0;
pub const FOOTER: f32 = 52.0;
/// The empty shelf's drop area.
pub const EMPTY: f32 = 150.0;
pub const MARGIN: f32 = 12.0;

/// Where the shelf's pieces are, in DIPs relative to the shelf.
#[derive(Debug, Clone, PartialEq)]
pub struct Layout {
    /// The shelf in its work area (DIPs).
    pub rect: Rect,
    pub title: Rect,
    pub close: Rect,
    /// The list's viewport.
    pub list: Rect,
    /// Each item's row, before scrolling (relative to the list's top).
    pub rows: Vec<Rect>,
    pub content_h: f32,
    /// Footer buttons: "Drag all out" and "Clear".
    pub all: Rect,
    pub clear: Rect,
}

/// The shelf for `n` items at the right edge of `work` (DIPs), or the left
/// when `left`.
pub fn layout(work: Rect, n: usize, left: bool) -> Layout {
    let content_h = if n == 0 { EMPTY } else { n as f32 * ROW };
    let max_h = (work.h - 2.0 * MARGIN).max(HEADER + FOOTER + ROW);
    let h = (HEADER + content_h + FOOTER + 8.0).min(max_h);
    let x = if left { work.x + MARGIN } else { work.right() - MARGIN - WIDTH };
    let y = work.y + (work.h - h) / 2.0;
    let list = Rect::new(8.0, HEADER, WIDTH - 16.0, h - HEADER - FOOTER);
    let rows = (0..n).map(|i| Rect::new(0.0, i as f32 * ROW, list.w, ROW - 4.0)).collect();
    let bw = (WIDTH - 16.0 - 8.0) / 2.0;
    Layout {
        rect: Rect::new(x, y, WIDTH, h),
        title: Rect::new(16.0, 0.0, WIDTH - 72.0, HEADER),
        close: Rect::new(WIDTH - 44.0, 8.0, 32.0, 32.0),
        list,
        rows,
        content_h,
        all: Rect::new(8.0, h - FOOTER + 8.0, bw, 36.0),
        clear: Rect::new(8.0 + bw + 8.0, h - FOOTER + 8.0, bw, 36.0),
    }
}

/// How far the list can scroll.
pub fn max_scroll(l: &Layout) -> f32 {
    (l.content_h - l.list.h).max(0.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn paths_dedupe_and_follow_renames() {
        let mut s = Shelf::default();
        s.add_paths(&[(r"C:\a\one.txt".into(), false), (r"C:\a\dir".into(), true)], 5);
        s.add_paths(&[(r"c:\A\ONE.txt".into(), false)], 6);
        assert_eq!(s.items.len(), 2);
        assert_eq!(s.items[1].label, "ONE.txt");
        assert_eq!(s.items[0].kind, ItemKind::Folder);
        s.add_paths(&[(r"C:\a\dir\inner.png".into(), false)], 7);
        assert!(s.renamed(r"C:\a\dir", r"D:\moved"));
        assert_eq!(s.items[0].path, r"D:\moved");
        assert_eq!(s.items[2].path, r"D:\moved\inner.png");
        assert!(!s.renamed(r"C:\a\di", r"X:\no"));
    }

    #[test]
    fn kept_files_are_returned_for_deleting() {
        let mut s = Shelf::default();
        s.add_kept(ItemKind::Text, r"C:\shelf\Text - hi.txt".into(), "hi".into(), String::new(), 1);
        s.add_paths(&[(r"C:\x.txt".into(), false)], 2);
        let ids: Vec<u64> = s.items.iter().map(|i| i.id).collect();
        assert_eq!(s.remove(&ids[..1]), vec![r"C:\shelf\Text - hi.txt".to_string()]);
        assert!(s.clear().is_empty(), "a pointed-to file is never deleted");
        for i in 0..MAX_ITEMS + 2 {
            let gone = s.add_kept(ItemKind::Link, format!("k{i}.url"), "l".into(), "https://a.b".into(), 3);
            if i >= MAX_ITEMS {
                assert_eq!(gone.len(), 1);
            }
        }
        assert_eq!(s.items.len(), MAX_ITEMS);
        let back = Shelf::parse(&s.to_toml());
        assert_eq!(back, s);
    }

    #[test]
    fn names_for_text_and_links() {
        assert_eq!(text_file_name("\n  Meet at: 5pm?\nsecond"), "Text - Meet at 5pm.txt");
        assert_eq!(text_label(&"x".repeat(70)).chars().count(), 61);
        assert_eq!(as_url(" https://github.com/a/b "), Some("https://github.com/a/b".into()));
        assert_eq!(as_url("see https://x.y"), None);
        assert_eq!(host_of("https://www.GitHub.com:443/a?b"), Some("github.com".into()));
        assert_eq!(host_of("https://user@docs.rs/x"), Some("docs.rs".into()));
        assert_eq!(host_of("localhost"), None);
        assert_eq!(link_file_name("https://github.com/x", "Repo: x"), "github.com - Repo x.url");
        assert_eq!(link_file_name("https://github.com/x", ""), "github.com.url");
        assert_eq!(link_label("https://github.com/x", ""), "github.com");
        assert_eq!(link_file("https://a.b/\r\nX=1"), "[InternetShortcut]\r\nURL=https://a.b/X=1\r\n");
        let taken = vec!["a.txt".to_string(), "A (2).txt".to_string()];
        assert_eq!(unique_name("a.txt", &taken), "a (3).txt");
        assert_eq!(unique_name("b.txt", &taken), "b.txt");
        assert_eq!(file_name(r"C:\x\y\"), "y");
        assert_eq!(under(r"C:\a\b", r"c:\A\"), Some(r"\b"));
        assert_eq!(under(r"C:\ab", r"C:\a"), None);
    }

    #[test]
    fn shake_needs_four_quick_wide_turns() {
        let mut s = Shake::default();
        let mut t = 0;
        let mut fired = false;
        // Small wiggles never count.
        for i in 0..40 {
            t += 20;
            fired |= s.moved(500 + if i % 2 == 0 { 10 } else { -10 }, t);
        }
        assert!(!fired);
        // Wide swings back and forth: the fourth turn fires.
        s.reset();
        let xs = [500, 560, 620, 560, 480, 560, 640, 560, 480, 560, 640];
        let mut at = None;
        for (i, x) in xs.iter().enumerate() {
            t += 40;
            if s.moved(*x, t) {
                at = Some(i);
                break;
            }
        }
        assert!(at.is_some(), "a shake");
        // Not again straight away.
        let mut again = false;
        for x in xs {
            t += 40;
            again |= s.moved(x, t);
        }
        assert!(!again);
        // Slow swings are not a shake.
        let mut slow = Shake::default();
        let mut t = 0;
        let mut any = false;
        for x in xs {
            t += 400;
            any |= slow.moved(x, t);
        }
        assert!(!any);
    }

    #[test]
    fn layout_fits_the_work_area() {
        let work = Rect::new(0.0, 0.0, 1280.0, 720.0);
        let l = layout(work, 3, false);
        assert_eq!(l.rect.right(), 1280.0 - MARGIN);
        assert_eq!(l.rows.len(), 3);
        assert!(l.rect.h < 720.0 && max_scroll(&l) == 0.0);
        let many = layout(work, 40, true);
        assert_eq!(many.rect.x, MARGIN);
        assert!(many.rect.bottom() <= 720.0 - MARGIN + 0.01);
        assert!(max_scroll(&many) > 0.0);
        assert_eq!(layout(work, 0, false).list.h, EMPTY + 8.0);
    }
}
