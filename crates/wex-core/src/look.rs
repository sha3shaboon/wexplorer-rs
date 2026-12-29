//! Themes you can share: the look settings of `config.toml` gathered in one
//! file. A `.wextheme` is a zip holding `theme.toml` and the files it names
//! (a wallpaper, a video, a folder of timed pictures, an icon pack); the
//! Themes folder holds them unpacked, one folder each.
//!
//! `theme.toml` is a piece of `config.toml` with a name on top:
//!
//! ```toml
//! name = "Aurora"
//! author = "wexplorer"
//! [theme]
//! mode = "dark"
//! glass = 0.9
//! [theme.dark]
//! accent = "#3DDC97"
//! [desktop]
//! live = "shader"
//! shader = "aurora"
//! ```
//!
//! Applying a theme sets the settings it holds and resets the look settings
//! it leaves out, so nothing of the theme before lingers.

use std::path::Path;

use crate::config::{self, Config};

/// A theme file's extension.
pub const EXTENSION: &str = "wextheme";
/// The settings inside a theme (folder or zip).
pub const MANIFEST: &str = "theme.toml";

/// A look setting: its section and key in `config.toml`, and whether its
/// value names a file or folder (kept inside a theme, a full path once
/// applied).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Key {
    pub section: &'static str,
    pub key: &'static str,
    pub path: bool,
}

const fn key(section: &'static str, key: &'static str) -> Key {
    Key { section, key, path: false }
}

const fn path(section: &'static str, key: &'static str) -> Key {
    Key { section, key, path: true }
}

/// Every setting a theme holds, in the order a theme file lists them.
pub const KEYS: &[Key] = &[
    key("theme", "mode"),
    key("theme", "accent"),
    key("theme", "color_source"),
    key("theme", "scheme"),
    key("theme", "transparency"),
    key("theme", "glass"),
    key("theme", "glass_tint"),
    key("theme", "glass_tint_strength"),
    key("theme", "roundness"),
    key("theme", "font_family"),
    key("theme", "text_scale"),
    key("theme", "app_icons"),
    path("theme", "icon_pack"),
    key("theme.light", "accent"),
    key("theme.light", "surface"),
    key("theme.dark", "accent"),
    key("theme.dark", "surface"),
    key("taskbar", "style"),
    path("desktop", "wallpaper"),
    path("desktop", "wallpaper_dark"),
    path("desktop", "timed"),
    key("desktop", "mode"),
    key("desktop", "background"),
    key("desktop", "live"),
    path("desktop", "video"),
    key("desktop", "shader"),
    key("desktop", "shader_speed"),
    key("desktop", "live_pointer"),
    key("desktop", "live_music"),
];

/// Wallpaper values that are not files.
const NOT_FILES: &[&str] = &["", "wexplorer", crate::slideshow::SPOTLIGHT];

/// A theme: its name and the look settings it sets.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct ThemeFile {
    pub name: String,
    pub author: String,
    pub description: String,
    /// The settings it sets, in [`KEYS`] order.
    pub values: Vec<(Key, toml::Value)>,
    /// Keys in the file that are not look settings (left out).
    pub ignored: Vec<String>,
}

/// One change to `config.toml`.
#[derive(Debug, Clone, PartialEq)]
pub enum Edit {
    /// `key = value` (`value` as TOML).
    Set { section: &'static str, key: &'static str, value: String },
    /// The line commented out: back to the default.
    Unset { section: &'static str, key: &'static str },
}

/// The longest name a theme may have.
const MAX_NAME: usize = 64;

