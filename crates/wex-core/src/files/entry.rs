//! Folder entries and what is done with them before they are drawn:
//! sorting, filtering, name checks and formatting.

use crate::i18n::{tr, tr_fmt};
use std::cmp::Ordering;

use crate::desktop::natural_cmp;

/// File attribute bits (the Win32 `FILE_ATTRIBUTE_*` values).
pub mod attr {
    pub const READONLY: u32 = 0x1;
    pub const HIDDEN: u32 = 0x2;
    pub const SYSTEM: u32 = 0x4;
    pub const DIRECTORY: u32 = 0x10;
    pub const ARCHIVE: u32 = 0x20;
    pub const REPARSE_POINT: u32 = 0x400;
    pub const COMPRESSED: u32 = 0x800;
    pub const OFFLINE: u32 = 0x1000;
    pub const ENCRYPTED: u32 = 0x4000;
    /// Cloud files that are not on this machine.
    pub const RECALL_ON_DATA_ACCESS: u32 = 0x40_0000;
}

/// One item in a folder.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Entry {
    /// What is shown (may hide the extension, or be a localized name).
    pub name: String,
    /// The file name on disk, or the shell parsing name for virtual items.
    pub file_name: String,
    /// Full path, or `::{CLSID}...` for shell items: how the item is found again.
    pub key: String,
    pub folder: bool,
    pub size: u64,
    /// FILETIME: 100 ns ticks since 1601-01-01 UTC (0 if unknown).
    pub modified: u64,
    pub created: u64,
    pub attrs: u32,
    /// Type description ("Text Document"); empty until known.
    pub kind: String,
}

impl Entry {
    /// Lowercase extension without the dot ("" for folders and names without one).
    pub fn ext(&self) -> String {
        if self.folder {
            return String::new();
        }
        extension(&self.file_name).to_lowercase()
    }

    pub fn hidden(&self) -> bool {
        self.attrs & attr::HIDDEN != 0
    }

    /// Hidden and system: "protected operating system files".
    pub fn protected(&self) -> bool {
        self.attrs & (attr::HIDDEN | attr::SYSTEM) == attr::HIDDEN | attr::SYSTEM
    }

    /// A type name for sorting and showing when the system has not given one.
    pub fn kind_or_ext(&self) -> std::borrow::Cow<'_, str> {
        if !self.kind.is_empty() {
            return self.kind.as_str().into();
        }
        if self.folder {
            return "File folder".into();
        }
        match self.ext() {
            e if e.is_empty() => "File".into(),
            e => format!("{} File", e.to_uppercase()).into(),
        }
    }
}

// ---------------------------------------------------------------- kinds

/// The filter chips over a folder: what sort of item to show.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Hash)]
pub enum Kind {
    #[default]
    All,
    Folders,
    Images,
    Documents,
    Videos,
    Music,
}

const IMAGES: &[&str] = &[
    "png", "jpg", "jpeg", "gif", "bmp", "webp", "heic", "heif", "avif", "tif", "tiff", "ico", "svg", "raw", "cr2", "nef", "dng", "psd",
    "jxl",
];
const DOCUMENTS: &[&str] = &[
    "txt", "md", "rtf", "pdf", "doc", "docx", "odt", "xls", "xlsx", "ods", "csv", "ppt", "pptx", "odp", "pages", "numbers", "key", "epub",
    "json", "xml", "yaml", "yml", "toml", "ini", "log", "html", "htm", "one", "fig",
];
const VIDEOS: &[&str] = &["mp4", "mkv", "mov", "avi", "wmv", "webm", "m4v", "mpg", "mpeg", "flv", "3gp", "ts"];
const MUSIC: &[&str] = &["mp3", "flac", "wav", "m4a", "aac", "ogg", "opus", "wma", "aiff", "mid", "midi"];

impl Kind {
    pub const ALL: [Kind; 6] = [Kind::All, Kind::Folders, Kind::Images, Kind::Documents, Kind::Videos, Kind::Music];

