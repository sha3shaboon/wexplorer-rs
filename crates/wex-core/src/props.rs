//! The Properties sheet's model: what it says about one item or a
//! selection, as rows of label and value. The platform fills an [`Info`]
//! (the size of a folder comes in while it is counted) and paints
//! [`rows`]; "More" opens Windows' own dialog with its other tabs.

use crate::files::entry::{attr, civil, format_datetime, group_digits, size_short};

/// What a size count has found so far.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Tally {
    pub bytes: u64,
    pub files: u64,
    pub folders: u64,
    /// Folders it could not open.
    pub denied: u64,
    pub done: bool,
}

impl Tally {
    pub fn add(&mut self, other: &Tally) {
        self.bytes += other.bytes;
        self.files += other.files;
        self.folders += other.folders;
        self.denied += other.denied;
    }
}

/// A drive's file system and how full it is.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Drive {
    pub label: String,
    pub file_system: String,
    pub total: u64,
    pub free: u64,
}

impl Drive {
    pub fn used(&self) -> u64 {
        self.total.saturating_sub(self.free)
    }

    /// How full, 0..=1.
    pub fn fraction(&self) -> f32 {
        if self.total == 0 {
            0.0
        } else {
            (self.used() as f64 / self.total as f64) as f32
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub enum Hashes {
    /// Not worked out unless asked (a big file takes a while).
    #[default]
    NotAsked,
    /// Thousandths done.
    Working(u32),
    Done {
        sha256: String,
        crc32: String,
    },
    Failed(String),
}

/// Whether the user can change the item.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Access {
    Change,
    ReadOnly,
    /// Not even listed or read.
    None,
}

/// Everything the sheet shows; filled in as it is learned.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Info {
    /// The name, or "3 items".
    pub title: String,
    /// "Text Document", "File folder", "All of type Text Document", "Several types".
    pub kind: String,
    /// The folder it is in.
    pub location: String,
    pub count: usize,
    /// Of the files themselves, and below folders.
    pub size: Tally,
    /// Whether a folder (or several items) is being counted.
    pub counting: bool,
    pub created: u64,
    pub modified: u64,
    pub accessed: u64,
    pub opens_with: Option<String>,
    /// Of the one item (with more, only those all have).
    pub attrs: u32,
    pub drive: Option<Drive>,
    pub owner: Option<String>,
    pub access: Option<Access>,
    pub hashes: Hashes,
    /// A file (hashes can be worked out).
    pub file: bool,
    /// A link's target.
    pub target: Option<String>,
}

/// One line of the sheet.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Row {
    pub label: &'static str,
    pub value: String,
    /// Shown in the monospaced face (hashes) and can be copied.
    pub mono: bool,
}

fn row(label: &'static str, value: impl Into<String>) -> Row {
    Row { label, value: value.into(), mono: false }
}

/// "1.17 MB (1,234,567 bytes)"; small sizes once ("532 bytes").
pub fn size_line(bytes: u64) -> String {
    if bytes < 1024 {
        return if bytes == 1 { "1 byte".into() } else { format!("{bytes} bytes") };
    }
    format!("{} ({} bytes)", size_short(bytes), group_digits(bytes))
}

fn plural(n: u64, one: &str, many: &str) -> String {
    format!("{} {}", group_digits(n), if n == 1 { one } else { many })
}

/// "3,210 files, 45 folders".
pub fn contents_line(t: &Tally) -> String {
    let mut s = format!("{}, {}", plural(t.files, "file", "files"), plural(t.folders, "folder", "folders"));
    if t.denied > 0 {
        s.push_str(&format!(" ({} not readable)", plural(t.denied, "folder", "folders")));
    }
    s
}

/// The type line for several items: one type, or several.
pub fn kinds_line(kinds: &[&str]) -> String {
    match kinds.split_first() {
        None => String::new(),
        Some((first, rest)) if rest.iter().all(|k| k == first) => {
            if kinds.len() == 1 {
                first.to_string()
            } else {
                format!("All of type {first}")
            }
        }
        _ => "Several types".into(),
    }
}

/// Attribute names, as the sheet's chips show them.
pub const ATTRS: [(u32, &str); 2] = [(attr::READONLY, "Read-only"), (attr::HIDDEN, "Hidden")];

/// Lowercase hex.
pub fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

fn when(ft: u64, offset_min: i64) -> Option<String> {
    (ft != 0).then(|| format_datetime(civil(ft, offset_min)))
}

