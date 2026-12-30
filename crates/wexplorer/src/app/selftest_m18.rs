//! Self-test stage: the widget boards (M18). In shell mode the widgets are
//! tried on the desktop's board; in dev mode, which has no desktop, on the
//! Win+W panel's. The board shows; the system monitor gets its meters,
//! world clocks tell the time elsewhere, a note and a to-do list are typed
//! into and kept as files; widgets drag and resize in edit mode; the
//! agenda answers; Win+W opens the panel and Esc closes it.

use std::cell::Cell;

use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::UI::Input::KeyboardAndMouse::{VK_ESCAPE, VK_LWIN, VK_RETURN, VK_W};
use windows::Win32::UI::WindowsAndMessaging::{WM_CHAR, WM_KEYDOWN, WM_LBUTTONDOWN, WM_LBUTTONUP, WM_MOUSEMOVE};

use wex_core::board::{Kind, Size, Where};
use wex_core::keys::Command;
use wex_core::Point;

use super::board::Typing;
use super::popup::ids::WIDGET_BASE;
use super::selftest::{key_event, send, SelfTest, M18, M19};
use super::shell::Shell;

const DONE: u32 = 90;

thread_local! {
    /// The board under test.
    static PLACE: Cell<Where> = const { Cell::new(Where::Desktop) };
    /// Whether the desktop icons showed before the stage hid them.
    static ICONS: Cell<Option<bool>> = const { Cell::new(None) };
    /// The widget settings before the stage: (desktop widgets, columns, panel).
    static BEFORE: Cell<Option<(bool, u32, bool)>> = const { Cell::new(None) };
}

fn place() -> Where {
    PLACE.with(|c| c.get())
}

fn file_name(place: Where) -> &'static str {
    match place {
        Where::Desktop => "desktop",
        Where::Panel => "panel",
    }
}

fn hwnd_of(sh: &Shell, place: Where) -> Option<HWND> {
    match place {
        Where::Desktop => sh.desktop.as_ref().map(|d| d.hwnd),
        Where::Panel => sh.wpanel.win.as_ref().map(|w| w.hwnd),
    }
}

fn lp(sh: &Shell, place: Where, pt: Point) -> LPARAM {
    let scale = match place {
        Where::Desktop => sh.desktop.as_ref().map(|d| d.scale()).unwrap_or(1.0),
        Where::Panel => sh.wpanel.win.as_ref().map(|w| w.surface.scale()).unwrap_or(1.0),
    };
    let (x, y) = ((pt.x * scale) as isize, (pt.y * scale) as isize);
    LPARAM(((y & 0xFFFF) << 16) | (x & 0xFFFF))
}

/// The panel stays open for the steps that use it (it closes itself when
/// something else comes to the front).
fn ready(sh: &mut Shell) -> Option<HWND> {
    let p = place();
    if p == Where::Panel && sh.wpanel.win.is_none() {
        sh.open_widget_panel();
    }
    hwnd_of(sh, p)
}

/// A click on the board at `pt` (window DIPs), as the mouse makes it.
fn click(sh: &mut Shell, h: HWND, pt: Point) {
    let p = place();
    let l = lp(sh, p, pt);
    sh.board_input(p, h, WM_LBUTTONDOWN, WPARAM(0), l, pt);
    sh.board_input(p, h, WM_LBUTTONUP, WPARAM(0), l, pt);
}

/// Typing, as WM_CHAR messages (and Enter as a key).
fn type_text(sh: &mut Shell, h: HWND, text: &str) {
    let p = place();
    for unit in text.encode_utf16() {
        if unit == '\n' as u16 {
            sh.board_input(p, h, WM_KEYDOWN, WPARAM(VK_RETURN.0 as usize), LPARAM(0), Point::default());
        } else {
            sh.board_input(p, h, WM_CHAR, WPARAM(unit as usize), LPARAM(0), Point::default());
        }
    }
}

fn first_of(sh: &Shell, kind: Kind) -> Option<u32> {
    sh.host(place()).board.items.iter().find(|i| i.kind == kind).map(|i| i.id)
}

/// A widget of `kind` on the board under test, added when there is none
/// (in the place of one the stage doesn't use, so it lands where it shows).
fn ensure(sh: &mut Shell, kind: Kind) -> u32 {
    match first_of(sh, kind) {
        Some(id) => id,
        None => {
            if let Some(spare) = [Kind::Agenda, Kind::NowPlaying, Kind::Clocks, Kind::Focus].iter().find_map(|k| first_of(sh, *k)) {
                sh.host_mut(place()).board.remove(spare);
            }
            let id = sh.widget_add(place(), kind);
            sh.board_invalidate(place());
            id
        }
    }
}

