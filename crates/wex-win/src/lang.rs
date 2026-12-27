//! The display language (M27): Windows' preferred languages, the
//! `shell.language` setting, and the person's own `translations.toml`.

use std::path::PathBuf;

use wex_core::i18n::{self, Lang};
use windows::core::PWSTR;
use windows::Win32::Globalization::{GetUserPreferredUILanguages, MUI_LANGUAGE_NAME};

/// Windows' display languages, most preferred first ("fr-FR", "en-US").
pub fn ui_languages() -> Vec<String> {
    let mut count = 0u32;
    let mut len = 0u32;
    unsafe {
        if GetUserPreferredUILanguages(MUI_LANGUAGE_NAME, &mut count, None, &mut len).is_err() || len == 0 {
            return Vec::new();
        }
        let mut buf = vec![0u16; len as usize];
        if GetUserPreferredUILanguages(MUI_LANGUAGE_NAME, &mut count, Some(PWSTR(buf.as_mut_ptr())), &mut len).is_err() {
            return Vec::new();
        }
        // A double-NUL-terminated list.
        buf.split(|c| *c == 0).filter(|s| !s.is_empty()).map(String::from_utf16_lossy).collect()
    }
}

/// `%APPDATA%\wexplorer\translations.toml`: the person's own fixes.
pub fn overrides_file() -> PathBuf {
    std::env::var_os("APPDATA").map(PathBuf::from).unwrap_or_else(std::env::temp_dir).join("wexplorer").join("translations.toml")
}

/// Show strings in the language `setting` ("auto" or a code) asks for,
/// with the person's fixes. `WEX_LANG` (a code) wins, for tests. Returns
/// the language and what was wrong with the fixes file, if anything.
pub fn apply(setting: &str) -> (Lang, Option<String>) {
    let forced = std::env::var("WEX_LANG").ok().filter(|s| !s.trim().is_empty());
    let l = Lang::resolve(forced.as_deref().unwrap_or(setting), &ui_languages());
    i18n::set_lang(l);
    let problem = match std::fs::read_to_string(overrides_file()) {
        Ok(text) => i18n::load_overrides(&text).err(),
        Err(_) => {
            let _ = i18n::load_overrides("");
            None
        }
    };
    (l, problem)
}
