//! The name index.
//!
//! Every file and folder is a node with its name and its parent, so a rename
//! or move of a folder is one change, and a full path is a walk up to the
//! volume's root. Nodes are found by the key the file system gives them (the
//! NTFS file reference number, or a number the per-user indexer hands out).
//!
//! All folded names (lowercase, accents removed) sit one after another in a
//! single buffer, each followed by a zero byte. A search looks for its most
//! telling word through the whole buffer at once, which takes a few
//! milliseconds for a million names, and only the names it hits are looked
//! at further. A renamed or removed name stays in the buffer as garbage until
//! [`Index::compact`] rebuilds it.

use std::collections::HashMap;

use memchr::memmem;

use super::query::{Only, Query};
use crate::search::normalize;

/// A node's place in the index (not stable across [`Index::compact`]).
pub type Id = u32;
const NONE: Id = u32::MAX;

const DIR: u8 = 1;
/// Has a name (a placeholder parent, seen before its own record, has none).
const NAMED: u8 = 2;
const ROOT: u8 = 4;
const DEAD: u8 = 8;

/// What a volume's indexer needs to carry on after a restart.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct VolMeta {
    /// The volume serial number.
    pub serial: u64,
    /// The change journal's id: another id means a new journal, so start over.
    pub journal: u64,
    /// The next change to read.
    pub usn: i64,
}

/// A volume (`"C:"`), or a folder the per-user indexer covers (`"C:\Users\ann"`).
#[derive(Debug, Clone)]
pub struct Vol {
    /// What goes in front of the names on the path below the root.
    pub prefix: String,
    pub root: Id,
    pub root_key: u64,
    pub meta: VolMeta,
    keys: HashMap<u64, Id>,
}

#[derive(Debug, Clone, Copy)]
struct Node {
    key: u64,
    parent: Id,
    name_off: u32,
    span: u32,
    name_len: u16,
    vol: u16,
    flags: u8,
}

/// Where a folded name starts in the buffer, and whose it is.
#[derive(Debug, Clone, Copy)]
struct Span {
    start: u32,
    node: Id,
}

/// One search result.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Hit {
    pub id: Id,
    pub score: i32,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Found {
    /// Best first, at most the number asked for.
    pub hits: Vec<Hit>,
    /// Every match.
    pub total: usize,
}

/// Folders whose contents are rarely what someone is looking for: their
/// matches go below the others.
const NOISY: &[&[u8]] = &[
    b"windows",
    b"winsxs",
    b"$recycle.bin",
    b"appdata",
    b"node_modules",
    b".git",
    b"programdata",
    b"system volume information",
    b"$windows.~bt",
    b"$windows.~ws",
    b"__pycache__",
    b"temp",
    b"cache",
];

#[derive(Debug, Clone, Default)]
pub struct Index {
    vols: Vec<Vol>,
    nodes: Vec<Node>,
    names: String,
    fold: Vec<u8>,
    spans: Vec<Span>,
    live: usize,
    garbage: usize,
}

impl Index {
    pub fn new() -> Index {
        Index::default()
    }

    /// Named files and folders.
    pub fn len(&self) -> usize {
        self.live
    }

    pub fn is_empty(&self) -> bool {
        self.live == 0
    }

    /// Bytes of names that were renamed or removed and wait for [`Index::compact`].
    pub fn garbage(&self) -> usize {
        self.garbage
    }

    pub fn volumes(&self) -> &[Vol] {
        &self.vols
    }

    pub fn volume(&self, prefix: &str) -> Option<u16> {
        self.vols.iter().position(|v| v.prefix.eq_ignore_ascii_case(prefix)).map(|v| v as u16)
    }

    pub fn meta(&self, vol: u16) -> VolMeta {
        self.vols.get(vol as usize).map(|v| v.meta).unwrap_or_default()
    }

    pub fn set_meta(&mut self, vol: u16, meta: VolMeta) {
        if let Some(v) = self.vols.get_mut(vol as usize) {
            v.meta = meta;
        }
    }

