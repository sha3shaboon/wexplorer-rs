//! Where a folder window is: back/forward history, the parent folder,
//! breadcrumbs and what was typed in the address bar.
//!
//! Locations are file system paths (`C:\Users`, `\\server\share`) or shell
//! locations (`::{CLSID}`, such as This PC), as the platform parses them.

/// This PC, the parent of drive roots.
pub const THIS_PC: &str = "::{20D04FE0-3AEA-1069-A2D8-08002B30309D}";
pub const RECYCLE_BIN: &str = "::{645FF040-5081-101B-9F08-00AA002F954E}";
/// Home (Quick access) in Windows 11.
pub const HOME: &str = "::{F874310E-B6B7-47DC-BC84-B9E6B38F5903}";

/// Back and forward. `T` is a visit: a location and whatever is worth
/// returning to (scroll position, focused item).
#[derive(Debug, Clone, PartialEq)]
pub struct NavHistory<T> {
    back: Vec<T>,
    forward: Vec<T>,
    cap: usize,
}

impl<T> Default for NavHistory<T> {
    fn default() -> Self {
        Self::new(100)
    }
}

impl<T> NavHistory<T> {
    pub fn new(cap: usize) -> Self {
        Self { back: Vec::new(), forward: Vec::new(), cap: cap.max(1) }
    }

    pub fn can_back(&self) -> bool {
        !self.back.is_empty()
    }

    pub fn can_forward(&self) -> bool {
        !self.forward.is_empty()
    }

    /// Going somewhere new: `leaving` goes on the back stack, forward is cleared.
    pub fn visit(&mut self, leaving: T) {
        self.back.push(leaving);
        if self.back.len() > self.cap {
            self.back.remove(0);
        }
        self.forward.clear();
    }

    /// Back: returns the visit to go to; `current` becomes reachable with Forward.
    pub fn back(&mut self, current: T) -> Option<T> {
        let to = self.back.pop()?;
        self.forward.push(current);
        Some(to)
    }

    pub fn forward(&mut self, current: T) -> Option<T> {
        let to = self.forward.pop()?;
        self.back.push(current);
        Some(to)
    }

    /// The back list, most recent first (for the Back button's menu).
    pub fn back_list(&self) -> impl Iterator<Item = &T> {
        self.back.iter().rev()
    }

    pub fn forward_list(&self) -> impl Iterator<Item = &T> {
        self.forward.iter().rev()
    }

    /// Jump `n` + 1 steps back at once (n = 0 is the same as `back`).
    pub fn back_to(&mut self, n: usize, current: T) -> Option<T> {
        if n >= self.back.len() {
            return None;
        }
        let mut cur = current;
        for _ in 0..n {
            let v = self.back.pop()?;
            self.forward.push(cur);
            cur = v;
        }
        self.back(cur)
    }
}

/// True for `::{...}` shell locations and search results: places that are
/// not one file system folder.
pub fn is_shell(loc: &str) -> bool {
    loc.starts_with("::") || loc.starts_with(SEARCH)
}

/// Search results are a location of their own: `search:SCOPE|WHAT`.
pub const SEARCH: &str = "search:";

/// The location of the results of searching for `query` in `scope` and below.
pub fn search_loc(scope: &str, query: &str) -> String {
    format!("{SEARCH}{scope}|{query}")
}

/// `(scope, query)` of a search location.
pub fn parse_search(loc: &str) -> Option<(&str, &str)> {
    loc.strip_prefix(SEARCH)?.split_once('|')
}

/// The folder above a location: `C:\a\b` -> `C:\a`, `C:\` -> This PC,
/// `\\server\share\x` -> `\\server\share`. None at the top.
pub fn parent(loc: &str) -> Option<String> {
    if let Some((scope, _)) = parse_search(loc) {
        return Some(scope.to_owned());
    }
    if is_shell(loc) {
        return (loc != THIS_PC && loc != HOME).then(|| THIS_PC.to_owned()).filter(|_| loc.contains('\\'));
    }
    let crumbs = crumbs(loc);
    match crumbs.len() {
        0 => None,
        1 if is_unc(loc) => None,
        1 => Some(THIS_PC.to_owned()),
        n => Some(crumbs[n - 2].target.clone()),
    }
}

fn is_unc(p: &str) -> bool {
    p.starts_with(r"\\")
}

/// One part of the address bar.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Crumb {
    pub label: String,
    /// The location it opens.
    pub target: String,
}

