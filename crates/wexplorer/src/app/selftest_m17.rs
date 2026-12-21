//! Self-test stage: the command palette, window tools and self-update
//! (M17). Alt+Space opens the palette; it finds apps and answers sums,
//! and Enter copies the answer. Win+Ctrl+T keeps Notepad on top and lets
//! it go. Win+Shift+C picks a colour off the frozen screen, Win+Shift+T
//! reads the palette's own text back, and the update check answers.

use std::cell::RefCell;

use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::UI::Input::KeyboardAndMouse::{VIRTUAL_KEY, VK_C, VK_LCONTROL, VK_LMENU, VK_LSHIFT, VK_LWIN, VK_SPACE, VK_T};
use windows::Win32::UI::WindowsAndMessaging::{PostMessageW, WM_CLOSE};

use wex_core::keys::Command;
use wex_core::palette::Kind;
use wex_core::snip::Purpose;
use wex_core::tools;
use wex_win::window;

use super::launch::{self, Origin};
use super::selftest::{key_event, send, SelfTest, AFTER, M17};
use super::shell::Shell;
use super::sysactions::bring_to_front;
use super::tracker;
use super::wintools::is_topmost;

const PAL: u32 = 0;
const TOOLS: u32 = 20;
const PICK: u32 = 30;
const OCR: u32 = 40;
const UPDATE: u32 = 50;
const DONE: u32 = 90;
/// What the palette shows for the text-from-screen step to read back.
const WORDS: &str = "WEXPLORER PALETTE 2468";

#[derive(Default)]
struct Ctx {
    notepads_before: Vec<HWND>,
    win: Option<HWND>,
    /// Where the palette was when the screen was frozen.
    palette_rect: Option<wex_core::geom::PxRect>,
}

thread_local! {
    static CTX: RefCell<Ctx> = RefCell::new(Ctx::default());
}

fn ctx<R>(f: impl FnOnce(&mut Ctx) -> R) -> R {
    CTX.with(|c| f(&mut c.borrow_mut()))
}

fn notepads(sh: &Shell) -> Vec<HWND> {
    SelfTest::find_notepads(sh).into_iter().map(tracker::hwnd_of).collect()
}

/// The keys as a person presses them (with the shell's keyboard hook),
/// else the command they make.
fn press(sh: &mut Shell, keys: &[VIRTUAL_KEY], cmd: Command) {
    if sh.winkey.is_some() {
        let mut v: Vec<_> = keys.iter().map(|k| key_event(*k, false)).collect();
        v.extend(keys.iter().rev().map(|k| key_event(*k, true)));
        send(&v);
    } else {
        sh.key_command(cmd);
    }
}

fn titles(sh: &Shell) -> Vec<(Kind, String)> {
    sh.palette.as_ref().map(|p| p.items.iter().map(|i| (i.kind, i.title.clone())).collect()).unwrap_or_default()
}

