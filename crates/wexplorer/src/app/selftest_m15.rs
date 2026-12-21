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
use wex_core::keys::{Command, VK_OEM_PERIOD, VK_R, VK_S, VK_V};
use wex_core::snip::Purpose;
use wex_win::window;

use super::log;
use super::selftest::{key, key_event, send, type_text, SelfTest, AFTER, M15};
use super::shell::Shell;

const TEXT: &str = "wexplorer clipboard test";
const SNIP: u32 = 20;
const REC: u32 = 40;
const ARC: u32 = 60;
const PROPS: u32 = 70;
const CONF: u32 = 80;
const DONE: u32 = 90;

#[derive(Default)]
struct Ctx {
    folder: Option<String>,
    shot_rect: Option<PxRect>,
    /// The folder window of the archive steps.
    files: isize,
    /// The Properties sheet of those steps.
    sheet: isize,
}

thread_local! {
    static CTX: RefCell<Ctx> = RefCell::new(Ctx::default());
}

fn ctx<R>(f: impl FnOnce(&mut Ctx) -> R) -> R {
    CTX.with(|c| f(&mut c.borrow_mut()))
}

/// The shortcut Win (and Shift) with `vk`, as a person presses it. The
/// keyboard hook is only installed when wexplorer is the shell; in dev
/// mode Explorer owns these keys, so the command the hook would give is
/// run directly.
fn press(sh: &mut Shell, shift: bool, vk: u32, cmd: Command) {
    if sh.winkey.is_some() {
        chord(shift, vk);
    } else {
        sh.key_command(cmd);
    }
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

/// Files on the clipboard (CF_HDROP), as a paste would get them.
fn clipboard_files() -> Vec<PathBuf> {
    use windows::Win32::System::DataExchange::{CloseClipboard, GetClipboardData, OpenClipboard};
    use windows::Win32::UI::Shell::{DragQueryFileW, HDROP};
    let mut out = Vec::new();
    unsafe {
        if OpenClipboard(None).is_err() {
            return out;
        }
        if let Ok(h) = GetClipboardData(15) {
            let drop = HDROP(h.0);
            for i in 0..DragQueryFileW(drop, u32::MAX, None) {
                let mut buf = vec![0u16; 1024];
                let n = DragQueryFileW(drop, i, Some(&mut buf)) as usize;
                out.push(PathBuf::from(String::from_utf16_lossy(&buf[..n])));
            }
        }
        let _ = CloseClipboard();
    }
    out
}

fn files_hwnd() -> windows::Win32::Foundation::HWND {
    windows::Win32::Foundation::HWND(ctx(|c| c.files) as *mut _)
}

/// The archive steps' window: its location, whether it is still
/// listing or busy with an operation, and the names it shows.
fn files_view(sh: &Shell) -> Option<(String, bool, Vec<String>)> {
    let fw = sh.folders.iter().find(|f| f.hwnd == files_hwnd())?;
    let t = fw.tab();
    let names = (0..t.shown.len()).filter_map(|i| t.entry(i).map(|e| e.file_name.clone())).collect();
    Some((t.loc.clone(), t.loading || fw.op.is_some() || fw.progress.is_some(), names))
}

/// Select `name` in the archive steps' window.
fn select(sh: &mut Shell, name: &str) -> bool {
    let h = files_hwnd();
    let Some(fw) = sh.fm(h) else { return false };
    let t = fw.tab_mut();
    let Some(i) = (0..t.shown.len()).find(|&i| t.entry(i).is_some_and(|e| e.file_name.eq_ignore_ascii_case(name))) else { return false };
    t.sel.only(i);
    true
}

fn arch_dir(st: &SelfTest) -> PathBuf {
    st.dir.join("archives")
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
            press(sh, false, VK_OEM_PERIOD, Command::Emoji);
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
            press(sh, false, VK_V, Command::Clipboard);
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
            press(sh, true, VK_S, Command::Screenshot);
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
            press(sh, true, VK_R, Command::Record);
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
            press(sh, true, VK_R, Command::Record);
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
                st.goto(M15 + ARC);
            }
        }
        // Archives: compress a folder to ZIP and 7z from Files, browse into
        // both, copy a file out of one, and extract all of the other.
        ARC => {
            sh.close_all_toasts();
            let dir = arch_dir(st);
            let _ = std::fs::remove_dir_all(&dir);
            let made = (|| -> std::io::Result<()> {
                std::fs::create_dir_all(dir.join("src").join("deep"))?;
                std::fs::write(dir.join("src").join("a.txt"), "archive self-test a\r\n".repeat(200))?;
                std::fs::write(dir.join("src").join("deep").join("b.txt"), "archive self-test b\r\n")?;
                Ok(())
            })();
            let h = made.is_ok().then(|| sh.open_folder_window(&dir.to_string_lossy())).flatten();
            st.check("archive_test_folder", h.is_some(), format!("{made:?}"));
            match h {
                Some(h) => {
                    ctx(|c| c.files = h.0 as isize);
                    st.next();
                }
                None => st.goto(M15 + DONE),
            }
        }
        61 if st.waited(800) => {
            if files_view(sh).is_some_and(|v| !v.1) || st.waited(10_000) {
                if select(sh, "src") {
                    sh.fm_command(files_hwnd(), super::fm::cmd::COMPRESS_ZIP);
                }
                st.next();
            }
        }
        62 if st.waited(500) => {
            let zip = arch_dir(st).join("src.zip");
            if files_view(sh).is_some_and(|v| !v.1) || st.waited(20_000) {
                let len = std::fs::metadata(&zip).map(|m| m.len()).unwrap_or(0);
                st.check("compress_to_zip", len > 100, format!("{} is {len} bytes", zip.display()));
                if select(sh, "src") {
                    sh.fm_command(files_hwnd(), super::fm::cmd::COMPRESS_7Z);
                }
                st.next();
            }
        }
        63 if st.waited(500) => {
            let seven = arch_dir(st).join("src.7z");
            if files_view(sh).is_some_and(|v| !v.1 && v.2.iter().any(|n| n == "src.7z")) || st.waited(20_000) {
                let len = std::fs::metadata(&seven).map(|m| m.len()).unwrap_or(0);
                st.check("compress_to_7z", len > 50, format!("{} is {len} bytes", seven.display()));
                // Open the ZIP as a person would: it opens as a folder.
                let h = files_hwnd();
                let i = sh.fm(h).and_then(|fw| {
                    let t = fw.tab();
                    (0..t.shown.len()).find(|&i| t.entry(i).is_some_and(|e| e.file_name.eq_ignore_ascii_case("src.zip")))
                });
                if let Some(i) = i {
                    sh.fm_open_items(h, vec![i], false);
                }
                st.next();
            }
        }
        64 if st.waited(800) => {
            if files_view(sh).is_some_and(|v| !v.1) || st.waited(10_000) {
                let v = files_view(sh).unwrap_or_default();
                let ok = v.0.to_lowercase().ends_with("src.zip") && v.2 == ["src"];
                st.check("archive_opens_as_folder", ok, format!("{} lists {:?}", v.0, v.2));
                let inner = format!("{}\\src", v.0);
                sh.fm_go(files_hwnd(), &inner, None);
                st.next();
            }
        }
        65 if st.waited(800) => {
            if files_view(sh).is_some_and(|v| !v.1) || st.waited(10_000) {
                let mut v = files_view(sh).unwrap_or_default();
                v.2.sort();
                st.check("archive_folder_lists", v.2 == ["a.txt", "deep"], format!("{} lists {:?}", v.0, v.2));
                st.shot(sh, "9d-archive");
                // Copy a.txt out: it is taken out, then on the clipboard as a file.
                if select(sh, "a.txt") {
                    sh.fm_command(files_hwnd(), super::deskicons::cmd::COPY);
                }
                st.next();
            }
        }
        66 if st.waited(800) => {
            let files = clipboard_files();
            let want = std::fs::read(arch_dir(st).join("src").join("a.txt")).unwrap_or_default();
            let same = files.len() == 1 && std::fs::read(&files[0]).is_ok_and(|b| b == want);
            if same || st.waited(10_000) {
                st.check("archive_copy_to_clipboard", same, format!("the clipboard has {files:?}"));
                // Into the 7z, to its inner folder, and Extract all from there.
                let deep = format!("{}\\src\\deep", arch_dir(st).join("src.7z").display());
                sh.fm_go(files_hwnd(), &deep, None);
                st.next();
            }
        }
        67 if st.waited(800) => {
            if files_view(sh).is_some_and(|v| !v.1) || st.waited(10_000) {
                let v = files_view(sh).unwrap_or_default();
                st.check("archive_7z_browses", v.2 == ["b.txt"], format!("{} lists {:?}", v.0, v.2));
                sh.fm_command(files_hwnd(), super::fm::cmd::EXTRACT_ALL);
                st.next();
            }
        }
        68 if st.waited(800) => {
            // "src" is taken beside the archive, so Extract all makes "src (2)".
            let out = arch_dir(st).join("src (2)");
            let at_out = files_view(sh).is_some_and(|v| !v.1 && v.0.eq_ignore_ascii_case(&out.to_string_lossy()));
            if at_out || st.waited(20_000) {
                let a = std::fs::read(out.join("src").join("a.txt")).ok();
                let b = std::fs::read(out.join("src").join("deep").join("b.txt")).ok();
                let want = (
                    std::fs::read(arch_dir(st).join("src").join("a.txt")).ok(),
                    std::fs::read(arch_dir(st).join("src").join("deep").join("b.txt")).ok(),
                );
                let ok = at_out && a.is_some() && (a, b) == want;
                let shown = files_view(sh).map(|v| v.0).unwrap_or_default();
                st.check("archive_extract_all", ok, format!("into {} (the window shows {shown})", out.display()));
                unsafe {
                    let _ = windows::Win32::UI::WindowsAndMessaging::PostMessageW(
                        Some(files_hwnd()),
                        windows::Win32::UI::WindowsAndMessaging::WM_CLOSE,
                        windows::Win32::Foundation::WPARAM(0),
                        windows::Win32::Foundation::LPARAM(0),
                    );
                }
                st.goto(M15 + PROPS);
            }
        }
        // Properties: a folder's size is counted; a file's hashes are worked
        // out on asking and match; Read-only applies at once.
        PROPS => {
            let src = arch_dir(st).join("src");
            let h = sh.open_props(vec![src.to_string_lossy().into_owned()]);
            st.check("properties_sheet_opens", h.is_some(), format!("for {}", src.display()));
            match h {
                Some(h) => {
                    ctx(|c| c.sheet = h.0 as isize);
                    st.next();
                }
                None => st.goto(M15 + DONE),
            }
        }
        71 if st.waited(500) => {
            let h = ctx(|c| c.sheet);
            let info = sh.sheets.iter().find(|s| s.hwnd.0 as isize == h).map(|s| s.info.clone());
            if info.as_ref().is_some_and(|i| i.size.done && !i.kind.is_empty()) || st.waited(10_000) {
                let src = arch_dir(st).join("src");
                let want =
                    ["a.txt", "deep\\b.txt"].iter().map(|f| std::fs::metadata(src.join(f)).map(|m| m.len()).unwrap_or(0)).sum::<u64>();
                let i = info.unwrap_or_default();
                let ok = i.size.done && i.size.files == 2 && i.size.folders == 1 && i.size.bytes == want;
                st.check(
                    "properties_counts_folder",
                    ok,
                    format!("{:?} (want {want} bytes in 2 files, 1 folder); type {:?}", i.size, i.kind),
                );
                st.check(
                    "properties_owner_and_access",
                    i.owner.is_some() && i.access == Some(wex_core::props::Access::Change),
                    format!("owner {:?}, access {:?}", i.owner, i.access),
                );
                st.shot(sh, "9e-properties");
                sh.close_props(windows::Win32::Foundation::HWND(h as *mut _));
                let file = src.join("a.txt");
                let h = sh.open_props(vec![file.to_string_lossy().into_owned()]);
                if let Some(h) = h {
                    ctx(|c| c.sheet = h.0 as isize);
                    // The Hashes button, as a screen reader presses it.
                    sh.props_a11y_act(h, wex_core::a11y::id(4, 2), wex_core::a11y::Action::Invoke);
                }
                st.next();
            }
        }
        72 if st.waited(500) => {
            let h = windows::Win32::Foundation::HWND(ctx(|c| c.sheet) as *mut _);
            let info = sh.sheets.iter().find(|s| s.hwnd == h).map(|s| s.info.clone()).unwrap_or_default();
            let done = matches!(info.hashes, wex_core::props::Hashes::Done { .. } | wex_core::props::Hashes::Failed(_));
            if done || st.waited(10_000) {
                use sha2::Digest;
                let bytes = std::fs::read(arch_dir(st).join("src").join("a.txt")).unwrap_or_default();
                let want = wex_core::props::hex(&sha2::Sha256::digest(&bytes));
                let got = match &info.hashes {
                    wex_core::props::Hashes::Done { sha256, .. } => sha256.clone(),
                    other => format!("{other:?}"),
                };
                st.check("properties_hashes", got == want, format!("SHA-256 {got}"));
                st.check("properties_opens_with", info.opens_with.is_some(), format!("{:?}", info.opens_with));
                // Read-only on, then off again.
                sh.props_a11y_act(h, wex_core::a11y::id(3, 0), wex_core::a11y::Action::Invoke);
                st.next();
            }
        }
        73 if st.waited(300) => {
            let h = windows::Win32::Foundation::HWND(ctx(|c| c.sheet) as *mut _);
            let file = arch_dir(st).join("src").join("a.txt");
            let ro = std::fs::metadata(&file).map(|m| m.permissions().readonly()).unwrap_or(false);
            sh.props_a11y_act(h, wex_core::a11y::id(3, 0), wex_core::a11y::Action::Invoke);
            let back = !std::fs::metadata(&file).map(|m| m.permissions().readonly()).unwrap_or(true);
            st.check("properties_read_only_chip", ro && back, format!("set: {ro}, cleared again: {back}"));
            sh.close_props(h);
            st.goto(M15 + CONF);
        }
        // Pasting over a name that is taken asks first: Keep both, Skip, Replace.
        CONF => {
            let (src, dst) = (arch_dir(st).join("conf-src"), arch_dir(st).join("conf-dst"));
            let made = (|| -> std::io::Result<()> {
                std::fs::create_dir_all(&src)?;
                std::fs::create_dir_all(&dst)?;
                std::fs::write(src.join("a.txt"), "the pasted one")?;
                std::fs::write(dst.join("a.txt"), "the one already here")
            })();
            let copied = made.is_ok() && super::fileops::set_clipboard(&[src.join("a.txt").to_string_lossy().into_owned()], false).is_ok();
            let h = copied.then(|| sh.open_folder_window(&dst.to_string_lossy())).flatten();
            st.check("conflict_test_setup", h.is_some(), format!("{made:?}; on the clipboard: {copied}"));
            match h {
                Some(h) => {
                    ctx(|c| c.files = h.0 as isize);
                    st.next();
                }
                None => st.goto(M15 + DONE),
            }
        }
        81 if st.waited(800) => {
            if files_view(sh).is_some_and(|v| !v.1) || st.waited(10_000) {
                sh.fm_command(files_hwnd(), super::deskicons::cmd::PASTE);
                st.next();
            }
        }
        82 if st.waited(600) => {
            let names: Vec<String> = sh.conflict.as_ref().map(|c| c.conflicts.iter().map(|k| k.name.clone()).collect()).unwrap_or_default();
            st.check("paste_conflict_asks", names == ["a.txt"], format!("the dialog lists {names:?}"));
            st.shot(sh, "9f-conflict");
            sh.conflict_choose(super::conflict::Choice::KeepBoth);
            st.next();
        }
        83 if st.waited(500) => {
            let dst = arch_dir(st).join("conf-dst");
            // The pasted one under a new name (Windows chooses it: "a - Copy.txt").
            let both = std::fs::read_dir(&dst)
                .into_iter()
                .flatten()
                .flatten()
                .map(|e| e.path())
                .find(|p| !p.file_name().is_some_and(|n| n.eq_ignore_ascii_case("a.txt")));
            let new = both.as_ref().and_then(|b| std::fs::read_to_string(b).ok()).unwrap_or_default();
            if !new.is_empty() || st.waited(10_000) {
                let old = std::fs::read_to_string(dst.join("a.txt")).unwrap_or_default();
                st.check(
                    "paste_keep_both",
                    old == "the one already here" && new == "the pasted one",
                    format!("a.txt {old:?}, {both:?} {new:?}"),
                );
                sh.fm_command(files_hwnd(), super::deskicons::cmd::PASTE);
                let asked = sh.conflict.is_some();
                sh.conflict_choose(super::conflict::Choice::Skip);
                st.counter = asked as u32;
                st.next();
            }
        }
        84 if st.waited(1500) => {
            let dst = arch_dir(st).join("conf-dst");
            let files = std::fs::read_dir(&dst).map(|r| r.count()).unwrap_or(0);
            let old = std::fs::read_to_string(dst.join("a.txt")).unwrap_or_default();
            st.check(
                "paste_skip",
                st.counter == 1 && files == 2 && old == "the one already here",
                format!("asked: {}; {files} files; a.txt {old:?}", st.counter == 1),
            );
            sh.fm_command(files_hwnd(), super::deskicons::cmd::PASTE);
            sh.conflict_choose(super::conflict::Choice::Replace);
            st.next();
        }
        85 if st.waited(500) => {
            let dst = arch_dir(st).join("conf-dst");
            let now = std::fs::read_to_string(dst.join("a.txt")).unwrap_or_default();
            if now == "the pasted one" || st.waited(10_000) {
                st.check("paste_replace", now == "the pasted one", format!("a.txt {now:?}"));
                unsafe {
                    let _ = windows::Win32::UI::WindowsAndMessaging::PostMessageW(
                        Some(files_hwnd()),
                        windows::Win32::UI::WindowsAndMessaging::WM_CLOSE,
                        windows::Win32::Foundation::WPARAM(0),
                        windows::Win32::Foundation::LPARAM(0),
                    );
                }
                st.goto(M15 + DONE);
            }
        }
        DONE if st.waited(600) => {
            sh.close_conflict();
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