    pub fn label(self) -> &'static str {
        match self {
            Kind::All => tr("All"),
            Kind::Folders => tr("Folders"),
            Kind::Images => tr("Images"),
            Kind::Documents => tr("Documents"),
            Kind::Videos => tr("Videos"),
            Kind::Music => tr("Music"),
        }
    }

    /// The kind a file is, by its extension (None: folders, and files of
    /// no listed kind).
    pub fn of(e: &Entry) -> Option<Kind> {
        if e.folder {
            return Some(Kind::Folders);
        }
        Kind::of_ext(&e.ext())
    }

    /// The kind a file with the (lower case) extension `ext` is.
    pub fn of_ext(ext: &str) -> Option<Kind> {
        [(Kind::Images, IMAGES), (Kind::Documents, DOCUMENTS), (Kind::Videos, VIDEOS), (Kind::Music, MUSIC)]
            .into_iter()
            .find(|(_, list)| list.contains(&ext))
            .map(|(k, _)| k)
    }

    pub fn shows(self, e: &Entry) -> bool {
        self == Kind::All || Kind::of(e) == Some(self)
    }
}

/// The extension of a file name, without the dot ("" if none; ".bashrc" has none).
pub fn extension(name: &str) -> &str {
    match name.rfind('.') {
        Some(p) if p > 0 && p + 1 < name.len() => &name[p + 1..],
        _ => "",
    }
}

/// The name without its extension (what is selected when renaming).
pub fn stem_len(name: &str, folder: bool) -> usize {
    if folder {
        return name.len();
    }
    match extension(name) {
        "" => name.len(),
        e => name.len() - e.len() - 1,
    }
}

/// Which hidden items are shown.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Visibility {
    pub hidden: bool,
    /// Hidden *and* system files.
    pub protected: bool,
}

impl Visibility {
    pub fn shows(&self, e: &Entry) -> bool {
        if e.protected() {
            return self.protected;
        }
        !e.hidden() || self.hidden
    }
}

// ---------------------------------------------------------------- sorting

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum Column {
    #[default]
    Name,
    Modified,
    Kind,
    Size,
    Created,
}

impl Column {
    pub const ALL: [Column; 5] = [Column::Name, Column::Modified, Column::Kind, Column::Size, Column::Created];

    pub fn parse(s: &str) -> Option<Column> {
        match s {
            "name" => Some(Column::Name),
            "modified" | "date" => Some(Column::Modified),
            "type" | "kind" => Some(Column::Kind),
            "size" => Some(Column::Size),
            "created" => Some(Column::Created),
            _ => None,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Column::Name => "name",
            Column::Modified => "modified",
            Column::Kind => "type",
            Column::Size => "size",
            Column::Created => "created",
        }
    }