    /// Add a volume whose root has `root_key`, or find it again by `prefix`.
    pub fn add_volume(&mut self, prefix: &str, root_key: u64) -> u16 {
        if let Some(v) = self.volume(prefix) {
            if self.vols[v as usize].root_key == root_key {
                return v;
            }
            self.clear_volume(v);
            let root = self.vols[v as usize].root;
            let vol = &mut self.vols[v as usize];
            vol.keys.clear();
            vol.keys.insert(root_key, root);
            vol.root_key = root_key;
            self.nodes[root as usize].key = root_key;
            return v;
        }
        let v = self.vols.len() as u16;
        let root = self.nodes.len() as Id;
        self.nodes.push(Node { key: root_key, parent: NONE, name_off: 0, span: NONE, name_len: 0, vol: v, flags: ROOT | DIR });
        let mut keys = HashMap::new();
        keys.insert(root_key, root);
        self.vols.push(Vol { prefix: prefix.trim_end_matches('\\').to_owned(), root, root_key, meta: VolMeta::default(), keys });
        v
    }

    /// Forget everything on a volume but its root (to index it again).
    pub fn clear_volume(&mut self, vol: u16) {
        let Some(v) = self.vols.get_mut(vol as usize) else { return };
        let root = v.root;
        v.keys.retain(|_, id| *id == root);
        for (i, n) in self.nodes.iter_mut().enumerate() {
            if n.vol == vol && i as Id != root && n.flags & DEAD == 0 {
                if n.flags & NAMED != 0 {
                    self.live -= 1;
                    self.garbage += n.name_len as usize;
                }
                n.flags = DEAD;
                n.span = NONE;
            }
        }
    }

    /// The node for `key`, made as a nameless placeholder if it is not known yet.
    fn node_for(&mut self, vol: u16, key: u64) -> Id {
        if let Some(&id) = self.vols[vol as usize].keys.get(&key) {
            return id;
        }
        let id = self.nodes.len() as Id;
        self.nodes.push(Node { key, parent: NONE, name_off: 0, span: NONE, name_len: 0, vol, flags: DIR });
        self.vols[vol as usize].keys.insert(key, id);
        id
    }

    fn set_name(&mut self, id: Id, name: &str) {
        let n = &mut self.nodes[id as usize];
        n.name_off = self.names.len() as u32;
        n.name_len = name.len().min(u16::MAX as usize) as u16;
        n.span = self.spans.len() as u32;
        self.names.push_str(&name[..n.name_len as usize]);
        self.spans.push(Span { start: self.fold.len() as u32, node: id });
        self.fold.extend(normalize(name).bytes().filter(|&b| b != 0));
        self.fold.push(0);
    }

    /// A file or folder was found, made, renamed or moved: `key` is now
    /// `name` in the folder `parent_key`.
    pub fn upsert(&mut self, vol: u16, key: u64, parent_key: u64, name: &str, dir: bool) {
        let Some(v) = self.vols.get(vol as usize) else { return };
        if key == v.root_key || key == parent_key || name.is_empty() || name.len() > 4096 {
            return;
        }
        let existing = v.keys.get(&key).copied();
        let parent = self.node_for(vol, parent_key);
        let id = match existing {
            Some(id) => {
                let n = self.nodes[id as usize];
                if n.flags & NAMED != 0 {
                    if n.parent == parent && self.name(id) == name {
                        let f = &mut self.nodes[id as usize].flags;
                        *f = if dir { *f | DIR } else { *f & !DIR };
                        return;
                    }
                    self.garbage += n.name_len as usize;
                } else {
                    self.live += 1;
                }
                id
            }
            None => {
                let id = self.nodes.len() as Id;
                self.nodes.push(Node { key, parent, name_off: 0, span: NONE, name_len: 0, vol, flags: 0 });
                self.vols[vol as usize].keys.insert(key, id);
                self.live += 1;
                id
            }
        };
        self.set_name(id, name);
        let n = &mut self.nodes[id as usize];
        n.parent = parent;
        n.flags = NAMED | if dir { DIR } else { 0 };
    }

    fn kill(&mut self, id: Id) {
        let n = &mut self.nodes[id as usize];
        if n.flags & (ROOT | DEAD) != 0 {
            return;
        }
        if n.flags & NAMED != 0 {
            self.live -= 1;
            self.garbage += n.name_len as usize;
        }
        n.flags = DEAD;
        n.span = NONE;
        let key = n.key;
        self.vols[n.vol as usize].keys.remove(&key);
    }

