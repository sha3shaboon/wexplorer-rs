//! What Windows reports about names, read from the bytes it hands back.
//!
//! - `USN_RECORD_V2`, from listing a volume's file table
//!   (`FSCTL_ENUM_USN_DATA`) and from reading its change journal
//!   (`FSCTL_READ_USN_JOURNAL`).
//! - `FILE_NOTIFY_INFORMATION`, from `ReadDirectoryChangesW`.

/// Journal reasons that matter here.
pub mod reason {
    pub const FILE_CREATE: u32 = 0x100;
    pub const FILE_DELETE: u32 = 0x200;
    pub const RENAME_OLD_NAME: u32 = 0x1000;
    pub const RENAME_NEW_NAME: u32 = 0x2000;
}

pub const FILE_ATTRIBUTE_DIRECTORY: u32 = 0x10;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UsnRecord {
    pub frn: u64,
    pub parent: u64,
    pub usn: i64,
    pub reason: u32,
    pub attrs: u32,
    pub name: String,
}

impl UsnRecord {
    pub fn dir(&self) -> bool {
        self.attrs & FILE_ATTRIBUTE_DIRECTORY != 0
    }
}

/// What a journal record means for the index.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Change {
    Upsert { frn: u64, parent: u64, name: String, dir: bool },
    Remove { frn: u64 },
    Nothing,
}

/// Deleted: gone. The old half of a rename: the new half follows. Anything
/// else: the file is there with this name in this folder (the index ignores
/// it when it already knows that).
pub fn change_of(r: &UsnRecord) -> Change {
    if r.reason & reason::FILE_DELETE != 0 {
        Change::Remove { frn: r.frn }
    } else if r.reason & reason::RENAME_OLD_NAME != 0 && r.reason & reason::RENAME_NEW_NAME == 0 {
        Change::Nothing
    } else {
        Change::Upsert { frn: r.frn, parent: r.parent, name: r.name.clone(), dir: r.dir() }
    }
}

fn u16_at(b: &[u8], at: usize) -> Option<u16> {
    Some(u16::from_le_bytes(b.get(at..at + 2)?.try_into().ok()?))
}

fn u32_at(b: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_le_bytes(b.get(at..at + 4)?.try_into().ok()?))
}

fn u64_at(b: &[u8], at: usize) -> Option<u64> {
    Some(u64::from_le_bytes(b.get(at..at + 8)?.try_into().ok()?))
}

fn utf16(b: &[u8]) -> String {
    let units: Vec<u16> = b.chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).collect();
    String::from_utf16_lossy(&units)
}

/// The `USN_RECORD_V2`s in `buf`: what follows the 8-byte header both calls
/// put first. Records of other versions are skipped; a broken one ends the list.
pub fn parse_usn(buf: &[u8]) -> Vec<UsnRecord> {
    let mut out = Vec::new();
    let mut at = 0;
    while at + 60 <= buf.len() {
        let Some(len) = u32_at(buf, at).map(|l| l as usize) else { break };
        if len < 60 || at + len > buf.len() {
            break;
        }
        let r = &buf[at..at + len];
        if u16_at(r, 4) == Some(2) {
            let name_len = u16_at(r, 56).unwrap_or(0) as usize;
            let name_off = u16_at(r, 58).unwrap_or(0) as usize;
            if let Some(name) = r.get(name_off..name_off + name_len) {
                out.push(UsnRecord {
                    frn: u64_at(r, 8).unwrap_or(0),
                    parent: u64_at(r, 16).unwrap_or(0),
                    usn: u64_at(r, 24).unwrap_or(0) as i64,
                    reason: u32_at(r, 40).unwrap_or(0),
                    attrs: u32_at(r, 52).unwrap_or(0),
                    name: utf16(name),
                });
            }
        }
        at += len;
    }
    out
}

