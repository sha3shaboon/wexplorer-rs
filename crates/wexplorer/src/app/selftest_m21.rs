//! Self-test stage: utilities (M21). The ruler opens over the screen and
//! measures; picked colours are kept in the picker's history panel; a
//! workspace saves Notepad's place, moves it back, and starts it again
//! when it is closed; keep awake turns on with an island activity that
//! adds time and turns it off; and Files' tools rename a batch (with
//! undo), resize a picture, say which program holds a file, and find
//! duplicates and delete the marked ones.

use std::cell::RefCell;
use std::path::{Path, PathBuf};

use windows::Win32::Foundation::{HWND, RECT};
use windows::Win32::UI::WindowsAndMessaging::{GetWindowRect, SetWindowPos, SWP_NOACTIVATE, SWP_NOZORDER};

use wex_core::island::Kind;
use wex_core::snip::Purpose;
use wex_core::utilities::RulerMode;

use super::filetool::Tool;
use super::island_paint::Part;
use super::launch::{self, Origin};
use super::selftest::{SelfTest, AFTER, M21};
use super::shell::Shell;
use super::{filework, sysactions, tracker};

const WORKSPACE: u32 = 20;
const AWAKE: u32 = 40;
const RENAME: u32 = 50;
const RESIZE: u32 = 60;
const HOLDERS: u32 = 70;
const DUPES: u32 = 80;
const DONE: u32 = 90;

const WS_NAME: &str = "Self-test workspace";