    pub fn title(self) -> &'static str {
        match self {
            Column::Name => tr("Name"),
            Column::Modified => tr("Date modified"),
            Column::Kind => tr("Type"),
            Column::Size => tr("Size"),
            Column::Created => tr("Date created"),
        }
    }

    /// The direction a first click on the header sorts in (dates and sizes: largest first).
    pub fn default_descending(self) -> bool {
        matches!(self, Column::Modified | Column::Created | Column::Size)
    }

    /// Numbers are right-aligned.
    pub fn right_aligned(self) -> bool {
        self == Column::Size
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Sort {
    pub column: Column,
    pub descending: bool,
}

impl Sort {
    /// A click on a column header: the same column flips, a new one starts in its usual direction.
    pub fn clicked(self, column: Column) -> Sort {
        if self.column == column {
            Sort { column, descending: !self.descending }
        } else {
            Sort { column, descending: column.default_descending() }
        }
    }
}

/// Compare two entries for `sort`. Folders always come before files; ties
/// go by name, then by key, so the order is stable and total.
pub fn compare(a: &Entry, b: &Entry, sort: Sort) -> Ordering {
    let by = match sort.column {
        Column::Name => natural_cmp(&a.name, &b.name),
        Column::Modified => a.modified.cmp(&b.modified),
        Column::Created => a.created.cmp(&b.created),
        Column::Size => a.size.cmp(&b.size),
        Column::Kind => a.kind_or_ext().chars().flat_map(char::to_lowercase).cmp(b.kind_or_ext().chars().flat_map(char::to_lowercase)),
    };
    let by = if sort.descending { by.reverse() } else { by };
    b.folder.cmp(&a.folder).then(by).then_with(|| natural_cmp(&a.name, &b.name)).then_with(|| a.key.cmp(&b.key))
}

/// Put `idx` (indices into `entries`) in display order, like sorting with
/// `compare`, but with each name's `natural_key` made once: a big folder
/// sorts several times faster this way.
pub fn sort_indices(entries: &[Entry], idx: &mut [usize], sort: Sort) {
    if idx.len() < 64 {
        idx.sort_unstable_by(|&a, &b| compare(&entries[a], &entries[b], sort));
        return;
    }
    let mut keys: Vec<Vec<u8>> = vec![Vec::new(); entries.len()];
    let mut kinds: Vec<String> = Vec::new();
    if sort.column == Column::Kind {
        kinds = vec![String::new(); entries.len()];
    }
    for &i in idx.iter() {
        keys[i] = crate::desktop::natural_key(&entries[i].name);
        if let Some(k) = kinds.get_mut(i) {
            *k = entries[i].kind_or_ext().chars().flat_map(char::to_lowercase).collect();
        }
    }
    let by_name = |a: usize, b: usize| keys[a].cmp(&keys[b]).then_with(|| entries[a].name.cmp(&entries[b].name));
    idx.sort_unstable_by(|&a, &b| {
        let (x, y) = (&entries[a], &entries[b]);
        let by = match sort.column {
            Column::Name => by_name(a, b),
            Column::Modified => x.modified.cmp(&y.modified),
            Column::Created => x.created.cmp(&y.created),
            Column::Size => x.size.cmp(&y.size),
            Column::Kind => kinds[a].cmp(&kinds[b]),
        };
        let by = if sort.descending { by.reverse() } else { by };
        y.folder.cmp(&x.folder).then(by).then_with(|| by_name(a, b)).then_with(|| x.key.cmp(&y.key))
    });
}

/// The display order of `entries` (indices into it).
pub fn sorted(entries: &[Entry], sort: Sort) -> Vec<usize> {
    let mut idx: Vec<usize> = (0..entries.len()).collect();
    idx.sort_unstable_by(|&i, &j| compare(&entries[i], &entries[j], sort));
    idx
}

// ---------------------------------------------------------------- filtering

/// Case-insensitive name filter: every word must match. A word with `*` or
/// `?` is a wildcard pattern over the whole name; any other word matches
/// anywhere in it.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Filter {
    terms: Vec<Term>,
}

#[derive(Debug, Clone, PartialEq)]
enum Term {
    Contains(String),
    Pattern(Vec<char>),
}

impl Filter {
    pub fn new(query: &str) -> Filter {
        let terms = query
            .split_whitespace()
            .map(|w| {
                let w = w.to_lowercase();
                if w.contains(['*', '?']) {
                    Term::Pattern(w.chars().collect())
                } else {
                    Term::Contains(w)
                }
            })
            .collect();
        Filter { terms }
    }

    pub fn is_empty(&self) -> bool {
        self.terms.is_empty()
    }

    pub fn matches(&self, name: &str) -> bool {
        if self.terms.is_empty() {
            return true;
        }
        let low = name.to_lowercase();
        let chars: Vec<char> = low.chars().collect();
        self.terms.iter().all(|t| match t {
            Term::Contains(w) => low.contains(w.as_str()),
            Term::Pattern(p) => wildcard(p, &chars),
        })
    }
}

/// `*` matches any run, `?` one character. Linear-time with backtracking to the last star.
fn wildcard(p: &[char], s: &[char]) -> bool {
    let (mut pi, mut si) = (0, 0);
    let (mut star, mut mark) = (None, 0);
    while si < s.len() {
        if pi < p.len() && (p[pi] == '?' || p[pi] == s[si]) {
            pi += 1;
            si += 1;
        } else if pi < p.len() && p[pi] == '*' {
            star = Some(pi);
            pi += 1;
            mark = si;
        } else if let Some(st) = star {
            pi = st + 1;
            mark += 1;
            si = mark;
        } else {
            return false;
        }
    }
    p[pi..].iter().all(|&c| c == '*')
}

