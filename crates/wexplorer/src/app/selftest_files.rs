//! Self-test steps for the file manager (both modes): a generated folder of
//! 100,000 files opened through `explorer.exe PATH` (which the shell keeps),
//! then listing and paint timings, keyboard and mouse, search, preview,
//! rename, new folder, delete, navigation, tabs, views, the context menu and
//! `--open` forwarding from a second process.

use std::cell::Cell;
use std::path::PathBuf;
use std::time::Instant;

use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::WindowsAndMessaging::{PostMessageW, SetForegroundWindow, WM_CLOSE};

use wex_core::files::ViewMode;

use super::fm::{FolderWindow, PreviewContent};
use super::launch::{self, Origin};
use super::log;
use super::selftest::{click_at, key, key_event, right_click_at, send, type_text, SelfTest, FILES};
use super::selftest_desk::{restore_windows, uncover_desktop};
use super::shell::Shell;

/// Files generated in the test folder (plus readme.txt, sub and sub2).
const N: usize = 100_000;
const EXTRA: usize = 3;
/// A network place that does not exist.
/// The test folder's making: how long it took, or why it failed.
static MADE: std::sync::Mutex<Option<Result<f64, String>>> = std::sync::Mutex::new(None);

const UNREACHABLE: &str = r"\\wex-no-such-host-7f3a\share";
/// Where the test goes when done.
const AFTER: u32 = super::selftest::APPS;

thread_local! {
    static WIN: Cell<isize> = const { Cell::new(0) };
}

/// In the temp folder, by its long name (the TEMP variable may hold an
/// 8.3 name such as RUNNER~1, while windows show long names).
fn test_dir() -> PathBuf {
    let tmp = std::env::temp_dir();
    let w = wex_win::util::wide(&tmp.display().to_string());
    let mut buf = vec![0u16; 1024];
    let n = unsafe { windows::Win32::Storage::FileSystem::GetLongPathNameW(windows::core::PCWSTR(w.as_ptr()), Some(&mut buf)) } as usize;
    let long = if n > 0 && n < buf.len() { PathBuf::from(String::from_utf16_lossy(&buf[..n])) } else { tmp };
    long.join("wex-files-test")
}

fn dir_str() -> String {
    test_dir().display().to_string()
}

fn hwnd() -> HWND {
    HWND(WIN.with(|w| w.get()) as *mut _)
}

fn win(sh: &Shell) -> Option<&FolderWindow> {
    sh.folders.iter().find(|f| f.hwnd == hwnd())
}

fn win_mut(sh: &mut Shell) -> Option<&mut FolderWindow> {
    let h = hwnd();
    sh.folders.iter_mut().find(|f| f.hwnd == h)
}

fn index_of(fw: &FolderWindow, file_name: &str) -> Option<usize> {
    let t = fw.tab();
    (0..t.shown.len()).find(|&i| t.entry(i).is_some_and(|e| e.file_name.eq_ignore_ascii_case(file_name)))
}

fn selected(sh: &Shell) -> Vec<String> {
    win(sh).map(|fw| fw.tab().selected_entries().iter().map(|e| e.file_name.clone()).collect()).unwrap_or_default()
}

fn loc(sh: &Shell) -> String {
    win(sh).map(|fw| fw.tab().loc.clone()).unwrap_or_default()
}

/// Where to click item `name`, scrolling it into view first.
fn item_point(sh: &mut Shell, name: &str) -> Option<(i32, i32)> {
    let fw = win_mut(sh)?;
    let i = index_of(fw, name)?;
    fw.tab_mut().layout.ensure_visible(i);
    let h = fw.hwnd;
    sh.fm_paint(h);
    sh.fm_item_screen_point(h, i)
}

fn chord(keys: &[VIRTUAL_KEY]) {
    let mut v: Vec<INPUT> = keys.iter().map(|&k| key_event(k, false)).collect();
    v.extend(keys.iter().rev().map(|&k| key_event(k, true)));
    send(&v);
}