    /// `key` was deleted.
    pub fn remove(&mut self, vol: u16, key: u64) {
        if let Some(id) = self.vols.get(vol as usize).and_then(|v| v.keys.get(&key).copied()) {
            self.kill(id);
        }
    }

    /// `key` and everything below it were deleted (a folder notification
    /// names only the folder).
    pub fn remove_tree(&mut self, vol: u16, key: u64) {
        let Some(top) = self.vols.get(vol as usize).and_then(|v| v.keys.get(&key).copied()) else { return };
        let below: Vec<Id> = (0..self.nodes.len() as Id).filter(|&i| self.nodes[i as usize].vol == vol && self.is_below(i, top)).collect();
        for id in below {
            self.kill(id);
        }
        self.kill(top);
    }

    fn is_below(&self, mut id: Id, top: Id) -> bool {
        for _ in 0..512 {
            let p = self.nodes[id as usize].parent;
            if p == NONE {
                return false;
            }
            if p == top {
                return true;
            }
            id = p;
        }
        false
    }

    /// The key of a node.
    pub fn key(&self, id: Id) -> Option<u64> {
        self.nodes.get(id as usize).filter(|n| n.flags & DEAD == 0).map(|n| n.key)
    }

    /// The node for `key` on `vol`.
    pub fn find(&self, vol: u16, key: u64) -> Option<Id> {
        self.vols.get(vol as usize)?.keys.get(&key).copied()
    }

    pub fn name(&self, id: Id) -> &str {
        let n = &self.nodes[id as usize];
        &self.names[n.name_off as usize..n.name_off as usize + n.name_len as usize]
    }

    pub fn is_dir(&self, id: Id) -> bool {
        self.nodes.get(id as usize).is_some_and(|n| n.flags & DIR != 0)
    }

    pub fn parent(&self, id: Id) -> Option<Id> {
        self.nodes.get(id as usize).map(|n| n.parent).filter(|&p| p != NONE)
    }

    fn fold_of(&self, id: Id) -> &[u8] {
        let s = self.nodes[id as usize].span;
        if s == NONE {
            return &[];
        }
        self.span_slice(s as usize)
    }

    fn span_slice(&self, s: usize) -> &[u8] {
        let start = self.spans[s].start as usize;
        let end = self.spans.get(s + 1).map(|n| n.start as usize - 1).unwrap_or(self.fold.len() - 1);
        &self.fold[start..end]
    }

    /// The span holds the node's current name.
    fn current(&self, s: usize) -> bool {
        let n = &self.nodes[self.spans[s].node as usize];
        n.span as usize == s && n.flags & (NAMED | DEAD) == NAMED
    }

    /// The full path, or `None` when it no longer leads to a root.
    pub fn path(&self, id: Id) -> Option<String> {
        let mut chain = Vec::new();
        let mut cur = id;
        loop {
            let n = self.nodes.get(cur as usize)?;
            if n.flags & DEAD != 0 {
                return None;
            }
            if n.flags & ROOT != 0 {
                let prefix = &self.vols[n.vol as usize].prefix;
                let mut out = String::with_capacity(prefix.len() + 64);
                out.push_str(prefix);
                if chain.is_empty() {
                    out.push('\\');
                }
                for &c in chain.iter().rev() {
                    out.push('\\');
                    out.push_str(self.name(c));
                }
                return Some(out);
            }
            if n.flags & NAMED == 0 || n.parent == NONE || chain.len() > 512 {
                return None;
            }
            chain.push(cur);
            cur = n.parent;
        }
    }

    /// The node at a full path (any case), if indexed.
    pub fn resolve(&self, path: &str) -> Option<Id> {
        let path = path.trim_end_matches('\\');
        let (v, vol) = self
            .vols
            .iter()
            .enumerate()
            .filter(|(_, v)| {
                path.len() >= v.prefix.len()
                    && path.is_char_boundary(v.prefix.len())
                    && path[..v.prefix.len()].eq_ignore_ascii_case(&v.prefix)
                    && (path.len() == v.prefix.len() || path.as_bytes()[v.prefix.len()] == b'\\')
            })
            .max_by_key(|(_, v)| v.prefix.len())?;
        let mut cur = vol.root;
        for comp in path[vol.prefix.len()..].split('\\').filter(|c| !c.is_empty()) {
            cur = self.child(v as u16, cur, comp)?;
        }
        Some(cur)
    }

