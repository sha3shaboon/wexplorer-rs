//! Themes in the shell: the bundled ones and those in the Themes folder
//! (`%APPDATA%\wexplorer\themes`, one folder each), applying one, putting a
//! `.wextheme` there, and saving the current look as one. The Open and Save
//! dialogs and the zip work run on threads of their own and post the
//! outcome back (`WM_WEX_THEMES`).

use std::path::{Path, PathBuf};

use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::UI::WindowsAndMessaging::{PostMessageW, WM_APP};

use wex_core::i18n::tr;
use wex_core::look::{self, ThemeFile};

use super::log;
use super::paths;
use super::shell::Shell;

/// `lParam`: a `Box<Done>`.
pub const WM_WEX_THEMES: u32 = WM_APP + 32;

/// A theme file larger than this unpacked is refused.
const MAX_UNPACKED: u64 = 512 * 1024 * 1024;

pub fn themes_dir() -> PathBuf {
    paths::config_dir().join("themes")
}

/// A theme the Themes card offers.
#[derive(Debug, Clone)]
pub struct ThemeEntry {
    pub file: ThemeFile,
    /// Where its files are (None: bundled, it has none).
    pub dir: Option<PathBuf>,
}

/// The bundled themes, then those in the Themes folder (by name).
pub fn list() -> Vec<ThemeEntry> {
    let mut out: Vec<ThemeEntry> =
        look::BUNDLED.iter().filter_map(|(_, text)| ThemeFile::parse(text).ok()).map(|file| ThemeEntry { file, dir: None }).collect();
    let mut own = Vec::new();
    if let Ok(rd) = std::fs::read_dir(themes_dir()) {
        for e in rd.flatten() {
            let dir = e.path();
            if !dir.is_dir() || e.file_name().to_string_lossy().starts_with('.') {
                continue;
            }
            let Ok(text) = std::fs::read_to_string(dir.join(look::MANIFEST)) else { continue };
            match ThemeFile::parse(&text) {
                Ok(file) => own.push(ThemeEntry { file, dir: Some(dir) }),
                Err(e) => log::warn(&format!("theme {}: {e}", dir.display())),
            }
        }
    }
    own.sort_by_key(|t| t.file.name.to_lowercase());
    // A theme of the same name as a bundled one shows once (the folder's).
    out.retain(|b| !own.iter().any(|o| o.file.name.eq_ignore_ascii_case(&b.file.name)));
    out.extend(own);
    out
}

/// What a theme job came to.
pub enum Done {
    Installed(Result<ThemeEntry, String>),
    Exported(Result<PathBuf, String>),
    Cancelled,
}

fn post(to: isize, d: Done) {
    let ptr = Box::into_raw(Box::new(d));
    unsafe {
        if PostMessageW(Some(HWND(to as *mut _)), WM_WEX_THEMES, WPARAM(0), LPARAM(ptr as isize)).is_err() {
            drop(Box::from_raw(ptr));
        }
    }
}