impl ThemeFile {
    /// A theme from its `theme.toml`.
    pub fn parse(text: &str) -> Result<ThemeFile, String> {
        let table: toml::Table = text.parse().map_err(|e: toml::de::Error| e.message().to_owned())?;
        let meta = |k: &str| table.get(k).and_then(|v| v.as_str()).map(|s| s.trim().to_owned()).unwrap_or_default();
        let name = meta("name");
        if name.is_empty() {
            return Err("the theme has no name".into());
        }
        if name.chars().count() > MAX_NAME || name.chars().any(char::is_control) {
            return Err("the theme's name is too long or has control characters".into());
        }
        let mut theme = ThemeFile { name, author: meta("author"), description: meta("description"), ..Default::default() };
        for k in KEYS {
            if let Some(v) = lookup(&table, k) {
                if k.path && !path_is_inside(v.as_str().unwrap_or("")) {
                    theme.ignored.push(format!("{}.{} (a file outside the theme)", k.section, k.key));
                    continue;
                }
                theme.values.push((*k, v.clone()));
            }
        }
        collect_unknown(&table, "", &mut theme.ignored);
        // The values must be ones config.toml takes.
        Config::from_toml(&theme.config_text()).map_err(|e| format!("a setting has a value wexplorer does not take: {e}"))?;
        Ok(theme)
    }

    /// The theme's `theme.toml`.
    pub fn to_toml(&self) -> String {
        let mut out = String::new();
        let line = |out: &mut String, k: &str, v: &str| {
            if !v.is_empty() {
                out.push_str(&format!("{k} = {}\n", toml::Value::String(v.to_owned())));
            }
        };
        line(&mut out, "name", &self.name);
        line(&mut out, "author", &self.author);
        line(&mut out, "description", &self.description);
        out.push_str(&self.config_text());
        out
    }

    /// The settings as `config.toml` sections.
    fn config_text(&self) -> String {
        let mut out = String::new();
        let mut section = "";
        for (k, v) in &self.values {
            if k.section != section {
                section = k.section;
                out.push_str(&format!("\n[{section}]\n"));
            }
            out.push_str(&format!("{} = {v}\n", k.key));
        }
        out
    }

    /// The value of `section.key`, if the theme sets it.
    pub fn get(&self, section: &str, key: &str) -> Option<&toml::Value> {
        self.values.iter().find(|(k, _)| k.section == section && k.key == key).map(|(_, v)| v)
    }

    /// The files and folders inside the theme that it names.
    pub fn files(&self) -> Vec<String> {
        self.values
            .iter()
            .filter(|(k, _)| k.path)
            .filter_map(|(_, v)| v.as_str())
            .filter(|s| !NOT_FILES.contains(&s.trim()))
            .map(str::to_owned)
            .collect()
    }

    /// The changes to `config.toml` that apply the theme, whose files are
    /// in `dir`: every look setting set or reset, and its name noted.
    pub fn edits(&self, dir: &Path) -> Vec<Edit> {
        let mut edits: Vec<Edit> = KEYS
            .iter()
            .map(|k| match self.get(k.section, k.key) {
                Some(v) => {
                    let value = match v.as_str() {
                        Some(s) if k.path && !NOT_FILES.contains(&s.trim()) => {
                            let dir = dir.to_string_lossy();
                            let full = format!("{}\\{}", dir.trim_end_matches(['\\', '/']), s.trim().replace('/', "\\"));
                            toml::Value::String(full).to_string()
                        }
                        _ => v.to_string(),
                    };
                    Edit::Set { section: k.section, key: k.key, value }
                }
                None => Edit::Unset { section: k.section, key: k.key },
            })
            .collect();
        edits.push(Edit::Set { section: "theme", key: "name", value: toml::Value::String(self.name.clone()).to_string() });
        edits
    }

    /// The config this theme gives over the defaults (for a preview).
    pub fn preview(&self) -> Config {
        Config::from_toml(&self.config_text()).unwrap_or_default()
    }

    /// A theme of the look settings `config_text` sets, named `name`, and
    /// the files it names with the names they get inside the theme
    /// (`wallpaper.jpg`, `icons`...): what exporting the current look writes.
    pub fn from_config(config_text: &str, name: &str, author: &str) -> (ThemeFile, Vec<(String, String)>) {
        let table: toml::Table = config_text.parse().unwrap_or_default();
        let mut theme = ThemeFile { name: name.trim().to_owned(), author: author.trim().to_owned(), ..Default::default() };
        let mut files = Vec::new();
        for k in KEYS {
            let Some(v) = lookup(&table, k) else { continue };
            let v = match v.as_str() {
                Some(s) if k.path && !NOT_FILES.contains(&s.trim()) => {
                    let inside = inside_name(k, s);
                    files.push((s.to_owned(), inside.clone()));
                    toml::Value::String(inside)
                }
                _ => v.clone(),
            };
            theme.values.push((*k, v));
        }
        (theme, files)
    }
}

