//! Icon packs: a folder of pictures (SVG or PNG) named by what they stand
//! for, used in place of Windows' folder and file icons and of the shell's
//! own line symbols. Apps keep their own icons.
//!
//! ```text
//! pack.toml            name = "...", author = "..." (optional)
//! folder.svg           every folder
//! folder-documents.svg a known folder: desktop, documents, downloads, music,
//!                      pictures, videos, home
//! drive.svg            drives: drive-removable, drive-network, drive-cd
//! file.svg             any file without a picture of its own
//! image.svg            a kind: image, video, audio, document, archive,
//!                      code, program
//! pdf.svg              by extension
//! ui/wifi.svg          a shell symbol, by its name in wexplorer Symbols
//!                      (Material Symbols names: wifi, volume_up, bluetooth...)
//! ```
//!
//! An SVG wins over a PNG of the same name.

use std::collections::HashMap;
use std::sync::OnceLock;

/// The pack's name and author.
pub const MANIFEST: &str = "pack.toml";

/// A known folder with a picture of its own.
pub const SPECIAL_FOLDERS: &[&str] = &["desktop", "documents", "downloads", "music", "pictures", "videos", "home"];

/// A drive's kind.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Drive {
    Fixed,
    Removable,
    Network,
    Cd,
}

/// An icon pack's pictures by name.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct IconPack {
    pub name: String,
    pub author: String,
    /// Name (lower case, without the extension; "ui/wifi" for symbols) →
    /// the file, relative to the pack's folder.
    files: HashMap<String, String>,
}

const ARCHIVES: &[&str] = &["zip", "7z", "rar", "tar", "gz", "xz", "bz2", "zst", "cab", "iso"];
const CODE: &[&str] = &[
    "rs", "c", "h", "cpp", "hpp", "cs", "java", "kt", "py", "js", "ts", "tsx", "jsx", "go", "rb", "php", "swift", "lua", "sh", "ps1",
    "bat", "cmd", "css", "scss", "sql",
];
const PROGRAMS: &[&str] = &["exe", "msi", "msix", "appx", "com", "scr"];
/// Files whose icon is their own (an app's): a pack leaves them be.
const OWN_ICON: &[&str] = &["exe", "lnk", "ico", "url", "cur", "ani", "msc", "scr", "cpl", "appref-ms", "pif", "website", "com"];

impl IconPack {
    /// A pack from the file names in its folder (`ui/` ones included, with
    /// `/` between) and its `pack.toml`.
    pub fn from_names<I: IntoIterator<Item = String>>(names: I, manifest: Option<&str>) -> IconPack {
        let mut pack = IconPack::default();
        if let Some(table) = manifest.and_then(|m| m.parse::<toml::Table>().ok()) {
            let get = |k: &str| table.get(k).and_then(|v| v.as_str()).unwrap_or("").trim().to_owned();
            pack.name = get("name");
            pack.author = get("author");
        }
        for file in names {
            let normal = file.replace('\\', "/");
            let lower = normal.to_ascii_lowercase();
            let (stem, svg) = if let Some(s) = lower.strip_suffix(".svg") {
                (s.to_owned(), true)
            } else if let Some(s) = lower.strip_suffix(".png") {
                (s.to_owned(), false)
            } else {
                continue;
            };
            if stem.is_empty() || stem.matches('/').count() > 1 || (stem.contains('/') && !stem.starts_with("ui/")) {
                continue;
            }
            match pack.files.get(&stem) {
                Some(have) if have.to_ascii_lowercase().ends_with(".svg") && !svg => {}
                _ => {
                    pack.files.insert(stem, normal);
                }
            }
        }
        pack
    }

    /// The pack in `dir`: its pictures, those in `ui/`, and `pack.toml`.
    pub fn load(dir: &std::path::Path) -> std::io::Result<IconPack> {
        let mut names = Vec::new();
        for e in std::fs::read_dir(dir)?.flatten() {
            let name = e.file_name().to_string_lossy().into_owned();
            if e.path().is_dir() {
                if name.eq_ignore_ascii_case("ui") {
                    for u in std::fs::read_dir(e.path())?.flatten() {
                        names.push(format!("{name}/{}", u.file_name().to_string_lossy()));
                    }
                }
            } else {
                names.push(name);
            }
        }
        let manifest = std::fs::read_to_string(dir.join(MANIFEST)).ok();
        Ok(IconPack::from_names(names, manifest.as_deref()))
    }