/// The breadcrumbs of a file system path. Drive roots are labelled "C:"
/// (the platform may give them their volume label); a UNC path's first
/// crumb is `\\server\share`.
pub fn crumbs(path: &str) -> Vec<Crumb> {
    if let Some((scope, query)) = parse_search(path) {
        let mut out = crumbs(scope);
        out.push(Crumb { label: format!("Search \u{201c}{query}\u{201d}"), target: path.to_owned() });
        return out;
    }
    let p = path.replace('/', "\\");
    let mut out = Vec::new();
    let (root, rest) = if let Some(unc) = p.strip_prefix(r"\\") {
        let mut it = unc.splitn(3, '\\');
        let server = it.next().unwrap_or("");
        let share = it.next().unwrap_or("");
        if server.is_empty() {
            return out;
        }
        let root = if share.is_empty() { format!(r"\\{server}") } else { format!(r"\\{server}\{share}") };
        (root, it.next().unwrap_or("").to_owned())
    } else if p.len() >= 2 && p.as_bytes()[1] == b':' && p.as_bytes()[0].is_ascii_alphabetic() {
        let drive = p[..2].to_ascii_uppercase();
        (format!("{drive}\\"), p[2..].trim_start_matches('\\').to_owned())
    } else {
        return out;
    };
    let label = root.trim_end_matches('\\').to_owned();
    out.push(Crumb { label, target: root.clone() });
    let mut acc = root.trim_end_matches('\\').to_owned();
    for part in rest.split('\\').filter(|s| !s.is_empty()) {
        acc.push('\\');
        acc.push_str(part);
        out.push(Crumb { label: part.to_owned(), target: acc.clone() });
    }
    out
}

/// Which breadcrumbs fit in `avail` DIPs. `widths` are the crumbs' widths,
/// each including its separator. The last crumb always shows; earlier ones
/// drop off the front into an overflow button of `overflow_w`. Returns the
/// first crumb shown.
pub fn fit_crumbs(widths: &[f32], avail: f32, overflow_w: f32) -> usize {
    let n = widths.len();
    if n == 0 {
        return 0;
    }
    let total: f32 = widths.iter().sum();
    if total <= avail {
        return 0;
    }
    let mut used = overflow_w + widths[n - 1];
    let mut first = n - 1;
    while first > 0 && used + widths[first - 1] <= avail {
        first -= 1;
        used += widths[first];
    }
    first
}

/// What the address bar was asked for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Address {
    /// A file system path, made absolute and tidied (may not exist).
    Path(String),
    /// `shell:` names, `::{CLSID}`, environment variables and the like: the
    /// platform resolves these.
    Shell(String),
    /// A web or other URL: open it with its handler.
    Url(String),
    Empty,
}

/// Parse address bar text, relative to the folder shown (for `..`, `sub\dir`).
pub fn parse_address(text: &str, current: &str) -> Address {
    let t = text.trim().trim_matches('"').trim();
    if t.is_empty() {
        return Address::Empty;
    }
    if t.contains('%') || t.starts_with("::") || t.to_ascii_lowercase().starts_with("shell:") {
        return Address::Shell(t.to_owned());
    }
    if let Some((scheme, _)) = t.split_once("://") {
        if scheme.len() > 1 && scheme.chars().all(|c| c.is_ascii_alphanumeric() || "+.-".contains(c)) {
            return Address::Url(t.to_owned());
        }
    }
    if t.eq_ignore_ascii_case("this pc") || t.eq_ignore_ascii_case("computer") {
        return Address::Shell(THIS_PC.to_owned());
    }
    let t = t.replace('/', "\\");
    let absolute = t.starts_with(r"\\") || (t.len() >= 2 && t.as_bytes()[1] == b':' && t.as_bytes()[0].is_ascii_alphabetic());
    let joined = if absolute {
        t
    } else if is_shell(current) || current.is_empty() {
        return Address::Shell(t);
    } else if let Some(stripped) = t.strip_prefix('\\') {
        // "\dir": from the root of the current drive.
        format!("{}{stripped}", crumbs(current).first().map(|c| c.target.clone()).unwrap_or_default())
    } else {
        format!("{}\\{t}", current.trim_end_matches('\\'))
    };
    Address::Path(tidy(&joined))
}

/// Resolve `.` and `..`, drop doubled and trailing separators (keeping a
/// drive root's), uppercase the drive letter.
pub fn tidy(path: &str) -> String {
    let c = crumbs(path);
    let Some(root) = c.first() else { return path.to_owned() };
    let mut parts: Vec<&str> = Vec::new();
    for part in c.iter().skip(1).map(|c| c.label.as_str()) {
        match part {
            "." => {}
            ".." => {
                parts.pop();
            }
            p => parts.push(p),
        }
    }
    let mut out = root.target.clone();
    for (i, p) in parts.iter().enumerate() {
        if i > 0 || !out.ends_with('\\') {
            out.push('\\');
        }
        out.push_str(p);
    }
    out
}

/// Display title for a location: the last crumb (`C:` for a drive root).
pub fn title(loc: &str) -> String {
    crumbs(loc).last().map(|c| c.label.clone()).unwrap_or_else(|| loc.to_owned())
}

