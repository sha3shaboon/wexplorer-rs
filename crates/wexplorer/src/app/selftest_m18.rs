//! Self-test stage: the widget boards (M18). The desktop board shows right
//! of the icons; widgets are added, sized and dragged in edit mode; the
//! system monitor gets its meters, world clocks tell the time elsewhere,
//! a note and a to-do list are typed into and kept as files; the agenda
//! answers; Win+W opens the panel and Esc closes it.

use windows::Win32::Foundation::{LPARAM, WPARAM};
use windows::Win32::UI::Input::KeyboardAndMouse::{VK_ESCAPE, VK_LWIN, VK_RETURN, VK_W};
use windows::Win32::UI::WindowsAndMessaging::{WM_CHAR, WM_KEYDOWN, WM_LBUTTONDOWN, WM_LBUTTONUP, WM_MOUSEMOVE};

use wex_core::board::{Kind, Size, Where};
use wex_core::keys::Command;
use wex_core::Point;

use super::board::Typing;
use super::selftest::{key_event, send, SelfTest, AFTER, M18};
use super::shell::Shell;

const DONE: u32 = 90;

thread_local! {
    /// Whether the desktop icons showed before the stage hid them.
    static ICONS: std::cell::Cell<Option<bool>> = const { std::cell::Cell::new(None) };
}

fn lp(sh: &Shell, place: Where, pt: Point) -> LPARAM {
    let scale = match place {
        Where::Desktop => sh.desktop.as_ref().map(|d| d.scale()).unwrap_or(1.0),
        Where::Panel => sh.wpanel.win.as_ref().map(|w| w.surface.scale()).unwrap_or(1.0),
    };
    let (x, y) = ((pt.x * scale) as isize, (pt.y * scale) as isize);
    LPARAM(((y & 0xFFFF) << 16) | (x & 0xFFFF))
}

/// A click on the board at `pt` (window DIPs), as the mouse makes it.
fn click(sh: &mut Shell, place: Where, pt: Point) {
    let Some(h) = desk_hwnd(sh, place) else { return };
    let l = lp(sh, place, pt);
    sh.board_input(place, h, WM_LBUTTONDOWN, WPARAM(0), l, pt);
    sh.board_input(place, h, WM_LBUTTONUP, WPARAM(0), l, pt);
}

fn desk_hwnd(sh: &Shell, place: Where) -> Option<windows::Win32::Foundation::HWND> {
    match place {
        Where::Desktop => sh.desktop.as_ref().map(|d| d.hwnd),
        Where::Panel => sh.wpanel.win.as_ref().map(|w| w.hwnd),
    }
}

/// Typing, as WM_CHAR messages (and Enter as a key).
fn type_text(sh: &mut Shell, place: Where, text: &str) {
    let Some(h) = desk_hwnd(sh, place) else { return };
    for unit in text.encode_utf16() {
        if unit == '\n' as u16 {
            sh.board_input(place, h, WM_KEYDOWN, WPARAM(VK_RETURN.0 as usize), LPARAM(0), Point::default());
        } else {
            sh.board_input(place, h, WM_CHAR, WPARAM(unit as usize), LPARAM(0), Point::default());
        }
    }
}

fn first_of(sh: &Shell, place: Where, kind: Kind) -> Option<u32> {
    sh.host(place).board.items.iter().find(|i| i.kind == kind).map(|i| i.id)
}

fn no_overlaps(sh: &Shell, place: Where) -> bool {
    let b = &sh.host(place).board;
    b.items.iter().enumerate().all(|(n, a)| {
        let (w, h) = a.cells();
        a.col + w <= b.cols
            && b.items[n + 1..].iter().all(|c| {
                let (cw, ch) = c.cells();
                !(a.col < c.col + cw && c.col < a.col + w && a.row < c.row + ch && c.row < a.row + h)
            })
    })
}