fn make_test_folder() -> std::io::Result<()> {
    let dir = test_dir();
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("sub"))?;
    std::fs::create_dir_all(dir.join("sub2"))?;
    std::fs::write(dir.join("sub").join("inner.txt"), "inside\r\n")?;
    std::fs::write(dir.join("readme.txt"), "wexplorer self-test\r\nsecond line\r\n")?;
    // On several threads: one at a time, 100,000 files take half a minute.
    let threads = 8;
    let results: Vec<std::io::Result<()>> = std::thread::scope(|s| {
        let dir = &dir;
        let handles: Vec<_> = (0..threads)
            .map(|t| {
                s.spawn(move || {
                    for i in (1..=N).filter(|i| i % threads == t) {
                        std::fs::File::create(dir.join(format!("file-{i:05}.txt")))?;
                    }
                    Ok(())
                })
            })
            .collect();
        handles.into_iter().map(|h| h.join().unwrap_or_else(|_| Err(std::io::Error::other("thread panicked")))).collect()
    });
    results.into_iter().collect()
}

/// A window this stage opened: at the test folder, or at the unreachable
/// path it was sent to.
fn test_window(fw: &super::fm::FolderWindow) -> bool {
    let d = dir_str().to_lowercase();
    fw.tabs.list.iter().any(|t| t.loc.to_lowercase().starts_with(&d) || t.loc.eq_ignore_ascii_case(UNREACHABLE))
}

fn close_test_windows(sh: &Shell) {
    for fw in &sh.folders {
        if test_window(fw) {
            unsafe {
                let _ = PostMessageW(Some(fw.hwnd), WM_CLOSE, WPARAM(0), LPARAM(0));
            }
        }
    }
}

fn ms(t: Instant) -> f64 {
    t.elapsed().as_secs_f64() * 1000.0
}

