//! Jump lists: the recent files, pinned items and tasks an app lists for
//! its taskbar button's right-click menu.
//!
//! Apps write them with `ICustomDestinationList`, and Windows keeps them in
//! `%APPDATA%\Microsoft\Windows\Recent\CustomDestinations\<hash>.customDestinations-ms`,
//! named after a CRC-64 of the app's AppUserModelID; recent and frequent
//! files sit beside them in `AutomaticDestinations`, read through
//! `IApplicationDocumentLists`. This is the platform-free part: the hash,
//! the file's layout (categories of serialized shell links, described in
//! MS-SHLLINK), and which sections the menu shows.

use std::ops::Range;

/// The file-name hash of an app id: CRC-64 (reflected polynomial
/// 0x92C64265D32139A4, starting from all ones) over the upper-cased id as
/// UTF-16LE, as 16 lower-case hex digits.
pub fn app_id_hash(id: &str) -> String {
    const POLY: u64 = 0x92C6_4265_D321_39A4;
    let mut table = [0u64; 256];
    for (i, slot) in table.iter_mut().enumerate() {
        let mut c = i as u64;
        for _ in 0..8 {
            c = if c & 1 != 0 { (c >> 1) ^ POLY } else { c >> 1 };
        }
        *slot = c;
    }
    let mut crc = u64::MAX;
    for unit in id.to_uppercase().encode_utf16() {
        for b in unit.to_le_bytes() {
            crc = table[((crc ^ b as u64) & 0xFF) as usize] ^ (crc >> 8);
        }
    }
    format!("{crc:016x}")
}

/// The ids Windows may have given an app with no AppUserModelID of its
/// own: its path with the deepest known folder it is in written as that
/// folder's id (`{1AC14E77-…}\notepad.exe`), then the bare path. `folders`
/// pairs each known folder's id, braces included, with its path.
pub fn implicit_ids(exe: &str, folders: &[(&str, &str)]) -> Vec<String> {
    let exe = exe.replace('/', "\\");
    let lower = exe.to_lowercase();
    let mut hits: Vec<(usize, String)> = folders
        .iter()
        .filter(|(_, path)| !path.is_empty())
        .filter_map(|(guid, path)| {
            let p = path.trim_end_matches('\\').to_lowercase();
            let rest = lower.strip_prefix(&p)?.strip_prefix('\\')?;
            Some((p.len(), format!("{guid}\\{}", &exe[exe.len() - rest.len()..])))
        })
        .collect();
    hits.sort_by_key(|h| std::cmp::Reverse(h.0));
    let mut out: Vec<String> = hits.into_iter().map(|(_, id)| id).collect();
    out.push(exe);
    out.dedup();
    out
}

/// The well-known lists an app can place among its own.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Known {
    Frequent,
    Recent,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Section {
    /// An app's own category; the name may be an `@dll,-id` resource.
    Custom(String),
    Known(Known),
    Tasks,
}

/// One serialized object: the class that reads it and where its bytes are.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Entry {
    pub clsid: [u8; 16],
    pub bytes: Range<usize>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Category {
    pub section: Section,
    pub entries: Vec<Entry>,
}

/// CLSID_ShellLink {00021401-0000-0000-C000-000000000046} as stored.
pub const SHELL_LINK: [u8; 16] = [0x01, 0x14, 0x02, 0x00, 0x00, 0x00, 0x00, 0x00, 0xC0, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x46];
const FOOTER: u32 = 0xBABF_FBAB;

struct Reader<'a> {
    data: &'a [u8],
    at: usize,
}