// ---------------------------------------------------------------- names

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum NameError {
    Empty,
    /// A character Windows does not allow in names.
    BadChar(char),
    /// CON, PRN, AUX, NUL, COM1..9, LPT1..9 (with or without an extension).
    Reserved,
    TooLong,
}

impl std::fmt::Display for NameError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            NameError::Empty => write!(f, "A name is needed."),
            NameError::BadChar(_) => write!(f, "A file name can't contain any of the following characters: \\ / : * ? \" < > |"),
            NameError::Reserved => write!(f, "That name is reserved by Windows."),
            NameError::TooLong => write!(f, "The name is too long."),
        }
    }
}

/// Check a new name and return it cleaned up the way Windows stores it
/// (leading spaces, trailing spaces and dots are dropped).
pub fn check_name(name: &str) -> Result<String, NameError> {
    let n = name.trim_start_matches(' ').trim_end_matches([' ', '.']);
    if n.is_empty() {
        return Err(NameError::Empty);
    }
    if let Some(c) = n.chars().find(|&c| matches!(c, '<' | '>' | ':' | '"' | '/' | '\\' | '|' | '?' | '*') || (c as u32) < 32) {
        return Err(NameError::BadChar(c));
    }
    let base = n.split('.').next().unwrap_or("").trim_end().to_ascii_uppercase();
    let reserved = matches!(base.as_str(), "CON" | "PRN" | "AUX" | "NUL")
        || ((base.starts_with("COM") || base.starts_with("LPT")) && base.len() == 4 && matches!(base.as_bytes()[3], b'1'..=b'9'));
    if reserved {
        return Err(NameError::Reserved);
    }
    if n.encode_utf16().count() > 255 {
        return Err(NameError::TooLong);
    }
    Ok(n.to_owned())
}

/// A name not in `taken` (case-insensitive): "New folder", "New folder (2)", ...
pub fn unique_name(base: &str, ext: &str, taken: &[&str]) -> String {
    let lower: Vec<String> = taken.iter().map(|t| t.to_lowercase()).collect();
    let make = |n: usize| {
        let stem = if n == 1 { base.to_owned() } else { format!("{base} ({n})") };
        if ext.is_empty() {
            stem
        } else {
            format!("{stem}.{ext}")
        }
    };
    (1..).map(make).find(|c| !lower.contains(&c.to_lowercase())).unwrap_or_default()
}

// ---------------------------------------------------------------- formatting

/// Digits grouped by thousands: 1234567 -> "1,234,567".
pub fn group_digits(n: u64) -> String {
    let s = n.to_string();
    let mut out = String::with_capacity(s.len() + s.len() / 3);
    for (i, c) in s.chars().enumerate() {
        if i > 0 && (s.len() - i) % 3 == 0 {
            out.push(',');
        }
        out.push(c);
    }
    out
}

/// The Size column: whole kilobytes, rounded up, as Explorer shows them ("1 KB" for 1 byte).
pub fn size_kb(bytes: u64) -> String {
    format!("{} KB", group_digits(bytes.div_ceil(1024)))
}

/// A short size with three significant digits, truncated like Windows
/// ("532 bytes", "1.17 MB", "12.3 GB").
pub fn size_short(bytes: u64) -> String {
    if bytes < 1024 {
        return crate::i18n::tr_fmt("{n} bytes", &[("n", &bytes)]);
    }
    let units = ["KB", "MB", "GB", "TB", "PB", "EB"];
    let mut v = bytes as f64 / 1024.0;
    let mut u = 0;
    while v >= 1000.0 && u + 1 < units.len() {
        v /= 1024.0;
        u += 1;
    }
    let trunc = |v: f64, d: i32| (v * 10f64.powi(d)).floor() / 10f64.powi(d);
    let s = if v < 10.0 {
        format!("{:.2}", trunc(v, 2))
    } else if v < 100.0 {
        format!("{:.1}", trunc(v, 1))
    } else {
        format!("{:.0}", trunc(v, 0))
    };
    format!("{s} {}", units[u])
}

