//! Self-test of M11, the Settings app: it opens from Start on its home
//! page, the rail switches pages, a switch and a chip write config.toml
//! (one line each) and apply at once, search finds settings across pages,
//! light/dark on the home page changes the look, `--settings PAGE` from a
//! second process lands on that page, and the window closes cleanly.

use std::cell::RefCell;
use std::time::Instant;

use windows::Win32::Foundation::{HWND, LPARAM, POINT, WPARAM};
use windows::Win32::Graphics::Gdi::ClientToScreen;
use windows::Win32::UI::Input::KeyboardAndMouse::{VK_CONTROL, VK_ESCAPE, VK_F};
use windows::Win32::UI::WindowsAndMessaging::{PostMessageW, SetForegroundWindow, WM_CLOSE};

use wex_core::config::{Config, ThemeMode};
use wex_core::settings::{self as model, Control, PageId, Value, PAGES};
use wex_core::Rect;

use super::log;
use super::selftest::{click_at, key, key_event, send, type_text, SelfTest, M11};
use super::settings::{Hit, SettingsWindow};
use super::shell::Shell;

/// Surface mode's stage comes next.
const AFTER: u32 = super::selftest::SURFACE;

#[derive(Default)]
struct Ctx {
    hwnd: Option<HWND>,
    raw: Option<Config>,
    /// A setting's value before the test changed it.
    before: Option<Value>,
}

thread_local! {
    static CTX: RefCell<Ctx> = RefCell::new(Ctx::default());
}

fn ctx<R>(f: impl FnOnce(&mut Ctx) -> R) -> R {
    CTX.with(|c| f(&mut c.borrow_mut()))
}

fn window(sh: &mut Shell) -> Option<&mut SettingsWindow> {
    let h = ctx(|c| c.hwnd)?;
    sh.sw(h)
}

/// The middle of `r` (DIPs on the window) on the screen.
fn screen(sw: &SettingsWindow, r: Rect) -> (i32, i32) {
    let s = sw.scale();
    let mut pt = POINT { x: ((r.x + r.w / 2.0) * s) as i32, y: ((r.y + r.h / 2.0) * s) as i32 };
    unsafe {
        let _ = ClientToScreen(sw.hwnd, &mut pt);
    }
    (pt.x, pt.y)
}

/// Click `r` on the settings window, in front first.
fn click(sw: &SettingsWindow, r: Rect) {
    unsafe {
        let _ = SetForegroundWindow(sw.hwnd);
    }
    let (x, y) = screen(sw, r);
    click_at(x, y);
}

/// The row showing `section.key`, with where its control is on the window.
/// A setting's row, scrolled into view, and its control on the window.
fn row(sw: &mut SettingsWindow, section: &str, key: &str) -> Option<(usize, Rect)> {
    let i = sw.layout.rows.iter().position(|r| r.setting.section == section && r.setting.key == key)?;
    let r = sw.place(sw.layout.rows[i].control);
    let view = sw.frame.content;
    if r.y < view.y || r.bottom() > view.bottom() {
        sw.scroll += r.y - view.y - view.h / 3.0;
        sw.clamp_scroll();
        super::shell::invalidate(sw.hwnd);
    }
    Some((i, sw.place(sw.layout.rows[i].control)))
}

fn file_has(sh: &Shell, line: &str) -> bool {
    std::fs::read_to_string(&sh.cfg_path).unwrap_or_default().lines().any(|l| l.trim().starts_with(line))
}

fn names(sh: &mut Shell, h: HWND, want: &[&str]) -> (bool, String) {
    let tree = sh.settings_a11y(h);
    let missing: Vec<&str> = want.iter().copied().filter(|n| tree.as_ref().is_none_or(|t| t.find_by_name(n).is_none())).collect();
    (missing.is_empty(), if missing.is_empty() { String::new() } else { format!("missing {missing:?}") })
}