impl Reader<'_> {
    fn u16(&mut self) -> Option<u16> {
        let b = self.data.get(self.at..self.at + 2)?;
        self.at += 2;
        Some(u16::from_le_bytes([b[0], b[1]]))
    }
    fn u32(&mut self) -> Option<u32> {
        let b = self.data.get(self.at..self.at + 4)?;
        self.at += 4;
        Some(u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
    }
    fn peek_u32(&self) -> Option<u32> {
        let b = self.data.get(self.at..self.at + 4)?;
        Some(u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
    }
    fn take(&mut self, n: usize) -> Option<&[u8]> {
        let b = self.data.get(self.at..self.at.checked_add(n)?)?;
        self.at += n;
        Some(b)
    }
}

/// How many bytes the shell link at the start of `data` takes (MS-SHLLINK:
/// header, ID list, link info, strings, extra data blocks).
pub fn link_len(data: &[u8]) -> Option<usize> {
    let mut r = Reader { data, at: 0 };
    if r.u32()? != 0x4C {
        return None;
    }
    r.take(16)?; // LinkCLSID
    let flags = r.u32()?;
    r.take(0x4C - 24)?;
    if flags & 0x1 != 0 {
        let n = r.u16()? as usize;
        r.take(n)?;
    }
    if flags & 0x2 != 0 {
        let n = r.peek_u32()? as usize;
        r.take(n.max(4))?;
    }
    let unicode = flags & 0x80 != 0;
    for bit in [0x4, 0x8, 0x10, 0x20, 0x40] {
        if flags & bit != 0 {
            let n = r.u16()? as usize;
            r.take(if unicode { n * 2 } else { n })?;
        }
    }
    loop {
        let size = r.u32()? as usize;
        if size < 4 {
            break;
        }
        r.take(size - 4)?;
    }
    Some(r.at)
}

/// The categories of a `.customDestinations-ms` file, in order. Parsing
/// stops, keeping what came before, at anything it cannot read.
pub fn parse_custom(data: &[u8]) -> Vec<Category> {
    let mut r = Reader { data, at: 0 };
    let mut out = Vec::new();
    let Some(_version) = r.u32() else { return out };
    let Some(count) = r.u32() else { return out };
    let Some(_) = r.u32() else { return out };
    for _ in 0..count.min(64) {
        let Some(kind) = r.u32() else { break };
        let section = match kind {
            0 => {
                let Some(n) = r.u16() else { break };
                let Some(b) = r.take(n as usize * 2) else { break };
                let units: Vec<u16> = b.chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).collect();
                Section::Custom(String::from_utf16_lossy(&units))
            }
            1 => match r.u32() {
                Some(1) => Section::Known(Known::Frequent),
                Some(2) => Section::Known(Known::Recent),
                _ => break,
            },
            2 => Section::Tasks,
            _ => break,
        };
        let mut entries = Vec::new();
        let mut whole = true;
        if kind != 1 {
            let Some(n) = r.u32() else { break };
            for _ in 0..n.min(256) {
                let Some(clsid) = r.take(16).map(|b| <[u8; 16]>::try_from(b).unwrap_or_default()) else {
                    whole = false;
                    break;
                };
                let len = if clsid == SHELL_LINK { link_len(&data[r.at..]) } else { None };
                let Some(len) = len else {
                    whole = false;
                    break;
                };
                entries.push(Entry { clsid, bytes: r.at..r.at + len });
                r.at += len;
            }
        }
        out.push(Category { section, entries });
        if !whole {
            break;
        }
        if r.peek_u32() == Some(FOOTER) {
            r.at += 4;
        }
    }
    out
}

/// The sections a button's menu shows, in order: the app's own layout
/// when it has written one, else its recent files; its tasks last.
pub fn sections(custom: Option<&[Category]>) -> Vec<Section> {
    let mut out: Vec<Section> = match custom {
        Some(c) => c.iter().map(|c| c.section.clone()).filter(|s| *s != Section::Tasks).collect(),
        None => vec![Section::Known(Known::Recent)],
    };
    if custom.is_some_and(|c| c.iter().any(|c| c.section == Section::Tasks)) {
        out.push(Section::Tasks);
    }
    out.dedup();
    out
}

