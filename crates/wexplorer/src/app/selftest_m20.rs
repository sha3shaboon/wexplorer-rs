//! Self-test stage: the taskbar's tools (M20). Live meters show beside
//! the tray and fill with readings; dragging the pinned Notepad onto the
//! pinned Terminal makes a group whose button holds Notepad's window and
//! whose pop-up lists both apps and the window; renaming it saves the
//! name; a small folder stack pops up as a grid and a big one as a list;
//! ungrouping puts the apps back; and the pins are written to the config
//! file without disturbing the rest of it.

use std::cell::RefCell;

use windows::Win32::Foundation::HWND;

use wex_core::config::{PinKind, PinnedApp};
use wex_core::settings::Value;
use wex_core::{Point, Rect};

use super::launch::{self, Origin};
use super::selftest::{SelfTest, AFTER, M20};
use super::shell::Shell;
use super::{sysactions, tracker};

const DONE: u32 = 90;
const FEW: usize = 6;
const MANY: usize = 26;

#[derive(Default)]
struct Ctx {
    pins_before: Vec<PinnedApp>,
    meters_before: bool,
    notepads_before: Vec<HWND>,
    notepad: Option<HWND>,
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

fn mid(r: Rect) -> Point {
    Point::new(r.x + r.w / 2.0, r.y + r.h / 2.0)
}

/// A folder of `n` small files, written a second apart so the newest is clear.
fn make_folder(dir: &std::path::Path, name: &str, n: usize) -> String {
    let d = dir.join(name);
    let _ = std::fs::remove_dir_all(&d);
    let _ = std::fs::create_dir_all(&d);
    for i in 0..n {
        let f = d.join(format!("note {:02}.txt", i + 1));
        let _ = std::fs::write(&f, format!("file {}\n", i + 1));
        if let Ok(file) = std::fs::File::options().write(true).open(&f) {
            let t = std::time::SystemTime::now() - std::time::Duration::from_secs((n - i) as u64 * 60);
            let _ = file.set_modified(t);
        }
    }
    d.to_string_lossy().into_owned()
}

fn set_meters(sh: &mut Shell, on: bool) {
    if let Some(s) = wex_core::settings::find("taskbar.meters.show") {
        sh.set_setting(s, Value::Bool(on));
    }
}

pub fn step(sh: &mut Shell, st: &mut SelfTest) {
    let n = st.step - M20;
    match n {
        0 if st.waited(500) => {
            sh.close_flyout();
            sh.close_center();
            sh.hide_start();
            sh.close_menu();
            sh.close_tbpop();
            let few = make_folder(&st.dir, "stack-few", FEW);
            let many = make_folder(&st.dir, "stack-many", MANY);
            ctx(|c| {
                c.pins_before = sh.cfg.taskbar.pinned.clone();
                c.meters_before = sh.cfg.taskbar.meters.show;
                c.notepads_before = notepads(sh);
            });
            let pins = vec![
                PinnedApp::app("Terminal", "cmd.exe"),
                PinnedApp::app("Notepad", "notepad.exe"),
                PinnedApp::stack_of(&few),
                PinnedApp::stack_of(&many),
            ];
            sh.save_pins(pins, "self-test pins");
            set_meters(sh, true);
            st.next();
        }
        // The meters: a capsule beside the tray, with readings in it.
        1 if st.waited(2500) => {
            sh.paint_taskbar();
            let layout = sh.taskbar.last_layout.clone();
            let capsule = layout.as_ref().and_then(|l| l.meters);
            let tray_x = layout.as_ref().map(|l| l.clock.x).unwrap_or(0.0);
            let read = sh.wdata.meters.last.is_some() && sh.wdata.meters.cpu.len() >= 2;
            let text = sh.meters_text();
            st.check(
                "meters_capsule",
                capsule.is_some_and(|m| m.right() <= tray_x + 0.5) && read && text.starts_with("Processor"),
                format!("capsule {capsule:?} (clock at {tray_x}); {} samples; {text:?}", sh.wdata.meters.cpu.len()),
            );
            let tree = sh.taskbar_a11y();
            let named = tree.as_ref().is_some_and(|t| t.nodes.iter().any(|n| n.name == "Live meters"));
            st.check("meters_a11y", named, "a \"Live meters\" button in the taskbar's tree");
            st.shot(sh, "m20-01-meters");
            st.next();
        }
        // Drag the pinned Notepad onto the pinned Terminal.
        2 => {
            sh.paint_taskbar();
            let buttons = sh.taskbar.last_layout.as_ref().map(|l| l.buttons.clone()).unwrap_or_default();
            if buttons.len() < 2 {
                st.check("group_by_dragging", false, format!("{} buttons", buttons.len()));
                st.goto(M20 + DONE);
                return;
            }
            let (from, onto) = (mid(buttons[1]), mid(buttons[0]));
            sh.pin_press(1, from);
            sh.pin_drag_move(Point::new((from.x + onto.x) / 2.0, (from.y + onto.y) / 2.0));
            sh.pin_drag_move(onto);
            sh.paint_taskbar();
            st.next();
        }
        3 if st.waited(300) => {
            let view = sh.drag_view();
            st.shot(sh, "m20-02-drag");
            let dropped = sh.pin_release();
            let p = &sh.cfg.taskbar.pinned;
            let ok = dropped && p.len() == 3 && p[0].kind() == PinKind::Group && p[0].group.len() == 2;
            st.check(
                "group_by_dragging",
                ok && view.is_some_and(|v| matches!(v.at, Some(wex_core::tbtools::DropAt::Onto(0)))),
                format!(
                    "drag {view:?}, dropped {dropped}; pins {:?}",
                    p.iter().map(|x| (x.name.clone(), x.kind(), x.group.len())).collect::<Vec<_>>()
                ),
            );
            launch::spawn(launch::request("notepad.exe", "", Origin::SelfTest), sh.controller);
            st.next();
        }
        // The group's button holds Notepad's window.
        4 => {
            let before = ctx(|c| c.notepads_before.clone());
            let new: Vec<HWND> = notepads(sh).into_iter().filter(|h| !before.contains(h)).collect();
            if let (Some(&h), true) = (new.first(), st.waited(1500)) {
                ctx(|c| c.notepad = Some(h));
                let groups = sh.groups();
                let holds = groups.first().is_some_and(|g| g.pinned == Some(0) && g.windows.contains(&tracker::id_of(h)));
                let alone = groups.iter().filter(|g| g.windows.contains(&tracker::id_of(h))).count() == 1;
                st.check("group_holds_windows", holds && alone, format!("{} buttons; first {:?}", groups.len(), groups.first()));
                sh.paint_taskbar();
                st.shot(sh, "m20-03-group-button");
                sh.toggle_pin_pop(0, false);
                st.next();
            } else if st.waited(20_000) {
                st.check("group_holds_windows", false, format!("{} new Notepad windows after 20 s", new.len()));
                st.goto(M20 + 6);
            }
        }
        // Its pop-up: both apps and the window.
        5 if st.waited(700) => {
            let state = sh.tbpop_state();
            let tree = sh.tbpop_a11y();
            let names: Vec<String> = tree.as_ref().map(|t| t.nodes.iter().map(|n| n.name.clone()).collect()).unwrap_or_default();
            let visible = sh.tbpop_hwnd().is_some_and(|h| unsafe { windows::Win32::UI::WindowsAndMessaging::IsWindowVisible(h) }.as_bool());
            st.check(
                "group_pop_up",
                visible
                    && state.is_some_and(|(pin, _, _, apps, _)| pin == 0 && apps == 2)
                    && names.iter().any(|n| n == "Start Notepad")
                    && names.len() >= 4,
                format!("{state:?}; {names:?}"),
            );
            st.shot(sh, "m20-04-group-pop-up");
            st.next();
        }
        // Renaming saves the name (and the pop-up comes back).
        6 if st.waited(300) => {
            sh.rename_pin(0, "Tools");
            let saved = sh.cfg.taskbar.pinned.first().map(|p| p.name.clone());
            let file = std::fs::read_to_string(&sh.cfg_path).unwrap_or_default();
            st.check(
                "group_renamed",
                saved.as_deref() == Some("Tools") && file.contains("name = \"Tools\""),
                format!("name {saved:?}; pop-up {:?}", sh.tbpop_state()),
            );
            sh.close_tbpop();
            sh.toggle_pin_pop(1, false);
            st.next();
        }
        // A small stack: a grid of its files, newest first.
        7 if st.waited(1800) => {
            let state = sh.tbpop_state();
            st.check(
                "stack_grid",
                state.is_some_and(|(pin, w, _, files, list)| pin == 1 && files == FEW && !list && w > 250.0),
                format!("{state:?}"),
            );
            st.shot(sh, "m20-05-stack-grid");
            sh.close_tbpop();
            sh.toggle_pin_pop(2, false);
            st.next();
        }
        // A big one: a scrolling list.
        8 if st.waited(1800) => {
            let state = sh.tbpop_state();
            st.check("stack_list", state.is_some_and(|(pin, _, _, files, list)| pin == 2 && files == MANY && list), format!("{state:?}"));
            st.shot(sh, "m20-06-stack-list");
            sh.close_tbpop();
            st.next();
        }
        // Ungroup: the apps take the group's place.
        9 if st.waited(300) => {
            let g = sh.groups().into_iter().find(|g| g.pinned == Some(0));
            if let Some(g) = g {
                sh.pin_menu_command(&g, super::tbgroups::ids::UNGROUP);
            }
            let p = &sh.cfg.taskbar.pinned;
            let kinds: Vec<PinKind> = p.iter().map(PinnedApp::kind).collect();
            st.check(
                "group_ungrouped",
                kinds == [PinKind::App, PinKind::App, PinKind::Stack, PinKind::Stack] && p[0].name == "Terminal" && p[1].name == "Notepad",
                format!("{:?}", p.iter().map(|x| (x.name.clone(), x.kind())).collect::<Vec<_>>()),
            );
            // The file keeps the rest of what it had.
            let file = std::fs::read_to_string(&sh.cfg_path).unwrap_or_default();
            let blocks = file.lines().filter(|l| l.trim() == "[[taskbar.pinned]]").count();
            let parsed = wex_core::config::Config::from_toml(&file);
            st.check(
                "pins_saved_in_place",
                parsed.as_ref().is_ok_and(|c| c.taskbar.pinned == sh.cfg.taskbar.pinned && c.taskbar.meters.show)
                    && blocks == 4
                    && file.contains("stack = true"),
                format!("{blocks} pinned blocks; parses {}", parsed.is_ok()),
            );
            st.goto(M20 + DONE);
        }
        DONE => {
            sh.close_tbpop();
            sh.pin_drag_cancel();
            if let Some(h) = ctx(|c| c.notepad.take()) {
                sysactions::close(h);
            }
            let (pins, meters) = ctx(|c| (std::mem::take(&mut c.pins_before), c.meters_before));
            sh.save_pins(pins, "self-test pins put back");
            set_meters(sh, meters);
            st.next();
        }
        91 if st.waited(600) => st.goto(AFTER),
        _ => {}
    }
}