/// A calendar date and time.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct DateTime {
    pub year: i64,
    pub month: u32,
    pub day: u32,
    pub hour: u32,
    pub minute: u32,
    pub second: u32,
}

/// FILETIME ticks between 1601-01-01 and 1970-01-01.
pub const UNIX_EPOCH_TICKS: u64 = 116_444_736_000_000_000;

/// A FILETIME in local time, given the offset from UTC in minutes.
pub fn civil(filetime: u64, utc_offset_min: i64) -> DateTime {
    let secs = (filetime as i128 - UNIX_EPOCH_TICKS as i128) / 10_000_000 + utc_offset_min as i128 * 60;
    let days = secs.div_euclid(86_400) as i64;
    let rem = secs.rem_euclid(86_400) as u32;
    // Howard Hinnant's civil_from_days.
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let month = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    let year = yoe + era * 400 + i64::from(month <= 2);
    DateTime { year, month, day, hour: rem / 3600, minute: rem % 3600 / 60, second: rem % 60 }
}

static DATETIME_FORMAT: std::sync::OnceLock<fn(DateTime) -> String> = std::sync::OnceLock::new();

/// Format dates and times the platform's way (Windows' regional format)
/// from now on, everywhere [`format_datetime`] is used.
pub fn set_datetime_format(f: fn(DateTime) -> String) {
    let _ = DATETIME_FORMAT.set(f);
}

/// A date and time in the platform's regional format, once one is set;
/// until then "2026-12-17 14:05".
pub fn format_datetime(d: DateTime) -> String {
    match DATETIME_FORMAT.get() {
        Some(f) => f(d),
        None => iso_datetime(d),
    }
}

/// "2026-12-17 14:05".
pub fn iso_datetime(d: DateTime) -> String {
    format!("{:04}-{:02}-{:02} {:02}:{:02}", d.year, d.month, d.day, d.hour, d.minute)
}

