//! Self-test stage: other apps on the taskbar (M24).
//!
//! A stand-in app in its own process (`--test-client taskband`) calls
//! Windows' own `ITaskbarList3`, the way browsers, chat apps and media
//! players do: it waits for `TaskbarButtonCreated`, then sets progress
//! (normal, paused, error, moving, none), an overlay badge with its text,
//! thumbnail toolbar buttons and a tooltip, updates a button, and marks
//! itself full screen. Each change must arrive through `TaskbandHWND` and
//! show on its button; a thumbnail button click must reach the app. Its
//! hover preview must show its window and buttons, and its jump list (a
//! category and a task written with `ICustomDestinationList`) must head its
//! button's menu, with the task running when chosen.
//!
//! Shell mode only: in dev mode Explorer's taskbar answers these calls.

use std::cell::RefCell;

use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::UI::WindowsAndMessaging::{FindWindowW, PostMessageW};
use windows_core::PCWSTR;

use wex_core::menu::MenuItem;
use wex_core::tasklist::{Bar, Tone};

use super::selftest::{SelfTest, M24, REAL as AFTER};
use super::shell::{Mode, Shell};
use super::taskbandclient::{CATEGORY, CLASS, NOTE_TITLE, STEP, TASK_TITLE};
use super::{sysactions, tracker};

#[derive(Default)]
struct Ctx {
    app: Option<HWND>,
}

thread_local! {
    static CTX: RefCell<Ctx> = RefCell::new(Ctx::default());
}

fn app() -> Option<HWND> {
    CTX.with(|c| c.borrow().app)
}

fn ask(n: u32) {
    if let Some(h) = app() {
        unsafe {
            let _ = PostMessageW(Some(h), STEP + n, WPARAM(0), LPARAM(0));
        }
    }
}

fn bar(sh: &Shell) -> Option<Bar> {
    app().and_then(|h| sh.button_bar(tracker::id_of(h), super::mat::now()))
}

fn near(b: Option<Bar>, f: f32, tone: Tone) -> bool {
    b.is_some_and(|b| b.tone == tone && b.fraction.is_some_and(|x| (x - f).abs() < 0.01))
}