    /// The child of `parent` called `name` (any case).
    pub fn child(&self, vol: u16, parent: Id, name: &str) -> Option<Id> {
        let mut pat: Vec<u8> = normalize(name).into_bytes();
        pat.push(0);
        for o in memmem::find_iter(&self.fold, &pat) {
            if o > 0 && self.fold[o - 1] != 0 {
                continue;
            }
            let s = self.spans.partition_point(|sp| sp.start as usize <= o) - 1;
            if !self.current(s) {
                continue;
            }
            let id = self.spans[s].node;
            let n = &self.nodes[id as usize];
            if n.parent == parent && n.vol == vol {
                return Some(id);
            }
        }
        None
    }

    /// Look for `q` (in `scope` and below it, if given): the best `max`
    /// matches and how many there are.
    pub fn search(&self, q: &Query, scope: Option<Id>, max: usize) -> Found {
        let mut out = Found::default();
        if q.is_empty() {
            return out;
        }
        let exts: Vec<Vec<u8>> = q.exts.iter().map(|e| format!(".{e}").into_bytes()).collect();
        let finders: Vec<memmem::Finder> = q.terms.iter().map(|t| memmem::Finder::new(t.as_bytes())).collect();
        let mut scored: Vec<(i32, Id)> = Vec::new();
        let mut consider = |s: usize, out: &mut Found| {
            let id = self.spans[s].node;
            let n = &self.nodes[id as usize];
            let dir = n.flags & DIR != 0;
            match q.only {
                Some(Only::Folders) if !dir => return,
                Some(Only::Files) if dir => return,
                _ => {}
            }
            let name = self.span_slice(s);
            if !exts.is_empty() && (dir || !exts.iter().any(|e| name.ends_with(e))) {
                return;
            }
            if !finders.iter().all(|f| f.find(name).is_some()) {
                return;
            }
            let Some(walk) = self.walk(id, scope) else { return };
            out.total += 1;
            scored.push((score(name, q, dir, &walk), id));
        };
        // Scan for the word with the fewest hits in a sample of the names
        // (the longest, on a tie): the fewest names to look at.
        let sample = &self.fold[..self.fold.len().min(256 * 1024)];
        let lead = (0..finders.len()).min_by_key(|&i| (finders[i].find_iter(sample).take(4096).count(), usize::MAX - q.terms[i].len()));
        match lead {
            Some(i) => {
                let f = &finders[i];
                let mut pos = 0;
                while pos < self.fold.len() {
                    let Some(at) = f.find(&self.fold[pos..]) else { break };
                    let o = pos + at;
                    let s = self.spans.partition_point(|sp| sp.start as usize <= o) - 1;
                    pos = self.spans.get(s + 1).map(|n| n.start as usize).unwrap_or(self.fold.len());
                    if self.current(s) {
                        consider(s, &mut out);
                    }
                }
            }
            None => {
                for s in 0..self.spans.len() {
                    if self.current(s) {
                        consider(s, &mut out);
                    }
                }
            }
        }
        let by = |a: &(i32, Id), b: &(i32, Id)| b.0.cmp(&a.0).then_with(|| self.fold_of(a.1).cmp(self.fold_of(b.1)));
        if scored.len() > max && max > 0 {
            scored.select_nth_unstable_by(max - 1, by);
            scored.truncate(max);
        }
        scored.truncate(max);
        scored.sort_unstable_by(by);
        out.hits = scored.into_iter().map(|(score, id)| Hit { id, score }).collect();
        out
    }

    /// Up from `id` to its root: how deep it is, whether it is in a noisy
    /// folder, and whether `scope` is above it. `None` when it does not lead
    /// to a root or is not in `scope`.
    fn walk(&self, id: Id, scope: Option<Id>) -> Option<Walk> {
        let mut w = Walk::default();
        let mut in_scope = scope.is_none();
        let mut cur = self.nodes[id as usize].parent;
        loop {
            if cur == NONE || w.depth > 512 {
                return None;
            }
            if Some(cur) == scope {
                in_scope = true;
            }
            let n = &self.nodes[cur as usize];
            if n.flags & DEAD != 0 {
                return None;
            }
            if n.flags & ROOT != 0 {
                return in_scope.then_some(w);
            }
            if n.flags & NAMED == 0 {
                return None;
            }
            let name = self.fold_of(cur);
            if NOISY.contains(&name) || name.starts_with(b".") {
                w.noisy = true;
            }
            w.depth += 1;
            cur = n.parent;
        }
    }