/// The name a file or folder gets inside an exported theme.
fn inside_name(k: &Key, source: &str) -> String {
    let ext = Path::new(source).extension().and_then(|e| e.to_str()).map(|e| format!(".{}", e.to_ascii_lowercase())).unwrap_or_default();
    match k.key {
        "icon_pack" => "icons".into(),
        "timed" => "timed".into(),
        "wallpaper_dark" => format!("wallpaper-dark{ext}"),
        "video" => format!("video{ext}"),
        _ => format!("wallpaper{ext}"),
    }
}

/// `k`'s value in a config table.
fn lookup<'a>(t: &'a toml::Table, k: &Key) -> Option<&'a toml::Value> {
    let mut table = t;
    for part in k.section.split('.') {
        table = table.get(part)?.as_table()?;
    }
    table.get(k.key)
}

/// The dotted names in `t` that are neither look settings nor the theme's
/// name and notes.
fn collect_unknown(t: &toml::Table, prefix: &str, out: &mut Vec<String>) {
    for (name, v) in t {
        if prefix.is_empty() && ["name", "author", "description"].contains(&name.as_str()) {
            continue;
        }
        let full = if prefix.is_empty() { name.clone() } else { format!("{prefix}.{name}") };
        match v.as_table() {
            Some(inner) => collect_unknown(inner, &full, out),
            None => {
                let known = KEYS.iter().any(|k| prefix == k.section && name == k.key);
                if !known {
                    out.push(full);
                }
            }
        }
    }
}

/// `p` is a relative path that stays inside the theme (or no file at all).
fn path_is_inside(p: &str) -> bool {
    let p = p.trim();
    if NOT_FILES.contains(&p) {
        return true;
    }
    // Windows paths: either slash separates.
    !p.contains(':') && !p.starts_with(['\\', '/']) && p.split(['\\', '/']).all(|part| !part.is_empty() && part != "." && part != "..")
}

/// `config_text` with `edits` made, comments and other lines kept.
pub fn apply_edits(config_text: &str, edits: &[Edit]) -> String {
    let mut text = config_text.to_owned();
    for e in edits {
        text = match e {
            Edit::Set { section, key, value } => config::set_value(&text, section, key, value),
            Edit::Unset { section, key } => config::unset_value(&text, section, key),
        };
    }
    text
}

/// A folder name for a theme called `name` (in the Themes folder).
pub fn folder_name(name: &str) -> String {
    let clean: String =
        name.trim().chars().map(|c| if c.is_alphanumeric() || c == ' ' || c == '-' || c == '_' { c } else { '-' }).collect();
    let clean = clean.trim().trim_matches('.').to_owned();
    if clean.is_empty() {
        "theme".into()
    } else {
        clean
    }
}

