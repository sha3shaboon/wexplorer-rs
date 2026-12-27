//! Self-test steps for desktop icons, drag and drop, and context menus
//! from the extension host (shell mode only: next to explorer the desktop
//! is explorer's).
//!
//! Test items are made in the user's Desktop folder and removed at the end.
//! Mouse drags run on a separate thread, because a drag runs the system's
//! drag loop on the shell's thread until the button is released.

use std::cell::RefCell;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use windows::Win32::Foundation::{HWND, LPARAM};
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::WindowsAndMessaging::{
    EnumWindows, GetWindow, GetWindowLongW, GetWindowThreadProcessId, IsIconic, IsWindow, IsWindowVisible, ShowWindow, GWL_EXSTYLE,
    GWL_STYLE, GW_OWNER, SW_MINIMIZE, SW_SHOWNOACTIVATE, WS_CAPTION, WS_EX_TOOLWINDOW,
};
use windows_core::BOOL;

use wex_core::a11y::Role;
use wex_core::exthost::Request;
use wex_core::menu::{strip_mnemonic, MenuItem};
use wex_win::window;

use super::deskicons::cmd;
use super::deskitems::{self, RECYCLE_BIN};
use super::dragdrop::DRAG_STATS;
use super::exthost::EXT_BASE;
use super::log;
use super::popup::Purpose;
use super::selftest::{click_at, key, key_event, right_click_at, send, type_text, SelfTest, AFTER_DESK, DESK};
use super::shell::Shell;
use super::widgets::WPart;

const A: &str = "wex-test-a.txt";
const B: &str = "wex-test-b.txt";
const FOLDER: &str = "wex-test-folder";
const RENAMED: &str = "wex-test-renamed.txt";
const COPY: &str = "wex-test-renamed - Copy.txt";

#[derive(Clone, Copy, Debug)]
pub(super) enum In {
    Move(i32, i32),
    Down,
    Up,
    KeyDown(VIRTUAL_KEY),
    KeyUp(VIRTUAL_KEY),
    Wait(u64),
}