    /// Every named node whose parent is known, for saving:
    /// `(vol, key, parent key, folder, name)`.
    pub fn each(&self, mut f: impl FnMut(u16, u64, u64, bool, &str)) {
        for (i, n) in self.nodes.iter().enumerate() {
            if n.flags & (NAMED | DEAD) == NAMED && n.parent != NONE {
                let p = self.nodes[n.parent as usize].key;
                f(n.vol, n.key, p, n.flags & DIR != 0, self.name(i as Id));
            }
        }
    }

    /// Rebuild without the garbage when it is more than half the names.
    pub fn maybe_compact(&mut self) -> bool {
        if self.garbage > 64 * 1024 && self.garbage * 2 > self.fold.len() {
            self.compact();
            true
        } else {
            false
        }
    }

    /// Rebuild the buffers without removed and renamed names. Ids change.
    pub fn compact(&mut self) {
        let old = std::mem::take(&mut self.nodes);
        let names = std::mem::take(&mut self.names);
        self.fold.clear();
        self.spans.clear();
        let mut map = vec![NONE; old.len()];
        for (i, n) in old.iter().enumerate() {
            if n.flags & DEAD == 0 {
                map[i] = self.nodes.len() as Id;
                self.nodes.push(Node { span: NONE, ..*n });
            }
        }
        for v in &mut self.vols {
            v.keys.clear();
            v.root = map[v.root as usize];
        }
        for i in 0..self.nodes.len() {
            let n = self.nodes[i];
            self.nodes[i].parent = if n.parent == NONE { NONE } else { map[n.parent as usize] };
            self.vols[n.vol as usize].keys.insert(n.key, i as Id);
            if n.flags & NAMED != 0 {
                let name = &names[n.name_off as usize..n.name_off as usize + n.name_len as usize];
                self.set_name(i as Id, name);
            }
        }
        self.garbage = 0;
    }
}

#[derive(Debug, Clone, Copy, Default)]
struct Walk {
    depth: i32,
    noisy: bool,
}

/// A word starts at `at`: the start of the name or after a non-letter.
fn word_start(name: &[u8], at: usize) -> bool {
    at == 0 || !(name[at - 1].is_ascii_alphanumeric() || name[at - 1] >= 0x80)
}

fn starts_a_word(name: &[u8], term: &[u8]) -> bool {
    memmem::find_iter(name, term).any(|at| word_start(name, at))
}

/// Higher is better: the whole name, then the name's start, a word's start,
/// anywhere; folders a little first; shallow, short and visible names first.
fn score(name: &[u8], q: &Query, dir: bool, w: &Walk) -> i32 {
    let joined = q.joined();
    let joined = joined.as_bytes();
    let stem = if dir { name } else { name.iter().rposition(|&b| b == b'.').filter(|&d| d > 0).map(|d| &name[..d]).unwrap_or(name) };
    let mut s = match q.terms.first().map(|t| t.as_bytes()) {
        None => 300,
        Some(_) if name == joined || stem == joined => 1000,
        Some(t) if name.starts_with(t) => 600,
        Some(t) if starts_a_word(name, t) => 400,
        Some(_) => 200,
    };
    s += q.terms.iter().skip(1).filter(|t| starts_a_word(name, t.as_bytes())).count() as i32 * 20;
    if dir {
        s += 30;
    }
    if w.noisy {
        s -= 500;
    }
    if matches!(name.first(), Some(b'.' | b'$' | b'~')) {
        s -= 150;
    }
    s - w.depth * 6 - (name.len() as i32) / 3
}

#[cfg(test)]
mod tests {
    use super::super::query::parse;
    use super::*;