pub fn step(sh: &mut Shell, st: &mut SelfTest) {
    let n = st.step - M17;
    match n {
        PAL if st.waited(500) => {
            sh.close_flyout();
            sh.close_center();
            sh.hide_start();
            sh.close_all_toasts();
            ctx(|c| *c = Ctx::default());
            press(sh, &[VK_LMENU, VK_SPACE], Command::Palette);
            st.next();
        }
        1 if st.waited(800) => {
            let items = titles(sh);
            st.check(
                "palette_opens",
                sh.palette_is_open() && !items.is_empty(),
                format!("Alt+Space: open {}, {} items: {:?}", sh.palette_is_open(), items.len(), items.iter().take(4).collect::<Vec<_>>()),
            );
            st.shot(sh, "m17-01-palette");
            sh.close_palette();
            sh.open_palette("notepad");
            st.next();
        }
        2 if st.waited(600) => {
            let items = titles(sh);
            st.check(
                "palette_finds_apps",
                items.iter().any(|(k, t)| *k == Kind::App && t.to_lowercase().contains("notepad")),
                format!("\"notepad\": {:?}", items.iter().take(5).collect::<Vec<_>>()),
            );
            st.shot(sh, "m17-02-palette-apps");
            sh.close_palette();
            sh.open_palette("2+3*4");
            st.next();
        }
        3 if st.waited(600) => {
            let items = titles(sh);
            let first = items.first().cloned();
            st.check(
                "palette_answers_sums",
                first.as_ref().is_some_and(|(k, t)| *k == Kind::Answer && t == "= 14"),
                format!("\"2+3*4\": {first:?}"),
            );
            st.shot(sh, "m17-03-palette-calc");
            if sh.palette.as_ref().is_some_and(|p| !p.items.is_empty()) {
                sh.palette_choose(0, false);
            }
            st.next();
        }
        4 if st.waited(500) => {
            let text = wex_win::clipboard::get_text(sh.controller).unwrap_or_default();
            st.check(
                "palette_copies_answer",
                text == "14" && !sh.palette_is_open(),
                format!("clipboard {text:?}, open {}", sh.palette_is_open()),
            );
            st.goto(M17 + TOOLS);
        }
        // Always on top, with Notepad.
        TOOLS => {
            ctx(|c| c.notepads_before = notepads(sh));
            launch::spawn(launch::request("notepad.exe", "", Origin::SelfTest), sh.controller);
            st.next();
        }
        21 => {
            let before = ctx(|c| c.notepads_before.clone());
            let new: Vec<HWND> = notepads(sh).into_iter().filter(|h| !before.contains(h)).collect();
            if let Some(h) = new.first().copied().filter(|_| st.waited(1500)) {
                ctx(|c| c.win = Some(h));
                bring_to_front(h);
                st.next();
            } else if st.waited(20_000) {
                st.check("window_kept_on_top", false, "no new Notepad window after 20 s");
                st.goto(M17 + PICK);
            }
        }
        22 if st.waited(800) => {
            press(sh, &[VK_LWIN, VK_LCONTROL, VK_T], Command::OnTop);
            st.next();
        }
        23 if st.waited(600) => {
            let h = ctx(|c| c.win).unwrap_or_default();
            let on = is_topmost(h) && sh.on_top.contains(&(h.0 as isize));
            st.shot(sh, "m17-04-on-top");
            if on {
                bring_to_front(h);
                press(sh, &[VK_LWIN, VK_LCONTROL, VK_T], Command::OnTop);
            }
            st.check("window_kept_on_top", on, format!("topmost {}, tracked {}", is_topmost(h), sh.on_top.contains(&(h.0 as isize))));
            st.next();
        }
        24 if st.waited(600) => {
            let h = ctx(|c| c.win).unwrap_or_default();
            st.check("window_let_go", !is_topmost(h) && !sh.on_top.contains(&(h.0 as isize)), format!("topmost {}", is_topmost(h)));
            st.goto(M17 + PICK);
        }
        // The colour picker: the loupe, and a click copies the colour.
        PICK => {
            sh.selftest_holds_snip = true;
            press(sh, &[VK_LWIN, VK_LSHIFT, VK_C], Command::ColorPicker);
            st.next();
        }
        31 if st.waited(1000) => {
            let open = sh.snip.as_ref().map(|s| s.purpose);
            st.check("color_picker_opens", open == Some(Purpose::Color), format!("Win+Shift+C: {open:?}"));
            st.shot(sh, "m17-05-color-picker");
            let m = window::primary_monitor().map(|m| m.bounds).unwrap_or_default();
            let at = (m.left + m.width() / 2, m.top + m.height() / 3);
            let want = sh.snip.as_ref().and_then(|s| s.color_at_screen(at.0, at.1));
            sh.pick_color(at);
            let want = want.map(|(r, g, b)| tools::format_color(r, g, b, tools::ColorFormat::parse(&sh.cfg.tools.color_format)));
            let text = wex_win::clipboard::get_text(sh.controller).unwrap_or_default();
            st.check(
                "color_picker_copies",
                want.as_ref().is_some_and(|w| *w == text) && sh.snip.is_none(),
                format!("copied {text:?}, the screen there {want:?}"),
            );
            st.goto(M17 + OCR);
        }
        // Text from the screen: the palette's own words read back.
        OCR => {
            sh.last_ocr = None;
            sh.open_palette(WORDS);
            st.next();
        }
        41 if st.waited(700) => {
            let r = sh.palette.as_ref().map(|p| window::window_rect(p.hwnd));
            ctx(|c| c.palette_rect = r);
            press(sh, &[VK_LWIN, VK_LSHIFT, VK_T], Command::TextFromScreen);
            st.next();
        }
        42 if st.waited(1000) => {
            let open = sh.snip.as_ref().map(|s| s.purpose);
            st.check("text_capture_opens", open == Some(Purpose::Text), format!("Win+Shift+T: {open:?}"));
            st.shot(sh, "m17-06-text-capture");
            match (ctx(|c| c.palette_rect), sh.snip.is_some()) {
                (Some(r), true) => sh.finish_snip(r),
                _ => sh.close_snip(),
            }
            sh.close_palette();
            st.next();
        }
        43 => {
            let got = sh.last_ocr.clone();
            if got.is_some() || st.waited(20_000) {
                let squash = |s: &str| s.chars().filter(|c| c.is_alphanumeric()).collect::<String>().to_uppercase();
                let ok = got.as_ref().is_some_and(|r| r.as_ref().is_ok_and(|t| squash(t).contains("WEXPLORERPALETTE")));
                // A machine with no OCR language pack cannot read; that
                // is said, not hidden.
                let no_pack = got.as_ref().is_some_and(|r| r.as_ref().is_err_and(|e| e.contains("no OCR language")));
                st.check(
                    "text_from_screen_reads",
                    ok || no_pack,
                    format!("{}{got:?}", if no_pack { "skipped, no OCR language on this machine: " } else { "" }),
                );
                st.goto(M17 + UPDATE);
            }
        }
        // The update check answers (a newer release, none, or why not).
        UPDATE => {
            sh.selftest_holds_snip = false;
            sh.update.last = None;
            sh.check_for_updates(true);
            st.next();
        }
        51 => {
            if sh.update.last.is_some() || st.waited(25_000) {
                st.check("update_check_answers", sh.update.last.is_some(), format!("{:?}", sh.update.last));
                st.goto(M17 + DONE);
            }
        }
        DONE if st.waited(600) => {
            if let Some(h) = ctx(|c| c.win.take()) {
                unsafe {
                    let _ = PostMessageW(Some(h), WM_CLOSE, WPARAM(0), LPARAM(0));
                }
            }
            sh.close_all_toasts();
            st.next();
        }
        91 if st.waited(600) => st.goto(AFTER),
        _ => {}
    }
}
