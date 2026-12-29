//! Self-test stage: customization (M32).
//!
//! Settings' Themes card lists the bundled themes; applying one sets its
//! look and marks it in use; corners and text size change live; the
//! current look saved as a `.wextheme`, handed to the shell as
//! `wexplorer --theme FILE` would, lands in the Themes folder and is
//! applied; a broken theme file is refused with a note; the default theme
//! puts the look back. An icon pack's pictures stand in for folder and file
//! icons in Files and for the shell's symbols, and go when it is unset.
//! The config file is restored at the end.

use std::cell::RefCell;
use std::path::PathBuf;

use windows::Win32::Foundation::{LPARAM, WPARAM};
use windows::Win32::System::DataExchange::COPYDATASTRUCT;
use windows::Win32::UI::WindowsAndMessaging::{PostMessageW, WM_CLOSE};

use wex_core::config::{self, Config};
use wex_core::settings::PageId;

use super::openfolder::COPYDATA_THEME;
use super::selftest::{SelfTest, AFTER, M32};
use super::shell::Shell;
use super::themes;

const SAVED_NAME: &str = "Selftest look";

#[derive(Default)]
struct Ctx {
    /// The config file as it was.
    text_was: Option<String>,
    file: Option<PathBuf>,
    /// The Files window open on the icon pack's test folder.
    files: Option<windows::Win32::Foundation::HWND>,
}

thread_local! {
    static CTX: RefCell<Ctx> = RefCell::new(Ctx::default());
}

fn ctx<R>(f: impl FnOnce(&mut Ctx) -> R) -> R {
    CTX.with(|c| f(&mut c.borrow_mut()))
}

fn hand_over(sh: &mut Shell, path: &std::path::Path) -> bool {
    let data: Vec<u16> = path.to_string_lossy().encode_utf16().collect();
    let cds = COPYDATASTRUCT { dwData: COPYDATA_THEME, cbData: (data.len() * 2) as u32, lpData: data.as_ptr() as *mut _ };
    sh.open_copydata(&cds)
}

fn note(sh: &Shell) -> String {
    sh.settings.first().map(|sw| sw.theme_note.clone()).unwrap_or_default()
}