    /// The picture for a Files or desktop item: a drive (`C:\`), a known
    /// folder (`special`), a folder, or a file by its extension. Programs,
    /// shortcuts and icons keep their own (apps keep their icons).
    pub fn item(&self, path: &str, folder: bool, special: Option<&str>, drive: Option<Drive>) -> Option<&str> {
        if let Some(d) = drive {
            return self.drive(d);
        }
        if folder {
            return self.folder(special);
        }
        let name = path.rsplit(['\\', '/']).next().unwrap_or(path);
        let ext = match name.rsplit_once('.') {
            Some((stem, ext)) if !stem.is_empty() => ext.to_ascii_lowercase(),
            _ => String::new(),
        };
        if OWN_ICON.contains(&ext.as_str()) {
            return None;
        }
        self.file(&ext)
    }

    pub fn is_empty(&self) -> bool {
        self.files.is_empty()
    }

    pub fn len(&self) -> usize {
        self.files.len()
    }

    fn get(&self, name: &str) -> Option<&str> {
        self.files.get(name).map(String::as_str)
    }

    /// A file's picture, by its extension: its own, its kind's, or the
    /// pack's file picture.
    pub fn file(&self, ext: &str) -> Option<&str> {
        let ext = ext.trim_start_matches('.').to_ascii_lowercase();
        if !ext.is_empty() && !ext.contains('/') && !ext.starts_with("folder") && !ext.starts_with("drive") {
            if let Some(f) = self.get(&ext) {
                return Some(f);
            }
        }
        kind_of(&ext).and_then(|k| self.get(k)).or_else(|| self.get("file"))
    }

    /// A folder's picture (`special`: one of [`SPECIAL_FOLDERS`]).
    pub fn folder(&self, special: Option<&str>) -> Option<&str> {
        special.and_then(|s| self.get(&format!("folder-{}", s.to_ascii_lowercase()))).or_else(|| self.get("folder"))
    }

    /// A drive's picture.
    pub fn drive(&self, kind: Drive) -> Option<&str> {
        let own = match kind {
            Drive::Fixed => None,
            Drive::Removable => Some("drive-removable"),
            Drive::Network => Some("drive-network"),
            Drive::Cd => Some("drive-cd"),
        };
        own.and_then(|n| self.get(n)).or_else(|| self.get("drive"))
    }

    /// A shell symbol's picture, by the symbol (see [`crate::symbols`]).
    pub fn symbol(&self, ch: char) -> Option<&str> {
        let name = symbol_name(ch)?;
        self.get(&format!("ui/{name}"))
    }

    /// The symbols the pack replaces.
    pub fn symbols(&self) -> impl Iterator<Item = (char, &str)> {
        self.files.iter().filter_map(|(k, f)| Some((symbol_char(k.strip_prefix("ui/")?)?, f.as_str())))
    }
}

/// The kind a file of extension `ext` is, by its picture's name.
pub fn kind_of(ext: &str) -> Option<&'static str> {
    use crate::files::Kind;
    match Kind::of_ext(ext) {
        Some(Kind::Images) => Some("image"),
        Some(Kind::Videos) => Some("video"),
        Some(Kind::Music) => Some("audio"),
        Some(Kind::Documents) => Some("document"),
        _ if ARCHIVES.contains(&ext) => Some("archive"),
        _ if CODE.contains(&ext) => Some("code"),
        _ if PROGRAMS.contains(&ext) => Some("program"),
        _ => None,
    }
}

fn codepoints() -> &'static HashMap<u32, &'static str> {
    static MAP: OnceLock<HashMap<u32, &'static str>> = OnceLock::new();
    MAP.get_or_init(|| {
        let mut map = HashMap::new();
        for line in include_str!("../../../assets/fonts/WexplorerSymbols.codepoints").lines() {
            if let Some((name, hex)) = line.split_once(' ') {
                if let Ok(cp) = u32::from_str_radix(hex.trim(), 16) {
                    map.entry(cp).or_insert(name);
                }
            }
        }
        map
    })
}

/// A shell symbol's name ("wifi" for [`crate::symbols::WIFI`]).
pub fn symbol_name(ch: char) -> Option<&'static str> {
    codepoints().get(&(ch as u32)).copied()
}