/// `ReadDirectoryChangesW` actions.
pub mod action {
    pub const ADDED: u32 = 1;
    pub const REMOVED: u32 = 2;
    pub const MODIFIED: u32 = 3;
    pub const RENAMED_OLD: u32 = 4;
    pub const RENAMED_NEW: u32 = 5;
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Notify {
    pub action: u32,
    /// Relative to the watched folder.
    pub name: String,
}

/// The `FILE_NOTIFY_INFORMATION`s in `buf`.
pub fn parse_notify(buf: &[u8]) -> Vec<Notify> {
    let mut out = Vec::new();
    let mut at = 0;
    while let (Some(next), Some(action), Some(len)) = (u32_at(buf, at), u32_at(buf, at + 4), u32_at(buf, at + 8)) {
        let Some(name) = buf.get(at + 12..at + 12 + len as usize) else { break };
        out.push(Notify { action, name: utf16(name) });
        if next == 0 {
            break;
        }
        at += next as usize;
    }
    out
}

/// The bytes of a `USN_RECORD_V2`, as Windows would lay them out.
pub fn usn_bytes(r: &UsnRecord) -> Vec<u8> {
    let name: Vec<u8> = r.name.encode_utf16().flat_map(|u| u.to_le_bytes()).collect();
    let len = (60 + name.len()).div_ceil(8) * 8;
    let mut b = vec![0u8; len];
    b[0..4].copy_from_slice(&(len as u32).to_le_bytes());
    b[4..6].copy_from_slice(&2u16.to_le_bytes());
    b[8..16].copy_from_slice(&r.frn.to_le_bytes());
    b[16..24].copy_from_slice(&r.parent.to_le_bytes());
    b[24..32].copy_from_slice(&r.usn.to_le_bytes());
    b[40..44].copy_from_slice(&r.reason.to_le_bytes());
    b[52..56].copy_from_slice(&r.attrs.to_le_bytes());
    b[56..58].copy_from_slice(&(name.len() as u16).to_le_bytes());
    b[58..60].copy_from_slice(&60u16.to_le_bytes());
    b[60..60 + name.len()].copy_from_slice(&name);
    b
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rec(frn: u64, parent: u64, reason: u32, attrs: u32, name: &str) -> UsnRecord {
        UsnRecord { frn, parent, usn: 77, reason, attrs, name: name.into() }
    }

    #[test]
    fn usn_records_round_trip() {
        let a = rec(0x0005_0000_0000_0123, 0x0005_0000_0000_0005, reason::FILE_CREATE, 0x20, "Résumé.docx");
        let b = rec(9, 5, reason::RENAME_NEW_NAME, FILE_ATTRIBUTE_DIRECTORY, "New folder");
        let mut buf = usn_bytes(&a);
        // A version 3 record (128-bit references) in between is skipped.
        let mut v3 = usn_bytes(&b);
        v3[4] = 3;
        buf.extend(v3);
        buf.extend(usn_bytes(&b));
        // A cut-off record at the end is ignored.
        buf.extend(&usn_bytes(&a)[..30]);
        let got = parse_usn(&buf);
        assert_eq!(got, vec![a.clone(), b.clone()]);
        assert!(got[1].dir());
        assert!(parse_usn(&[0u8; 10]).is_empty());
        // A zero length ends the list instead of looping.
        assert!(parse_usn(&[0u8; 100]).is_empty());
    }

    #[test]
    fn changes() {
        let up = |r: u32| change_of(&rec(1, 2, r, 0, "x"));
        assert_eq!(up(reason::FILE_CREATE), Change::Upsert { frn: 1, parent: 2, name: "x".into(), dir: false });
        assert_eq!(up(reason::FILE_CREATE | reason::FILE_DELETE), Change::Remove { frn: 1 });
        assert_eq!(up(reason::RENAME_OLD_NAME), Change::Nothing);
        assert!(matches!(up(reason::RENAME_NEW_NAME), Change::Upsert { .. }));
        assert!(matches!(up(0x1), Change::Upsert { .. }));
    }

    #[test]
    fn notifications() {
        let mut buf = Vec::new();
        let entries = [(action::ADDED, r"a\b.txt"), (action::RENAMED_OLD, "x"), (action::RENAMED_NEW, "ÿ")];
        for (i, (act, name)) in entries.iter().enumerate() {
            let n: Vec<u8> = name.encode_utf16().flat_map(|u| u.to_le_bytes()).collect();
            let len = (12 + n.len()).div_ceil(4) * 4;
            let next = if i + 1 == entries.len() { 0 } else { len as u32 };
            let mut e = vec![0u8; len];
            e[0..4].copy_from_slice(&next.to_le_bytes());
            e[4..8].copy_from_slice(&act.to_le_bytes());
            e[8..12].copy_from_slice(&(n.len() as u32).to_le_bytes());
            e[12..12 + n.len()].copy_from_slice(&n);
            buf.extend(e);
        }
        let got = parse_notify(&buf);
        assert_eq!(got.len(), 3);
        assert_eq!(got[0], Notify { action: action::ADDED, name: r"a\b.txt".into() });
        assert_eq!(got[2].name, "ÿ");
        assert!(parse_notify(&[1, 2]).is_empty());
    }
}