/// What `explorer.exe` was asked to show: its arguments are comma- or
/// space-separated switches (`/e`, `/n`, `/root,X`, `/select,X`) and a place.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct ExplorerArgs {
    /// The folder to open (None: the default, Home).
    pub loc: Option<String>,
    /// An item to select in it.
    pub select: Option<String>,
}

pub fn explorer_args(params: &str) -> ExplorerArgs {
    // Split on commas and spaces outside quotes.
    let mut parts = Vec::new();
    let mut cur = String::new();
    let mut quoted = false;
    for c in params.chars() {
        match c {
            '"' => quoted = !quoted,
            ',' | ' ' | '\t' if !quoted => {
                if !cur.is_empty() {
                    parts.push(std::mem::take(&mut cur));
                }
            }
            c => cur.push(c),
        }
    }
    if !cur.is_empty() {
        parts.push(cur);
    }
    let mut out = ExplorerArgs::default();
    let mut it = parts.into_iter();
    while let Some(p) = it.next() {
        match p.to_ascii_lowercase().as_str() {
            "/e" | "/n" | "/separate" | "-e" | "-n" => {}
            "/root" => out.loc = it.next(),
            "/select" => {
                if let Some(x) = it.next() {
                    out.loc = parent(&tidy(&x));
                    out.select = Some(tidy(&x));
                }
            }
            _ if p.starts_with('/') && !p.starts_with("//") => {}
            _ => out.loc = Some(p),
        }
    }
    out.loc = out.loc.map(|l| if l.starts_with("::") || l.to_ascii_lowercase().starts_with("shell:") { l } else { tidy(&l) });
    out
}

/// The groups This PC shows its items in, in order.
pub const THIS_PC_GROUPS: [&str; 3] =
    [crate::i18n::tx("Folders"), crate::i18n::tx("Devices and drives"), crate::i18n::tx("Network locations")];

/// Which of [`THIS_PC_GROUPS`] an item of This PC (by its key) goes in.
pub fn this_pc_group(key: &str) -> usize {
    let b = key.as_bytes();
    if b.len() == 3 && b[0].is_ascii_alphabetic() && &b[1..] == b":\\" {
        1
    } else if key.starts_with("\\\\") {
        2
    } else {
        0
    }
}