#[derive(Default)]
struct Ctx {
    root: PathBuf,
    folder: Option<HWND>,
    notepads_before: Vec<HWND>,
    notepad: Option<HWND>,
    saved_rect: Option<RECT>,
    held: Option<std::fs::File>,
    island_was: bool,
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

fn rect(h: HWND) -> RECT {
    let mut r = RECT::default();
    unsafe {
        let _ = GetWindowRect(h, &mut r);
    }
    r
}

fn near(a: RECT, b: RECT) -> bool {
    (a.left - b.left).abs() <= 8 && (a.top - b.top).abs() <= 8 && (a.right - b.right).abs() <= 8 && (a.bottom - b.bottom).abs() <= 8
}

/// A 24-bit BMP of `w`×`h` (a gradient), for the resize test.
fn write_bmp(path: &Path, w: u32, h: u32) {
    let row = (w * 3).div_ceil(4) * 4;
    let size = 54 + row * h;
    let mut b = Vec::with_capacity(size as usize);
    b.extend_from_slice(b"BM");
    b.extend_from_slice(&size.to_le_bytes());
    b.extend_from_slice(&[0; 4]);
    b.extend_from_slice(&54u32.to_le_bytes());
    b.extend_from_slice(&40u32.to_le_bytes());
    b.extend_from_slice(&(w as i32).to_le_bytes());
    b.extend_from_slice(&(h as i32).to_le_bytes());
    b.extend_from_slice(&1u16.to_le_bytes());
    b.extend_from_slice(&24u16.to_le_bytes());
    b.extend_from_slice(&[0; 4]);
    b.extend_from_slice(&(row * h).to_le_bytes());
    b.extend_from_slice(&[0; 16]);
    for y in 0..h {
        for x in 0..w {
            b.extend_from_slice(&[(x * 255 / w) as u8, (y * 255 / h) as u8, 160]);
        }
        b.resize(b.len() + (row - w * 3) as usize, 0);
    }
    let _ = std::fs::write(path, b);
}

/// The test's folders: names to rename, a picture, a held file, and
/// duplicates (two copies alike, one in a subfolder, and a same-size
/// file that differs).
fn make_files(root: &Path) {
    let _ = std::fs::remove_dir_all(root);
    let rename = root.join("rename");
    let _ = std::fs::create_dir_all(&rename);
    for n in ["one", "two", "three"] {
        let _ = std::fs::write(rename.join(format!("{n}.txt")), n);
    }
    let pics = root.join("pictures");
    let _ = std::fs::create_dir_all(&pics);
    write_bmp(&pics.join("gradient.bmp"), 1000, 600);
    let _ = std::fs::write(root.join("held.txt"), "held by the self-test");
    let dupes = root.join("dupes");
    let _ = std::fs::create_dir_all(dupes.join("sub"));
    let same = vec![7u8; 4096];
    let mut other = same.clone();
    other[100] = 8;
    let _ = std::fs::write(dupes.join("a.bin"), &same);
    let _ = std::fs::write(dupes.join("b.bin"), &same);
    let _ = std::fs::write(dupes.join("sub").join("c.bin"), &same);
    let _ = std::fs::write(dupes.join("different.bin"), &other);
}

fn names(dir: &Path) -> Vec<String> {
    let mut v: Vec<String> =
        std::fs::read_dir(dir).into_iter().flatten().flatten().map(|e| e.file_name().to_string_lossy().into_owned()).collect();
    v.sort();
    v
}

fn island_on(sh: &mut Shell, on: bool) {
    if let Some(s) = wex_core::settings::find("island.enabled") {
        sh.set_setting(s, wex_core::settings::Value::Bool(on));
    }
}

fn s(p: &Path) -> String {
    p.to_string_lossy().into_owned()
}

pub fn step(sh: &mut Shell, st: &mut SelfTest) {
    let n = st.step - M21;
    match n {
        0 if st.waited(500) => {
            sh.close_flyout();
            sh.close_center();
            sh.hide_start();
            sh.close_menu();
            let root = st.dir.join("m21");
            make_files(&root);
            let folder = sh.open_folder_window(&s(&root));
            ctx(|c| {
                c.root = root;
                c.folder = folder;
                c.notepads_before = notepads(sh);
            });
            st.next();
        }
        // The ruler over the Files window: it opens and reads something.
        1 if st.waited(1500) => {
            sh.selftest_holds_snip = true;
            sh.start_ruler();
            st.next();
        }
        2 if st.waited(1000) => {
            let open = sh.snip.as_ref().map(|s| s.purpose);
            let f = ctx(|c| c.folder).map(wex_win::window::window_rect).unwrap_or_default();
            sh.ruler_point((f.left + f.width() / 2, f.bottom - 80));
            let state = sh.ruler_state();
            st.check(
                "ruler_measures",
                open == Some(Purpose::Ruler) && state.as_ref().is_some_and(|(m, w, h, _)| *m == RulerMode::Spacing && (*w > 0 || *h > 0)),
                format!("{open:?}; reading {state:?}"),
            );
            st.shot(sh, "m21-01-ruler");
            sh.close_snip();
            // Picked colours are remembered: the picker shows them.
            for rgb in [(0x1a, 0x73, 0xe8), (0xff, 0x8a, 0x00), (0x8e, 0x44, 0xad)] {
                sh.remember_color(rgb);
            }
            sh.start_color_picker();
            st.next();
        }
        3 if st.waited(1000) => {
            let view = sh.color_panel_view();
            let tree = sh.color_a11y();
            let swatches = tree.as_ref().map(|t| t.nodes.iter().filter(|n| n.name.starts_with('#')).count()).unwrap_or(0);
            let file = std::fs::read_to_string(st.dir.join("colors.json")).unwrap_or_default();
            st.check(
                "color_history_panel",
                view.as_ref().is_some_and(|v| v.colors.first() == Some(&(0x8e, 0x44, 0xad)) && v.colors.len() >= 3)
                    && swatches >= 3
                    && file.to_lowercase().contains("8e44ad"),
                format!("{} colours, {swatches} named swatches; file {file:?}", view.map(|v| v.colors.len()).unwrap_or(0)),
            );
            st.shot(sh, "m21-02-color-history");
            sh.close_snip();
            sh.selftest_holds_snip = false;
            launch::spawn(launch::request("notepad.exe", "", Origin::SelfTest), sh.controller);
            st.goto(M21 + WORKSPACE);
        }
        // A workspace: Notepad's place is saved and put back.
        WORKSPACE => {
            let before = ctx(|c| c.notepads_before.clone());
            let new: Vec<HWND> = notepads(sh).into_iter().filter(|h| !before.contains(h)).collect();
            if let (Some(&h), true) = (new.first(), st.waited(1500)) {
                unsafe {
                    let _ = SetWindowPos(h, None, 140, 120, 720, 480, SWP_NOZORDER | SWP_NOACTIVATE);
                }
                ctx(|c| c.notepad = Some(h));
                st.next();
            } else if st.waited(20_000) {
                st.check("workspace_saved", false, "no Notepad window after 20 s");
                st.goto(M21 + AWAKE);
            }
        }
        21 if st.waited(600) => {
            let h = ctx(|c| c.notepad).unwrap_or_default();
            let saved = sh.save_workspace(WS_NAME);
            let mine = saved.as_ref().and_then(|w| w.windows.iter().find(|x| x.app.to_lowercase().contains("notepad")).cloned());
            ctx(|c| c.saved_rect = Some(rect(h)));
            st.check(
                "workspace_saved",
                mine.as_ref().is_some_and(|w| w.rect == [140, 120, 720, 480]) && sh.workspace_names().iter().any(|n| n == WS_NAME),
                format!("{mine:?}; names {:?}", sh.workspace_names()),
            );
            unsafe {
                let _ = SetWindowPos(h, None, 400, 300, 500, 300, SWP_NOZORDER | SWP_NOACTIVATE);
            }
            st.next();
        }
        22 if st.waited(500) => {
            sh.open_workspace(WS_NAME);
            st.next();
        }
        23 if st.waited(800) => {
            let (h, want) = ctx(|c| (c.notepad.unwrap_or_default(), c.saved_rect.unwrap_or_default()));
            let got = rect(h);
            st.check("workspace_moves_back", near(got, want), format!("at {got:?}, saved {want:?}"));
            sysactions::close(h);
            st.next();
        }
        // Closed, it is started again and put in its place.
        24 if st.waited(1500) => {
            ctx(|c| c.notepads_before = notepads(sh));
            sh.open_workspace(WS_NAME);
            st.next();
        }
        25 => {
            let (before, want) = ctx(|c| (c.notepads_before.clone(), c.saved_rect.unwrap_or_default()));
            let new: Vec<HWND> = notepads(sh).into_iter().filter(|h| !before.contains(h)).collect();
            let placed = new.iter().find(|h| near(rect(**h), want)).copied();
            if placed.is_some() && st.waited(2500) || st.waited(25_000) {
                let got = new.first().map(|h| rect(*h));
                st.check("workspace_launches", placed.is_some(), format!("{} new Notepad; first at {got:?}, saved {want:?}", new.len()));
                st.shot(sh, "m21-03-workspace");
                ctx(|c| c.notepad = placed.or(new.first().copied()));
                if let Some(h) = ctx(|c| c.notepad.take()) {
                    sysactions::close(h);
                }
                sh.delete_workspace(WS_NAME);
                st.goto(M21 + AWAKE);
            }
        }
        // Keep awake: on for 30 minutes, the island's coffee activity adds
        // half an hour, and turns it off.
        AWAKE => {
            ctx(|c| c.island_was = sh.cfg_raw.island.enabled);
            island_on(sh, true);
            sh.keep_awake_for(30);
            st.next();
        }
        41 if st.waited(700) => {
            let left = sh.awake_view().and_then(|v| v.0).unwrap_or(0);
            let tile = sh.cfg.quick.tiles.iter().any(|t| t == "keep_awake")
                || wex_core::quick::tiles_from_config(&sh.cfg.quick.tiles).contains(&wex_core::quick::TileKind::Awake);
            let file = std::fs::read_to_string(st.dir.join("awake.txt")).unwrap_or_default();
            st.check(
                "keep_awake_on",
                sh.awake_on()
                    && (1700..=1800).contains(&left)
                    && sh.island.model.has(Kind::Awake)
                    && tile
                    && file.trim().parse::<u64>().is_ok(),
                format!("on {}, {left} s left; island {}; tile {tile}; saved {file:?}", sh.awake_on(), sh.island.model.has(Kind::Awake)),
            );
            sh.island_click(Part::Body, None);
            st.next();
        }
        42 if st.waited(900) => {
            st.shot(sh, "m21-04-keep-awake");
            sh.island_click(Part::AwakeMore, None);
            let left = sh.awake_view().and_then(|v| v.0).unwrap_or(0);
            sh.island_click(Part::AwakeStop, None);
            st.check(
                "keep_awake_island",
                (3500..=3600).contains(&left) && !sh.awake_on(),
                format!("{left} s after half an hour more; on after stop {}", sh.awake_on()),
            );
            island_on(sh, ctx(|c| c.island_was));
            st.goto(M21 + RENAME);
        }
        // Batch rename: a preview of every new name, then undo.
        RENAME => {
            let (root, owner) = ctx(|c| (c.root.clone(), c.folder));
            let dir = root.join("rename");
            let paths: Vec<String> = ["one.txt", "three.txt", "two.txt"].iter().map(|n| s(&dir.join(n))).collect();
            if let Some(owner) = owner {
                sh.open_file_tool(owner, Tool::Rename, s(&dir), paths);
                sh.file_tool_set_fields("", "note {n:2}");
            }
            st.next();
        }
        51 if st.waited(700) => {
            let preview: Vec<Option<String>> = sh
                .file_tool
                .as_ref()
                .and_then(|t| t.outcomes.as_ref().ok().cloned())
                .unwrap_or_default()
                .iter()
                .map(|o| o.new_name().map(str::to_owned))
                .collect();
            let want: Vec<Option<String>> = ["note 01.txt", "note 02.txt", "note 03.txt"].iter().map(|s| Some(s.to_string())).collect();
            st.check("rename_preview", preview == want, format!("{preview:?}"));
            st.shot(sh, "m21-05-rename");
            sh.file_tool_press_go();
            st.next();
        }
        52 if st.waited(500) => {
            let dir = ctx(|c| c.root.join("rename"));
            let after = names(&dir);
            st.check(
                "rename_applies",
                after == ["note 01.txt", "note 02.txt", "note 03.txt"] && sh.file_tool.is_none(),
                format!("{after:?}"),
            );
            sh.undo_batch_rename();
            let undone = names(&dir);
            st.check("rename_undo", undone == ["one.txt", "three.txt", "two.txt"], format!("{undone:?}"));
            st.goto(M21 + RESIZE);
        }
        // Resize: Small, as a copy beside it.
        RESIZE => {
            let (root, owner) = ctx(|c| (c.root.clone(), c.folder));
            let dir = root.join("pictures");
            if let Some(owner) = owner {
                sh.open_file_tool(owner, Tool::Resize, s(&dir), vec![s(&dir.join("gradient.bmp"))]);
                sh.file_tool_chip(0);
            }
            st.next();
        }
        61 if st.waited(1500) => {
            let read = sh.file_tool.as_ref().map(|t| t.sizes.values().copied().collect::<Vec<_>>()).unwrap_or_default();
            st.check("resize_reads_sizes", read == [(1000, 600)], format!("{read:?}"));
            st.shot(sh, "m21-06-resize");
            sh.file_tool_press_go();
            st.next();
        }
        62 => {
            let out = ctx(|c| c.root.join("pictures").join("gradient (Small).bmp"));
            let size = out.exists().then(|| filework::picture_size_of(&s(&out))).flatten();
            if size.is_some() || st.waited(15_000) {
                st.check(
                    "resize_writes_copy",
                    size == Some((800, 480)) && sh.file_tool.is_none(),
                    format!("{} \u{2192} {size:?}", out.display()),
                );
                st.goto(M21 + HOLDERS);
            }
        }
        // What's using a file: this shell holds one open.
        HOLDERS => {
            let (root, owner) = ctx(|c| (c.root.clone(), c.folder));
            let held = root.join("held.txt");
            ctx(|c| c.held = std::fs::File::open(&held).ok());
            if let Some(owner) = owner {
                sh.open_file_tool(owner, Tool::Holders, s(&root), vec![s(&held)]);
            }
            st.next();
        }
        71 => {
            let got = sh.file_tool.as_ref().and_then(|t| t.holders.clone());
            if got.is_some() || st.waited(15_000) {
                let me = std::process::id();
                let ok = got.as_ref().is_some_and(|h| h.as_ref().is_ok_and(|h| h.iter().any(|x| x.pid == me && x.kind == "This shell")));
                st.check("holders_listed", ok, format!("{got:?}"));
                st.shot(sh, "m21-07-holders");
                sh.close_file_tool();
                ctx(|c| c.held = None);
                st.goto(M21 + DUPES);
            }
        }
        // Duplicates: three alike, all but the oldest marked, deleted.
        DUPES => {
            let (root, owner) = ctx(|c| (c.root.clone(), c.folder));
            if let Some(owner) = owner {
                sh.open_file_tool(owner, Tool::Duplicates, s(&root), vec![s(&root.join("dupes"))]);
            }
            st.next();
        }
        81 => {
            let groups = sh.file_tool.as_ref().and_then(|t| t.groups.clone());
            if groups.is_some() || st.waited(20_000) {
                let marked = sh.file_tool.as_ref().map(|t| t.marked.len()).unwrap_or(0);
                let sets: Vec<usize> = groups.iter().flatten().map(Vec::len).collect();
                st.check("duplicates_found", sets == [3] && marked == 2, format!("sets {sets:?}, {marked} marked"));
                st.shot(sh, "m21-08-duplicates");
                sh.file_tool_press_go();
                st.next();
            }
        }
        82 => {
            let dir = ctx(|c| c.root.join("dupes"));
            let left = ["a.bin", "b.bin", "sub/c.bin"].iter().filter(|n| dir.join(n).exists()).count();
            if left == 1 || st.waited(15_000) {
                st.check(
                    "duplicates_deleted",
                    left == 1 && dir.join("different.bin").exists() && sh.file_tool.is_none(),
                    format!("{left} of the three left"),
                );
                st.goto(M21 + DONE);
            }
        }
        DONE => {
            sh.selftest_holds_snip = false;
            sh.close_snip();
            sh.close_file_tool();
            sh.keep_awake_for_off();
            ctx(|c| c.held = None);
            if let Some(h) = ctx(|c| c.notepad.take()) {
                sysactions::close(h);
            }
            if let Some(h) = ctx(|c| c.folder.take()) {
                sysactions::close(h);
            }
            st.next();
        }
        91 if st.waited(600) => {
            let root = ctx(|c| std::mem::take(&mut c.root));
            let _ = std::fs::remove_dir_all(root);
            st.goto(AFTER);
        }
        _ => {}
    }
}