pub fn step(sh: &mut Shell, st: &mut SelfTest) {
    let s = st.step - M32;
    match s {
        0 => {
            ctx(|c| *c = Ctx::default());
            let text = std::fs::read_to_string(&sh.cfg_path).unwrap_or_default();
            ctx(|c| c.text_was = Some(text));
            sh.open_settings(Some(PageId::Personalization));
            st.next();
        }
        1 if st.waited(900) => {
            let (n, card, names) = sh
                .settings
                .first()
                .map(|sw| (sw.themes.len(), sw.themes_card.h, sw.themes.iter().map(|t| t.entry.file.name.clone()).collect::<Vec<_>>()))
                .unwrap_or_default();
            st.check(
                "themes_card_lists_the_bundled_themes",
                n >= wex_core::look::BUNDLED.len() && card > 0.0,
                format!("{n} themes ({}), card {card:.0} px high", names.join(", ")),
            );
            let graphite =
                sh.settings.first().and_then(|sw| sw.themes.iter().find(|t| t.entry.file.name == "Graphite")).map(|t| t.entry.clone());
            let before = sh.cfg.theme.tokens.content;
            let applied = graphite.map(|g| sh.apply_theme(&g)).unwrap_or(false);
            let in_use = sh.settings.first().is_some_and(|sw| sw.themes.iter().any(|t| t.in_use && t.entry.file.name == "Graphite"));
            st.check(
                "applying_a_theme_sets_its_look",
                applied && sh.cfg_raw.theme.name == "Graphite" && in_use,
                format!(
                    "applied {applied}, theme.name {:?}, marked in use {in_use}, content colour {:?} -> {:?}",
                    sh.cfg_raw.theme.name, before, sh.cfg.theme.tokens.content
                ),
            );
            st.next();
        }
        2 if st.waited(600) => {
            let ok = sh.edit_config_text(
                |t| {
                    let t = config::set_value(t, "theme", "roundness", "0.5");
                    config::set_value(&t, "theme", "text_scale", "1.1")
                },
                "corners and text size (self-test)",
            );
            let (r, ts) = (wex_win::gfx::roundness(), wex_win::gfx::text_scale());
            st.check(
                "corners_and_text_size_change_live",
                ok && (r - 0.5).abs() < 1e-3 && (ts - 1.1).abs() < 1e-3,
                format!("saved {ok}, painter roundness {r}, text scale {ts}"),
            );
            // Save this look as a theme file.
            let out = st.dir.join(format!("selftest.{}", wex_core::look::EXTENSION));
            let _ = std::fs::remove_file(&out);
            let text = std::fs::read_to_string(&sh.cfg_path).unwrap_or_default();
            let r = themes::export(&text, SAVED_NAME, &out);
            let size = std::fs::metadata(&out).map(|m| m.len()).unwrap_or(0);
            st.check("the_look_saves_as_a_theme_file", r.is_ok() && size > 0, format!("{r:?}, {size} bytes"));
            ctx(|c| c.file = Some(out));
            // Something else in use, so the theme's own values show when it comes back.
            let plain = themes::list().into_iter().find(|t| t.file.name == "Paper");
            if let Some(p) = plain {
                sh.apply_theme(&p);
            }
            st.next();
        }
        3 if st.waited(600) => {
            let Some(file) = ctx(|c| c.file.clone()) else { return st.goto(M32 + 8) };
            let took = hand_over(sh, &file);
            st.check("the_shell_takes_a_theme_file", took, format!("{}", file.display()));
            st.next();
        }
        4 => {
            let dir = themes::themes_dir().join(wex_core::look::folder_name(SAVED_NAME));
            let done = sh.cfg_raw.theme.name == SAVED_NAME && dir.join(wex_core::look::MANIFEST).is_file();
            if done || st.waited(10_000) {
                st.check(
                    "a_theme_file_installs_and_applies",
                    done && (sh.cfg_raw.theme.roundness - 0.5).abs() < 1e-3 && (sh.cfg_raw.theme.text_scale - 1.1).abs() < 1e-3,
                    format!(
                        "theme.name {:?}, folder {} ({}), roundness {}, text scale {}; note {:?}",
                        sh.cfg_raw.theme.name,
                        dir.display(),
                        dir.exists(),
                        sh.cfg_raw.theme.roundness,
                        sh.cfg_raw.theme.text_scale,
                        note(sh)
                    ),
                );
                let _ = std::fs::remove_dir_all(&dir);
                // A file that is not a theme.
                let bad = st.dir.join("broken.wextheme");
                let _ = std::fs::write(&bad, b"not a zip at all");
                hand_over(sh, &bad);
                st.next();
            }
        }
        5 => {
            let n = note(sh);
            let refused = !n.is_empty() && sh.cfg_raw.theme.name == SAVED_NAME;
            if refused || st.waited(6000) {
                st.check("a_broken_theme_file_is_refused", refused, format!("note {n:?}, theme.name {:?}", sh.cfg_raw.theme.name));
                st.next();
            }
        }
        // An icon pack: folders, files and a shell symbol.
        6 => {
            let pack = st.dir.join("selftest-pack");
            let _ = std::fs::create_dir_all(pack.join("ui"));
            let square = |fill: &str| {
                format!("<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"24\" height=\"24\"><rect x=\"2\" y=\"2\" width=\"20\" height=\"20\" fill=\"{fill}\"/></svg>")
            };
            let _ = std::fs::write(pack.join("folder.svg"), square("#ff0000"));
            let _ = std::fs::write(pack.join("file.svg"), square("#0000ff"));
            let _ = std::fs::write(pack.join("ui").join("file_open.svg"), square("#000000"));
            let _ = std::fs::write(pack.join(wex_core::iconpack::MANIFEST), "name = \"Self-test\"\n");
            let docs = st.dir.join("pack-files");
            let _ = std::fs::create_dir_all(docs.join("inner"));
            let _ = std::fs::write(docs.join("notes.txt"), b"x");
            let value = format!("'{}'", pack.display());
            sh.edit_config_text(|t| config::set_value(t, "theme", "icon_pack", &value), "icon pack (self-test)");
            let h = sh.open_folder_window(&docs.display().to_string());
            ctx(|c| c.files = h);
            if let Some(h) = sh.settings.first().map(|sw| sw.hwnd) {
                super::shell::invalidate(h);
            }
            st.next();
        }
        7 if st.waited(2500) => {
            let loaded = super::packicons::current().map(|l| (l.pack.name.clone(), l.pack.len()));
            let docs = st.dir.join("pack-files");
            let wic: Option<windows::Win32::Graphics::Imaging::IWICImagingFactory> = unsafe {
                windows::Win32::System::Com::CoCreateInstance(
                    &windows::Win32::Graphics::Imaging::CLSID_WICImagingFactory,
                    None,
                    windows::Win32::System::Com::CLSCTX_INPROC_SERVER,
                )
                .ok()
            };
            // The folder picture drawn: red in its middle.
            let red =
                wic.as_ref().and_then(|w| super::packicons::pixels_for(w, &docs.join("inner").display().to_string(), true, 32)).map(|p| {
                    let i = ((16 * 32 + 16) * 4) as usize;
                    (p[i], p[i + 1], p[i + 2], p[i + 3])
                });
            let h = ctx(|c| c.files);
            let fw = sh.folders.iter().find(|f| Some(f.hwnd) == h);
            let icons = fw.map(|f| f.icons.iter().filter(|(k, b)| k.ends_with("|<folder>") && b.is_some()).count()).unwrap_or(0);
            st.check(
                "an_icon_pack_draws_folders_and_files",
                loaded.is_some() && red == Some((0, 0, 255, 255)) && icons > 0,
                format!("pack {loaded:?}, folder picture's middle (BGRA) {red:?}, folder icons in Files {icons}, window {}", fw.is_some()),
            );
            let drawn = sh.gfx.symbol_pictures();
            st.check("an_icon_pack_draws_the_shell_symbols", drawn > 0, format!("{drawn} symbol pictures drawn"));
            sh.edit_config_text(|t| config::unset_value(t, "theme", "icon_pack"), "no icon pack (self-test)");
            st.check("no_icon_pack_brings_windows_icons_back", super::packicons::current().is_none(), String::new());
            if let Some(h) = h {
                unsafe {
                    let _ = PostMessageW(Some(h), WM_CLOSE, WPARAM(0), LPARAM(0));
                }
            }
            st.next();
        }
        8 => {
            // The default theme puts the look back.
            if let Some(d) = themes::list().into_iter().find(|t| t.file.name == "wexplorer") {
                sh.apply_theme(&d);
            }
            let text = std::fs::read_to_string(&sh.cfg_path).unwrap_or_default();
            let restored = Config::from_toml(&text).ok();
            st.check(
                "the_default_theme_resets_the_look",
                restored.as_ref().is_some_and(|c| c.theme.roundness == 1.0 && c.theme.text_scale == 1.0 && c.theme.light.accent.is_none()),
                format!(
                    "theme.name {:?}, roundness {}, text scale {}",
                    sh.cfg_raw.theme.name, sh.cfg_raw.theme.roundness, sh.cfg_raw.theme.text_scale
                ),
            );
            if let Some(was) = ctx(|c| c.text_was.take()) {
                let _ = std::fs::write(&sh.cfg_path, &was);
                if let Ok(cfg) = Config::from_toml(&was) {
                    sh.apply_config(cfg, true);
                }
            }
            for sw in &sh.settings {
                unsafe {
                    let _ = PostMessageW(Some(sw.hwnd), WM_CLOSE, WPARAM(0), LPARAM(0));
                }
            }
            st.next();
        }
        9 if st.waited(800) => st.goto(AFTER),
        _ => {}
    }
}