/// The themes that come with wexplorer: (file name, `theme.toml`).
pub const BUNDLED: &[(&str, &str)] = &[
    ("wexplorer", include_str!("../../../themes/wexplorer.toml")),
    ("graphite", include_str!("../../../themes/graphite.toml")),
    ("paper", include_str!("../../../themes/paper.toml")),
    ("aurora", include_str!("../../../themes/aurora.toml")),
    ("ember", include_str!("../../../themes/ember.toml")),
    ("ocean", include_str!("../../../themes/ocean.toml")),
];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bundled_themes_parse_and_hold_only_look_settings() {
        for (file, text) in BUNDLED {
            let t = ThemeFile::parse(text).unwrap_or_else(|e| panic!("{file}: {e}"));
            assert!(t.ignored.is_empty(), "{file}: {:?}", t.ignored);
            assert!(t.files().is_empty(), "{file} names files, but bundled themes ship none");
            let again = ThemeFile::parse(&t.to_toml()).unwrap();
            assert_eq!(again, t, "{file} round-trips");
        }
        // The first is the plain look: it resets everything.
        assert!(ThemeFile::parse(BUNDLED[0].1).unwrap().values.is_empty());
    }

    #[test]
    fn a_theme_needs_a_name_and_takes_only_valid_values() {
        assert!(ThemeFile::parse("[theme]\nmode = \"dark\"").is_err());
        assert!(ThemeFile::parse("name = \"x\"\n[theme]\nmode = \"purple\"").is_err());
        assert!(ThemeFile::parse("name = \"x\"\n[theme]\nglass = \"lots\"").is_err());
        let t = ThemeFile::parse("name = \"x\"\n[theme]\nmode = \"dark\"\nfoo = 1\n[shell]\nhotkeys = false").unwrap();
        assert_eq!(t.values.len(), 1);
        assert_eq!(t.ignored, vec!["shell.hotkeys".to_string(), "theme.foo".to_string()]);
    }

    #[test]
    fn files_must_stay_inside_the_theme() {
        let t = ThemeFile::parse(
            "name = \"x\"\n[desktop]\nwallpaper = '..\\..\\secret.jpg'\nvideo = 'C:\\Windows\\a.mp4'\ntimed = \"timed\"\n[theme]\nicon_pack = \"icons\"",
        )
        .unwrap();
        assert_eq!(t.files(), vec!["icons".to_string(), "timed".to_string()]);
        assert_eq!(t.ignored.len(), 2, "{:?}", t.ignored);
        // Our own picture is no file.
        let own = ThemeFile::parse("name = \"x\"\n[desktop]\nwallpaper = \"wexplorer\"").unwrap();
        assert!(own.files().is_empty());
    }

    #[test]
    fn applying_sets_what_it_holds_and_resets_the_rest() {
        let config = "[theme]\nmode = \"light\"\nroundness = 0.5\n\n[desktop]\nwallpaper = 'C:\\pics\\a.jpg'\nwidgets = true\n";
        let t = ThemeFile::parse(
            "name = \"Night\"\n[theme]\nmode = \"dark\"\n[theme.dark]\naccent = \"#3DDC97\"\n[desktop]\nwallpaper = \"pic.jpg\"",
        )
        .unwrap();
        let out = apply_edits(config, &t.edits(Path::new(r"C:\Users\me\AppData\Local\wexplorer\themes\Night")));
        let cfg = Config::from_toml(&out).unwrap();
        assert_eq!(cfg.theme.mode, crate::config::ThemeMode::Dark);
        assert_eq!(cfg.theme.roundness, 1.0, "reset: the theme does not set it");
        assert!(out.contains("# roundness = 0.5"), "the old line stays, commented: {out}");
        assert_eq!(cfg.theme.dark.accent, crate::Color::parse("#3DDC97"));
        assert_eq!(cfg.desktop.wallpaper, r"C:\Users\me\AppData\Local\wexplorer\themes\Night\pic.jpg");
        assert!(cfg.desktop.widgets, "settings that are not the look stay");
        assert_eq!(cfg.theme.name, "Night");
    }

    #[test]
    fn exporting_gathers_the_look_and_its_files() {
        let config = "[theme]\nmode = \"dark\"\nglass = 0.4\n[theme.dark]\nsurface = \"#101418\"\n[taskbar]\nstyle = \"dock\"\nheight = 40.0\n[desktop]\nwallpaper = 'D:\\Pictures\\Lake.JPG'\nwidgets = false\n";
        let (t, files) = ThemeFile::from_config(config, "Mine", "me");
        assert_eq!(t.name, "Mine");
        assert_eq!(t.get("taskbar", "style").and_then(|v| v.as_str()), Some("dock"));
        assert!(t.get("taskbar", "height").is_none(), "only the look");
        assert_eq!(t.get("desktop", "wallpaper").and_then(|v| v.as_str()), Some("wallpaper.jpg"));
        assert_eq!(files, vec![(r"D:\Pictures\Lake.JPG".to_string(), "wallpaper.jpg".to_string())]);
        let back = ThemeFile::parse(&t.to_toml()).unwrap();
        assert_eq!(back.values, t.values);
    }

    #[test]
    fn folder_names_are_safe() {
        assert_eq!(folder_name("Aurora"), "Aurora");
        assert_eq!(folder_name("../../x"), "------x");
        assert_eq!(folder_name("a:b*c"), "a-b-c");
        assert_eq!(folder_name("  "), "theme");
    }
}