pub fn step(sh: &mut Shell, st: &mut SelfTest) {
    let s = st.step - FILES;
    // Dialogs that pop up on the test machine would take our keys.
    if s > 0 {
        uncover_desktop();
    }
    match s {
        0 => {
            // The files are made on a thread of their own (over a minute on
            // a CI machine), so the UI thread goes on answering.
            if st.step_just_started() {
                uncover_desktop();
                *MADE.lock().unwrap_or_else(|e| e.into_inner()) = None;
                log::spawn("selftest-files", || {
                    let t0 = Instant::now();
                    let r = make_test_folder().map(|()| ms(t0)).map_err(|e| e.to_string());
                    *MADE.lock().unwrap_or_else(|e| e.into_inner()) = Some(r);
                });
                return;
            }
            let Some(made) = MADE.lock().unwrap_or_else(|e| e.into_inner()).take() else { return };
            match made {
                Ok(t) => log::info(&format!("self-test: made {N} files in {t:.0} ms")),
                Err(e) => {
                    st.check("files_test_folder", false, e);
                    st.goto(AFTER);
                    return;
                }
            }
            super::selftest::memory_note("with the files made");
            let before = sh.folders.len();
            sh.launch(launch::request("explorer.exe", &format!("\"{}\"", dir_str()), Origin::Menu));
            let opened = sh.folders.len() == before + 1;
            st.check("explorer_launch_opens_folder_window", opened, format!("{} folder windows", sh.folders.len()));
            if !opened {
                st.goto(FILES + 30);
                return;
            }
            let h = sh.folders.last().map(|f| f.hwnd.0 as isize).unwrap_or(0);
            WIN.with(|w| w.set(h));
            st.mark = Instant::now();
            st.next();
        }
        1 => {
            let Some(fw) = win(sh) else { return st.goto(FILES + 30) };
            let t = fw.tab();
            if (!t.loading && t.all.len() >= N + EXTRA) || st.waited(30_000) {
                let (count, list, first) = (t.all.len(), t.list_ms.unwrap_or(-1.0), t.first_batch_ms.unwrap_or(-1.0));
                st.check("folder_lists_100000_items", count == N + EXTRA, format!("{count} items in {list:.0} ms"));
                st.check("folder_first_items_fast", (0.0..1000.0).contains(&first), format!("first batch after {first:.0} ms"));
                st.check("folder_listing_under_5s", (0.0..5000.0).contains(&list), format!("{list:.0} ms"));
                // Taking in a batch (sorting 100,000 names included) must not hold the window up.
                let (most, batches) = (fw.stats.max_batch_ms, fw.stats.batches);
                st.check("folder_batches_never_block", most < 100.0, format!("{batches} batches, longest {most:.1} ms"));
                super::selftest::memory_note("with 100,000 files listed");
                st.mark = Instant::now();
                st.next();
            }
        }
        2 => {
            let Some(fw) = win(sh) else { return st.goto(FILES + 30) };
            let px = fw.icon_px();
            let thumbs = fw.mode.thumbnails();
            let t = fw.tab();
            let visible: Vec<usize> = t.layout.visible().collect();
            let have = visible
                .iter()
                .filter(|&&i| t.entry(i).is_some_and(|e| fw.icons.contains_key(&super::folder::icon_key(e, px, thumbs))))
                .count();
            if (!visible.is_empty() && have == visible.len()) || st.waited(15_000) {
                st.check(
                    "folder_icons_for_visible_items",
                    have == visible.len(),
                    format!("{have}/{} in {:.0} ms", visible.len(), ms(st.mark)),
                );
                st.next();
            }
        }
        3 => {
            // Scroll through the folder a page at a time, drawing each frame.
            let h = hwnd();
            let mut times = Vec::new();
            for _ in 0..40 {
                if let Some(fw) = win_mut(sh) {
                    let page = fw.tab().layout.view_h;
                    fw.tab_mut().layout.scroll_by(page * 3.0);
                }
                sh.fm_paint(h);
                times.push(win(sh).map(|f| f.stats.last_paint_ms).unwrap_or(0.0));
            }
            let avg = times.iter().sum::<f64>() / times.len().max(1) as f64;
            let max = times.iter().cloned().fold(0.0, f64::max);
            st.check("folder_scroll_frames_fast", avg < 50.0, format!("40 frames: avg {avg:.1} ms, max {max:.1} ms"));
            super::selftest::memory_note("after scrolling");
            if let Some(fw) = win_mut(sh) {
                fw.tab_mut().layout.scroll_y = 0.0;
            }
            sh.fm_paint(h);
            st.next();
        }
        4 if st.waited(800) => {
            st.shot(sh, "files-details");
            match item_point(sh, "file-00002.txt") {
                Some((x, y)) => click_at(x, y),
                None => log::warn("self-test: file-00002.txt is not on screen"),
            }
            st.next();
        }
        5 if st.waited(500) => {
            let sel = selected(sh);
            st.check("folder_click_selects", sel == ["file-00002.txt"], sel.join(", "));
            key(VK_DOWN);
            st.next();
        }
        6 if st.waited(400) => {
            let sel = selected(sh);
            st.check("folder_arrow_key_moves", sel == ["file-00003.txt"], sel.join(", "));
            chord(&[VK_CONTROL, VK_E]);
            type_text("file-0001");
            st.next();
        }
        // The filter can take a moment on a busy machine: wait for it.
        7 if st.waited(700) => {
            let n = win(sh).map(|f| f.tab().shown.len()).unwrap_or(0);
            if n == 10 || st.waited(4000) {
                let typed = win(sh).map(|f| f.tab().filter.clone()).unwrap_or_default();
                st.check("folder_search_filters", n == 10, format!("{n} shown for {typed:?}"));
                key(VK_ESCAPE);
                st.next();
            }
        }
        8 if st.waited(500) => {
            let n = win(sh).map(|f| f.tab().shown.len()).unwrap_or(0);
            st.check("folder_search_clears", n == N + EXTRA, format!("{n} shown"));
            chord(&[VK_MENU, VK_P]);
            type_text("readme");
            st.mark = Instant::now();
            st.next();
        }
        9 => {
            let text = win(sh)
                .and_then(|f| f.preview.as_ref())
                .is_some_and(|p| matches!(&p.content, PreviewContent::Text(t) if t.contains("self-test")));
            if text || st.waited(5000) {
                let sel = selected(sh);
                st.check("folder_type_to_find", sel == ["readme.txt"], sel.join(", "));
                st.check("folder_preview_shows_text", text, format!("{:.0} ms", ms(st.mark)));
                st.shot(sh, "files-preview");
                st.next();
            }
        }
        // Quick Look: Space opens wex-media's preview of readme.txt; Space
        // there closes it.
        10 if st.waited(1200) => {
            key(VK_SPACE);
            st.mark = Instant::now();
            st.next();
        }
        11 => {
            let open = super::quicklook::window().is_some();
            if open || st.waited(8000) {
                st.check("folder_space_quick_look", open, format!("{:.0} ms", ms(st.mark)));
                st.next();
            }
        }
        12 if st.waited(1000) => {
            if let Some(w) = super::quicklook::window() {
                unsafe {
                    let _ = SetForegroundWindow(w);
                }
                key(VK_SPACE);
            }
            st.mark = Instant::now();
            st.next();
        }
        13 => {
            let gone = super::quicklook::window().is_none();
            if gone || st.waited(5000) {
                st.check("folder_quick_look_closes", gone, format!("{:.0} ms", ms(st.mark)));
                if let Some(w) = super::quicklook::window() {
                    unsafe {
                        let _ = PostMessageW(Some(w), WM_CLOSE, WPARAM(0), LPARAM(0));
                    }
                }
                unsafe {
                    let _ = SetForegroundWindow(hwnd());
                }
                key(VK_F2);
                st.next();
            }
        }
        14 if st.waited(500) => {
            let renaming = win(sh).is_some_and(|f| f.rename.is_some());
            st.check("folder_f2_starts_rename", renaming, "");
            type_text("renamed");
            key(VK_RETURN);
            st.next();
        }
        15 => {
            let done = test_dir().join("renamed.txt").exists();
            if done || st.waited(5000) {
                st.check("folder_rename", done, if done { "readme.txt -> renamed.txt" } else { "renamed.txt not found" });
                chord(&[VK_CONTROL, VK_SHIFT, VK_N]);
                st.next();
            }
        }
        16 => {
            let made = test_dir().join("New folder").is_dir();
            let renaming = win(sh).is_some_and(|f| f.rename.is_some());
            if (made && renaming) || st.waited(6000) {
                st.check("folder_new_folder_then_rename", made && renaming, format!("made {made}, rename box {renaming}"));
                type_text("made");
                key(VK_RETURN);
                st.next();
            }
        }
        17 => {
            let named = test_dir().join("made").is_dir();
            let sel = selected(sh);
            if (named && sel == ["made"]) || st.waited(6000) {
                st.check("folder_new_folder_named", named, sel.join(", "));
                key(VK_DELETE);
                st.next();
            }
        }
        18 => {
            let gone = !test_dir().join("made").exists();
            // Wait for the listing too, or "sub" is clicked where it was.
            let listed = win(sh).is_some_and(|f| index_of(f, "made").is_none() && !f.tab().loading);
            if (gone && listed) || st.waited(8000) {
                st.check("folder_delete", gone, "");
                super::selftest::memory_note("after a delete");
                if let Some((x, y)) = item_point(sh, "sub") {
                    click_at(x, y);
                    click_at(x, y);
                }
                st.next();
            }
        }
        19 => {
            let inside = loc(sh).to_lowercase().ends_with("\\sub");
            let listed = win(sh).is_some_and(|f| !f.tab().loading);
            if (inside && listed) || st.waited(5000) {
                st.check("folder_double_click_opens", inside, loc(sh));
                chord(&[VK_MENU, VK_UP]);
                st.next();
            }
        }
        20 => {
            let back = loc(sh).eq_ignore_ascii_case(&dir_str());
            let sel = selected(sh);
            if (back && sel == ["sub"]) || st.waited(5000) {
                st.check("folder_up_selects_child", back && sel == ["sub"], format!("{} [{}]", loc(sh), sel.join(", ")));
                chord(&[VK_MENU, VK_LEFT]);
                st.next();
            }
        }
        21 => {
            let inside = loc(sh).to_lowercase().ends_with("\\sub");
            if inside || st.waited(5000) {
                st.check("folder_back", inside, loc(sh));
                chord(&[VK_CONTROL, VK_T]);
                st.next();
            }
        }
        22 if st.waited(600) => {
            let n = win(sh).map(|f| f.tabs.len()).unwrap_or(0);
            st.check("folder_new_tab", n == 2, format!("{n} tabs"));
            chord(&[VK_CONTROL, VK_W]);
            st.next();
        }
        23 if st.waited(600) => {
            let n = win(sh).map(|f| f.tabs.len()).unwrap_or(0);
            st.check("folder_close_tab", n == 1, format!("{n} tabs"));
            // Every view, drawn once each.
            let h = hwnd();
            let mut times = Vec::new();
            for m in ViewMode::ALL {
                sh.fm_command(h, super::fm::cmd::VIEW_BASE + ViewMode::ALL.iter().position(|x| *x == m).unwrap_or(0) as u32);
                sh.fm_paint(h);
                times.push(format!("{}: {:.1} ms", m.as_str(), win(sh).map(|f| f.stats.last_paint_ms).unwrap_or(-1.0)));
            }
            let all = win(sh).is_some_and(|f| f.mode == ViewMode::Details);
            st.check("folder_view_modes", all, times.join(", "));
            super::selftest::memory_note("after the view modes");
            st.next();
        }
        24 if st.waited(300) => {
            if let Some((x, y)) = item_point(sh, "inner.txt") {
                right_click_at(x, y);
            }
            st.next();
        }
        25 => {
            let open = sh.menu.is_some();
            if open || st.waited(4000) {
                let labels = sh.menu.as_ref().map(|m| super::selftest_desk::menu_labels(&m.view.items)).unwrap_or_default();
                st.check("folder_context_menu", open, labels);
                super::selftest::memory_note("with a context menu");
                key(VK_ESCAPE);
                st.counter = sh.folders.len() as u32;
                let exe = std::env::current_exe().unwrap_or_default();
                let target = test_dir().join("sub2").display().to_string();
                if let Err(e) = std::process::Command::new(exe).arg("--open").arg(&target).spawn() {
                    log::warn(&format!("self-test: --open: {e}"));
                }
                st.next();
            }
        }
        26 => {
            let opened =
                sh.folders.len() as u32 > st.counter && sh.folders.last().is_some_and(|f| f.tab().loc.to_lowercase().ends_with("\\sub2"));
            if opened || st.waited(10_000) {
                st.check("open_forwarded_to_shell", opened, format!("{} folder windows", sh.folders.len()));
                st.next();
            }
        }
        27 => {
            // A network place that is not there must not freeze the window
            // (Windows can take many seconds to give up on it).
            let t0 = Instant::now();
            sh.fm_address_submit(hwnd(), UNREACHABLE);
            let took = ms(t0);
            let at = loc(sh);
            let went = at.eq_ignore_ascii_case(UNREACHABLE);
            // Either Windows gave up at once ("Can't find"), or the window
            // went there without waiting and the listing will say.
            let status = win(sh).and_then(|f| f.status.as_ref().map(|s| s.0.clone())).unwrap_or_default();
            st.check(
                "unreachable_path_never_freezes",
                took < 1000.0 && (went || status.starts_with("Can't find")),
                format!("answered in {took:.0} ms, at {at:?}, status {status:?}"),
            );
            st.mark = Instant::now();
            if went {
                st.next();
            } else {
                st.goto(FILES + 30);
            }
        }
        28 => {
            let Some(fw) = win(sh) else { return st.goto(FILES + 30) };
            let t = fw.tab();
            if !t.loading || st.waited(60_000) {
                let detail = format!("after {:.0} ms: {}", ms(st.mark), t.error.clone().unwrap_or_else(|| "still loading".into()));
                st.check("unreachable_path_says_so", !t.loading && t.error.is_some(), detail);
                st.goto(FILES + 30);
            }
        }
        30 => {
            close_test_windows(sh);
            st.next();
        }
        31 if st.waited(800) => {
            let left = sh.folders.iter().filter(|f| test_window(f)).count();
            st.check("folder_windows_close", left == 0, format!("{left} left; {} Files windows open in all", sh.folders.len()));
            super::selftest::memory_note("with the folder windows closed");
            // Off the UI thread too: 100,000 files take a while to go.
            log::spawn("selftest-files", || {
                let _ = std::fs::remove_dir_all(test_dir());
            });
            restore_windows();
            st.goto(AFTER);
        }
        _ => {}
    }
}
