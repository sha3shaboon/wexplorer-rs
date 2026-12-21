//! Self-test stage: the clipboard and emoji panel, screenshots and screen
//! recording (M15). Each is opened with its real shortcut. Win+. and a
//! search types an emoji into the Run box; Win+V lists what was just
//! copied (when Windows keeps a clipboard history here) and pastes it.
//! Win+Shift+S freezes the screen; a rectangle goes on the clipboard and
//! into a toast whose Save button saves it. Win+Shift+R records a part of
//! the screen for a few seconds, and FFmpeg's ffprobe reads the video back.

use std::cell::RefCell;
use std::path::PathBuf;

use windows::Win32::UI::Input::KeyboardAndMouse::{VIRTUAL_KEY, VK_LSHIFT, VK_LWIN, VK_RETURN};

use wex_core::clip::Tab;
use wex_core::geom::PxRect;
use wex_core::keys::{VK_OEM_PERIOD, VK_R, VK_S, VK_V};
use wex_core::snip::Purpose;
use wex_win::window;

use super::log;
use super::selftest::{key, key_event, send, type_text, SelfTest, AFTER, M15};
use super::shell::Shell;

const TEXT: &str = "wexplorer clipboard test";
const SNIP: u32 = 20;
const REC: u32 = 40;
const DONE: u32 = 90;

#[derive(Default)]
struct Ctx {
    folder: Option<String>,
    shot_rect: Option<PxRect>,
}

thread_local! {
    static CTX: RefCell<Ctx> = RefCell::new(Ctx::default());
}

fn ctx<R>(f: impl FnOnce(&mut Ctx) -> R) -> R {
    CTX.with(|c| f(&mut c.borrow_mut()))
}

/// Win (and Shift) with `vk`, as a person presses them.
fn chord(shift: bool, vk: u32) {
    let vk = VIRTUAL_KEY(vk as u16);
    let mut v = vec![key_event(VK_LWIN, false)];
    if shift {
        v.push(key_event(VK_LSHIFT, false));
    }
    v.push(key_event(vk, false));
    v.push(key_event(vk, true));
    if shift {
        v.push(key_event(VK_LSHIFT, true));
    }
    v.push(key_event(VK_LWIN, true));
    send(&v);
}

fn run_text(sh: &Shell) -> String {
    sh.run.as_ref().map(|r| r.textbox.edit.text().to_owned()).unwrap_or_default()
}

/// Plain text on the clipboard, as a program copying it would put it.
fn copy_text(text: &str) -> bool {
    use windows::Win32::System::DataExchange::{CloseClipboard, EmptyClipboard, OpenClipboard, SetClipboardData};
    use windows::Win32::System::Memory::{GlobalAlloc, GlobalLock, GlobalUnlock, GMEM_MOVEABLE};
    let units: Vec<u16> = text.encode_utf16().chain(std::iter::once(0)).collect();
    unsafe {
        if OpenClipboard(None).is_err() {
            return false;
        }
        let ok = (|| -> windows::core::Result<()> {
            EmptyClipboard()?;
            let h = GlobalAlloc(GMEM_MOVEABLE, units.len() * 2)?;
            let p = GlobalLock(h) as *mut u16;
            if !p.is_null() {
                std::ptr::copy_nonoverlapping(units.as_ptr(), p, units.len());
            }
            let _ = GlobalUnlock(h);
            // CF_UNICODETEXT
            SetClipboardData(13, Some(windows::Win32::Foundation::HANDLE(h.0)))?;
            Ok(())
        })()
        .is_ok();
        let _ = CloseClipboard();
        ok
    }
}

/// The size of the bitmap on the clipboard (CF_DIB), if there is one.
fn clipboard_bitmap() -> Option<(i32, i32)> {
    use windows::Win32::Foundation::HGLOBAL;
    use windows::Win32::Graphics::Gdi::BITMAPINFOHEADER;
    use windows::Win32::System::DataExchange::{CloseClipboard, GetClipboardData, OpenClipboard};
    use windows::Win32::System::Memory::{GlobalLock, GlobalUnlock};
    unsafe {
        OpenClipboard(None).ok()?;
        let got = GetClipboardData(8).ok().and_then(|h| {
            let g = HGLOBAL(h.0);
            let p = GlobalLock(g) as *const BITMAPINFOHEADER;
            let size = (!p.is_null()).then(|| ((*p).biWidth, (*p).biHeight.abs()));
            let _ = GlobalUnlock(g);
            size
        });
        let _ = CloseClipboard();
        got
    }
}

