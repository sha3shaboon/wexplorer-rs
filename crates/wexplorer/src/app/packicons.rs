//! The icon pack in use (`[theme] icon_pack`): its pictures in place of
//! Windows' folder, drive and file icons in Files and on the desktop, and
//! of the shell's line symbols. Read by the icon threads, so it lives
//! behind a lock; changed by the shell when the config changes.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, OnceLock, RwLock};

use windows::core::PCWSTR;
use windows::Win32::Graphics::Imaging::IWICImagingFactory;
use windows::Win32::Storage::FileSystem::GetDriveTypeW;
use windows::Win32::UI::Shell::{
    FOLDERID_Desktop, FOLDERID_Documents, FOLDERID_Downloads, FOLDERID_Music, FOLDERID_Pictures, FOLDERID_Profile, FOLDERID_Videos,
};

use wex_core::iconpack::{Drive, IconPack};
use wex_win::util::wide;

use super::{log, paths};

pub struct Loaded {
    pub dir: PathBuf,
    pub pack: IconPack,
}

static CURRENT: RwLock<Option<Arc<Loaded>>> = RwLock::new(None);

pub fn current() -> Option<Arc<Loaded>> {
    CURRENT.read().ok().and_then(|g| g.clone())
}

/// Where `setting` points: a folder, or a pack's name in `%APPDATA%\wexplorer\icons`.
pub fn resolve(setting: &str) -> Option<PathBuf> {
    let s = setting.trim();
    if s.is_empty() {
        return None;
    }
    let p = Path::new(s);
    Some(if p.is_absolute() { p.to_path_buf() } else { paths::config_dir().join("icons").join(s) })
}

/// Use the pack `setting` names (none when empty). Returns whether that
/// changed what is in use.
pub fn set(setting: &str) -> bool {
    let want = resolve(setting);
    let have = current().map(|l| l.dir.clone());
    if want == have {
        return false;
    }
    let loaded = want.and_then(|dir| match IconPack::load(&dir) {
        Ok(pack) if !pack.is_empty() => {
            log::info(&format!("icon pack {:?} ({} pictures) from {}", pack.name, pack.len(), dir.display()));
            Some(Arc::new(Loaded { dir, pack }))
        }
        Ok(_) => {
            log::warn(&format!("icon pack {}: no SVG or PNG pictures", dir.display()));
            None
        }
        Err(e) => {
            log::warn(&format!("icon pack {}: {e}", dir.display()));
            None
        }
    });
    let changed = loaded.as_ref().map(|l| &l.dir) != current().as_ref().map(|l| &l.dir);
    if let Ok(mut g) = CURRENT.write() {
        *g = loaded;
    }
    changed
}

/// Known folders with a picture of their own, by lower-case path.
fn special_folders() -> &'static HashMap<String, &'static str> {
    static MAP: OnceLock<HashMap<String, &'static str>> = OnceLock::new();
    MAP.get_or_init(|| {
        let ids = [
            (&FOLDERID_Desktop, "desktop"),
            (&FOLDERID_Documents, "documents"),
            (&FOLDERID_Downloads, "downloads"),
            (&FOLDERID_Music, "music"),
            (&FOLDERID_Pictures, "pictures"),
            (&FOLDERID_Videos, "videos"),
            (&FOLDERID_Profile, "home"),
        ];
        ids.into_iter()
            .filter_map(|(id, name)| super::deskitems::known_folder(id).map(|p| (p.trim_end_matches('\\').to_lowercase(), name)))
            .collect()
    })
}

fn drive_of(path: &str) -> Option<Drive> {
    let b = path.as_bytes();
    if !(b.len() == 3 && b[1] == b':' && (b[2] == b'\\' || b[2] == b'/') && b[0].is_ascii_alphabetic()) {
        return None;
    }
    let w = wide(path);
    Some(match unsafe { GetDriveTypeW(PCWSTR(w.as_ptr())) } {
        2 => Drive::Removable,
        4 => Drive::Network,
        5 => Drive::Cd,
        _ => Drive::Fixed,
    })
}

/// The pack's picture for an item (a parsing name), if it has one.
pub fn picture_for(item: &str, folder: bool) -> Option<PathBuf> {
    let l = current()?;
    if item.starts_with("::") || item.starts_with(r"\\?") {
        return None;
    }
    let drive = drive_of(item);
    let special =
        if folder && drive.is_none() { special_folders().get(&item.trim_end_matches('\\').to_lowercase()).copied() } else { None };
    l.pack.item(item, folder || drive.is_some(), special, drive).map(|f| l.dir.join(f.replace('/', "\\")))
}

/// The pack's picture for an item at `px`, as premultiplied BGRA.
pub fn pixels_for(wic: &IWICImagingFactory, item: &str, folder: bool, px: u32) -> Option<Vec<u8>> {
    let path = picture_for(item, folder)?;
    wex_win::icons::picture_pixels(wic, &path, px)
}

impl super::shell::Shell {
    /// Another icon pack (or none): Files and the desktop draw their icons again.
    pub fn icon_pack_changed(&mut self) {
        for fw in &mut self.folders {
            fw.icons.clear();
            fw.last_wanted.clear();
            super::shell::invalidate(fw.hwnd);
        }
        if let Some(desk) = &mut self.desk {
            desk.bitmaps.clear();
        }
        self.desk_rescan();
        wex_win::gfx::set_symbol_pack(current().map(|l| symbol_files(&l)).unwrap_or_default());
    }
}

/// The pack's shell symbols: each symbol's picture file.
pub fn symbol_files(l: &Loaded) -> Vec<(char, PathBuf)> {
    l.pack.symbols().map(|(c, f)| (c, l.dir.join(f.replace('/', "\\")))).collect()
}