fn mouse(flags: MOUSE_EVENT_FLAGS, dx: i32, dy: i32) -> INPUT {
    INPUT { r#type: INPUT_MOUSE, Anonymous: INPUT_0 { mi: MOUSEINPUT { dx, dy, mouseData: 0, dwFlags: flags, time: 0, dwExtraInfo: 0 } } }
}

/// An absolute move over the whole virtual screen (no pointer acceleration).
fn move_to(x: i32, y: i32) -> INPUT {
    let vs = window::virtual_screen();
    let nx = ((x - vs.left) as i64 * 65535 / (vs.width() - 1).max(1) as i64) as i32;
    let ny = ((y - vs.top) as i64 * 65535 / (vs.height() - 1).max(1) as i64) as i32;
    mouse(MOUSEEVENTF_MOVE | MOUSEEVENTF_ABSOLUTE | MOUSEEVENTF_VIRTUALDESK, nx, ny)
}

/// Play input on another thread (the shell's thread may be in a drag loop).
pub(super) fn play(script: Vec<In>) {
    std::thread::spawn(move || {
        for s in script {
            match s {
                In::Move(x, y) => send(&[move_to(x, y)]),
                In::Down => send(&[mouse(MOUSEEVENTF_LEFTDOWN, 0, 0)]),
                In::Up => send(&[mouse(MOUSEEVENTF_LEFTUP, 0, 0)]),
                In::KeyDown(k) => send(&[key_event(k, false)]),
                In::KeyUp(k) => send(&[key_event(k, true)]),
                In::Wait(ms) => std::thread::sleep(Duration::from_millis(ms)),
            }
        }
    });
}

/// Press at `from`, move in steps, release at `to`.
pub(super) fn drag(from: (i32, i32), to: (i32, i32)) -> Vec<In> {
    let mut s = vec![In::Move(from.0, from.1), In::Wait(80), In::Down, In::Wait(150)];
    let steps = 16;
    for k in 1..=steps {
        let x = from.0 + (to.0 - from.0) * k / steps;
        let y = from.1 + (to.1 - from.1) * k / steps;
        s.push(In::Move(x, y));
        s.push(In::Wait(30));
    }
    s.extend([In::Wait(250), In::Move(to.0, to.1), In::Wait(150), In::Up]);
    s
}

fn chord(modifier: VIRTUAL_KEY, vk: VIRTUAL_KEY) {
    send(&[key_event(modifier, false), key_event(vk, false), key_event(vk, true), key_event(modifier, true)]);
}

fn desktop_dir() -> PathBuf {
    PathBuf::from(deskitems::user_desktop().unwrap_or_default())
}

fn key_of(name: &str) -> String {
    desktop_dir().join(name).display().to_string()
}

fn listed(sh: &Shell, name: &str) -> bool {
    sh.desk.as_ref().is_some_and(|d| d.index_of(&key_of(name)).is_some())
}

fn center(sh: &Shell, name: &str) -> Option<(i32, i32)> {
    sh.desk_item_screen_center(&key_of(name))
}

/// The file name of an item (display names hide extensions).
fn file_name(key: &str) -> String {
    Path::new(key).file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_else(|| key.to_owned())
}

fn selected_names(sh: &Shell) -> Vec<String> {
    sh.desk.as_ref().map(|d| d.selection().into_iter().map(|i| file_name(&d.items[i].key)).collect()).unwrap_or_default()
}

thread_local! {
    /// Windows minimized so that the desktop can be clicked (on the CI
    /// machine the runner's console covers most of it).
    static MINIMIZED: RefCell<Vec<isize>> = const { RefCell::new(Vec::new()) };
}

/// Minimize other programs' top-level windows; `restore_windows` puts them back.
pub(super) fn uncover_desktop() {
    unsafe extern "system" fn each(hwnd: HWND, lp: LPARAM) -> BOOL {
        let out = unsafe { &mut *(lp.0 as *mut Vec<isize>) };
        unsafe {
            let mut pid = 0u32;
            GetWindowThreadProcessId(hwnd, Some(&mut pid));
            let style = GetWindowLongW(hwnd, GWL_STYLE) as u32;
            let ex = GetWindowLongW(hwnd, GWL_EXSTYLE) as u32;
            if pid != std::process::id()
                && IsWindowVisible(hwnd).as_bool()
                && !IsIconic(hwnd).as_bool()
                // Owned windows too (a dialog of a hidden window), unless
                // minimizing their visible owner takes them along.
                && GetWindow(hwnd, GW_OWNER).map(|o| o.is_invalid() || !IsWindowVisible(o).as_bool()).unwrap_or(true)
                && style & WS_CAPTION.0 == WS_CAPTION.0
                && ex & WS_EX_TOOLWINDOW.0 == 0
            {
                out.push(hwnd.0 as isize);
            }
        }
        BOOL(1)
    }
    let mut found: Vec<isize> = Vec::new();
    unsafe {
        let _ = EnumWindows(Some(each), LPARAM(&mut found as *mut Vec<isize> as isize));
        for &h in &found {
            let hwnd = HWND(h as *mut _);
            log::info(&format!("self-test: minimizing {:?} to reach the desktop", super::tracker::title(hwnd)));
            let _ = ShowWindow(hwnd, SW_MINIMIZE);
        }
    }
    MINIMIZED.with(|m| m.borrow_mut().extend(found));
}

pub(super) fn restore_windows() {
    for h in MINIMIZED.with(|m| std::mem::take(&mut *m.borrow_mut())).into_iter().rev() {
        let hwnd = HWND(h as *mut _);
        unsafe {
            if IsWindow(Some(hwnd)).as_bool() && IsIconic(hwnd).as_bool() {
                let _ = ShowWindow(hwnd, SW_SHOWNOACTIVATE);
            }
        }
    }
}

/// A point in an empty grid cell next to `name`'s icon (a rubber band starts there).
fn empty_point_near(sh: &Shell, name: &str) -> Option<(i32, i32)> {
    let d = sh.desk.as_ref()?;
    let (c, r) = d.cells[d.index_of(&key_of(name))?];
    let near = [(c + 1, r), (c.wrapping_sub(1), r), (c, r + 1), (c, r.wrapping_sub(1)), (c + 1, r + 1), (c + 1, r.wrapping_sub(1))];
    let free = near.into_iter().find(|&(x, y)| x < d.grid.cols && y < d.grid.rows && !d.cells.contains(&(x, y)))?;
    let rect = d.grid.rect(free);
    let dd = sh.desktop.as_ref()?;
    Some((
        dd.origin().left + ((rect.x + rect.w / 2.0) * dd.scale()) as i32,
        dd.origin().top + ((rect.y + rect.h / 2.0) * dd.scale()) as i32,
    ))
}

fn is_selected(sh: &Shell, name: &str) -> bool {
    sh.desk.as_ref().is_some_and(|d| d.index_of(&key_of(name)).is_some_and(|i| d.selected.contains(&i)))
}

/// The menu is on screen and settled: the host's entries are in, or it
/// has stopped waiting for them. (A busy host's menu opens first with the
/// built-in entries, and its own join a moment later.)
fn menu_open(sh: &Shell) -> bool {
    sh.ext_pending.is_none()
        && sh.menu.as_ref().is_some_and(|m| unsafe { windows::Win32::UI::WindowsAndMessaging::IsWindowVisible(m.hwnd).as_bool() })
}

fn has_host_items(items: &[MenuItem]) -> bool {
    items.iter().any(|m| m.id().is_some_and(|id| id >= EXT_BASE) || m.children().is_some_and(has_host_items))
}

pub(super) fn menu_labels(items: &[MenuItem]) -> String {
    items.iter().map(|m| strip_mnemonic(&m.display_label()).0).filter(|l| !l.is_empty()).collect::<Vec<_>>().join(", ")
}

fn remove_test_items() {
    let dir = desktop_dir();
    if dir.as_os_str().is_empty() {
        return;
    }
    for f in [A, B, RENAMED, COPY] {
        let _ = std::fs::remove_file(dir.join(f));
    }
    let _ = std::fs::remove_dir_all(dir.join(FOLDER));
    // Folders the "New > Folder" step made.
    if let Ok(rd) = std::fs::read_dir(&dir) {
        for e in rd.flatten() {
            let n = e.file_name().to_string_lossy().to_string();
            if n.starts_with("New folder")
                && e.path().is_dir()
                && std::fs::read_dir(e.path()).map(|mut r| r.next().is_none()).unwrap_or(false)
            {
                let _ = std::fs::remove_dir(e.path());
            }
        }
    }
}

fn exists(name: &str) -> bool {
    desktop_dir().join(name).exists()
}

fn ms_since(t: Instant) -> f64 {
    t.elapsed().as_secs_f64() * 1000.0
}

/// The clock, chips and widget board sit on the desktop, the icons keep
/// clear of them, and the focus chip starts and stops the timer.
fn desktop_widgets(sh: &mut Shell, st: &mut SelfTest) {
    let Some(w) = sh.widget_layout() else {
        st.check("desktop_widgets", false, "no widget layout (screen narrower than 800 DIPs?)");
        return;
    };
    let clear = sh.desk.as_ref().is_some_and(|d| {
        let g = &d.grid;
        let beside = w.board.is_none_or(|b| g.origin.x + g.cols as f32 * g.cell_w <= b.grid.x + 0.5);
        g.origin.y >= w.chips.bottom() && beside && g.capacity() >= d.items.len()
    });
    let was = sh.focus_timer.running();
    sh.widget_click(WPart::FocusChip);
    let started = sh.focus_timer.running() != was;
    sh.widget_click(WPart::FocusChip);
    let stopped = sh.focus_timer.running() == was;
    let painted = sh.widget_view().is_some();
    let names: Vec<String> = sh
        .desktop_a11y()
        .map(|t| t.nodes.iter().filter(|n| n.role != Role::ListItem).map(|n| n.name.clone()).collect())
        .unwrap_or_default();
    let readable = names.iter().any(|n| n == "Desktop widgets") && names.iter().any(|n| n.starts_with("Start a focus"));
    st.check(
        "desktop_widgets",
        clear && started && stopped && painted && readable,
        format!(
            "icons clear {clear}, focus toggles {started}/{stopped}, view {painted}, UIA {names:?}; clock {:?} board {:?}",
            w.clock,
            w.board.map(|b| b.rect())
        ),
    );
    st.shot(sh, "10b-desktop-widgets");
}

pub fn step(sh: &mut Shell, st: &mut SelfTest) {
    let s = st.step - DESK;
    // Windows that pop up on the test machine (it opens dialogs of its own
    // now and then) would take the clicks and keys meant for the desktop.
    if (1..29).contains(&s) || (40..44).contains(&s) {
        uncover_desktop();
    }
    match s {
        0 => {
            if sh.desk.is_none() || desktop_dir().as_os_str().is_empty() {
                st.goto(AFTER_DESK);
                return;
            }
            uncover_desktop();
            remove_test_items();
            let dir = desktop_dir();
            let _ = std::fs::write(dir.join(A), "wexplorer self-test file A\r\n");
            let _ = std::fs::write(dir.join(B), "wexplorer self-test file B\r\n");
            let _ = std::fs::create_dir_all(dir.join(FOLDER));
            st.mark = Instant::now();
            st.next();
        }
        1 => {
            let d = sh.desk.as_ref();
            let present = [A, B, FOLDER].iter().all(|n| listed(sh, n));
            let with_icons = d.is_some_and(|d| !d.busy() && d.items.iter().all(|i| d.bitmaps.contains_key(&i.stamp)));
            if (present && with_icons) || st.waited(10_000) {
                let d = sh.desk.as_ref().unwrap();
                let names: Vec<&str> = d.items.iter().map(|i| i.name.as_str()).collect();
                st.check("desktop_icons_listed", present, format!("{} items: {names:?}", d.items.len()));
                st.check(
                    "desktop_change_notification",
                    present,
                    format!("new files shown {:.0} ms after they were made", ms_since(st.mark)),
                );
                st.check("desktop_recycle_bin_shown", d.index_of(RECYCLE_BIN).is_some(), "");
                st.check(
                    "desktop_icons_extracted",
                    with_icons,
                    format!("{} images, last batch of {} in {:.1} ms", d.bitmaps.len(), d.stats.icons_extracted, d.stats.last_icons_ms),
                );
                st.check("desktop_scan_fast", d.stats.last_scan_ms < 500.0, format!("listed in {:.1} ms", d.stats.last_scan_ms));
                st.shot(sh, "10-desktop-icons");
                desktop_widgets(sh, st);
                if let Some(p) = center(sh, A) {
                    click_at(p.0, p.1);
                }
                st.next();
            }
        }
        2 if st.waited(500) => {
            let sel = selected_names(sh);
            let focused = sh.desktop.as_ref().is_some_and(|d| unsafe { GetFocus() } == d.hwnd);
            st.check("desktop_click_selects", sel == [A.to_string()], format!("{sel:?}"));
            st.check("desktop_click_takes_focus", focused, "");
            if let Some(p) = center(sh, B) {
                play(vec![
                    In::KeyDown(VK_CONTROL),
                    In::Move(p.0, p.1),
                    In::Wait(50),
                    In::Down,
                    In::Up,
                    In::Wait(50),
                    In::KeyUp(VK_CONTROL),
                ]);
            }
            st.next();
        }
        3 if st.waited(600) => {
            let sel = selected_names(sh);
            st.check("desktop_ctrl_click_adds", sel.len() == 2 && is_selected(sh, A) && is_selected(sh, B), format!("{sel:?}"));
            if let Some(p) = sh.desk_background_screen_point() {
                click_at(p.0, p.1);
            }
            st.next();
        }
        4 if st.waited(500) => {
            let sel = selected_names(sh);
            st.check("desktop_background_click_clears", sel.is_empty(), format!("{sel:?}"));
            // Rubber band from an empty cell next to B's icon over to it.
            st.counter = DRAG_STATS.with(|s| s.borrow().drags);
            match (empty_point_near(sh, B), center(sh, B)) {
                (Some(start), Some(end)) => play(drag(start, end)),
                _ => log::warn("self-test: no empty cell next to the test icon"),
            }
            st.next();
        }
        5 if st.waited(1600) => {
            let sel = selected_names(sh);
            let drags = DRAG_STATS.with(|s| s.borrow().drags);
            st.check(
                "desktop_band_selects",
                is_selected(sh, B) && drags == st.counter,
                format!("{sel:?}; {} drags started", drags - st.counter),
            );
            if let Some(p) = center(sh, A) {
                click_at(p.0, p.1);
            }
            st.next();
        }
        6 if st.waited(500) => {
            key(VK_F2);
            st.next();
        }
        7 if st.waited(400) => {
            let rn = sh.desk.as_ref().and_then(|d| d.rename.as_ref()).map(|r| (r.key.clone(), r.text.edit.selected_text().to_owned()));
            st.check(
                "desktop_f2_starts_rename",
                rn.as_ref().is_some_and(|(k, sel)| k.eq_ignore_ascii_case(&key_of(A)) && sel == "wex-test-a"),
                format!("{rn:?} (the name is selected without its extension)"),
            );
            st.shot(sh, "11-desktop-rename");
            type_text("wex-test-renamed");
            key(VK_RETURN);
            st.mark = Instant::now();
            st.next();
        }
        8 => {
            let ok = exists(RENAMED) && !exists(A) && listed(sh, RENAMED);
            if (ok && is_selected(sh, RENAMED)) || st.waited(8000) {
                st.check("desktop_rename", ok, format!("{:.0} ms", ms_since(st.mark)));
                st.check("desktop_renamed_stays_selected", is_selected(sh, RENAMED), format!("{:?}", selected_names(sh)));
                chord(VK_CONTROL, VK_C);
                std::thread::sleep(Duration::from_millis(100));
                chord(VK_CONTROL, VK_V);
                st.mark = Instant::now();
                st.next();
            }
        }
        9 => {
            let ok = exists(COPY) && listed(sh, COPY);
            if (ok && is_selected(sh, COPY)) || st.waited(10_000) {
                st.check("desktop_copy_paste", ok, format!("{:.0} ms; selected {:?}", ms_since(st.mark), selected_names(sh)));
                st.counter = sh.desk.as_ref().map(|d| d.stats.scans).unwrap_or(0);
                if is_selected(sh, COPY) {
                    key(VK_DELETE);
                }
                st.mark = Instant::now();
                st.next();
            }
        }
        10 => {
            let gone = !exists(COPY) && !listed(sh, COPY);
            let bin_full =
                sh.desk.as_ref().and_then(|d| d.index_of(RECYCLE_BIN).map(|i| d.items[i].stamp.ends_with("|true"))).unwrap_or(false);
            if (gone && bin_full) || st.waited(10_000) {
                st.check("desktop_delete_to_recycle_bin", gone, format!("{:.0} ms", ms_since(st.mark)));
                st.check("desktop_recycle_bin_icon_full", bin_full, "");
                if let (Some(b), Some(f)) = (center(sh, B), center(sh, FOLDER)) {
                    play(drag(b, f));
                }
                st.mark = Instant::now();
                st.next();
            }
        }
        11 => {
            let moved = desktop_dir().join(FOLDER).join(B).exists() && !exists(B);
            if (moved && !listed(sh, B)) || st.waited(10_000) {
                let stats = DRAG_STATS.with(|s| s.borrow().clone());
                st.check("desktop_drag_onto_folder", moved, format!("{:.0} ms; {stats:?}", ms_since(st.mark)));
                st.check("desktop_drag_icon_gone", !listed(sh, B), "");
                // Now move the folder icon to an empty spot: no file operation, just a new place.
                let d = sh.desk.as_ref().unwrap();
                st.cell_before = d.index_of(&key_of(FOLDER)).map(|i| d.cells[i]);
                let target_cell = (d.grid.cols.saturating_sub(3), 2);
                let r = d.grid.icon_rect(target_cell, d.view.size);
                let dd = sh.desktop.as_ref().unwrap();
                let to =
                    (dd.origin().left + ((r.x + r.w / 2.0) * dd.scale()) as i32, dd.origin().top + ((r.y + r.h / 2.0) * dd.scale()) as i32);
                st.counter = target_cell.0;
                if let Some(f) = center(sh, FOLDER) {
                    play(drag(f, to));
                }
                st.next();
            }
        }
        12 if st.waited(2500) => {
            let d = sh.desk.as_ref().unwrap();
            let now = d.index_of(&key_of(FOLDER)).map(|i| d.cells[i]);
            st.check(
                "desktop_drag_repositions",
                now.is_some_and(|c| c.0 == st.counter) && exists(FOLDER),
                format!("{:?} -> {now:?}", st.cell_before),
            );
            st.shot(sh, "12-desktop-moved");
            if let Some(p) = center(sh, RENAMED) {
                right_click_at(p.0, p.1);
            }
            st.mark = Instant::now();
            st.next();
        }
        13 => {
            if menu_open(sh) || st.waited(4000) {
                let elapsed = ms_since(st.mark);
                let items = sh.menu.as_ref().map(|m| m.view.items.clone()).unwrap_or_default();
                let purpose = sh.menu.as_ref().map(|m| m.purpose.clone());
                st.check(
                    "desktop_item_menu_opens",
                    matches!(purpose, Some(Purpose::DeskItems(_))),
                    format!("{elapsed:.0} ms: {}", menu_labels(&items)),
                );
                st.check(
                    "exthost_item_menu",
                    has_host_items(&items),
                    format!("host built it in {:?} ms; host pid {}", sh.ext.last_menu_ms, sh.ext.pid),
                );
                let sub = items.iter().position(|m| m.is_submenu() && m.is_selectable());
                match sub.and_then(|i| sh.popup_item_screen_center(0, i)) {
                    Some(p) => play(vec![In::Move(p.0 - 10, p.1), In::Wait(40), In::Move(p.0, p.1)]),
                    None => st.check("desktop_submenu_opens", false, "no submenu in the menu"),
                }
                st.counter = sub.map(|_| 1).unwrap_or(0);
                st.next();
            }
        }
        14 if st.waited(900) => {
            if st.counter == 1 {
                let child = sh.submenus.first().map(|p| menu_labels(&p.view.items));
                st.check("desktop_submenu_opens", child.is_some(), format!("{child:?}"));
            }
            st.shot(sh, "13-desktop-item-menu");
            key(VK_ESCAPE);
            key(VK_ESCAPE);
            st.next();
        }
        15 if st.waited(500) => {
            if sh.menu_is_open() {
                key(VK_ESCAPE);
            }
            if let Some(p) = sh.desk_background_screen_point() {
                right_click_at(p.0, p.1);
            }
            st.mark = Instant::now();
            st.next();
        }
        16 => {
            if menu_open(sh) || st.waited(4000) {
                let items = sh.menu.as_ref().map(|m| m.view.items.clone()).unwrap_or_default();
                let purpose = sh.menu.as_ref().map(|m| m.purpose.clone());
                st.check(
                    "desktop_background_menu_opens",
                    purpose == Some(Purpose::DeskBackground),
                    format!("{:.0} ms: {}", ms_since(st.mark), menu_labels(&items)),
                );
                st.check("exthost_background_menu", has_host_items(&items), "");
                let new = items.iter().position(|m| m.is_submenu() && strip_mnemonic(&m.display_label()).0.eq_ignore_ascii_case("new"));
                st.check("desktop_new_submenu", new.is_some(), "");
                if let Some(p) = new.and_then(|i| sh.popup_item_screen_center(0, i)) {
                    play(vec![In::Move(p.0 - 10, p.1), In::Wait(40), In::Move(p.0, p.1)]);
                }
                st.next();
            }
        }
        17 if st.waited(900) => {
            let folder = sh.submenus.first().and_then(|p| p.view.items.iter().position(|m| m.id() == Some(cmd::NEW_FOLDER)));
            st.shot(sh, "14-desktop-menu-new");
            match folder.and_then(|i| sh.popup_item_screen_center(1, i)) {
                Some(p) => {
                    play(vec![In::Move(p.0, p.1), In::Wait(80), In::Down, In::Up]);
                    st.mark = Instant::now();
                    st.next();
                }
                None => {
                    let labels = sh.submenus.first().map(|p| menu_labels(&p.view.items));
                    st.check("desktop_new_folder", false, format!("no Folder entry: {labels:?}"));
                    key(VK_ESCAPE);
                    key(VK_ESCAPE);
                    st.goto(DESK + 19);
                }
            }
        }
        18 => {
            let rn = sh.desk.as_ref().and_then(|d| d.rename.as_ref()).map(|r| r.key.clone());
            let ok = rn.as_ref().is_some_and(|k| {
                Path::new(k).file_name().is_some_and(|n| n.to_string_lossy().starts_with("New folder")) && Path::new(k).is_dir()
            });
            if ok || st.waited(8000) {
                st.check("desktop_new_folder", ok, format!("{:.0} ms; renaming {rn:?}", ms_since(st.mark)));
                st.shot(sh, "15-desktop-new-folder");
                key(VK_ESCAPE);
                st.next();
            }
        }
        19 if st.waited(400) => {
            // A hung extension host: the menu opens anyway, with the built-in entries.
            let notify = sh.controller;
            sh.ext.test_request(notify, Request::Hang { ms: 3000 });
            st.counter = sh.ext.timeouts;
            if let Some(p) = center(sh, RENAMED) {
                right_click_at(p.0, p.1);
            }
            st.mark = Instant::now();
            st.next();
        }
        20 => {
            if menu_open(sh) || st.waited(4000) {
                let elapsed = ms_since(st.mark);
                let limit = sh.cfg.shell.extension_timeout_ms as f64 + 700.0;
                let items = sh.menu.as_ref().map(|m| m.view.items.clone()).unwrap_or_default();
                st.check(
                    "exthost_hang_fallback",
                    menu_open(sh) && !has_host_items(&items) && sh.ext.timeouts > st.counter && elapsed < limit,
                    format!("menu after {elapsed:.0} ms (limit {limit:.0}): {}", menu_labels(&items)),
                );
                st.shot(sh, "16-desktop-menu-host-hung");
                key(VK_ESCAPE);
                st.next();
            }
        }
        21 if st.waited(3500) => {
            let notify = sh.controller;
            st.counter = sh.ext.starts;
            sh.ext.test_request(notify, Request::Crash);
            st.next();
        }
        22 => {
            let restarted = sh.ext.starts > st.counter && sh.ext.alive();
            if (restarted && st.waited(800)) || st.waited(6000) {
                st.check("exthost_restarts_after_crash", restarted, format!("{} starts", sh.ext.starts));
                if let Some(p) = center(sh, RENAMED) {
                    right_click_at(p.0, p.1);
                }
                st.mark = Instant::now();
                st.next();
            }
        }
        23 => {
            let items = sh.menu.as_ref().map(|m| m.view.items.clone()).unwrap_or_default();
            if (menu_open(sh) && has_host_items(&items)) || st.waited(4000) {
                st.check("exthost_menu_after_restart", has_host_items(&items), format!("{:.0} ms", ms_since(st.mark)));
                key(VK_ESCAPE);
                st.goto(DESK + 40);
            }
        }
        // 40..43: a host that stays stuck is replaced (then back to 24).
        40 if st.waited(400) => {
            let notify = sh.controller;
            st.counter = sh.ext.replaced;
            sh.ext.test_request(notify, Request::Hang { ms: 9000 });
            if let Some(p) = center(sh, RENAMED) {
                right_click_at(p.0, p.1);
            }
            st.next();
        }
        41 => {
            if menu_open(sh) || st.waited(4000) {
                key(VK_ESCAPE);
                st.next();
            }
        }
        42 if st.waited(5600) => {
            if let Some(p) = center(sh, RENAMED) {
                right_click_at(p.0, p.1);
            }
            st.mark = Instant::now();
            st.next();
        }
        43 => {
            let items = sh.menu.as_ref().map(|m| m.view.items.clone()).unwrap_or_default();
            if (menu_open(sh) && has_host_items(&items)) || st.waited(5000) {
                st.check(
                    "exthost_replaced_when_stuck",
                    sh.ext.replaced > st.counter && has_host_items(&items),
                    format!("{} replaced; menu in {:.0} ms from a new host (pid {})", sh.ext.replaced, ms_since(st.mark), sh.ext.pid),
                );
                key(VK_ESCAPE);
                st.goto(DESK + 24);
            }
        }
        24 if st.waited(400) => {
            if let Some(p) = center(sh, RENAMED) {
                click_at(p.0, p.1);
            }
            st.next();
        }
        25 if st.waited(400) => {
            type_text("wex-test-f");
            st.next();
        }
        26 if st.waited(400) => {
            let focus = sh.desk.as_ref().and_then(|d| d.focus.map(|i| file_name(&d.items[i].key)));
            st.check("desktop_type_to_find", focus.as_deref() == Some(FOLDER), format!("{focus:?}"));
            key(VK_UP);
            st.next();
        }
        27 if st.waited(300) => {
            let sel = selected_names(sh);
            st.check("desktop_arrow_keys", sel.len() == 1 && sel[0] != FOLDER, format!("{sel:?}"));
            st.counter = sh.desk.as_ref().map(|d| d.px).unwrap_or(0);
            sh.desk_command(&Purpose::DeskBackground, cmd::SIZE_LARGE);
            st.next();
        }
        28 => {
            let d = sh.desk.as_ref().unwrap();
            let done = d.px > st.counter && !d.busy() && d.items.iter().all(|i| d.bitmaps.contains_key(&i.stamp));
            if done || st.waited(10_000) {
                st.check("desktop_large_icons", done, format!("{} px icons, {:.0} ms for all of them", d.px, d.stats.last_total_ms));
                let mut cells = d.cells.clone();
                cells.sort_unstable();
                cells.dedup();
                let column = sh.widget_layout().map(|w| w.column());
                st.check(
                    "desktop_large_icons_one_per_cell",
                    cells.len() == d.items.len(),
                    format!(
                        "{} icons in {} cells ({} in the grid); widget column {column:?}",
                        d.items.len(),
                        cells.len(),
                        d.grid.capacity()
                    ),
                );
                st.shot(sh, "17-desktop-large-icons");
                sh.desk_command(&Purpose::DeskBackground, cmd::SIZE_MEDIUM);
                st.next();
            }
        }
        29 if st.waited(1000) => {
            remove_test_items();
            restore_windows();
            log::info("desktop test items removed");
            st.next();
        }
        30 if st.waited(1500) => {
            let left = [RENAMED, FOLDER].iter().filter(|n| listed(sh, n)).count();
            st.check("desktop_cleanup_noticed", left == 0, format!("{left} test icons left"));
            st.goto(AFTER_DESK);
        }
        _ => {}
    }
}