pub fn step(sh: &mut Shell, st: &mut SelfTest) {
    let s = st.step - M11;
    match s {
        0 => {
            ctx(|c| *c = Ctx::default());
            sh.close_menu();
            ctx(|c| c.raw = Some(sh.cfg_raw.clone()));
            // From Start's Settings button, as a user would.
            sh.show_start(false);
            let t0 = Instant::now();
            sh.start_activate(super::startmenu::Target::Settings, false);
            let ms = t0.elapsed().as_secs_f64() * 1000.0;
            let h = sh.settings.first().map(|w| w.hwnd);
            ctx(|c| c.hwnd = h);
            st.check("settings_opens_from_start", h.is_some() && !sh.start_visible(), format!("{ms:.0} ms to open"));
            if h.is_none() {
                return st.goto(M11 + 20);
            }
            // Opening it again brings the same window back.
            let again = sh.open_settings(None);
            st.check("settings_single_window", again == h && sh.settings.len() == 1, format!("{} windows", sh.settings.len()));
            st.next();
        }
        1 if st.waited(1500) => {
            let Some(h) = ctx(|c| c.hwnd) else { return st.goto(M11 + 20) };
            let (ok, detail) =
                names(sh, h, &["Dynamic colour", "Wi-Fi", "Rename", "Light mode", "Dark mode", "Auto mode", "Taskbar", "Find a setting"]);
            st.check("settings_home_dashboard", ok, detail);
            let Some(sw) = window(sh) else { return st.goto(M11 + 20) };
            let (paints, ms) = (sw.stats.paints, sw.stats.last_paint_ms);
            st.check("settings_paints_fast", paints > 0 && ms < 40.0, format!("{paints} frames, last {ms:.1} ms"));
            let cards = [sw.home.device, sw.home.update, sw.home.color, sw.home.wifi]
                .iter()
                .chain(&sw.home.tiles)
                .all(|r| r.w > 100.0 && r.h > 60.0);
            st.check("settings_home_cards_laid_out", cards, format!("{:?}", sw.home));
            st.shot(sh, "m11-settings-home");
            // The welcome card: first on Home, named for screen readers,
            // and gone for good after Got it.
            if let Some(sw) = window(sh) {
                sw.welcome = true;
                sw.relayout();
            }
            let first = window(sh).is_some_and(|w| w.home.welcome.h > 0.0 && w.home.device.y > w.home.welcome.bottom());
            let (named, detail) = names(sh, h, &["Welcome to wexplorer", "Got it", "Switch to Windows Explorer"]);
            // Every node of the page has its own id (the card's group once
            // shared the colour card's, which hid that one).
            let dupes = sh.settings_a11y(h).map_or(0, |t| {
                let mut ids: Vec<u32> = t.nodes.iter().map(|n| n.id).collect();
                let n = ids.len();
                ids.sort_unstable();
                ids.dedup();
                n - ids.len()
            });
            let (also, detail2) = names(sh, h, &["Dynamic colour", "Wi-Fi"]);
            let (named, detail) = (named && also && dupes == 0, format!("{detail} {detail2} {dupes} repeated ids"));
            sh.settings_activate(h, Hit::Welcome(0));
            let gone = window(sh).is_some_and(|w| !w.welcome && w.home.welcome.h == 0.0) && !super::settings::welcome_due();
            st.check("settings_welcome_card", first && named && gone, format!("first {first}, gone {gone} {detail}"));
            // The rail: Taskbar.
            let Some(sw) = window(sh) else { return st.goto(M11 + 20) };
            let i = PAGES.iter().position(|p| p.id == PageId::Taskbar).unwrap_or(2);
            let r = sw.frame.nav[i];
            click(sw, r);
            st.next();
        }
        2 if st.waited(1000) => {
            let Some(sw) = window(sh) else { return st.goto(M11 + 20) };
            st.check("settings_rail_switches_page", sw.page == PageId::Taskbar, format!("{:?}", sw.page));
            // A switch: the search button.
            let Some((_, r)) = row(sw, "taskbar", "search_button") else {
                st.check("settings_switch_writes_config", false, "no search_button row");
                return st.goto(M11 + 20);
            };
            let before = sh.setting_value(model::find("taskbar.search_button").unwrap_or(&model::MODE));
            ctx(|c| c.before = before);
            let Some(sw) = window(sh) else { return st.goto(M11 + 20) };
            click(sw, r);
            st.next();
        }
        3 if st.waited(1000) => {
            let before = ctx(|c| c.before.clone()).is_some_and(|v| v.as_bool());
            let now = sh.cfg_raw.taskbar.search_button;
            let line = format!("search_button = {}", !before);
            let saved = file_has(sh, &line);
            st.check("settings_switch_writes_config", now != before && saved, format!("{before} -> {now}, file has {line:?}: {saved}"));
            st.shot(sh, "m11-settings-taskbar");
            // Put it back, then a chip: the running-app mark.
            let Some(sw) = window(sh) else { return st.goto(M11 + 20) };
            if let Some((_, r)) = row(sw, "taskbar", "search_button") {
                click(sw, r);
            }
            st.next();
        }
        4 if st.waited(800) => {
            let Some(sw) = window(sh) else { return st.goto(M11 + 20) };
            let Some((i, _)) = row(sw, "taskbar", "indicator_style") else {
                st.check("settings_chip_writes_config", false, "no indicator_style row");
                return st.goto(M11 + 20);
            };
            let s = sw.layout.rows[i].setting;
            let Control::Choice(opts) = s.control else { return st.goto(M11 + 20) };
            let chips = sw.layout.rows[i].chips.clone();
            let before = sh.setting_value(s).map(|v| v.as_str().to_owned()).unwrap_or_default();
            let k = opts.iter().position(|o| o.0 != before).unwrap_or(0);
            ctx(|c| c.before = Some(Value::Str(before)));
            let Some(sw) = window(sh) else { return st.goto(M11 + 20) };
            let r = sw.place(chips[k]);
            click(sw, r);
            st.counter = k as u32;
            st.next();
        }
        5 if st.waited(1000) => {
            let before = ctx(|c| c.before.clone()).map(|v| v.as_str().to_owned()).unwrap_or_default();
            let s = model::find("taskbar.indicator_style");
            let now = s.and_then(|s| sh.setting_value(s)).map(|v| v.as_str().to_owned()).unwrap_or_default();
            let saved = file_has(sh, &format!("indicator_style = \"{now}\""));
            st.check("settings_chip_writes_config", now != before && saved, format!("{before:?} -> {now:?}, saved {saved}"));
            // Back as it was.
            if let Some(s) = s {
                sh.set_setting(s, Value::Str(before));
            }
            // Search from the keyboard: Ctrl+F, then type.
            let Some(sw) = window(sh) else { return st.goto(M11 + 20) };
            unsafe {
                let _ = SetForegroundWindow(sw.hwnd);
            }
            send(&[key_event(VK_CONTROL, false), key_event(VK_F, false), key_event(VK_F, true), key_event(VK_CONTROL, true)]);
            type_text("taskbar style");
            st.next();
        }
        6 if st.waited(1200) => {
            let Some(sw) = window(sh) else { return st.goto(M11 + 20) };
            let q = sw.query();
            let found = sw.layout.rows.first().map(|r| r.setting.path());
            st.check(
                "settings_search_finds",
                q == "taskbar style" && found.as_deref() == Some("taskbar.style"),
                format!("query {q:?}, first {found:?}, {} rows, {} links", sw.layout.rows.len(), sw.links.len()),
            );
            st.shot(sh, "m11-settings-search");
            key(VK_ESCAPE);
            st.next();
        }
        7 if st.waited(800) => {
            let Some(sw) = window(sh) else { return st.goto(M11 + 20) };
            st.check("settings_search_clears", !sw.searching(), format!("{:?}", sw.query()));
            // Home, then Dark on its light/dark/auto control.
            let h = sw.hwnd;
            sh.settings_go(h, PageId::Home);
            let Some(sw) = window(sh) else { return st.goto(M11 + 20) };
            let r = sw.frame.mode[1];
            click(sw, r);
            st.next();
        }
        8 if st.waited(1500) => {
            let dark = sh.cfg_raw.theme.mode == ThemeMode::Dark && sh.cfg.theme.files.dark;
            st.check("settings_dark_mode", dark && file_has(sh, "mode = \"dark\""), format!("{:?}", sh.cfg_raw.theme.mode));
            st.shot(sh, "m11-settings-dark");
            // A page in dark too.
            if let Some(h) = ctx(|c| c.hwnd) {
                sh.settings_go(h, PageId::Personalization);
            }
            st.next();
        }
        9 if st.waited(1200) => {
            st.shot(sh, "m11-settings-personalization-dark");
            let Some(sw) = window(sh) else { return st.goto(M11 + 20) };
            let h = sw.hwnd;
            sh.settings_go(h, PageId::Home);
            let Some(sw) = window(sh) else { return st.goto(M11 + 20) };
            let r = sw.frame.mode[2];
            click(sw, r);
            // `--settings weather` from a second process.
            let exe = std::env::current_exe().unwrap_or_default();
            if let Err(e) = std::process::Command::new(exe).args(["--settings", "weather"]).spawn() {
                log::warn(&format!("self-test: --settings: {e}"));
            }
            st.next();
        }
        10 => {
            let page = window(sh).map(|w| w.page);
            if page == Some(PageId::Weather) || st.waited(10_000) {
                st.check("settings_forwarded_to_shell", page == Some(PageId::Weather), format!("{page:?}, {} windows", sh.settings.len()));
                st.check("settings_auto_mode_back", sh.cfg_raw.theme.mode == ThemeMode::Auto, format!("{:?}", sh.cfg_raw.theme.mode));
                let Some(h) = ctx(|c| c.hwnd) else { return st.goto(M11 + 20) };
                let (ok, detail) = names(sh, h, &["Weather", "City"]);
                st.check("settings_a11y_names", ok, detail);
                // The Edit button on the Shell page stays for those who want the file.
                sh.settings_go(h, PageId::Shell);
                let edit = window(sh).is_some_and(|w| w.focusables().iter().any(|(h, _)| *h == Hit::EditConfig));
                st.check("settings_shell_page_edit_button", edit, "");
                st.goto(M11 + 20);
            }
        }
        20 => {
            if let Some(h) = ctx(|c| c.hwnd.take()) {
                unsafe {
                    let _ = PostMessageW(Some(h), WM_CLOSE, WPARAM(0), LPARAM(0));
                }
            }
            st.next();
        }
        21 if st.waited(800) => {
            st.check("settings_window_closes", sh.settings.is_empty(), format!("{} left", sh.settings.len()));
            if let Some(raw) = ctx(|c| c.raw.take()) {
                if sh.cfg_raw.theme.mode != raw.theme.mode {
                    sh.set_config(raw);
                }
            }
            st.goto(AFTER);
        }
        _ => {}
    }
}