/// The sheet's rows, in order.
pub fn rows(i: &Info, offset_min: i64) -> Vec<Row> {
    let mut out = vec![row("Type", i.kind.clone())];
    if let Some(t) = &i.target {
        out.push(row("Target", t.clone()));
    }
    if !i.location.is_empty() {
        out.push(row("Location", i.location.clone()));
    }
    if let Some(d) = &i.drive {
        if !d.file_system.is_empty() {
            out.push(row("File system", d.file_system.clone()));
        }
        out.push(row("Used", size_line(d.used())));
        out.push(row("Free", size_line(d.free)));
        out.push(row("Capacity", size_line(d.total)));
    } else {
        let counting = if i.counting { " …" } else { "" };
        out.push(row("Size", format!("{}{counting}", size_line(i.size.bytes))));
        if i.size.folders > 0 || i.size.denied > 0 || i.count > 1 || i.counting {
            out.push(row("Contains", format!("{}{counting}", contents_line(&i.size))));
        }
    }
    if let Some(app) = &i.opens_with {
        out.push(row("Opens with", app.clone()));
    }
    for (label, ft) in [("Created", i.created), ("Modified", i.modified), ("Accessed", i.accessed)] {
        if let Some(t) = when(ft, offset_min) {
            out.push(row(label, t));
        }
    }
    if let Some(o) = &i.owner {
        out.push(row("Owner", o.clone()));
    }
    if let Some(a) = i.access {
        out.push(row(
            "Your access",
            match a {
                Access::Change => "You can open and change it",
                Access::ReadOnly => "You can open it, not change it",
                Access::None => "You can't open it",
            },
        ));
    }
    match &i.hashes {
        Hashes::NotAsked => {}
        Hashes::Working(p) => out.push(row("SHA-256", format!("Working it out… {}%", p / 10))),
        Hashes::Done { sha256, crc32 } => {
            out.push(Row { label: "SHA-256", value: sha256.clone(), mono: true });
            out.push(Row { label: "CRC-32", value: crc32.clone(), mono: true });
        }
        Hashes::Failed(e) => out.push(row("SHA-256", format!("Can't read it: {e}"))),
    }
    out
}

/// The folder part of a path ("C:\a" for "C:\a\b.txt"; "" for a drive root).
pub fn location_of(path: &str) -> String {
    let t = path.trim_end_matches('\\');
    match t.rfind('\\') {
        Some(i) if i > 0 => {
            let head = &t[..i];
            // "C:" alone reads as the drive's root.
            if head.len() == 2 && head.ends_with(':') {
                format!("{head}\\")
            } else {
                head.to_owned()
            }
        }
        _ => String::new(),
    }
}

/// Whether `path` is a drive root ("C:\", "D:").
pub fn is_drive_root(path: &str) -> bool {
    let b = path.trim_end_matches('\\').as_bytes();
    b.len() == 2 && b[0].is_ascii_alphabetic() && b[1] == b':'
}

/// The name shown for `path`: its last part, or the drive ("C:\").
pub fn name_of(path: &str) -> String {
    if is_drive_root(path) {
        return format!("{}\\", path.trim_end_matches('\\'));
    }
    path.trim_end_matches('\\').rsplit('\\').next().unwrap_or(path).to_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sizes_read_like_windows() {
        assert_eq!(size_line(0), "0 bytes");
        assert_eq!(size_line(1), "1 byte");
        assert_eq!(size_line(532), "532 bytes");
        assert_eq!(size_line(1_234_567), "1.17 MB (1,234,567 bytes)");
    }

    #[test]
    fn contents_and_kinds() {
        let t = Tally { bytes: 0, files: 3210, folders: 1, denied: 0, done: true };
        assert_eq!(contents_line(&t), "3,210 files, 1 folder");
        let t = Tally { files: 1, folders: 2, denied: 1, ..t };
        assert_eq!(contents_line(&t), "1 file, 2 folders (1 folder not readable)");
        assert_eq!(kinds_line(&["Text Document"]), "Text Document");
        assert_eq!(kinds_line(&["Text Document", "Text Document"]), "All of type Text Document");
        assert_eq!(kinds_line(&["Text Document", "File folder"]), "Several types");
        assert_eq!(kinds_line(&[]), "");
    }

    #[test]
    fn paths() {
        assert_eq!(location_of(r"C:\a\b.txt"), r"C:\a");
        assert_eq!(location_of(r"C:\b.txt"), r"C:\");
        assert_eq!(location_of(r"C:\"), "");
        assert!(is_drive_root(r"D:\") && is_drive_root("D:") && !is_drive_root(r"D:\x"));
        assert_eq!(name_of(r"C:\a\b.txt"), "b.txt");
        assert_eq!(name_of(r"C:\a\"), "a");
        assert_eq!(name_of("c:"), r"c:\");
        assert_eq!(hex(&[0, 0xab, 0x10]), "00ab10");
    }

    #[test]
    fn rows_follow_what_is_known() {
        let mut i = Info { kind: "File folder".into(), location: r"C:\x".into(), counting: true, ..Default::default() };
        i.size = Tally { bytes: 2048, files: 2, folders: 1, ..Default::default() };
        let r = rows(&i, 0);
        let labels: Vec<&str> = r.iter().map(|r| r.label).collect();
        assert_eq!(labels, ["Type", "Location", "Size", "Contains"]);
        assert!(r[2].value.ends_with('…'));
        i.counting = false;
        i.modified = crate::files::entry::UNIX_EPOCH_TICKS;
        i.access = Some(Access::ReadOnly);
        i.hashes = Hashes::Done { sha256: "ab".into(), crc32: "cd".into() };
        let r = rows(&i, 0);
        assert_eq!(r.iter().find(|r| r.label == "Modified").map(|r| r.value.as_str()), Some("1970-01-01 00:00"));
        assert!(r.iter().any(|r| r.label == "SHA-256" && r.mono));
        assert!(!r[2].value.ends_with('…'));
        let d =
            Info { drive: Some(Drive { label: "OS".into(), file_system: "NTFS".into(), total: 1000, free: 250 }), ..Default::default() };
        let r = rows(&d, 0);
        assert!(r.iter().any(|r| r.label == "Used" && r.value == "750 bytes"));
        assert!((d.drive.as_ref().unwrap().fraction() - 0.75).abs() < 1e-6);
    }
}