fn no_overlaps(sh: &Shell) -> bool {
    let b = &sh.host(place()).board;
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
            BEFORE.with(|b| b.set(Some((raw.desktop.widgets, raw.widgets.desktop_columns, raw.widgets.panel))));
            raw.desktop.widgets = true;
            raw.widgets.desktop_columns = 2;
            raw.widgets.panel = true;
            sh.set_config(raw);
            let shell = sh.mode == super::shell::Mode::Shell && sh.desktop.is_some();
            PLACE.with(|c| c.set(if shell { Where::Desktop } else { Where::Panel }));
            // Earlier stages leave many items on a small screen; the board
            // makes way for icons, so hide them (in memory) for this stage.
            if let Some(d) = sh.desk.as_mut() {
                ICONS.with(|c| c.set(Some(d.view.show_icons)));
                d.view.show_icons = false;
            }
            sh.showcase_widgets();
            ready(sh);
            st.next();
        }
        1 if st.waited(1500) => {
            ready(sh);
            let p = place();
            let shown = sh.host(p).shown().count();
            let (ok, detail) = match p {
                Where::Desktop => {
                    let l = sh.widget_layout();
                    let board = l.as_ref().and_then(|l| l.board);
                    let beside = matches!((l.as_ref(), board), (Some(l), Some(b)) if l.icons.right() <= b.grid.x);
                    (board.is_some() && beside, format!("desktop board {:?}, icons beside it {beside}", board.map(|b| b.rect())))
                }
                Where::Panel => (
                    sh.wpanel.win.is_some() && sh.wpanel.host.rect_of(sh.wpanel.host.board.items[0].id).is_some(),
                    "panel board (dev mode has no desktop)".to_owned(),
                ),
            };
            st.check(
                "widgets_board_shows",
                ok && shown > 0 && no_overlaps(sh),
                format!("{detail}; {shown} of {} widgets shown", sh.host(p).board.items.len()),
            );
            st.shot(sh, "m18-01-board");
            st.next();
        }
        // The system monitor's meters, sampled once a second while it shows.
        2 => {
            ready(sh);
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
            ensure(sh, Kind::Notes);
            ready(sh);
            st.next();
        }
        // A note: click into it, type, and find the file.
        4 if st.waited(600) => {
            let p = place();
            let id = ensure(sh, Kind::Notes);
            match (ready(sh), sh.host(p).rect_of(id)) {
                (Some(h), Some(r)) => {
                    click(sh, h, Point::new(r.x + 40.0, r.y + 60.0));
                    let typing = sh.host(p).typing == Some(Typing::Note(id));
                    if let Some(n) = sh.host_mut(p).notes.get_mut(&id) {
                        n.edit.set_text("");
                    }
                    type_text(sh, h, "Self-test note\nsecond line");
                    let path = super::paths::config_dir().join("notes").join(format!("{}-{id}.md", file_name(p)));
                    let file = std::fs::read_to_string(&path).unwrap_or_default();
                    st.check(
                        "widgets_note_typing",
                        typing && file == "Self-test note\r\nsecond line",
                        format!("typing {typing}, {} holds {file:?}", path.display()),
                    );
                    st.shot(sh, "m18-02-note");
                    sh.board_input(p, h, WM_KEYDOWN, WPARAM(VK_ESCAPE.0 as usize), LPARAM(0), Point::default());
                }
                got => {
                    st.check("widgets_note_typing", false, format!("no note to type into: window {}, rect {:?}", got.0.is_some(), got.1))
                }
            }
            ensure(sh, Kind::Todo);
            st.next();
        }
        // A to-do list: add one, tick it.
        5 if st.waited(600) => {
            let p = place();
            let id = ensure(sh, Kind::Todo);
            match (ready(sh), sh.host(p).rect_of(id)) {
                (Some(h), Some(r)) => {
                    sh.host_mut(p).todo(id).items.clear();
                    click(sh, h, Point::new(r.x + 60.0, r.bottom() - 21.0));
                    let typing = sh.host(p).typing == Some(Typing::Todo(id));
                    type_text(sh, h, "buy milk\n");
                    let added = sh.host_mut(p).todo(id).items.iter().any(|t| t.text == "buy milk" && !t.done);
                    sh.board_input(p, h, WM_KEYDOWN, WPARAM(VK_ESCAPE.0 as usize), LPARAM(0), Point::default());
                    st.check("widgets_todo_add", typing && added, format!("typing {typing}, added {added}"));
                }
                got => st.check("widgets_todo_add", false, format!("no to-do list: window {}, rect {:?}", got.0.is_some(), got.1)),
            }
            st.next();
        }
        // Its box, on the first row, once it has been drawn.
        6 if st.waited(500) => {
            let p = place();
            let id = first_of(sh, Kind::Todo);
            if let (Some(h), Some(id), Some(r)) = (ready(sh), id, id.and_then(|id| sh.host(p).rect_of(id))) {
                click(sh, h, Point::new(r.x + 24.0, r.y + 38.0 + 12.0));
                let ticked = sh.host_mut(p).todo(id).items.iter().any(|t| t.text == "buy milk" && t.done);
                let path = super::paths::config_dir().join("notes").join(format!("{}-{id}-todo.md", file_name(p)));
                let file = std::fs::read_to_string(&path).unwrap_or_default();
                st.check("widgets_todo_tick", ticked && file.contains("- [x] buy milk"), format!("ticked {ticked}, file {file:?}"));
            } else {
                st.check("widgets_todo_tick", false, "no to-do list");
            }
            st.shot(sh, "m18-03-todo");
            st.next();
        }
        // Edit mode: drag a widget to another cell.
        7 => {
            let p = place();
            let Some(h) = ready(sh) else {
                st.check("widgets_drag", false, "no board window");
                st.next();
                return;
            };
            sh.board_edit(p, true);
            let host = sh.host(p);
            let pick = host.shown().find(|i| i.size == Size::Small).or_else(|| host.shown().next()).cloned();
            let (Some(it), Some(r)) = (pick.clone(), pick.and_then(|i| host.rect_of(i.id))) else {
                st.check("widgets_drag", false, "nothing to drag");
                st.next();
                return;
            };
            let cols = host.board.cols;
            let from = Point::new(r.x + 30.0, r.y + 30.0);
            // Over a column (away from the edge it is at), and a row down.
            let step_x = 110.0 + 12.0;
            let dx = if it.col + it.cells().0 < cols { step_x } else { -step_x };
            let to = Point::new(from.x + dx, from.y + 122.0);
            sh.board_input(p, h, WM_LBUTTONDOWN, WPARAM(0), lp(sh, p, from), from);
            let mid = Point::new((from.x + to.x) / 2.0, (from.y + to.y) / 2.0);
            sh.board_input(p, h, WM_MOUSEMOVE, WPARAM(0), lp(sh, p, mid), mid);
            sh.board_input(p, h, WM_MOUSEMOVE, WPARAM(0), lp(sh, p, to), to);
            st.shot(sh, "m18-04-edit-drag");
            sh.board_input(p, h, WM_LBUTTONUP, WPARAM(0), lp(sh, p, to), to);
            let now = sh.host(p).board.get(it.id).cloned();
            let moved = now.as_ref().is_some_and(|n| (n.col, n.row) != (it.col, it.row));
            st.check(
                "widgets_drag",
                moved && no_overlaps(sh),
                format!("{} from {},{} to {:?}", it.kind.name(), it.col, it.row, now.map(|n| (n.col, n.row))),
            );
            st.next();
        }
        // Sizes from the menu.
        8 => {
            let p = place();
            let id = first_of(sh, Kind::System);
            if let Some(id) = id {
                sh.widget_menu_command(p, Some(id), WIDGET_BASE + 20);
            }
            let size = id.and_then(|id| sh.host(p).board.get(id)).map(|i| i.size);
            st.check("widgets_resize", size == Some(Size::Small) && no_overlaps(sh), format!("system monitor now {size:?}"));
            sh.board_edit(p, false);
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
                sh.close_widget_panel();
                st.next();
            }
        }
        // Win+W: the panel.
        10 if st.waited(500) => {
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
            // The cards enter with an animation: the panel keeps drawing
            // until they are in (a paint once cleared its own request for
            // the next frame, and the panel sat empty for a second).
            let frames = sh.wpanel.win.as_ref().map(|w| w.surface.frames_since_shown()).unwrap_or(0);
            st.check(
                "widgets_panel_cards_animate_in",
                !sh.animations || frames >= 10,
                format!("{frames} frames in the first 1.2 s (animations {})", sh.animations),
            );
            st.shot(sh, "m18-05-panel");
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
            sh.close_widget_panel();
            let battery = super::boardshell::has_battery();
            sh.wdesk = super::board::BoardHost::new(Where::Desktop, battery);
            sh.wpanel = Default::default();
            if let (Some(d), Some(shown)) = (sh.desk.as_mut(), ICONS.with(|c| c.take())) {
                d.view.show_icons = shown;
            }
            // The settings too: a system monitor left on the desktop would
            // redraw it every second through every later stage.
            if let Some((widgets, cols, panel)) = BEFORE.with(|b| b.take()) {
                let mut raw = sh.cfg_raw.clone();
                raw.desktop.widgets = widgets;
                raw.widgets.desktop_columns = cols;
                raw.widgets.panel = panel;
                sh.set_config(raw);
            }
            sh.desk_layout();
            sh.desk_invalidate_all();
            sh.widgets_sync();
            st.next();
        }
        91 if st.waited(600) => st.goto(M19),
        _ => {}
    }
}