/// How many of a section's items the menu shows.
pub const MAX_ITEMS: usize = 10;

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// A minimal unicode shell link with a name and arguments.
    pub fn link(name: &str, args: &str) -> Vec<u8> {
        let mut v = Vec::new();
        v.extend(0x4Cu32.to_le_bytes());
        v.extend(SHELL_LINK);
        v.extend((0x4u32 | 0x20 | 0x80).to_le_bytes());
        v.resize(0x4C, 0);
        for s in [name, args] {
            let u: Vec<u16> = s.encode_utf16().collect();
            v.extend((u.len() as u16).to_le_bytes());
            v.extend(u.iter().flat_map(|c| c.to_le_bytes()));
        }
        // One extra data block, then the terminal block.
        v.extend(12u32.to_le_bytes());
        v.extend(0xA000_0009u32.to_le_bytes());
        v.extend([0u8; 4]);
        v.extend(0u32.to_le_bytes());
        v
    }

    fn custom_file() -> (Vec<u8>, Vec<usize>) {
        let mut v = Vec::new();
        v.extend(2u32.to_le_bytes());
        v.extend(3u32.to_le_bytes());
        v.extend(0u32.to_le_bytes());
        let mut starts = Vec::new();
        // A named category with one link.
        v.extend(0u32.to_le_bytes());
        let name: Vec<u16> = "Pinned notes".encode_utf16().collect();
        v.extend((name.len() as u16).to_le_bytes());
        v.extend(name.iter().flat_map(|c| c.to_le_bytes()));
        v.extend(1u32.to_le_bytes());
        v.extend(SHELL_LINK);
        starts.push(v.len());
        v.extend(link("Note one", "--note 1"));
        v.extend(FOOTER.to_le_bytes());
        // Recent, where the app placed it.
        v.extend(1u32.to_le_bytes());
        v.extend(2u32.to_le_bytes());
        v.extend(FOOTER.to_le_bytes());
        // Two tasks.
        v.extend(2u32.to_le_bytes());
        v.extend(2u32.to_le_bytes());
        for (n, a) in [("Write a mark", "--mark"), ("New window", "--new")] {
            v.extend(SHELL_LINK);
            starts.push(v.len());
            v.extend(link(n, a));
        }
        v.extend(FOOTER.to_le_bytes());
        (v, starts)
    }

    #[test]
    fn hashes_match_windows() {
        // Notepad's jump list file name.
        assert_eq!(app_id_hash(r"{1AC14E77-02E7-4E5D-B744-2EB1AE5198B7}\notepad.exe"), "9b9cdc69c1c24e2b");
        // Case does not matter.
        assert_eq!(app_id_hash(r"{1ac14e77-02e7-4e5d-b744-2eb1ae5198b7}\NOTEPAD.EXE"), "9b9cdc69c1c24e2b");
        assert_eq!(app_id_hash("x").len(), 16);
    }

    #[test]
    fn implicit_ids_use_the_deepest_folder() {
        let folders = [
            ("{F38BF404-1D43-42F2-9305-67DE0B28FC23}", r"C:\Windows"),
            ("{1AC14E77-02E7-4E5D-B744-2EB1AE5198B7}", r"C:\Windows\System32"),
            ("{X}", ""),
        ];
        let ids = implicit_ids(r"C:\Windows\System32\Notepad.exe", &folders);
        assert_eq!(
            ids,
            [
                r"{1AC14E77-02E7-4E5D-B744-2EB1AE5198B7}\Notepad.exe",
                r"{F38BF404-1D43-42F2-9305-67DE0B28FC23}\System32\Notepad.exe",
                r"C:\Windows\System32\Notepad.exe"
            ]
        );
        // Not under any: the path alone; a folder name that only starts the same is no match.
        assert_eq!(implicit_ids(r"C:\WindowsApps\a.exe", &folders), [r"C:\WindowsApps\a.exe"]);
    }

    #[test]
    fn link_lengths() {
        let l = link("A", "b");
        assert_eq!(link_len(&l), Some(l.len()));
        let mut longer = l.clone();
        longer.extend([9, 9, 9]);
        assert_eq!(link_len(&longer), Some(l.len()));
        assert_eq!(link_len(&l[..l.len() - 2]), None);
        assert_eq!(link_len(&[0u8; 8]), None);
    }

    #[test]
    fn parses_a_custom_file() {
        let (data, starts) = custom_file();
        let cats = parse_custom(&data);
        assert_eq!(cats.len(), 3);
        assert_eq!(cats[0].section, Section::Custom("Pinned notes".into()));
        assert_eq!(cats[0].entries.len(), 1);
        assert_eq!(cats[0].entries[0].bytes.start, starts[0]);
        assert_eq!(cats[1].section, Section::Known(Known::Recent));
        assert!(cats[1].entries.is_empty());
        assert_eq!(cats[2].section, Section::Tasks);
        assert_eq!(cats[2].entries.iter().map(|e| e.bytes.start).collect::<Vec<_>>(), &starts[1..]);
        let e = &cats[2].entries[1];
        assert_eq!(link_len(&data[e.bytes.clone()]), Some(e.bytes.len()));
        // A cut-off file keeps the whole categories before the cut.
        let cut = parse_custom(&data[..starts[1] + 10]);
        assert_eq!(cut.len(), 3);
        assert!(cut[2].entries.is_empty());
        assert!(parse_custom(&[]).is_empty());
    }

    #[test]
    fn menu_sections() {
        let (data, _) = custom_file();
        let cats = parse_custom(&data);
        assert_eq!(sections(Some(&cats)), [Section::Custom("Pinned notes".into()), Section::Known(Known::Recent), Section::Tasks]);
        assert_eq!(sections(None), [Section::Known(Known::Recent)]);
        // Tasks go last wherever the app put them.
        let tasks_first = vec![
            Category { section: Section::Tasks, entries: vec![] },
            Category { section: Section::Known(Known::Frequent), entries: vec![] },
        ];
        assert_eq!(sections(Some(&tasks_first)), [Section::Known(Known::Frequent), Section::Tasks]);
    }
}
