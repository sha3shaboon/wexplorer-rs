//! Self-test stage: the drop shelf and notes that stick to things (M22).
//!
//! The shelf: a file dragged out of Files with a shake opens it (in shell
//! mode, where the shell's mouse hook runs; in dev mode it is opened
//! first) and lands on it as a pointer; text, a link and a picture are
//! kept as files; it reads a real data object, survives a restart, shows
//! its taskbar button, follows a rename and lets items go.
//!
//! Notes: a note on a document hangs from Notepad's window and opens as a
//! card; it goes away when another window comes to the front and comes
//! back with Notepad; notes on a folder, an app and a website show where
//! they belong; Files marks the noted file; Win+Shift+N offers a choice of
//! targets; notes follow renames, survive a restart, are read by UI
//! Automation and are deleted from their card.

use std::cell::RefCell;
use std::path::{Path, PathBuf};

use windows::Win32::Foundation::{HWND, POINT};
use windows::Win32::Graphics::Gdi::ClientToScreen;
use windows::Win32::UI::WindowsAndMessaging::{IsWindowVisible, SetWindowPos, SWP_NOACTIVATE, SWP_NOZORDER};

use wex_core::shelf::ItemKind;
use wex_core::sticky::Target;

use super::launch::{self, Origin};
use super::selftest::{SelfTest, AFTER, M22};
use super::selftest_desk::{play, In};
use super::shelfwin::{Dropped, Opened};
use super::shell::Shell;
use super::{startmenu, sysactions, tracker};

const NOTES: u32 = 40;
const DONE: u32 = 90;

#[derive(Default)]
struct Ctx {
    root: PathBuf,
    folder: Option<HWND>,
    notepads_before: Vec<HWND>,
    notepad: Option<HWND>,
    doc_note: u64,
}

thread_local! {
    static CTX: RefCell<Ctx> = RefCell::new(Ctx::default());
}

fn ctx<R>(f: impl FnOnce(&mut Ctx) -> R) -> R {
    CTX.with(|c| f(&mut c.borrow_mut()))
}

fn s(p: &Path) -> String {
    p.to_string_lossy().into_owned()
}

fn notepads(sh: &Shell) -> Vec<HWND> {
    SelfTest::find_notepads(sh).into_iter().map(tracker::hwnd_of).collect()
}

/// An item's name in a Files window, on screen.
fn item_point(sh: &mut Shell, folder: HWND, key: &str) -> Option<(i32, i32)> {
    let fw = sh.fm(folder)?;
    let t = fw.tab();
    let i = (0..t.shown.len()).find(|&i| t.entry(i).is_some_and(|e| e.key.eq_ignore_ascii_case(key)))?;
    let r = super::fm::fm_rename_rect(fw, i);
    let scale = fw.surface.scale();
    let mut pt = POINT::default();
    unsafe {
        let _ = ClientToScreen(folder, &mut pt);
    }
    Some((pt.x + ((r.x + 14.0) * scale) as i32, pt.y + ((r.y + r.h / 2.0) * scale) as i32))
}

/// The shelf's list, on screen.
fn shelf_point(sh: &Shell) -> Option<(i32, i32)> {
    let s = sh.shelf.as_ref()?;
    let r = wex_win::window::window_rect(s.hwnd);
    Some(((r.left + r.right) / 2, r.top + r.height() / 3))
}