pub fn step(sh: &mut Shell, st: &mut SelfTest) {
    let n = st.step - M18;
    match n {
        0 if st.waited(500) => {
            sh.close_flyout();
            sh.close_center();
            sh.hide_start();
            sh.close_all_toasts();
            sh.close_menu();
            let mut raw = sh.cfg_raw.clone();
            raw.desktop.widgets = true;
            raw.widgets.desktop_columns = 2;
            sh.set_config(raw);
            // Earlier stages leave many items on a small screen; the board
            // makes way for icons, so hide them (in memory) for this stage.
            if let Some(d) = sh.desk.as_mut() {
                ICONS.with(|c| c.set(Some(d.view.show_icons)));
                d.view.show_icons = false;
            }
            sh.showcase_widgets();
            st.next();
        }
        1 if st.waited(1500) => {
            let l = sh.widget_layout();
            let board = l.as_ref().and_then(|l| l.board);
            let beside = match (l.as_ref(), board) {
                (Some(l), Some(b)) => l.icons.right() <= b.grid.x,
                _ => false,
            };
            let shown = sh.wdesk.shown().count();
            st.check(
                "widgets_desktop_board",
                board.is_some() && beside && shown > 0 && no_overlaps(sh, Where::Desktop),
                format!(
                    "board {:?}, {shown} of {} widgets shown, icons beside it {beside}",
                    board.map(|b| b.rect()),
                    sh.wdesk.board.items.len()
                ),
            );
            st.shot(sh, "m18-01-desktop-board");
            st.next();
        }
        // The system monitor's meters, sampled once a second while it shows.
        2 => {
            let got = sh.wdata.meters.last.is_some() && sh.wdata.meters.cpu.len() >= 2;
            if got || st.waited(6000) {
                let r = sh.wdata.meters.last;
                st.check(
                    "widgets_meters",
                    got && r.is_some_and(|r| r.mem_total > 0 && r.mem_used > 0 && r.cpu >= 0.0),
                    format!("{} samples, last {r:?}", sh.wdata.meters.cpu.len()),
                );
                st.next();
            }
        }
        // World clocks: the default cities, a sensible offset each.
        3 => {
            let v = sh.board_view();
            let ok = v.clocks.len() >= 3 && v.clocks.iter().all(|c| c.ahead_min.abs() <= 14 * 60 && c.ahead_days.abs() <= 1);
            let list: Vec<String> =
                v.clocks.iter().map(|c| format!("{} {} ({}m)", c.label, super::board::hm(c.civil, false), c.ahead_min)).collect();
            st.check("widgets_world_clocks", ok, format!("{list:?}"));
            st.next();
        }
        // A note: click into it, type, and find the file.
        4 => {
            match first_of(sh, Where::Desktop, Kind::Notes).and_then(|id| sh.wdesk.rect_of(id).map(|r| (id, r))) {
                Some((id, r)) => {
                    click(sh, Where::Desktop, Point::new(r.x + 40.0, r.y + 60.0));
                    let typing = sh.wdesk.typing == Some(Typing::Note(id));
                    if let Some(n) = sh.wdesk.notes.get_mut(&id) {
                        n.edit.set_text("");
                    }
                    type_text(sh, Where::Desktop, "Self-test note\nsecond line");
                    let path = super::paths::config_dir().join("notes").join(format!("desktop-{id}.md"));
                    let file = std::fs::read_to_string(&path).unwrap_or_default();
                    st.check(
                        "widgets_note_typing",
                        typing && file == "Self-test note\r\nsecond line",
                        format!("typing {typing}, {} holds {file:?}", path.display()),
                    );
                    let h = desk_hwnd(sh, Where::Desktop);
                    if let Some(h) = h {
                        sh.board_input(Where::Desktop, h, WM_KEYDOWN, WPARAM(VK_ESCAPE.0 as usize), LPARAM(0), Point::default());
                    }
                }
                None => st.check("widgets_note_typing", false, "no note on the board"),
            }
            st.next();
        }
        // A to-do list: add one, tick it.
        5 => {
            let id = sh.widget_add(Where::Desktop, Kind::Todo);
            let shows = sh.wdesk.shown().any(|i| i.id == id);
            if !shows {
                // The board is full: make room.
                if let Some(c) = first_of(sh, Where::Desktop, Kind::Clocks) {
                    sh.widget_menu_command(Where::Desktop, Some(c), super::popup::ids::WIDGET_BASE + 1);
                }
            }
            sh.board_invalidate(Where::Desktop);
            st.next();
        }
        6 if st.waited(600) => {
            let id = first_of(sh, Where::Desktop, Kind::Todo);
            match id.and_then(|id| sh.wdesk.rect_of(id).map(|r| (id, r))) {
                Some((id, r)) => {
                    sh.wdesk.todo(id).items.clear();
                    click(sh, Where::Desktop, Point::new(r.x + 60.0, r.bottom() - 21.0));
                    let typing = sh.wdesk.typing == Some(Typing::Todo(id));
                    type_text(sh, Where::Desktop, "buy milk\n");
                    let added = sh.wdesk.todo(id).items.iter().any(|t| t.text == "buy milk" && !t.done);
                    // Its box, on the first row.
                    click(sh, Where::Desktop, Point::new(r.x + 24.0, r.y + 38.0 + 12.0));
                    let ticked = sh.wdesk.todo(id).items.iter().any(|t| t.text == "buy milk" && t.done);
                    let path = super::paths::config_dir().join("notes").join(format!("desktop-{id}-todo.md"));
                    let file = std::fs::read_to_string(&path).unwrap_or_default();
                    st.check(
                        "widgets_todo",
                        typing && added && ticked && file.contains("- [x] buy milk"),
                        format!("typing {typing}, added {added}, ticked {ticked}, file {file:?}"),
                    );
                }
                None => st.check("widgets_todo", false, "no to-do list on the board"),
            }
            st.shot(sh, "m18-02-notes-todo");
            st.next();
        }
        // Edit mode: drag a widget to another cell.
        7 => {
            sh.board_edit(Where::Desktop, true);
            let pick = sh.wdesk.shown().find(|i| i.size == Size::Small).or_else(|| sh.wdesk.shown().next()).cloned();
            let (Some(it), Some(h)) = (pick, desk_hwnd(sh, Where::Desktop)) else {
                st.check("widgets_drag", false, "nothing to drag");
                st.next();
                return;
            };
            let r = sh.wdesk.rect_of(it.id).unwrap_or_default();
            let from = Point::new(r.x + 30.0, r.y + 30.0);
            // Over to the other column, a row down.
            let dx = if it.col == 0 { r.w + 12.0 } else { -(r.w + 12.0) };
            let to = Point::new(from.x + dx, from.y + 122.0);
            sh.board_input(Where::Desktop, h, WM_LBUTTONDOWN, WPARAM(0), lp(sh, Where::Desktop, from), from);
            let mid = Point::new((from.x + to.x) / 2.0, (from.y + to.y) / 2.0);
            sh.board_input(Where::Desktop, h, WM_MOUSEMOVE, WPARAM(0), lp(sh, Where::Desktop, mid), mid);
            sh.board_input(Where::Desktop, h, WM_MOUSEMOVE, WPARAM(0), lp(sh, Where::Desktop, to), to);
            st.shot(sh, "m18-03-edit-drag");
            sh.board_input(Where::Desktop, h, WM_LBUTTONUP, WPARAM(0), lp(sh, Where::Desktop, to), to);
            let now = sh.wdesk.board.get(it.id).cloned();
            let moved = now.as_ref().is_some_and(|n| (n.col, n.row) != (it.col, it.row));
            st.check(
                "widgets_drag",
                moved && no_overlaps(sh, Where::Desktop),
                format!("{} from {},{} to {:?}", it.kind.name(), it.col, it.row, now.map(|n| (n.col, n.row))),
            );
            st.next();
        }
        // Sizes from the menu.
        8 => {
            let id = first_of(sh, Where::Desktop, Kind::System);
            if let Some(id) = id {
                sh.widget_menu_command(Where::Desktop, Some(id), super::popup::ids::WIDGET_BASE + 20);
            }
            let size = id.and_then(|id| sh.wdesk.board.get(id)).map(|i| i.size);
            st.check(
                "widgets_resize",
                size == Some(Size::Small) && no_overlaps(sh, Where::Desktop),
                format!("system monitor now {size:?}"),
            );
            sh.board_edit(Where::Desktop, false);
            let cfg = sh.cfg.widgets.clone();
            sh.wdata.refresh_agenda(&cfg, true, sh.controller);
            st.next();
        }
        // The agenda answers: events, or why there are none.
        9 => {
            let s = &sh.wdata.agenda_state;
            if s.fetched.is_some() || st.waited(20_000) {
                st.check(
                    "widgets_agenda_answers",
                    s.fetched.is_some(),
                    format!("{} events from {} calendars; {:?}", sh.wdata.agenda.len(), s.sources, s.errors),
                );
                st.next();
            }
        }
        // Win+W: the panel.
        10 => {
            if sh.winkey.is_some() {
                send(&[key_event(VK_LWIN, false), key_event(VK_W, false), key_event(VK_W, true), key_event(VK_LWIN, true)]);
            } else {
                sh.key_command(Command::Widgets);
            }
            st.next();
        }
        11 if st.waited(1200) => {
            let open = sh.wpanel.win.is_some();
            let names: Vec<String> = sh
                .wpanel
                .win
                .as_ref()
                .map(|w| w.hwnd)
                .and_then(|h| sh.a11y_tree(super::shell::Kind::WidgetPanel, h))
                .map(|t| t.nodes.iter().map(|n| n.name.clone()).collect())
                .unwrap_or_default();
            st.check(
                "widgets_panel_opens",
                open && sh.wpanel.host.board.cols == 4
                    && names.iter().any(|n| n == "Add widget")
                    && names.iter().any(|n| n.starts_with("To do")),
                format!("open {open}, {} widgets, UIA {names:?}", sh.wpanel.host.board.items.len()),
            );
            st.shot(sh, "m18-04-panel");
            if let Some(h) = sh.wpanel.win.as_ref().map(|w| w.hwnd) {
                sh.widget_panel_message(h, WM_KEYDOWN, WPARAM(VK_ESCAPE.0 as usize), LPARAM(0));
            }
            st.next();
        }
        12 if st.waited(500) => {
            st.check("widgets_panel_closes", sh.wpanel.win.is_none(), "Esc");
            st.goto(M18 + DONE);
        }
        DONE => {
            // Back to the boards as they were on disk.
            let battery = super::boardshell::has_battery();
            sh.wdesk = super::board::BoardHost::new(Where::Desktop, battery);
            sh.wpanel = Default::default();
            if let (Some(d), Some(shown)) = (sh.desk.as_mut(), ICONS.with(|c| c.take())) {
                d.view.show_icons = shown;
            }
            sh.desk_layout();
            sh.desk_invalidate_all();
            sh.widgets_sync();
            st.next();
        }
        91 if st.waited(600) => st.goto(AFTER),
        _ => {}
    }
}
