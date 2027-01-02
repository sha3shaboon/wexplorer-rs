//! Self-test stage: the island (M19). It rests as a pill at the top
//! centre; a timer makes it compact and a stopwatch splits it; a click
//! opens it wide with working controls; volume and a notification open it
//! for a moment and let go; an alarm rings until dismissed; it docks at
//! the bottom and in the taskbar, docks where it is dropped, hides over a
//! full-screen app, and offers its menu and UI Automation buttons.

use std::cell::Cell;

use wex_core::island::{Form, Kind, Placement};
use wex_core::toast::{Action, Notification, Toast};

use super::island::{Fly, MENU_BASE};
use super::island_paint::{Part, Ring};
use super::osd::OsdKind;
use super::selftest::{SelfTest, M19, M20};
use super::shell::Shell;
use wex_core::settings::Value;

const DONE: u32 = 90;

thread_local! {
    /// The island settings before the stage.
    static BEFORE: Cell<Option<wex_core::config::IslandConfig>> = const { Cell::new(None) };
}

fn form(sh: &Shell) -> (Form, Option<Kind>, Option<Kind>) {
    sh.island_now().map(|(s, _, _)| (s.form, s.primary, s.secondary)).unwrap_or((Form::Hidden, None, None))
}

fn parts(sh: &Shell) -> Vec<Part> {
    sh.island_now().map(|n| n.2).unwrap_or_default()
}

fn visible(sh: &Shell) -> bool {
    sh.island.win.as_ref().is_some_and(|w| w.shown && unsafe { windows::Win32::UI::WindowsAndMessaging::IsWindowVisible(w.hwnd) }.as_bool())
}

/// Save `[island] key` to the config file, as Settings does. Dropping
/// the island saves its placement the same way, which reloads the file,
/// so what the stage relies on has to be in the file too.
fn save(sh: &mut Shell, key: &str, v: Value) {
    if let Some(s) = wex_core::settings::find(&format!("island.{key}")) {
        sh.set_setting(s, v);
    }
}

fn set(sh: &mut Shell, f: impl FnOnce(&mut wex_core::config::IslandConfig)) {
    let mut raw = sh.cfg_raw.clone();
    f(&mut raw.island);
    sh.set_config(raw);
}

/// Paint now, so the parts it offers are those of the shape it took.
fn paint(sh: &mut Shell) {
    sh.paint_island();
}

/// A notification as an app would send it.
pub fn sample_note() -> Notification {
    Notification {
        id: -900,
        app: "Sample.Calendar_0!App".into(),
        toast: Toast {
            title: "Lunch with Sam".into(),
            body: vec!["Tomorrow at 12:30, the place by the river".into()],
            actions: vec![Action { content: "Snooze".into(), arguments: "snooze".into(), ..Default::default() }],
            ..Default::default()
        },
        arrival: 0,
        tag: String::new(),
        group: String::new(),
    }
}