pub fn step(sh: &mut Shell, st: &mut SelfTest) {
    let n = st.step - M22;
    let shell_mode = sh.mode == super::shell::Mode::Shell;
    match n {
        0 if st.waited(500) => {
            sh.close_flyout();
            sh.close_center();
            sh.hide_start();
            sh.close_menu();
            sh.close_shelf();
            sh.shelf_clear();
            let root = st.dir.join("m22");
            let _ = std::fs::remove_dir_all(&root);
            let _ = std::fs::create_dir_all(root.join("project"));
            let _ = std::fs::write(root.join("report.txt"), "the quarterly report");
            let _ = std::fs::write(root.join("plan.txt"), "the plan");
            let folder = sh.open_folder_window(&s(&root));
            if let Some(f) = folder {
                unsafe {
                    let _ = SetWindowPos(f, None, 80, 80, 900, 600, SWP_NOZORDER | SWP_NOACTIVATE);
                }
            }
            ctx(|c| {
                c.root = root;
                c.folder = folder;
                c.notepads_before = notepads(sh);
            });
            st.next();
        }
        // Drag report.txt out of Files; a shake on the way calls the shelf
        // (dev mode: no hook, so it is opened first), and it lands there.
        1 if st.waited(1500) => {
            let (root, folder) = ctx(|c| (c.root.clone(), c.folder));
            let key = s(&root.join("report.txt"));
            let from = folder.and_then(|f| item_point(sh, f, &key));
            if !shell_mode {
                sh.open_shelf(Opened::Asked, None);
            }
            super::winkey::shelf_sees_injected(true);
            let Some((x, y)) = from else {
                st.check("shelf_drop_from_files", false, "report.txt not found in Files");
                st.goto(M22 + 10);
                return;
            };
            let mut script = vec![In::Move(x, y), In::Wait(100), In::Down, In::Wait(150)];
            // Out of the item far enough to start a drag, then a shake.
            for k in 1..=6 {
                script.push(In::Move(x + k * 20, y + 60));
                script.push(In::Wait(25));
            }
            let cx = x + 300;
            for k in 0..10 {
                script.push(In::Move(if k % 2 == 0 { cx + 90 } else { cx - 90 }, y + 120));
                script.push(In::Wait(45));
            }
            script.push(In::Wait(900));
            ctx(|c| c.doc_note = 0);
            play(script);
            st.next();
        }
        // The shake has been played: the shelf is out (shell mode), then the drop.
        2 if st.waited(2000) => {
            if shell_mode {
                st.check("shelf_shake_opens", sh.shelf.is_some(), format!("shelf open: {}", sh.shelf.is_some()));
            }
            let Some((tx, ty)) = shelf_point(sh) else {
                st.check("shelf_drop_from_files", false, "no shelf to drop on");
                play(vec![In::Up]);
                st.goto(M22 + 10);
                return;
            };
            let mut script = Vec::new();
            let (sx, sy) = super::taskbar::cursor_pos();
            for k in 1..=12 {
                script.push(In::Move(sx + (tx - sx) * k / 12, sy + (ty - sy) * k / 12));
                script.push(In::Wait(40));
            }
            script.extend([In::Wait(400), In::Move(tx, ty), In::Wait(300), In::Up]);
            play(script);
            st.next();
        }
        3 if st.waited(2500) => {
            let report = ctx(|c| s(&c.root.join("report.txt")));
            let items = sh.shelf_items().items.clone();
            let got = items.iter().find(|i| i.path.eq_ignore_ascii_case(&report)).cloned();
            st.check(
                "shelf_drop_from_files",
                got.as_ref().is_some_and(|i| i.kind == ItemKind::File) && Path::new(&report).exists(),
                format!(
                    "{} items: {:?}; source still there {}",
                    items.len(),
                    items.iter().map(|i| &i.label).collect::<Vec<_>>(),
                    Path::new(&report).exists()
                ),
            );
            super::winkey::shelf_sees_injected(false);
            st.goto(M22 + 10);
        }
        // Text, a link and a picture are kept as files; a folder as a pointer.
        10 => {
            let root = ctx(|c| c.root.clone());
            sh.shelf_take(Dropped { paths: vec![(s(&root.join("project")), true)], ..Default::default() });
            sh.shelf_take(Dropped { text: Some("Call the printer shop\nabout the posters".into()), ..Default::default() });
            sh.shelf_take(Dropped { url: Some(("https://www.example.com/guide".into(), "The guide".into())), ..Default::default() });
            sh.shelf_take(Dropped { picture: Some((b"BM-not-really-a-picture".to_vec(), "png")), ..Default::default() });
            st.next();
        }
        11 if st.waited(600) => {
            let items = sh.shelf_items().items.clone();
            let kinds: Vec<ItemKind> = items.iter().map(|i| i.kind).collect();
            let dir = sh.shelf_dir();
            let text = items.iter().find(|i| i.kind == ItemKind::Text);
            let link = items.iter().find(|i| i.kind == ItemKind::Link);
            let pic = items.iter().find(|i| i.kind == ItemKind::Picture);
            let link_file = link.map(|l| std::fs::read_to_string(&l.path).unwrap_or_default()).unwrap_or_default();
            let text_file = text.map(|l| std::fs::read_to_string(&l.path).unwrap_or_default()).unwrap_or_default();
            st.check(
                "shelf_keeps_kinds",
                kinds.contains(&ItemKind::Folder)
                    && text.is_some_and(|t| Path::new(&t.path).starts_with(&dir) && t.label.starts_with("Call the printer shop"))
                    && text_file.contains("about the posters")
                    && link.is_some_and(|l| l.label == "The guide" && l.url == "https://www.example.com/guide")
                    && link_file.contains("URL=https://www.example.com/guide")
                    && pic.is_some_and(|p| p.path.ends_with(".png") && Path::new(&p.path).exists()),
                format!("{kinds:?}; text {:?}; link {link_file:?}", text.map(|t| &t.label)),
            );
            // A real data object, as a drop brings it.
            let report = ctx(|c| s(&c.root.join("plan.txt")));
            let read = super::shellitem::data_object(std::slice::from_ref(&report)).map(|d| super::shelfwin::read_drop(&d));
            st.check(
                "shelf_reads_drops",
                read.as_ref().is_ok_and(|d| d.paths.iter().any(|(p, dir)| p.eq_ignore_ascii_case(&report) && !dir)),
                format!("{:?}", read.map(|d| d.paths)),
            );
            st.shot(sh, "m22-01-shelf");
            st.next();
        }
        // Restart: the shelf reads its file again; the taskbar has its button.
        12 if st.waited(300) => {
            let before = sh.shelf_count();
            sh.close_shelf();
            sh.shelf_model = None;
            let after = sh.shelf_count();
            let button = sh.indicator_views().iter().any(|v| v.kind == wex_core::config::Indicator::Shelf);
            st.check(
                "shelf_survives_restart",
                before >= 4 && after == before && button,
                format!("{before} before, {after} after; button {button}"),
            );
            sh.toggle_shelf();
            st.check("shelf_button_opens", sh.shelf.is_some(), format!("open {}", sh.shelf.is_some()));
            // A rename in Files: the shelf follows.
            let root = ctx(|c| c.root.clone());
            let (from, to) = (s(&root.join("report.txt")), s(&root.join("report (final).txt")));
            let moved = std::fs::rename(&from, &to).is_ok();
            sh.shelf_renamed(&from, &to);
            let follows = sh.shelf_items().items.iter().any(|i| i.path == to && i.label == "report (final).txt");
            st.check("shelf_follows_rename", moved && follows, format!("moved {moved}; follows {follows}"));
            // Items go: a kept text's file goes with it, a pointed-to file stays.
            let text = sh.shelf_items().items.iter().find(|i| i.kind == ItemKind::Text).map(|i| (i.id, i.path.clone()));
            let file = sh.shelf_items().items.iter().find(|i| i.path == to).map(|i| i.id);
            let ids: Vec<u64> = text.iter().map(|t| t.0).chain(file).collect();
            sh.shelf_remove(&ids);
            let text_gone = text.as_ref().is_some_and(|t| !Path::new(&t.1).exists());
            let ok = text_gone && Path::new(&to).exists() && !sh.shelf_items().items.iter().any(|i| ids.contains(&i.id));
            st.check("shelf_removes", ok, format!("kept text deleted {text_gone}; file kept {}", Path::new(&to).exists()));
            sh.shelf_clear();
            st.check("shelf_clears", sh.shelf_count() == 0 && sh.shelf.is_some(), format!("{} left", sh.shelf_count()));
            sh.close_shelf();
            launch::spawn(launch::request("notepad.exe", &format!("\"{}\"", s(&root.join("plan.txt"))), Origin::SelfTest), sh.controller);
            st.goto(M22 + NOTES);
        }
        // Notes: Notepad with plan.txt.
        NOTES => {
            let before = ctx(|c| c.notepads_before.clone());
            let new: Vec<HWND> = notepads(sh).into_iter().filter(|h| !before.contains(h) && tracker::title(*h).contains("plan")).collect();
            if let (Some(&h), true) = (new.first(), st.waited(1500)) {
                unsafe {
                    let _ = SetWindowPos(h, None, 260, 200, 760, 500, SWP_NOZORDER | SWP_NOACTIVATE);
                }
                startmenu::force_foreground(h);
                ctx(|c| c.notepad = Some(h));
                st.next();
            } else if st.waited(20_000) {
                st.check("note_on_document", false, "no Notepad with plan.txt after 20 s");
                st.goto(M22 + DONE);
            }
        }
        41 if st.waited(800) => {
            let (h, root) = ctx(|c| (c.notepad.unwrap_or_default(), c.root.clone()));
            let id = sh.new_note(Target::Document(s(&root.join("plan.txt"))), "Bring the slides\nand the budget", Some(h));
            ctx(|c| c.doc_note = id);
            st.next();
        }
        42 if st.waited(800) => {
            let (h, id) = ctx(|c| (c.notepad.unwrap_or_default(), c.doc_note));
            let w = sh.sticky.wins.iter().find(|w| w.id == id).map(|w| (w.hwnd, w.open));
            let r = w.map(|(hw, _)| wex_win::window::window_rect(hw)).unwrap_or_default();
            let nr = wex_win::window::window_rect(h);
            let visible = w.is_some_and(|(hw, _)| unsafe { IsWindowVisible(hw).as_bool() });
            st.check(
                "note_on_document",
                w.is_some_and(|(_, open)| open)
                    && visible
                    && sh.sticky.shown_for == h.0 as isize
                    && r.left >= nr.left - 4
                    && r.right <= nr.right + 4,
                format!("note window {w:?} at {r:?}, Notepad at {nr:?}"),
            );
            st.shot(sh, "m22-02-note-card");
            let tree = w.and_then(|(hw, _)| sh.note_a11y(hw));
            let edit = tree.as_ref().and_then(|t| t.nodes.iter().find(|n| n.role == wex_core::a11y::Role::Edit).cloned());
            st.check(
                "note_accessible",
                edit.as_ref().is_some_and(|e| e.value.as_ref().is_some_and(|(v, _)| v.contains("Bring the slides"))),
                format!("{edit:?}"),
            );
            // Folded back to its tab.
            if let Some(i) = sh.sticky.wins.iter().position(|w| w.id == id) {
                sh.note_set_open(i, false);
            }
            st.next();
        }
        43 if st.waited(700) => {
            let id = ctx(|c| c.doc_note);
            let w = sh.sticky.wins.iter().find(|w| w.id == id).map(|w| (w.hwnd, w.open));
            let r = w.map(|(hw, _)| wex_win::window::window_rect(hw)).unwrap_or_default();
            let scale = wex_win::window::primary_monitor().map(|m| m.dpi as f32 / 96.0).unwrap_or(1.0);
            let tab_w = (wex_core::sticky::TAB_W * scale) as i32;
            st.check(
                "note_folds_to_tab",
                w.is_some_and(|(_, open)| !open) && (r.width() - tab_w).abs() <= 2 && !sh.notes().get(id).is_some_and(|n| n.open),
                format!("{w:?} {}x{}", r.width(), r.height()),
            );
            st.shot(sh, "m22-03-note-tab");
            // Another window in front: the note goes.
            if let Some(f) = ctx(|c| c.folder) {
                startmenu::force_foreground(f);
            }
            st.next();
        }
        44 if st.waited(800) => {
            sh.notes_sync();
            let id = ctx(|c| c.doc_note);
            let gone = !sh.sticky.wins.iter().any(|w| w.id == id);
            if let Some(h) = ctx(|c| c.notepad) {
                startmenu::force_foreground(h);
            }
            st.check("note_leaves_with_window", gone, format!("{} notes shown", sh.sticky.wins.len()));
            st.next();
        }
        45 if st.waited(800) => {
            sh.notes_sync();
            let id = ctx(|c| c.doc_note);
            st.check(
                "note_returns_with_window",
                sh.sticky.wins.iter().any(|w| w.id == id),
                format!("{} notes shown", sh.sticky.wins.len()),
            );
            // Notes on the app and on a website show on Notepad too.
            let h = ctx(|c| c.notepad.unwrap_or_default());
            let app = sh.model.get(tracker::id_of(h)).map(|t| t.app.clone()).unwrap_or_default();
            sh.new_note(Target::App(app.clone()), "Notepad: save as UTF-8", Some(h));
            sh.sticky.test_url = Some((h.0 as isize, "https://docs.example.com/guide".into()));
            sh.new_note(Target::Site("example.com".into()), "Read chapter 3", Some(h));
            st.next();
        }
        46 if st.waited(900) => {
            sh.notes_sync();
            let n = sh.sticky.wins.len();
            let on: Vec<String> = sh.note_refs().iter().map(|r| r.on.clone()).collect();
            st.check(
                "notes_on_app_and_site",
                n == 3
                    && on.iter().any(|o| o == "plan.txt")
                    && on.iter().any(|o| o == "example.com")
                    && on.iter().any(|o| o.eq_ignore_ascii_case("notepad")),
                format!("{n} shown; on {on:?}"),
            );
            st.shot(sh, "m22-04-notes");
            // Win+Shift+N offers what this window has open.
            let h = ctx(|c| c.notepad.unwrap_or_default());
            sh.add_note_here(Some((h, String::new())));
            st.next();
        }
        47 if st.waited(700) => {
            let menu = sh.menu.as_ref().map(|m| m.purpose.clone());
            let labels: Vec<String> = sh
                .menu
                .as_ref()
                .map(|m| {
                    m.view
                        .items
                        .iter()
                        .filter_map(|i| match i {
                            wex_core::menu::MenuItem::Action { label, .. } => Some(label.clone()),
                            _ => None,
                        })
                        .collect()
                })
                .unwrap_or_default();
            st.check(
                "note_chooser",
                matches!(menu, Some(super::popup::Purpose::NoteTarget))
                    && labels.iter().any(|l| l.contains("document"))
                    && labels.iter().any(|l| l.contains("website")),
                format!("{labels:?}"),
            );
            st.shot(sh, "m22-05-note-chooser");
            sh.close_menu();
            // A folder's note on Files, and Files marks the noted file.
            let (root, f) = ctx(|c| (c.root.clone(), c.folder));
            if let Some(f) = f {
                startmenu::force_foreground(f);
                sh.new_note(Target::Folder(s(&root)), "Tidy this folder up", Some(f));
            }
            st.next();
        }
        48 if st.waited(900) => {
            let (root, f) = ctx(|c| (c.root.clone(), c.folder.unwrap_or_default()));
            sh.notes_sync_for_test(f);
            let shown = sh.sticky.shown_for == f.0 as isize && !sh.sticky.wins.is_empty();
            sh.fm_paint(f);
            let plan = s(&root.join("plan.txt")).to_lowercase();
            let marked = sh.fm(f).is_some_and(|fw| fw.noted.contains(&plan));
            st.check(
                "note_on_folder",
                shown,
                format!("shown for {:x}, Files {:x}; {} notes", sh.sticky.shown_for, f.0 as isize, sh.sticky.wins.len()),
            );
            st.check("files_marks_noted", marked, format!("noted {:?}", sh.fm(f).map(|fw| fw.noted.clone())));
            st.shot(sh, "m22-06-folder-note");
            // Renamed in Files: the note follows; then a restart.
            let id = ctx(|c| c.doc_note);
            let (from, to) = (s(&root.join("plan.txt")), s(&root.join("plan v2.txt")));
            sh.notes_renamed(&from, &to);
            let follows = sh.notes().get(id).is_some_and(|n| n.target == Target::Document(to.clone()));
            let count = sh.notes().notes.len();
            sh.notes_hide_all();
            sh.reset_notes_for_test();
            let file = std::fs::read_to_string(st.dir.join("notes.toml")).unwrap_or_default();
            let again = sh.notes().notes.len();
            st.check("note_follows_rename", follows && file.contains("plan v2.txt"), format!("follows {follows}"));
            st.check("notes_survive_restart", count == 4 && again == count, format!("{count} before, {again} after"));
            // Back on plan.txt's old name for the window's title, then deleted from its card.
            sh.notes_renamed(&to, &from);
            if let Some(h) = ctx(|c| c.notepad) {
                startmenu::force_foreground(h);
            }
            st.next();
        }
        49 if st.waited(900) => {
            sh.notes_sync();
            let id = ctx(|c| c.doc_note);
            if let Some(i) = sh.sticky.wins.iter().position(|w| w.id == id) {
                let hw = sh.sticky.wins[i].hwnd;
                sh.note_set_open(i, true);
                sh.note_a11y_act(hw, wex_core::a11y::id(3, 0), wex_core::a11y::Action::Invoke);
            }
            let gone = sh.notes().get(id).is_none() && !sh.sticky.wins.iter().any(|w| w.id == id);
            st.check("note_deleted", gone, format!("{} notes left", sh.notes().notes.len()));
            st.goto(M22 + DONE);
        }
        DONE => {
            sh.sticky.test_url = None;
            let ids: Vec<u64> = sh.notes().notes.iter().map(|n| n.id).collect();
            for id in ids {
                sh.notes().remove(id);
            }
            sh.notes_hide_all();
            sh.close_shelf();
            if let Some(h) = ctx(|c| c.notepad.take()) {
                sysactions::close(h);
            }
            if let Some(f) = ctx(|c| c.folder.take()) {
                sysactions::close(f);
            }
            st.goto(AFTER);
        }
        _ => {}
    }
}