/// Where each group starts in a list already ordered by group.
pub fn group_starts(groups: impl IntoIterator<Item = usize>) -> Vec<usize> {
    let mut out = Vec::new();
    let mut last = None;
    for (i, g) in groups.into_iter().enumerate() {
        if last != Some(g) {
            out.push(i);
            last = Some(g);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    #[test]
    fn this_pc_groups() {
        use super::{group_starts, this_pc_group};
        assert_eq!(this_pc_group("C:\\"), 1);
        assert_eq!(this_pc_group("C:\\Users\\me\\Desktop"), 0);
        assert_eq!(this_pc_group("\\\\nas\\share"), 2);
        assert_eq!(this_pc_group("::{F874310E-B6B7-47DC-BC84-B9E6B38F5903}"), 0);
        assert_eq!(group_starts([0, 0, 0, 1, 1, 2]), [0, 3, 5]);
        assert!(group_starts([]).is_empty());
    }

    use super::*;

    #[test]
    fn history() {
        let mut h = NavHistory::new(3);
        assert!(!h.can_back());
        h.visit("a");
        h.visit("b");
        assert_eq!(h.back("c"), Some("b"));
        assert_eq!(h.back("b"), Some("a"));
        assert_eq!(h.back("a"), None);
        assert_eq!(h.forward("a"), Some("b"));
        assert_eq!(h.forward_list().copied().collect::<Vec<_>>(), ["c"]);
        h.visit("b");
        assert!(!h.can_forward(), "a new visit clears forward");
        for x in ["x", "y", "z", "w"] {
            h.visit(x);
        }
        assert_eq!(h.back_list().copied().collect::<Vec<_>>(), ["w", "z", "y"], "capped");
        assert_eq!(h.back_to(1, "now"), Some("z"));
        assert_eq!(h.forward_list().copied().collect::<Vec<_>>(), ["w", "now"]);
        assert_eq!(h.back_to(5, "z"), None);
    }

    #[test]
    fn breadcrumbs() {
        let c = crumbs(r"c:\Users\me\Docs\");
        let labels: Vec<_> = c.iter().map(|c| c.label.as_str()).collect();
        assert_eq!(labels, ["C:", "Users", "me", "Docs"]);
        assert_eq!(c[0].target, r"C:\");
        assert_eq!(c[2].target, r"C:\Users\me");
        let u = crumbs(r"\\srv\share\a/b");
        assert_eq!(u.iter().map(|c| c.target.as_str()).collect::<Vec<_>>(), [r"\\srv\share", r"\\srv\share\a", r"\\srv\share\a\b"]);
        assert_eq!(crumbs(r"\\srv")[0].target, r"\\srv");
        assert!(crumbs("relative").is_empty());
        assert!(crumbs(THIS_PC).is_empty());
        assert_eq!(title(r"C:\"), "C:");
        assert_eq!(title(r"C:\Users\me"), "me");
    }

    #[test]
    fn parents() {
        assert_eq!(parent(r"C:\Users\me").as_deref(), Some(r"C:\Users"));
        assert_eq!(parent(r"C:\Users").as_deref(), Some(r"C:\"));
        assert_eq!(parent(r"C:\").as_deref(), Some(THIS_PC));
        assert_eq!(parent(THIS_PC), None);
        assert_eq!(parent(r"\\srv\share\x").as_deref(), Some(r"\\srv\share"));
        assert_eq!(parent(r"\\srv\share"), None);
        assert_eq!(parent(&format!(r"{THIS_PC}\::{{xyz}}")).as_deref(), Some(THIS_PC));
        assert_eq!(parent(RECYCLE_BIN), None);
    }

    #[test]
    fn crumbs_that_fit() {
        let w = [40.0, 60.0, 80.0, 100.0];
        assert_eq!(fit_crumbs(&w, 300.0, 20.0), 0);
        assert_eq!(fit_crumbs(&w, 210.0, 20.0), 2);
        assert_eq!(fit_crumbs(&w, 50.0, 20.0), 3, "the last one always shows");
        assert_eq!(fit_crumbs(&[], 10.0, 20.0), 0);
    }

    #[test]
    fn addresses() {
        let here = r"C:\Users\me";
        assert_eq!(parse_address("  ", here), Address::Empty);
        assert_eq!(parse_address(r#""D:/Games/""#, here), Address::Path(r"D:\Games".into()));
        assert_eq!(parse_address("..", here), Address::Path(r"C:\Users".into()));
        assert_eq!(parse_address(r"..\..\..", here), Address::Path(r"C:\".into()));
        assert_eq!(parse_address(r"Docs\.\x", here), Address::Path(r"C:\Users\me\Docs\x".into()));
        assert_eq!(parse_address(r"\Windows", here), Address::Path(r"C:\Windows".into()));
        assert_eq!(parse_address("d:", here), Address::Path(r"D:\".into()));
        assert_eq!(parse_address(r"\\srv\share\..\x", here), Address::Path(r"\\srv\share\x".into()));
        assert_eq!(parse_address("%USERPROFILE%", here), Address::Shell("%USERPROFILE%".into()));
        assert_eq!(parse_address("shell:Downloads", here), Address::Shell("shell:Downloads".into()));
        assert_eq!(parse_address("This PC", here), Address::Shell(THIS_PC.into()));
        assert_eq!(parse_address("Documents", THIS_PC), Address::Shell("Documents".into()));
        assert_eq!(parse_address("https://example.com/x", here), Address::Url("https://example.com/x".into()));
        assert_eq!(tidy(r"c:\a\\b\"), r"C:\a\b");
        assert_eq!(tidy(r"C:\"), r"C:\");
    }

    #[test]
    fn explorer_command_lines() {
        assert_eq!(explorer_args(""), ExplorerArgs::default());
        assert_eq!(explorer_args(r"C:\Users").loc.as_deref(), Some(r"C:\Users"));
        assert_eq!(explorer_args(r"/e,C:\Windows").loc.as_deref(), Some(r"C:\Windows"));
        assert_eq!(explorer_args(r#"/n,/e,"C:\Program Files""#).loc.as_deref(), Some(r"C:\Program Files"));
        assert_eq!(explorer_args("shell:Downloads").loc.as_deref(), Some("shell:Downloads"));
        assert_eq!(explorer_args("::{20D04FE0-3AEA-1069-A2D8-08002B30309D}").loc.as_deref(), Some(THIS_PC));
        let s = explorer_args(r#"/select,"C:\Users\me\a b.txt""#);
        assert_eq!(s.loc.as_deref(), Some(r"C:\Users\me"));
        assert_eq!(s.select.as_deref(), Some(r"C:\Users\me\a b.txt"));
    }

    #[test]
    fn search_locations() {
        let loc = search_loc(r"C:\Users\ann", "report | q3");
        assert_eq!(loc, r"search:C:\Users\ann|report | q3");
        assert_eq!(parse_search(&loc), Some((r"C:\Users\ann", "report | q3")));
        assert!(is_shell(&loc));
        assert_eq!(parent(&loc).as_deref(), Some(r"C:\Users\ann"));
        let c = crumbs(&loc);
        assert_eq!(c.len(), 4);
        assert_eq!(c[3].label, "Search \u{201c}report | q3\u{201d}");
        assert_eq!(c[3].target, loc);
        assert_eq!(parse_search(r"C:\x"), None);
    }
}