pub fn step(sh: &mut Shell, st: &mut SelfTest) {
    let n = st.step - M19;
    match n {
        0 if st.waited(500) => {
            sh.close_flyout();
            sh.close_center();
            sh.hide_start();
            sh.close_all_toasts();
            sh.close_menu();
            BEFORE.with(|b| b.set(Some(sh.cfg_raw.island.clone())));
            sh.island.clocks.timers.clear();
            sh.island.clocks.stopwatch.reset();
            sh.focus_timer.ends = None;
            save(sh, "enabled", Value::Bool(true));
            save(sh, "idle", Value::Str("sliver".into()));
            save(sh, "placement", Value::Str("top".into()));
            set(sh, |c| {
                c.enabled = true;
                c.placement = Placement::Top;
                c.idle = wex_core::island::Idle::Sliver;
                c.osd = true;
                c.notifications = true;
                c.timers = true;
                c.activities = true;
                c.hide_full_screen = true;
                c.alarms = String::new();
            });
            sh.island_sync();
            st.next();
        }
        // Resting: a pill at the top centre of the screen.
        1 if st.waited(900) => {
            paint(sh);
            let (f, ..) = form(sh);
            let mon = wex_win::window::primary_monitor();
            let at = sh.island_now().map(|n| n.1);
            let ok = match (mon, at) {
                (Some(m), Some(r)) => {
                    let mid = (r.left + r.right) / 2 - (m.work.left + m.work.right) / 2;
                    mid.abs() <= 2 && r.top >= m.work.top - 2 && r.top <= m.work.top + 4
                }
                _ => false,
            };
            st.check("island_pill", f == Form::Pill && visible(sh) && ok, format!("{f:?}, window {at:?}, work {:?}", mon.map(|m| m.work)));
            st.shot(sh, "m19-01-pill");
            sh.island_start_timer(300, "Tea");
            st.next();
        }
        // A timer: compact, counting down.
        2 if st.waited(900) => {
            paint(sh);
            let (f, k, _) = form(sh);
            let left = sh.island.clocks.timers.first().map(|t| t.left_ms(super::island::now_ms()));
            st.check(
                "island_timer_compact",
                f == Form::Compact && k == Some(Kind::Timer) && left.is_some_and(|l| l > 290_000),
                format!("{f:?} {k:?}, left {left:?} ms"),
            );
            st.shot(sh, "m19-02-timer");
            sh.island.clocks.stopwatch.toggle(super::island::now_ms());
            sh.island_sync();
            st.next();
        }
        // And a stopwatch: the island splits, the stopwatch in the bubble.
        3 if st.waited(900) => {
            paint(sh);
            let (f, k, k2) = form(sh);
            st.check(
                "island_split",
                f == Form::Split && k == Some(Kind::Timer) && k2 == Some(Kind::Stopwatch) && parts(sh).contains(&Part::Bubble),
                format!("{f:?} {k:?} + {k2:?}, parts {:?}", parts(sh)),
            );
            st.shot(sh, "m19-03-split");
            sh.island_click(Part::Body, None);
            st.next();
        }
        // A click opens it wide, with the timer's controls, for UI Automation too.
        4 if st.waited(900) => {
            paint(sh);
            let (f, k, _) = form(sh);
            let p = parts(sh);
            let tree = sh.island_a11y();
            let named = tree.as_ref().is_some_and(|t| t.nodes.iter().any(|n| n.name == "Pause or resume the timer"));
            st.check(
                "island_expands",
                f == Form::Expanded
                    && k == Some(Kind::Timer)
                    && p.contains(&Part::TimerToggle)
                    && p.contains(&Part::TimerAdd)
                    && named
                    && sh.island_still(),
                format!("{f:?} {k:?}, parts {p:?}, a11y named {named}"),
            );
            st.shot(sh, "m19-04-expanded");
            st.next();
        }
        // Its buttons work: pause, a minute more, stop.
        5 => {
            let ms = super::island::now_ms();
            let before = sh.island.clocks.timers.first().map(|t| t.left_ms(ms)).unwrap_or(0);
            sh.island_click(Part::TimerToggle, None);
            let paused = sh.island.clocks.timers.first().is_some_and(|t| !t.running());
            sh.island_click(Part::TimerAdd, None);
            let after = sh.island.clocks.timers.first().map(|t| t.left_ms(super::island::now_ms())).unwrap_or(0);
            sh.island_click(Part::TimerStop, None);
            let gone = sh.island.clocks.timers.is_empty();
            let saved = std::fs::read_to_string(st.dir.join("timers.json")).unwrap_or_default();
            st.check(
                "island_timer_controls",
                paused && after >= before + 59_000 && gone && saved.contains("stopwatch"),
                format!("paused {paused}, left {before} -> {after} ms, stopped {gone}, timers.json {} bytes", saved.len()),
            );
            st.next();
        }
        // The stopwatch: open it, lap, stop, reset: back to the pill.
        6 if st.waited(700) => {
            paint(sh);
            let (f0, k0, _) = form(sh);
            sh.island_click(Part::Body, None);
            paint(sh);
            let (f1, k1, _) = form(sh);
            sh.island_click(Part::SwLap, None);
            let laps = sh.island.clocks.stopwatch.laps.len();
            sh.island_click(Part::SwToggle, None);
            sh.island_click(Part::SwReset, None);
            let idle = !sh.island.clocks.stopwatch.active();
            st.check(
                "island_stopwatch",
                f0 == Form::Compact
                    && k0 == Some(Kind::Stopwatch)
                    && f1 == Form::Expanded
                    && k1 == Some(Kind::Stopwatch)
                    && laps == 1
                    && idle,
                format!("{f0:?} {k0:?} -> {f1:?} {k1:?}, {laps} lap(s), reset {idle}"),
            );
            st.next();
        }
        // Volume: in the island instead of its pop-up, then gone.
        7 if st.waited(700) => {
            sh.show_osd(OsdKind::Volume { level: 0.42, muted: false });
            paint(sh);
            let (f, k, _) = form(sh);
            st.check(
                "island_osd",
                f == Form::Expanded && k == Some(Kind::Osd) && !sh.osd_visible(),
                format!("{f:?} {k:?}, pop-up {}", sh.osd_visible()),
            );
            st.shot(sh, "m19-05-volume");
            st.next();
        }
        8 if st.waited(2600) => {
            paint(sh);
            let (f, ..) = form(sh);
            st.check("island_banner_ends", f == Form::Pill, format!("{f:?}"));
            let n = sample_note();
            let takes = sh.island_takes(&n);
            sh.island_note(n);
            paint(sh);
            let (f, k, _) = form(sh);
            let p = parts(sh);
            st.check(
                "island_notification",
                takes
                    && f == Form::Expanded
                    && k == Some(Kind::Notification)
                    && p.contains(&Part::NoteAction(0))
                    && p.contains(&Part::NoteClose),
                format!("takes {takes}, {f:?} {k:?}, parts {p:?}"),
            );
            st.shot(sh, "m19-06-notification");
            sh.island_click(Part::NoteClose, None);
            st.next();
        }
        // An alarm rings until dismissed.
        9 if st.waited(700) => {
            let (f0, ..) = form(sh);
            sh.island_ring(Ring { title: "7:30".into(), sub: "Wake up".into(), alarm: Some(1) });
            paint(sh);
            let (f, k, _) = form(sh);
            let p = parts(sh);
            st.shot(sh, "m19-07-alarm");
            sh.island_click(Part::Dismiss, None);
            paint(sh);
            let (f2, ..) = form(sh);
            st.check(
                "island_alarm",
                f0 == Form::Pill
                    && f == Form::Expanded
                    && k == Some(Kind::Alarm)
                    && p.contains(&Part::Snooze)
                    && f2 == Form::Pill
                    && sh.island.ring.is_none(),
                format!("after the note {f0:?}; ringing {f:?} {k:?} {p:?}; dismissed {f2:?}"),
            );
            set(sh, |c| c.placement = Placement::Bottom);
            st.next();
        }
        // At the bottom, above the taskbar.
        10 if st.waited(900) => {
            paint(sh);
            let mon = wex_win::window::primary_monitor();
            let at = sh.island_now().map(|n| n.1);
            let placement = sh.island.win.as_ref().map(|w| w.placement);
            let ok = matches!((mon, at), (Some(m), Some(r)) if r.bottom <= m.work.bottom + 2 && r.bottom >= m.work.bottom - 4);
            st.check(
                "island_bottom",
                ok && placement == Some(Placement::Bottom) && visible(sh),
                format!("{placement:?}, window {at:?}, work {:?}", mon.map(|m| m.work)),
            );
            st.shot(sh, "m19-08-bottom");
            set(sh, |c| c.placement = Placement::Taskbar);
            st.next();
        }
        // In the taskbar, in its widest free stretch.
        11 if st.waited(900) => {
            paint(sh);
            let at = sh.island_now().map(|n| n.1);
            let placement = sh.island.win.as_ref().map(|w| w.placement);
            let tb = sh.taskbar.rect;
            let inside = at.is_some_and(|r| r.intersects(&tb));
            st.check(
                "island_taskbar",
                placement == Some(Placement::Taskbar) && inside && visible(sh),
                format!("{placement:?}, window {at:?}, taskbar {tb:?}"),
            );
            st.shot(sh, "m19-09-taskbar");
            st.next();
        }
        // Dragged up and let go near the top: it docks there.
        12 => {
            let top = wex_win::window::primary_monitor().map(|m| m.work.top).unwrap_or(0);
            if let Some(w) = &mut sh.island.win {
                let h = w.win.height();
                w.win = wex_core::geom::PxRect::new(w.win.left, top + 20, w.win.right, top + 20 + h);
            }
            sh.island_drop();
            let to = sh.cfg.island.placement;
            st.check("island_drag_docks", to == Placement::Top && sh.island.stats.drops >= 1, format!("dropped: placement {to:?}"));
            st.next();
        }
        // Over a full-screen app it gets out of the way.
        13 if st.waited(900) => {
            sh.island_full_screen(true);
            paint(sh);
            let (f, ..) = form(sh);
            let hidden = !visible(sh);
            sh.island_full_screen(false);
            paint(sh);
            let (f2, ..) = form(sh);
            st.check(
                "island_full_screen",
                f == Form::Hidden && hidden && f2 == Form::Pill && visible(sh),
                format!("full screen {f:?} (hidden {hidden}); after {f2:?}"),
            );
            st.next();
        }
        // Its menu starts a timer.
        14 if st.waited(600) => {
            sh.island_menu(None);
            let menu = sh.menu.is_some();
            sh.close_menu();
            sh.island_menu_command(MENU_BASE + 10);
            let timer = sh.island.clocks.timers.first().map(|t| t.total);
            paint(sh);
            let (f, k, _) = form(sh);
            st.check(
                "island_menu",
                menu && timer == Some(60) && f == Form::Compact && k == Some(Kind::Timer),
                format!("menu {menu}, timer {timer:?}, {f:?} {k:?}"),
            );
            sh.island.clocks.timers.clear();
            sh.island_sync();
            st.next();
        }
        // Quick settings and the calendar open out of the island, under it.
        15 if st.waited(700) => {
            paint(sh);
            let island = sh.island_now().map(|n| n.1);
            sh.island_flyout(Fly::Quick(super::flyout::Page::Main));
            let quick = sh.flyout.as_ref().map(|f| wex_win::window::window_rect(f.hwnd));
            st.shot(sh, "m19-10-quick-settings");
            sh.island_flyout(Fly::Quick(super::flyout::Page::Main));
            let closed = sh.flyout.is_none();
            sh.island_flyout(Fly::Center);
            let center = sh.quick.center.as_ref().map(|c| wex_win::window::window_rect(c.hwnd));
            st.shot(sh, "m19-11-center");
            sh.close_center();
            // Under the island's window (which reaches below the pill), and
            // centred on it unless held in by the screen's edge.
            let under = |r: Option<wex_core::geom::PxRect>| match (r, island) {
                (Some(r), Some(i)) => {
                    let mid = (r.left + r.right) / 2 - (i.left + i.right) / 2;
                    r.top >= i.top && r.top <= i.bottom && mid.abs() <= 4
                }
                _ => false,
            };
            st.check(
                "island_flyouts_morph",
                under(quick) && closed && under(center),
                format!("island window {island:?}; quick settings {quick:?} (closed again {closed}); center {center:?}"),
            );
            st.goto(M19 + DONE);
        }
        DONE => {
            sh.island.clocks.timers.clear();
            sh.island.clocks.stopwatch.reset();
            sh.island_save_clocks();
            if let Some(c) = BEFORE.with(|b| b.take()) {
                save(sh, "enabled", Value::Bool(c.enabled));
                save(sh, "idle", Value::Str(c.idle.name().into()));
                save(sh, "placement", Value::Str(c.placement.name().into()));
                set(sh, |i| *i = c);
            }
            sh.island_sync();
            st.next();
        }
        91 if st.waited(600) => st.goto(M20),
        _ => {}
    }
}