/// Put the theme in `archive` (a `.wextheme` zip) in the Themes folder,
/// replacing one of the same name.
pub fn install(archive: &Path) -> Result<ThemeEntry, String> {
    // A theme file is a zip, whatever it is called.
    let zip = wex_archive::Format::Zip;
    let listing = wex_archive::list_as(archive, zip, 0).map_err(|e| format!("{}: {e}", tr("Not a theme file")))?;
    if listing.size_of(&[]) > MAX_UNPACKED {
        return Err(tr("The theme is too large").into());
    }
    let root = themes_dir();
    let stage = root.join(format!(".incoming-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&stage);
    let mut progress = |_: u64, _: u64| true;
    wex_archive::extract_as(archive, zip, &[], &stage, 0, &mut progress).map_err(|e| e.to_string())?;
    let result = (|| {
        // The theme may sit in a folder of its own inside the zip.
        let top = if stage.join(look::MANIFEST).is_file() {
            stage.clone()
        } else {
            let dirs: Vec<PathBuf> = std::fs::read_dir(&stage).map_err(|e| e.to_string())?.flatten().map(|e| e.path()).collect();
            match dirs.as_slice() {
                [one] if one.join(look::MANIFEST).is_file() => one.clone(),
                _ => return Err(tr("Not a theme file: it has no theme.toml").to_string()),
            }
        };
        let text = std::fs::read_to_string(top.join(look::MANIFEST)).map_err(|e| e.to_string())?;
        let file = ThemeFile::parse(&text)?;
        for f in file.files() {
            if !top.join(f.replace('/', "\\")).exists() {
                return Err(format!("{}: {f}", tr("The theme names a file it does not hold")));
            }
        }
        let dest = root.join(look::folder_name(&file.name));
        if dest.exists() {
            std::fs::remove_dir_all(&dest).map_err(|e| e.to_string())?;
        }
        std::fs::rename(&top, &dest).map_err(|e| e.to_string())?;
        Ok(ThemeEntry { file, dir: Some(dest) })
    })();
    let _ = std::fs::remove_dir_all(&stage);
    result
}

fn copy_all(from: &Path, to: &Path) -> std::io::Result<()> {
    if from.is_dir() {
        std::fs::create_dir_all(to)?;
        for e in std::fs::read_dir(from)?.flatten() {
            copy_all(&e.path(), &to.join(e.file_name()))?;
        }
        Ok(())
    } else {
        std::fs::copy(from, to).map(|_| ())
    }
}

/// Save the look `config_text` sets, and the files it names, as a theme
/// called `name` at `out`.
pub fn export(config_text: &str, name: &str, out: &Path) -> Result<PathBuf, String> {
    let (file, files) = ThemeFile::from_config(config_text, name, "");
    let stage = std::env::temp_dir().join(format!("wexplorer-theme-{}", std::process::id())).join(look::folder_name(name));
    let _ = std::fs::remove_dir_all(&stage);
    std::fs::create_dir_all(&stage).map_err(|e| e.to_string())?;
    let result = (|| {
        std::fs::write(stage.join(look::MANIFEST), file.to_toml()).map_err(|e| e.to_string())?;
        for (from, inside) in &files {
            copy_all(Path::new(from), &stage.join(inside)).map_err(|e| format!("{from}: {e}"))?;
        }
        let sources: Vec<PathBuf> = std::fs::read_dir(&stage).map_err(|e| e.to_string())?.flatten().map(|e| e.path()).collect();
        let mut progress = |_: u64, _: u64| true;
        wex_archive::create(out, wex_archive::NewFormat::Zip, &sources, 0, &mut progress).map_err(|e| e.to_string())?;
        Ok(out.to_path_buf())
    })();
    if let Some(parent) = stage.parent() {
        let _ = std::fs::remove_dir_all(parent);
    }
    result
}

impl Shell {
    /// Apply `t`: its look settings set, the rest of the look reset.
    pub fn apply_theme(&mut self, t: &ThemeEntry) -> bool {
        let dir = t.dir.clone().unwrap_or_else(themes_dir);
        let edits = t.file.edits(&dir);
        self.edit_config_text(|text| look::apply_edits(text, &edits), &format!("theme {}", t.file.name))
    }

    /// Ask for a theme file (on a thread of its own) and install it.
    pub fn import_theme(&mut self, owner: HWND) {
        let to = self.controller.0 as isize;
        let owner = owner.0 as isize;
        log::spawn("themes", move || {
            let filters = [(tr("Themes"), "*.wextheme;*.zip")];
            let filters: Vec<(&str, &str)> = filters.iter().map(|(a, b)| (*a, *b)).collect();
            let Some(path) = wex_win::dialog::open_file(HWND(owner as *mut _), tr("Open a theme"), &filters) else {
                return post(to, Done::Cancelled);
            };
            post(to, Done::Installed(install(&path)));
        });
    }

    /// Install the theme file at `path` (opened from Files or the command line).
    pub fn import_theme_file(&mut self, path: PathBuf) {
        let to = self.controller.0 as isize;
        log::spawn("themes", move || post(to, Done::Installed(install(&path))));
    }

    /// Ask where to save the current look as a theme (on a thread of its own).
    pub fn export_theme(&mut self, owner: HWND) {
        let to = self.controller.0 as isize;
        let owner = owner.0 as isize;
        let text = std::fs::read_to_string(&self.cfg_path).unwrap_or_default();
        let name = if self.cfg_raw.theme.name.trim().is_empty() { tr("My theme").to_owned() } else { self.cfg_raw.theme.name.clone() };
        log::spawn("themes", move || {
            let filters = [(tr("Themes"), "*.wextheme")];
            let filters: Vec<(&str, &str)> = filters.iter().map(|(a, b)| (*a, *b)).collect();
            let file = format!("{}.{}", look::folder_name(&name), look::EXTENSION);
            let Some(out) =
                wex_win::dialog::save_file(HWND(owner as *mut _), tr("Save the look as a theme"), &file, look::EXTENSION, &filters)
            else {
                return post(to, Done::Cancelled);
            };
            let stem = out.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or(name);
            post(to, Done::Exported(export(&text, &stem, &out)));
        });
    }

    pub fn open_themes_folder(&mut self) {
        let dir = themes_dir();
        let _ = std::fs::create_dir_all(&dir);
        self.open_folder_window(&dir.to_string_lossy());
    }

    /// A theme job finished.
    pub fn themes_done(&mut self, d: Done) {
        let note = match d {
            Done::Cancelled => return,
            Done::Installed(Ok(t)) => {
                log::info(&format!("theme {} installed in {}", t.file.name, t.dir.as_deref().unwrap_or(Path::new("")).display()));
                let name = t.file.name.clone();
                self.apply_theme(&t);
                wex_core::i18n::tr_fmt("{name} is in your themes and in use", &[("name", &name)])
            }
            Done::Installed(Err(e)) => {
                log::warn(&format!("theme not installed: {e}"));
                wex_core::i18n::tr_fmt("The theme was not installed: {why}", &[("why", &e)])
            }
            Done::Exported(Ok(p)) => {
                log::info(&format!("theme saved to {}", p.display()));
                wex_core::i18n::tr_fmt("Saved to {path}", &[("path", &p.display())])
            }
            Done::Exported(Err(e)) => {
                log::warn(&format!("theme not saved: {e}"));
                wex_core::i18n::tr_fmt("The theme was not saved: {why}", &[("why", &e)])
            }
        };
        self.settings_theme_note(note);
    }
}