/// The status bar: "12 items" on the left, "3 items selected  4.5 MB" next to it.
pub fn status_text(shown: usize, selected: usize, selected_bytes: Option<u64>) -> (String, String) {
    let items = |n: usize| if n == 1 { tr("1 item").to_owned() } else { tr_fmt("{n} items", &[("n", &group_digits(n as u64))]) };
    let left = items(shown);
    let right = match (selected, selected_bytes) {
        (0, _) => String::new(),
        (n, Some(b)) => format!("{}  {}", tr_fmt("{items} selected", &[("items", &items(n))]), size_short(b)),
        (n, None) => tr_fmt("{items} selected", &[("items", &items(n))]),
    };
    (left, right)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn kinds_by_extension() {
        let file = |n: &str| Entry { name: n.into(), file_name: n.into(), ..Default::default() };
        let dir = Entry { name: "Projects".into(), folder: true, ..Default::default() };
        assert_eq!(Kind::of(&dir), Some(Kind::Folders));
        assert_eq!(Kind::of(&file("Hero shot.PNG")), Some(Kind::Images));
        assert_eq!(Kind::of(&file("Launch film.mp4")), Some(Kind::Videos));
        assert_eq!(Kind::of(&file("Tokens.json")), Some(Kind::Documents));
        assert_eq!(Kind::of(&file("song.flac")), Some(Kind::Music));
        assert_eq!(Kind::of(&file("setup.exe")), None);
        assert!(Kind::All.shows(&file("setup.exe")) && Kind::All.shows(&dir));
        assert!(Kind::Folders.shows(&dir) && !Kind::Folders.shows(&file("a.png")));
        assert!(Kind::Images.shows(&file("a.png")) && !Kind::Images.shows(&dir));
    }

    fn e(name: &str, folder: bool, size: u64, modified: u64) -> Entry {
        Entry { name: name.into(), file_name: name.into(), key: format!(r"C:\t\{name}"), folder, size, modified, ..Default::default() }
    }

    #[test]
    fn sort_indices_matches_compare() {
        let mut v = Vec::new();
        for i in 0..300u64 {
            let name = match i % 5 {
                0 => format!("file-{:05}.txt", 300 - i),
                1 => format!("File {}", i * 7 % 13),
                2 => format!("Ä{}", i % 4),
                3 => format!("a{:03}b", i % 9),
                _ => format!("x{}", i % 2),
            };
            let mut x = e(&name, i % 7 == 0, i * 31 % 17, i * 13 % 11);
            x.key = format!(r"C:\t\{i}");
            v.push(x);
        }
        for column in [Column::Name, Column::Modified, Column::Kind, Column::Size, Column::Created] {
            for descending in [false, true] {
                let sort = Sort { column, descending };
                let mut idx: Vec<usize> = (0..v.len()).filter(|i| i % 3 != 1).collect();
                sort_indices(&v, &mut idx, sort);
                let mut want: Vec<usize> = (0..v.len()).filter(|i| i % 3 != 1).collect();
                want.sort_by(|&a, &b| compare(&v[a], &v[b], sort));
                assert_eq!(idx, want, "{sort:?}");
            }
        }
    }

    #[test]
    fn extensions() {
        assert_eq!(extension("a.txt"), "txt");
        assert_eq!(extension("a.tar.gz"), "gz");
        assert_eq!(extension(".bashrc"), "");
        assert_eq!(extension("README"), "");
        assert_eq!(extension("trailing."), "");
        assert_eq!(stem_len("report.final.docx", false), "report.final".len());
        assert_eq!(stem_len("my.folder", true), "my.folder".len());
        assert_eq!(e("A.TXT", false, 0, 0).ext(), "txt");
        assert_eq!(e("x.zip", false, 0, 0).kind_or_ext(), "ZIP File");
        assert_eq!(e("dir.d", true, 0, 0).kind_or_ext(), "File folder");
    }

    #[test]
    fn visibility() {
        let mut h = e("h", false, 0, 0);
        h.attrs = attr::HIDDEN;
        let mut p = e("p", false, 0, 0);
        p.attrs = attr::HIDDEN | attr::SYSTEM;
        let plain = e("n", false, 0, 0);
        let none = Visibility::default();
        assert!(none.shows(&plain) && !none.shows(&h) && !none.shows(&p));
        let hidden = Visibility { hidden: true, protected: false };
        assert!(hidden.shows(&h) && !hidden.shows(&p));
        assert!(Visibility { hidden: true, protected: true }.shows(&p));
    }

    #[test]
    fn sorting_keeps_folders_first() {
        let items = vec![
            e("file 10.txt", false, 5, 30),
            e("Zeta", true, 0, 10),
            e("file 2.txt", false, 500, 20),
            e("alpha", true, 0, 40),
            e("File 1.txt", false, 50, 10),
        ];
        let names = |order: Vec<usize>| order.into_iter().map(|i| items[i].name.as_str()).collect::<Vec<_>>();
        assert_eq!(names(sorted(&items, Sort::default())), ["alpha", "Zeta", "File 1.txt", "file 2.txt", "file 10.txt"]);
        let desc = Sort { column: Column::Name, descending: true };
        assert_eq!(names(sorted(&items, desc)), ["Zeta", "alpha", "file 10.txt", "file 2.txt", "File 1.txt"]);
        let size = Sort::default().clicked(Column::Size);
        assert!(size.descending);
        assert_eq!(names(sorted(&items, size)), ["alpha", "Zeta", "file 2.txt", "File 1.txt", "file 10.txt"]);
        assert!(!size.clicked(Column::Size).descending);
        let newest = Sort { column: Column::Modified, descending: true };
        assert_eq!(names(sorted(&items, newest)), ["alpha", "Zeta", "file 10.txt", "file 2.txt", "File 1.txt"]);
    }

    #[test]
    fn sorting_by_type_uses_the_extension_until_the_kind_is_known() {
        let items = vec![e("b.txt", false, 0, 0), e("a.zip", false, 0, 0), e("c.doc", false, 0, 0)];
        let order = sorted(&items, Sort { column: Column::Kind, descending: false });
        assert_eq!(order, [2, 0, 1]);
    }

    #[test]
    fn filters() {
        let f = Filter::new("REP");
        assert!(f.matches("Quarterly report.docx") && !f.matches("notes.txt"));
        let f = Filter::new("*.txt");
        assert!(f.matches("a.TXT") && !f.matches("a.txt.bak"));
        let f = Filter::new("q?arter* 2026");
        assert!(f.matches("Quarterly 2026.xlsx") && !f.matches("Quarterly 2025.xlsx"));
        assert!(Filter::new("  ").is_empty() && Filter::new("").matches("anything"));
        assert!(wildcard(&['*'], &[]));
        assert!(!wildcard(&['?'], &[]));
        assert!(wildcard(&"a*b*c".chars().collect::<Vec<_>>(), &"axxbyyc".chars().collect::<Vec<_>>()));
        assert!(!wildcard(&"a*b*c".chars().collect::<Vec<_>>(), &"axxbyy".chars().collect::<Vec<_>>()));
    }

    #[test]
    fn names() {
        assert_eq!(check_name("  report. . "), Ok("report".into()));
        assert_eq!(check_name("..."), Err(NameError::Empty));
        assert_eq!(check_name("a:b"), Err(NameError::BadChar(':')));
        assert_eq!(check_name("tab\there"), Err(NameError::BadChar('\t')));
        assert_eq!(check_name("con"), Err(NameError::Reserved));
        assert_eq!(check_name("Com3.txt"), Err(NameError::Reserved));
        assert_eq!(check_name("COM0"), Ok("COM0".into()));
        assert_eq!(check_name("console"), Ok("console".into()));
        assert_eq!(check_name(&"x".repeat(256)), Err(NameError::TooLong));
        assert_eq!(unique_name("New folder", "", &["new folder", "New folder (2)"]), "New folder (3)");
        assert_eq!(unique_name("New Text Document", "txt", &[]), "New Text Document.txt");
    }

    #[test]
    fn sizes() {
        assert_eq!(group_digits(0), "0");
        assert_eq!(group_digits(1234567), "1,234,567");
        assert_eq!(size_kb(0), "0 KB");
        assert_eq!(size_kb(1), "1 KB");
        assert_eq!(size_kb(1025), "2 KB");
        assert_eq!(size_kb(1_234_567_890), "1,205,633 KB");
        assert_eq!(size_short(532), "532 bytes");
        assert_eq!(size_short(1024), "1.00 KB");
        assert_eq!(size_short(1_229_000), "1.17 MB");
        assert_eq!(size_short(12_900_000), "12.3 MB");
        assert_eq!(size_short(1023 * 1024), "0.99 MB");
        assert_eq!(size_short(5 * 1024u64.pow(4)), "5.00 TB");
    }

    #[test]
    fn dates() {
        assert_eq!(civil(UNIX_EPOCH_TICKS, 0), DateTime { year: 1970, month: 1, day: 1, ..Default::default() });
        // 2024-02-29 23:30:15 UTC, shown at UTC+1.
        let t = UNIX_EPOCH_TICKS + 1_709_249_415 * 10_000_000;
        let d = civil(t, 60);
        assert_eq!((d.year, d.month, d.day, d.hour, d.minute, d.second), (2024, 3, 1, 0, 30, 15));
        assert_eq!(iso_datetime(civil(t, -300)), "2024-02-29 18:30");
        assert_eq!(civil(0, 0).year, 1601);
    }

    #[test]
    fn status() {
        assert_eq!(status_text(1, 0, None), ("1 item".into(), String::new()));
        assert_eq!(status_text(12_345, 2, Some(3 * 1024 * 1024)), ("12,345 items".into(), "2 items selected  3.00 MB".into()));
        assert_eq!(status_text(4, 1, None).1, "1 item selected");
    }
}