/// The symbol called `name`.
pub fn symbol_char(name: &str) -> Option<char> {
    codepoints().iter().find(|(_, n)| **n == name).and_then(|(cp, _)| char::from_u32(*cp))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pack(names: &[&str]) -> IconPack {
        IconPack::from_names(names.iter().map(|s| s.to_string()), Some("name = \"Mono\"\nauthor = \"me\""))
    }

    #[test]
    fn files_fall_back_from_extension_to_kind_to_file() {
        let p = pack(&["PDF.svg", "image.png", "file.svg", "folder.svg", "readme.txt"]);
        assert_eq!(p.name, "Mono");
        assert_eq!(p.len(), 4, "only pictures count");
        assert_eq!(p.file("pdf"), Some("PDF.svg"));
        assert_eq!(p.file(".JPG"), Some("image.png"));
        assert_eq!(p.file("xyz"), Some("file.svg"));
        assert_eq!(p.file(""), Some("file.svg"));
        // A file called "folder" is not taken for a file's picture.
        assert_eq!(p.file("folder"), Some("file.svg"));
        assert_eq!(pack(&["pdf.svg"]).file("txt"), None);
    }

    #[test]
    fn folders_and_drives() {
        let p = pack(&["folder.svg", "folder-Downloads.svg", "drive.png", "drive-usb.png", "drive-removable.svg"]);
        assert_eq!(p.folder(Some("downloads")), Some("folder-Downloads.svg"));
        assert_eq!(p.folder(Some("music")), Some("folder.svg"));
        assert_eq!(p.folder(None), Some("folder.svg"));
        assert_eq!(p.drive(Drive::Removable), Some("drive-removable.svg"));
        assert_eq!(p.drive(Drive::Network), Some("drive.png"));
    }

    #[test]
    fn svg_wins_and_only_ui_has_subfolders() {
        let p = pack(&["file.png", "file.svg", "ui/wifi.svg", r"ui\bluetooth.png", "other/x.svg", "ui/a/b.svg"]);
        assert_eq!(p.file("x"), Some("file.svg"));
        assert_eq!(pack(&["file.svg", "file.png"]).file("x"), Some("file.svg"));
        assert_eq!(p.symbol(crate::symbols::WIFI), Some("ui/wifi.svg"));
        assert_eq!(p.symbol(crate::symbols::BLUETOOTH), Some("ui/bluetooth.png"));
        assert_eq!(p.symbols().count(), 2);
        assert_eq!(p.len(), 3);
    }

    #[test]
    fn symbol_names_round_trip() {
        assert_eq!(symbol_name(crate::symbols::WIFI), Some("wifi"));
        assert_eq!(symbol_char("wifi"), Some(crate::symbols::WIFI));
        assert_eq!(symbol_name('a'), None);
    }

    #[test]
    fn kinds() {
        assert_eq!(kind_of("mp3"), Some("audio"));
        assert_eq!(kind_of("7z"), Some("archive"));
        assert_eq!(kind_of("rs"), Some("code"));
        assert_eq!(kind_of("exe"), Some("program"));
        assert_eq!(kind_of("qqq"), None);
    }

    #[test]
    fn items_pick_drives_folders_and_files_but_not_apps() {
        let names = ["folder.svg", "folder-music.svg", "drive.png", "drive-removable.svg", "file.svg", "image.svg", "pdf.png"];
        let p = IconPack::from_names(names.iter().map(|s| s.to_string()), None);
        assert_eq!(p.item("E:\\", true, None, Some(Drive::Removable)), Some("drive-removable.svg"));
        assert_eq!(p.item("D:\\", true, None, Some(Drive::Network)), Some("drive.png"));
        assert_eq!(p.item("C:\\Users\\a\\Music", true, Some("music"), None), Some("folder-music.svg"));
        assert_eq!(p.item("C:\\x", true, None, None), Some("folder.svg"));
        assert_eq!(p.item("C:\\x\\a.PDF", false, None, None), Some("pdf.png"));
        assert_eq!(p.item("C:\\x\\a.jpg", false, None, None), Some("image.svg"));
        assert_eq!(p.item("C:\\x\\.gitignore", false, None, None), Some("file.svg"));
        assert_eq!(p.item("C:\\x\\Edge.lnk", false, None, None), None);
        assert_eq!(p.item("C:\\x\\setup.exe", false, None, None), None);
    }

    #[test]
    fn a_pack_loads_from_its_folder() {
        let dir = std::env::temp_dir().join(format!("wex-pack-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("ui")).unwrap();
        for f in ["folder.svg", "file.png", "notes.txt", "ui/wifi.svg"] {
            std::fs::write(dir.join(f), b"x").unwrap();
        }
        std::fs::write(dir.join(MANIFEST), "name = \"Test\"").unwrap();
        let p = IconPack::load(&dir).unwrap();
        let _ = std::fs::remove_dir_all(&dir);
        assert_eq!(p.name, "Test");
        assert_eq!(p.len(), 3);
        assert_eq!(p.symbol(crate::symbols::WIFI), Some("ui/wifi.svg"));
    }
}