    /// C:\ with Users\ann\{Documents\{Report 2024.pdf, report-draft.docx, notes.txt}, AppData\cache\report.tmp}
    fn sample() -> Index {
        let mut ix = Index::new();
        let c = ix.add_volume("C:", 5);
        // Children before their parents, as the file table may list them.
        ix.upsert(c, 30, 20, "Report 2024.pdf", false);
        ix.upsert(c, 31, 20, "report-draft.docx", false);
        ix.upsert(c, 32, 20, "notes.txt", false);
        ix.upsert(c, 20, 11, "Documents", true);
        ix.upsert(c, 11, 10, "ann", true);
        ix.upsert(c, 10, 5, "Users", true);
        ix.upsert(c, 12, 11, "AppData", true);
        ix.upsert(c, 13, 12, "cache", true);
        ix.upsert(c, 33, 13, "report.tmp", false);
        ix
    }

    fn names(ix: &Index, f: &Found) -> Vec<String> {
        f.hits.iter().map(|h| ix.name(h.id).to_owned()).collect()
    }

    #[test]
    fn paths_and_resolve() {
        let ix = sample();
        assert_eq!(ix.len(), 9);
        let id = ix.find(0, 30).unwrap();
        assert_eq!(ix.path(id).unwrap(), r"C:\Users\ann\Documents\Report 2024.pdf");
        assert_eq!(ix.path(ix.vols[0].root).unwrap(), r"C:\");
        assert_eq!(ix.resolve(r"c:\users\ANN\documents\"), ix.find(0, 20));
        assert_eq!(ix.resolve(r"C:\"), Some(ix.vols[0].root));
        assert_eq!(ix.resolve(r"C:\Users\bob"), None);
        assert_eq!(ix.resolve(r"D:\Users"), None);
    }

    #[test]
    fn search_ranks_and_filters() {
        let ix = sample();
        let f = ix.search(&parse("report"), None, 10);
        assert_eq!(f.total, 3);
        // The name's start first (alike, by name), the noisy cache folder last
        // even though its name is the very word.
        assert_eq!(names(&ix, &f), vec!["Report 2024.pdf", "report-draft.docx", "report.tmp"]);
        let f = ix.search(&parse("report ext:pdf"), None, 10);
        assert_eq!(names(&ix, &f), vec!["Report 2024.pdf"]);
        let f = ix.search(&parse("2024 rep"), None, 10);
        assert_eq!(names(&ix, &f), vec!["Report 2024.pdf"]);
        let f = ix.search(&parse("doc folder:"), None, 10);
        assert_eq!(names(&ix, &f), vec!["Documents"]);
        let f = ix.search(&parse("doc file:"), None, 10);
        assert_eq!(names(&ix, &f), vec!["report-draft.docx"]);
        let f = ix.search(&parse("ext:txt"), None, 10);
        assert_eq!(names(&ix, &f), vec!["notes.txt"]);
        // An exact name wins.
        let f = ix.search(&parse("notes"), None, 10);
        assert_eq!(names(&ix, &f), vec!["notes.txt"]);
        assert!(f.hits[0].score > 900);
        // At most `max`, but every match counted.
        let f = ix.search(&parse("e"), None, 2);
        assert_eq!(f.hits.len(), 2);
        assert!(f.total >= 7);
        // In a folder and below.
        let docs = ix.resolve(r"C:\Users\ann\Documents");
        let f = ix.search(&parse("report"), docs, 10);
        assert_eq!(f.total, 2);
        assert!(ix.search(&parse("zzz"), None, 10).hits.is_empty());
    }

    #[test]
    fn renames_moves_and_deletes() {
        let mut ix = sample();
        // Rename, then move a file to another folder.
        ix.upsert(0, 32, 20, "todo.txt", false);
        assert!(ix.search(&parse("notes"), None, 10).hits.is_empty());
        ix.upsert(0, 32, 11, "todo.txt", false);
        let id = ix.find(0, 32).unwrap();
        assert_eq!(ix.path(id).unwrap(), r"C:\Users\ann\todo.txt");
        // Renaming a folder changes every path below it.
        ix.upsert(0, 20, 11, "Docs", true);
        assert_eq!(ix.path(ix.find(0, 30).unwrap()).unwrap(), r"C:\Users\ann\Docs\Report 2024.pdf");
        // The same name again changes nothing.
        let g = ix.garbage();
        ix.upsert(0, 20, 11, "Docs", true);
        assert_eq!(ix.garbage(), g);
        ix.remove(0, 30);
        assert_eq!(ix.search(&parse("report"), None, 10).total, 2);
        assert_eq!(ix.len(), 8);
        // A folder and everything in it.
        ix.remove_tree(0, 12);
        assert_eq!(ix.search(&parse("report"), None, 10).total, 1);
        assert_eq!(ix.len(), 5);
        // Compacting keeps what is there and finds it the same way.
        ix.compact();
        assert_eq!(ix.garbage(), 0);
        assert_eq!(ix.len(), 5);
        let f = ix.search(&parse("draft"), None, 10);
        assert_eq!(ix.path(f.hits[0].id).unwrap(), r"C:\Users\ann\Docs\report-draft.docx");
        assert_eq!(ix.resolve(r"C:\Users\ann\Docs"), ix.find(0, 20));
    }

    #[test]
    fn orphans_and_roots() {
        let mut ix = Index::new();
        let c = ix.add_volume("C:", 5);
        // The root's own record, and one pointing at itself, are ignored.
        ix.upsert(c, 5, 5, ".", true);
        ix.upsert(c, 7, 7, "loop", true);
        // A parent that never shows up: not reachable, so not found.
        ix.upsert(c, 40, 99, "lost.txt", false);
        assert!(ix.search(&parse("lost"), None, 10).hits.is_empty());
        // Until it does.
        ix.upsert(c, 99, 5, "Found", true);
        assert_eq!(ix.path(ix.find(c, 40).unwrap()).unwrap(), r"C:\Found\lost.txt");
        // A per-user folder volume.
        let u = ix.add_volume(r"C:\Users\ann\", 1);
        ix.upsert(u, 2, 1, "a.txt", false);
        assert_eq!(ix.path(ix.find(u, 2).unwrap()).unwrap(), r"C:\Users\ann\a.txt");
        assert_eq!(ix.resolve(r"C:\Users\ann\A.TXT"), ix.find(u, 2));
        // Clearing a volume forgets its names.
        ix.clear_volume(c);
        assert_eq!(ix.len(), 1);
        assert!(ix.search(&parse("found"), None, 10).hits.is_empty());
    }

    #[test]
    fn many_names() {
        let mut ix = Index::new();
        let c = ix.add_volume("C:", 5);
        for d in 0..100u64 {
            ix.upsert(c, 1000 + d, 5, &format!("folder {d}"), true);
            for f in 0..100u64 {
                ix.upsert(c, 100_000 + d * 100 + f, 1000 + d, &format!("file {f} of {d}.txt"), false);
            }
        }
        assert_eq!(ix.len(), 10_100);
        let f = ix.search(&parse("of 42.txt"), None, 500);
        assert_eq!(f.total, 100);
        let f = ix.search(&parse("file 7 of 42"), None, 5);
        assert_eq!(ix.name(f.hits[0].id), "file 7 of 42.txt");
    }

    /// `cargo test --release -p wex-core million -- --ignored --nocapture`
    #[test]
    #[ignore]
    fn million() {
        let t = std::time::Instant::now();
        let mut ix = Index::new();
        let c = ix.add_volume("C:", 5);
        for d in 0..10_000u64 {
            ix.upsert(c, 1_000_000 + d, 5 + (d / 100) * (d % 7 != 0) as u64, &format!("Folder number {d}"), true);
            for f in 0..100u64 {
                ix.upsert(c, 10_000_000 + d * 100 + f, 1_000_000 + d, &format!("document_{f}_draft {d}.txt"), false);
            }
        }
        println!("built {} in {:?}", ix.len(), t.elapsed());
        for q in ["draft 4242", "e", "number 77", "ext:txt 99_", "zzz"] {
            let t = std::time::Instant::now();
            let f = ix.search(&parse(q), None, 50);
            println!("{q:>12}: {} of {} in {:?}", f.hits.len(), f.total, t.elapsed());
        }
        let t = std::time::Instant::now();
        let bytes = super::super::store::save(&ix);
        let back = super::super::store::load(&bytes).unwrap();
        println!("saved {} MB, loaded {} in {:?}", bytes.len() >> 20, back.len(), t.elapsed());
    }
}