pub fn step(sh: &mut Shell, st: &mut SelfTest) {
    let n = st.step - M24;
    match n {
        0 => {
            if sh.mode != Mode::Shell {
                // Explorer's taskbar has the property in dev mode.
                st.goto(AFTER);
                return;
            }
            sh.close_flyout();
            sh.hide_start();
            st.start_client("taskband");
            st.next();
        }
        1 if st.waited(400) => {
            let class = wex_win::util::wide(CLASS);
            let found = unsafe { FindWindowW(PCWSTR(class.as_ptr()), PCWSTR::null()) }.ok();
            if let Some(h) = found {
                CTX.with(|c| c.borrow_mut().app = Some(h));
                st.next();
            } else if st.waited(8000) {
                st.check("taskband_button_created", false, "the stand-in app didn't start");
                st.goto(M24 + 90);
            }
        }
        2 => {
            // Its button appears and the shell tells it so.
            let log = st.client_log("taskband");
            if log.contains("button created") {
                let on_bar = app().is_some_and(|h| sh.model.get(tracker::id_of(h)).is_some());
                st.check("taskband_button_created", on_bar, log.lines().take(2).collect::<Vec<_>>().join(" | "));
                ask(0);
                st.next();
            } else if st.waited(6000) {
                st.check("taskband_button_created", false, format!("no TaskbarButtonCreated: {log:?}"));
                st.goto(M24 + 90);
            }
        }
        3 if st.waited(700) => {
            let b = bar(sh);
            let log = st.client_log("taskband");
            st.check("taskband_progress", near(b, 0.25, Tone::Normal), format!("{b:?}; {}", log.replace('\n', " | ")));
            let id = app().map(tracker::id_of).unwrap_or(0);
            let badge = sh.button_badge(id).is_some();
            let text = sh.taskband.list.overlay.get(&id).map(|o| o.1.clone()).unwrap_or_default();
            st.check("taskband_overlay_badge", badge && text == "3 unread", format!("badge {badge}, {text:?}"));
            let tips: Vec<String> =
                sh.taskband.list.buttons.get(&id).map(|l| l.iter().map(|b| b.tip.clone()).collect()).unwrap_or_default();
            let tooltip = sh.taskband.list.tooltip.get(&id).cloned().unwrap_or_default();
            st.check(
                "taskband_thumbnail_buttons",
                tips == ["Previous", "Play"] && tooltip == "Taskbar list test: playing",
                format!("{tips:?} {tooltip:?}"),
            );
            sh.paint_taskbar();
            st.shot(sh, "m24-progress-and-badge");
            // Its previews, as resting the pointer on its button shows them.
            let button = sh.taskbar.last_groups.iter().position(|g| g.windows.contains(&id));
            let opened = button.is_some_and(|i| sh.open_peek(i));
            if let Some(p) = &mut sh.peek {
                p.held = true;
            }
            st.check("peek_opens", opened, format!("button {button:?}"));
            st.next();
        }
        4 if st.waited(800) => {
            let id = app().map(tracker::id_of).unwrap_or(0);
            let shape = sh
                .peek
                .as_ref()
                .map(|p| (p.windows.clone(), p.layout.list, p.layout.cards.iter().map(|c| c.buttons.len()).collect::<Vec<_>>()));
            st.check(
                "peek_shows_window_and_buttons",
                shape.as_ref().is_some_and(|(w, list, b)| w == &[id] && !list && b == &[2]),
                format!("{shape:?}"),
            );
            let names: Vec<String> = sh.peek_a11y().map(|t| t.nodes.iter().map(|n| n.name.clone()).collect()).unwrap_or_default();
            st.check(
                "peek_accessible",
                names.iter().any(|n| n == "Taskbar list test: playing")
                    && names.iter().any(|n| n == "Previous")
                    && names.iter().any(|n| n == "Play"),
                format!("{names:?}"),
            );
            st.shot(sh, "m24-preview");
            // The app's own button, pressed in the preview.
            sh.peek_click(wex_core::peek::Part::Button(0, 0));
            st.next();
        }
        5 if st.waited(500) => {
            let log = st.client_log("taskband");
            st.check("peek_button_reaches_app", log.contains("clicked 1"), log.replace('\n', " | "));
            sh.close_peek();
            ask(1);
            st.next();
        }
        6 if st.waited(500) => {
            let b = bar(sh);
            st.check("taskband_paused", near(b, 0.5, Tone::Paused), format!("{b:?}"));
            sh.paint_taskbar();
            st.shot(sh, "m24-paused");
            ask(2);
            st.next();
        }
        7 if st.waited(500) => {
            let b = bar(sh);
            st.check("taskband_error", b.is_some_and(|b| b.tone == Tone::Error), format!("{b:?}"));
            sh.paint_taskbar();
            st.shot(sh, "m24-error");
            ask(3);
            st.next();
        }
        8 if st.waited(500) => {
            let b = bar(sh);
            st.check("taskband_indeterminate", b.is_some_and(|b| b.fraction.is_none()), format!("{b:?}"));
            ask(4);
            st.next();
        }
        9 if st.waited(500) => {
            let b = bar(sh);
            let id = app().map(tracker::id_of).unwrap_or(0);
            let badge = sh.button_badge(id).is_some();
            st.check("taskband_cleared", b.is_none() && !badge, format!("{b:?}, badge {badge}"));
            let play = sh.taskband.list.buttons.get(&id).and_then(|l| l.iter().find(|b| b.id == 2)).map(|b| (b.tip.clone(), b.icon != 0));
            st.check("taskband_button_updated", play.as_ref().is_some_and(|(t, icon)| t == "Pause" && *icon), format!("{play:?}"));
            // A thumbnail button pressed: the app hears it.
            let sent = sh.taskband_click(id, 2);
            st.check("taskband_click_sent", sent, "");
            st.next();
        }
        10 if st.waited(500) => {
            let log = st.client_log("taskband");
            st.check("taskband_click_reaches_app", log.contains("clicked 2"), log.replace('\n', " | "));
            ask(5);
            st.next();
        }
        11 if st.waited(500) => {
            let marked = app().is_some_and(|h| sh.marked_full_screen(h));
            st.check("taskband_full_screen_mark", marked, "");
            ask(6);
            st.next();
        }
        12 if st.waited(500) => {
            let marked = app().is_some_and(|h| sh.marked_full_screen(h));
            st.check("taskband_full_screen_unmarked", !marked, "");
            // Its jump list, in its button's right-click menu.
            let id = app().map(tracker::id_of).unwrap_or(0);
            match sh.taskbar.last_groups.iter().position(|g| g.windows.contains(&id)) {
                Some(i) => {
                    let at = sh.button_rect(i).map(|r| (r.left + r.width() / 2, r.top + r.height() / 2)).unwrap_or_default();
                    sh.open_group_menu(i, at);
                }
                None => st.check("jump_list_in_menu", false, "no button"),
            }
            st.next();
        }
        13 if st.waited(600) => {
            let items = sh.menu.as_ref().map(|m| m.view.items.clone()).unwrap_or_default();
            let labels = super::selftest_desk::menu_labels(&items);
            let header = |name: &str| items.iter().position(|m| *m == MenuItem::Header(name.into()));
            let action = |name: &str| items.iter().position(|m| m.id().is_some() && m.display_label() == name);
            let (cat, note, tasks, task) = (header(CATEGORY), action(NOTE_TITLE), header("Tasks"), action(TASK_TITLE));
            let ordered = matches!((cat, note, tasks, task), (Some(a), Some(b), Some(c), Some(d)) if a < b && b < c && c < d);
            let log = st.client_log("taskband");
            st.check("jump_list_in_menu", ordered, format!("{labels}; client: {}", log.replace('\n', " | ")));
            st.shot(sh, "m24-jump-list");
            // Its task chosen: it runs.
            let purpose = sh.menu.as_ref().map(|m| m.purpose.clone());
            let cmd = task.and_then(|k| items[k].id());
            sh.close_menu();
            match (purpose, cmd) {
                (Some(p), Some(cmd)) => sh.menu_command(p, cmd),
                _ => st.check("jump_task_runs", false, "no task in the menu"),
            }
            st.next();
        }
        14 => {
            let ran = st.dir.join("taskband-task.txt").exists();
            if ran || st.waited(8000) {
                if !st.has("jump_task_runs") {
                    st.check("jump_task_runs", ran, "");
                }
                if let Some(h) = app() {
                    sysactions::close(h);
                }
                st.next();
            }
        }
        15 if st.waited(1200) => {
            // Closed: nothing of it is left behind.
            let id = app().map(tracker::id_of).unwrap_or(0);
            let left =
                sh.taskband.list.buttons.contains_key(&id) || sh.taskband.list.overlay.contains_key(&id) || sh.button_badge(id).is_some();
            st.check("taskband_forgets_closed_app", !left, "");
            CTX.with(|c| c.borrow_mut().app = None);
            st.goto(AFTER);
        }
        90 => {
            if let Some(h) = CTX.with(|c| c.borrow_mut().app.take()) {
                sysactions::close(h);
            }
            st.goto(AFTER);
        }
        _ => {}
    }
}