/// How long a video is, by ffprobe beside ffmpeg.
fn duration_of(path: &std::path::Path) -> Option<f64> {
    use std::os::windows::process::CommandExt;
    let probe = super::snip::ffmpeg_exe()?.with_file_name("ffprobe.exe");
    let out = std::process::Command::new(probe)
        .args(["-v", "error", "-show_entries", "format=duration", "-of", "csv=p=0"])
        .arg(path)
        .creation_flags(0x0800_0000)
        .output()
        .ok()?;
    String::from_utf8_lossy(&out.stdout).trim().parse().ok()
}

/// A rectangle on the primary screen, `w` x `h`, a little in from its corner.
fn on_primary(w: i32, h: i32) -> PxRect {
    let m = window::primary_monitor().map(|m| m.bounds).unwrap_or(PxRect::new(0, 0, 1024, 768));
    PxRect::new(m.left + 60, m.top + 60, m.left + 60 + w, m.top + 60 + h)
}

pub fn step(sh: &mut Shell, st: &mut SelfTest) {
    let s = st.step - M15;
    match s {
        0 if st.waited(500) => {
            sh.close_flyout();
            sh.close_center();
            sh.hide_start();
            sh.close_all_toasts();
            ctx(|c| *c = Ctx::default());
            sh.open_run(Some(""), None);
            st.next();
        }
        1 if st.waited(800) => {
            if let Some(h) = sh.run.as_ref().map(|r| r.hwnd) {
                super::startmenu::force_foreground(h);
            }
            chord(false, VK_OEM_PERIOD);
            st.next();
        }
        2 if st.waited(900) => {
            let view = sh.clip_test_view();
            st.check(
                "emoji_panel_opens",
                view.as_ref().is_some_and(|v| v.0 == Tab::Emoji),
                format!("Win+. showed {:?}", view.map(|v| v.0)),
            );
            if sh.clip.is_none() {
                return st.goto(M15 + 4);
            }
            type_text("grinning face");
            st.next();
        }
        3 if st.waited(800) => {
            st.shot(sh, "98-emoji-panel");
            key(VK_RETURN);
            st.next();
        }
        4 if st.waited(1000) => {
            let text = run_text(sh);
            st.check("emoji_typed_into_the_window", text.contains('\u{1F600}'), format!("the Run box holds {text:?}"));
            st.check("emoji_panel_closes_after_a_choice", sh.clip.is_none(), "");
            let copied = copy_text(TEXT);
            log::info(&format!("selftest: copied the test text ({copied})"));
            st.next();
        }
        5 if st.waited(1000) => {
            if let Some(r) = sh.run.as_mut() {
                r.textbox.edit.set_text("");
            }
            if let Some(h) = sh.run.as_ref().map(|r| r.hwnd) {
                super::startmenu::force_foreground(h);
            }
            chord(false, VK_V);
            st.next();
        }
        6 if st.waited(2000) => {
            let view = sh.clip_test_view();
            st.check(
                "clipboard_panel_opens",
                view.as_ref().is_some_and(|v| v.0 == Tab::Clipboard),
                format!("Win+V showed {:?}", view.as_ref().map(|v| v.0)),
            );
            st.shot(sh, "99-clipboard-panel");
            let (state, items) = view.map(|v| (v.1, v.2)).unwrap_or((None, Vec::new()));
            st.check("clipboard_history_answered", state.is_some(), format!("{state:?}, {} items, first {:?}", items.len(), items.first()));
            if items.first().is_some_and(|t| t.contains(TEXT)) {
                key(VK_RETURN);
                st.next();
            } else {
                // Windows keeps no history here (it is a server, or it is
                // off): what the panel says instead was checked above.
                log::info(&format!("selftest: no clipboard history to paste from ({state:?})"));
                sh.close_clip();
                st.goto(M15 + SNIP);
            }
        }
        7 if st.waited(1500) => {
            let text = run_text(sh);
            st.check("clipboard_item_pasted", text.contains(TEXT), format!("the Run box holds {text:?}"));
            st.goto(M15 + SNIP);
        }
        SNIP => {
            sh.close_clip();
            sh.close_run();
            let folder = st.dir.join("captures");
            let _ = std::fs::create_dir_all(&folder);
            ctx(|c| c.folder = Some(std::mem::replace(&mut sh.cfg.capture.folder, folder.to_string_lossy().into_owned())));
            sh.selftest_holds_snip = true;
            chord(true, VK_S);
            st.next();
        }
        21 if st.waited(1200) => {
            let open = sh.snip.as_ref().map(|s| (s.purpose, s.mode));
            st.check("screenshot_overlay_opens", open.is_some_and(|o| o.0 == Purpose::Screenshot), format!("Win+Shift+S: {open:?}"));
            st.shot(sh, "9a-screenshot-overlay");
            let r = on_primary(320, 200);
            ctx(|c| c.shot_rect = Some(r));
            if sh.snip.is_some() {
                sh.finish_snip(r);
            } else {
                sh.open_snip(Purpose::Screenshot);
                sh.finish_snip(r);
            }
            st.next();
        }
        22 if st.waited(1200) => {
            let pic = sh.last_capture.clone();
            let size = pic
                .as_ref()
                .and_then(|p| wex_win::gfx::decode_image(&p.to_string_lossy(), wex_win::gfx::DecodeFit::Original).ok())
                .map(|i| (i.width, i.height));
            st.check("screenshot_file_written", size == Some((320, 200)), format!("{pic:?}: {size:?}"));
            let clip = clipboard_bitmap();
            st.check("screenshot_on_the_clipboard", clip == Some((320, 200)), format!("CF_DIB {clip:?}"));
            let toast = sh.quick.toasts.iter().find(|t| t.n.app == super::snip::LOCAL_APP).map(|t| t.n.clone());
            let save = toast.as_ref().and_then(|n| n.toast.actions.iter().find(|a| a.content == "Save")).map(|a| a.arguments.clone());
            st.check(
                "screenshot_toast_has_save",
                save.is_some() || !sh.toasts_enabled(),
                format!("toast {:?}, save {save:?}", toast.as_ref().map(|n| n.toast.title.clone())),
            );
            st.shot(sh, "9b-screenshot-toast");
            sh.last_saved = None;
            match save {
                // What the Save button does when it is clicked.
                Some(args) => sh.local_toast_action(&args),
                None => {
                    if let Some(p) = &pic {
                        sh.save_capture(p);
                    }
                }
            }
            st.next();
        }
        23 if st.waited(800) => {
            let folder = PathBuf::from(&sh.cfg.capture.folder);
            let saved = sh.last_saved.clone();
            st.check(
                "screenshot_saved",
                saved.as_ref().is_some_and(|p| p.starts_with(&folder) && p.is_file()),
                format!("{saved:?} (folder {})", folder.display()),
            );
            sh.close_all_toasts();
            st.goto(M15 + REC);
        }
        REC => {
            if super::snip::ffmpeg_exe().is_none() {
                st.check("screen_recording_saved", false, "ffmpeg.exe isn't beside wexplorer.exe");
                return st.goto(M15 + DONE);
            }
            chord(true, VK_R);
            st.next();
        }
        41 if st.waited(1200) => {
            let open = sh.snip.as_ref().map(|s| s.purpose);
            st.check("record_overlay_opens", open == Some(Purpose::Record), format!("Win+Shift+R: {open:?}"));
            let r = on_primary(640, 360);
            if sh.snip.is_some() {
                sh.finish_snip(r);
            } else {
                sh.start_recording(r);
            }
            st.next();
        }
        42 if st.waited(3500) => {
            let rec = sh.recording.as_ref().map(|r| (r.rect, r.path.clone()));
            st.check("recording_control_shown", rec.is_some(), format!("{rec:?}"));
            st.shot(sh, "9c-recording");
            // The same shortcut stops it.
            chord(true, VK_R);
            st.next();
        }
        43 => {
            if sh.recording.is_none() || st.waited(45_000) {
                let got = sh.last_recording.clone();
                let detail = match &got {
                    Some((path, enc, frames)) => {
                        let size = std::fs::metadata(path).map(|m| m.len()).unwrap_or(0);
                        let secs = duration_of(path);
                        let ok = size > 10_000 && *frames >= 20 && secs.is_some_and(|d| d >= 1.5);
                        (ok, format!("{} with {enc}: {} KB, {frames} frames, {secs:?} s", path.display(), size / 1024))
                    }
                    None => (false, format!("no recording (still recording: {})", sh.recording.is_some())),
                };
                st.check("screen_recording_saved", detail.0, detail.1);
                if sh.recording.is_some() {
                    sh.stop_recording();
                }
                st.goto(M15 + DONE);
            }
        }
        DONE if st.waited(600) => {
            sh.selftest_holds_snip = false;
            sh.close_snip();
            if let Some(f) = ctx(|c| c.folder.take()) {
                sh.cfg.capture.folder = f;
            }
            sh.close_all_toasts();
            st.next();
        }
        91 if st.waited(600) => st.goto(AFTER),
        _ => {}
    }
}
