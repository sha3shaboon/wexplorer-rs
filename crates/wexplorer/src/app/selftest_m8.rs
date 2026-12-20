//! Self-test of M8: UI Automation, taskbars on other monitors and the
//! accessibility settings.
//!
//! A UIA client in its own process (`--test-client uia`, as a screen reader
//! is) walks the taskbar, Start, quick settings and a menu, finds the Start
//! button at its screen point, opens Start with the Invoke pattern, searches
//! through the Value pattern and toggles a quick settings tile through the
//! Toggle pattern. Then a stand-in second monitor (the top half of the VM's
//! only one) gets its own taskbar, and a Notepad moved onto it must show on
//! the right taskbars in each button placement mode. Last, high contrast,
//! right-to-left and open animations are forced on through the config and
//! checked against the system palette, a mirrored layout and the compositor
//! animations that played.

use std::cell::RefCell;

use wex_core::a11y::dump;
use wex_core::config::{Backdrop, Config, Direction, Follow};
use wex_core::geom::PxRect;
use wex_core::quick::TileKind;
use wex_core::taskbar::{ButtonsOn, WindowId};
use wex_core::Rect;
use windows::Win32::UI::Input::KeyboardAndMouse::VK_ESCAPE;
use windows::Win32::UI::WindowsAndMessaging::{SetWindowPos, HWND_TOP, SWP_NOACTIVATE, SWP_NOZORDER};

use super::a11y::center_of;
use super::flyout::Page;
use super::launch::{self, Origin};
use super::log;
use super::motion;
use super::selftest::{key, SelfTest, M8};
use super::selftest_desk::uncover_desktop;
use super::shell::{Kind, Shell};
use super::{sysactions, tracker};

const QUICK_UIA: u32 = 10;
const MENU_UIA: u32 = 20;
const BARS: u32 = 30;
const DONE: u32 = 60;
const ACCESS: u32 = 70;

#[derive(Default)]
struct Ctx {
    taskbar_dump: Vec<String>,
    focus_before: bool,
    buttons_on: Option<ButtonsOn>,
    notepads_before: Vec<WindowId>,
    notepad: Option<WindowId>,
    bar: Option<usize>,
    bounds: PxRect,
    /// The config before the accessibility steps forced settings.
    raw: Option<Config>,
    /// The Start button in the left-to-right layout, and the bar's width (DIPs).
    ltr_launcher: Option<(Rect, f32)>,
    played: u32,
}

thread_local! {
    static CTX: RefCell<Ctx> = RefCell::new(Ctx::default());
}

fn ctx<R>(f: impl FnOnce(&mut Ctx) -> R) -> R {
    CTX.with(|c| f(&mut c.borrow_mut()))
}

pub(super) fn hex(h: windows::Win32::Foundation::HWND) -> String {
    format!("{:#x}", h.0 as usize)
}

/// Ask the UIA client process for `lines`.
pub(super) fn ask_uia(st: &mut SelfTest, lines: &[String]) {
    let _ = std::fs::remove_file(st.dir.join("uia-client.txt"));
    let _ = std::fs::write(st.dir.join("uia-request.txt"), lines.join("\n"));
    st.start_client("uia");
}

/// The client's answer, once it is complete.
pub(super) fn uia_answer(st: &SelfTest) -> Option<String> {
    let out = st.client_log("uia");
    out.lines().any(|l| l == "done").then_some(out)
}

/// The dump lines of each `tree` section of the answer, in order.
fn dumps(out: &str) -> Vec<Vec<String>> {
    let mut all: Vec<Vec<String>> = Vec::new();
    for l in out.lines() {
        if l.starts_with("tree ") || (l.starts_with("count ") && all.last().is_some_and(|d| !d.is_empty())) {
            all.push(Vec::new());
        } else if let Some(d) = l.strip_prefix("| ") {
            if all.is_empty() {
                all.push(Vec::new());
            }
            if let Some(last) = all.last_mut() {
                last.push(d.to_owned());
            }
        }
    }
    all.retain(|d| !d.is_empty());
    all
}

fn has_line(out: &str, line: &str) -> bool {
    out.lines().any(|l| l == line)
}

/// The clock's text changes each minute: leave it out of comparisons.
fn without_clock(d: &[String]) -> Vec<String> {
    d.iter().filter(|l| !l.contains("\"Clock ")).cloned().collect()
}

fn groups_have(groups: &[wex_core::taskbar::Group], id: WindowId) -> bool {
    groups.iter().any(|g| g.windows.contains(&id))
}

fn move_window(id: WindowId, x: i32, y: i32) {
    unsafe {
        let _ = SetWindowPos(tracker::hwnd_of(id), Some(HWND_TOP), x, y, 640, 360, SWP_NOACTIVATE | SWP_NOZORDER);
    }
}

pub fn step(sh: &mut Shell, st: &mut SelfTest) {
    let s = st.step - M8;
    match s {
        0 => {
            uncover_desktop();
            ctx(|c| *c = Ctx::default());
            sh.close_menu();
            sh.hide_start();
            let tb = sh.taskbar.hwnd;
            let tree = sh.a11y_tree(Kind::Taskbar, tb);
            st.check(
                "taskbar_tree_built",
                tree.as_ref().is_some_and(|t| t.problems().is_empty() && t.nodes.len() > 4),
                match &tree {
                    Some(t) => format!("{} nodes; {:?}", t.nodes.len(), t.problems()),
                    None => "no tree".into(),
                },
            );
            ctx(|c| c.taskbar_dump = tree.map(|t| dump(&t)).unwrap_or_default());
            let start_at = tree_start_center(sh);
            let mut req = vec![format!("hwnd {}", hex(tb)), "dump".into()];
            if let Some((x, y)) = start_at {
                req.push(format!("point {x} {y}"));
            }
            req.push("invoke Start".into());
            req.push("sleep 1200".into());
            if let Some(h) = sh.start.as_ref().map(|s| s.hwnd) {
                req.push(format!("hwnd {}", hex(h)));
                req.push("dump".into());
                req.push("setvalue Search apps, settings and documents=notepad".into());
                req.push("sleep 900".into());
                req.push("dump".into());
            }
            ask_uia(st, &req);
            st.next();
        }
        1 => {
            if let Some(out) = uia_answer(st) {
                log::info(&format!("uia client answer:\n{out}"));
                let d = dumps(&out);
                let want = ctx(|c| c.taskbar_dump.clone());
                let got = d.first().cloned().unwrap_or_default();
                let same = without_clock(&got) == without_clock(&want);
                st.check(
                    "uia_client_sees_taskbar_tree",
                    same && !got.is_empty(),
                    format!(
                        "{} elements seen, {} built; {}",
                        got.len(),
                        want.len(),
                        out.lines().find(|l| l.starts_with("count ")).unwrap_or("")
                    ),
                );
                let point_ok = out.lines().any(|l| l.starts_with("point ") && l.ends_with("Button \"Start\" [collapsed]"));
                st.check(
                    "uia_element_from_point_finds_start",
                    point_ok,
                    out.lines().find(|l| l.starts_with("point")).unwrap_or("no point line"),
                );
                st.check(
                    "uia_invoke_opens_start",
                    has_line(&out, "invoke Start: ok") && sh.start_visible(),
                    format!("start visible {}", sh.start_visible()),
                );
                let start = d.get(1).cloned().unwrap_or_default();
                st.check(
                    "uia_start_tree",
                    start.first().is_some_and(|l| l == "Window \"Start\"") && start.iter().any(|l| l.contains("Edit \"Search apps")),
                    format!("{} elements", start.len()),
                );
                let searched = d.get(2).cloned().unwrap_or_default();
                st.check(
                    "uia_value_pattern_searches_start",
                    has_line(&out, "setvalue Search apps, settings and documents: ok")
                        && searched.iter().any(|l| l.contains("value=\"notepad\""))
                        && searched.iter().any(|l| l.contains("ListItem \"Notepad")),
                    format!("{} elements after the search", searched.len()),
                );
                st.shot(sh, "70-uia-start-search");
                sh.hide_start();
                st.goto(M8 + QUICK_UIA);
            } else if st.waited(30_000) {
                st.check("uia_client_sees_taskbar_tree", false, "no answer from the UIA client in 30 s");
                sh.hide_start();
                st.goto(M8 + QUICK_UIA);
            }
        }
        QUICK_UIA if st.waited(500) => {
            sh.open_quick_settings(None, Page::Main);
            st.next();
        }
        11 if st.waited(900) => {
            let Some(h) = sh.flyout.as_ref().map(|f| f.hwnd) else {
                st.check("uia_quick_settings_tree", false, "quick settings did not open");
                st.goto(M8 + MENU_UIA);
                return;
            };
            let label = TileKind::Focus.label();
            ctx(|c| c.focus_before = sh.quick.focus);
            ask_uia(st, &[format!("hwnd {}", hex(h)), "dump".into(), format!("toggle {label}"), "sleep 700".into(), "dump".into()]);
            st.next();
        }
        12 => {
            if let Some(out) = uia_answer(st) {
                log::info(&format!("uia client answer:\n{out}"));
                let d = dumps(&out);
                let label = TileKind::Focus.label();
                let before = ctx(|c| c.focus_before);
                let first = d.first().cloned().unwrap_or_default();
                st.check(
                    "uia_quick_settings_tree",
                    first.first().is_some_and(|l| l == "Window \"Quick settings\"")
                        && first.iter().any(|l| l.contains("Slider \"Volume\"") || l.contains("Button \"All settings\"")),
                    format!("{} elements", first.len()),
                );
                let after = d.get(1).cloned().unwrap_or_default();
                let tile = |dd: &[String], on: bool| {
                    dd.iter().any(|l| l.trim_start() == format!("Button \"{label}\" [{}]", if on { "on" } else { "off" }))
                };
                st.check(
                    "uia_toggle_pattern_switches_tile",
                    has_line(&out, &format!("toggle {label}: ok"))
                        && sh.quick.focus != before
                        && tile(&first, before)
                        && tile(&after, !before),
                    format!("do not disturb {before} -> {}", sh.quick.focus),
                );
                sh.set_focus_mode(before);
                sh.close_flyout();
                st.goto(M8 + MENU_UIA);
            } else if st.waited(30_000) {
                st.check("uia_quick_settings_tree", false, "no answer from the UIA client in 30 s");
                sh.close_flyout();
                st.goto(M8 + MENU_UIA);
            }
        }
        MENU_UIA if st.waited(500) => {
            let r = sh.taskbar.rect;
            sh.open_taskbar_menu(((r.left + r.right) / 2, (r.top + r.bottom) / 2));
            st.next();
        }
        21 if st.waited(600) => {
            let Some(h) = sh.menu.as_ref().map(|m| m.hwnd) else {
                st.check("uia_menu_tree", false, "the taskbar menu did not open");
                st.goto(M8 + BARS);
                return;
            };
            let expect = sh.a11y_tree(Kind::Menu, h).map(|t| dump(&t)).unwrap_or_default();
            ctx(|c| c.taskbar_dump = expect);
            ask_uia(st, &[format!("hwnd {}", hex(h)), "dump".into()]);
            st.next();
        }
        22 => {
            if let Some(out) = uia_answer(st) {
                let got = dumps(&out).first().cloned().unwrap_or_default();
                let want = ctx(|c| c.taskbar_dump.clone());
                st.check(
                    "uia_menu_tree",
                    got == want && got.iter().filter(|l| l.contains("MenuItem")).count() >= 3,
                    format!("{} elements: {}", got.len(), got.iter().skip(1).take(4).cloned().collect::<Vec<_>>().join(" / ")),
                );
                key(VK_ESCAPE);
                sh.close_menu();
                st.goto(M8 + BARS);
            } else if st.waited(30_000) {
                st.check("uia_menu_tree", false, "no answer from the UIA client in 30 s");
                sh.close_menu();
                st.goto(M8 + BARS);
            }
        }
        BARS if st.waited(500) => {
            // A stand-in second monitor: the top half of the real one.
            let Some(mon) = wex_win::window::primary_monitor() else {
                st.check("simulated_monitor_taskbar", false, "no monitor");
                st.goto(M8 + DONE);
                return;
            };
            let b = mon.bounds;
            let bounds = PxRect::new(b.left, b.top, b.right, b.top + b.height() / 2);
            ctx(|c| {
                c.bounds = bounds;
                c.buttons_on = Some(sh.cfg.taskbar.buttons_on);
                c.notepads_before = SelfTest::find_notepads(sh);
            });
            let made = sh.add_simulated_bar(bounds);
            let k = made.and_then(|h| sh.bar_index_of(h));
            ctx(|c| c.bar = k);
            let rect = k.map(|k| sh.bars[k].rect);
            st.check(
                "simulated_monitor_taskbar",
                rect.is_some_and(|r| r.bottom == bounds.bottom && r.left == bounds.left && r.right == bounds.right && r.height() > 0),
                format!("bar {rect:?} for {bounds:?}"),
            );
            launch::spawn(launch::request("notepad.exe", "", Origin::SelfTest), sh.controller);
            st.next();
        }
        31 => {
            let before = ctx(|c| c.notepads_before.clone());
            let fresh = SelfTest::find_notepads(sh).into_iter().find(|id| !before.contains(id));
            if let Some(id) = fresh {
                ctx(|c| c.notepad = Some(id));
                let bounds = ctx(|c| c.bounds);
                move_window(id, bounds.left + 120, bounds.top + 60);
                sh.cfg.taskbar.buttons_on = ButtonsOn::Own;
                sh.taskbar.invalidate();
                sh.invalidate_bars();
                st.next();
            } else if st.waited(15_000) {
                st.check("own_mode_button_on_its_monitor", false, "Notepad did not start");
                st.goto(M8 + DONE);
            }
        }
        32 if st.waited(900) => {
            let id = ctx(|c| c.notepad).unwrap_or_default();
            let Some(k) = ctx(|c| c.bar) else { return st.goto(M8 + DONE) };
            let on_bar = groups_have(&sh.bar_groups(k), id);
            let on_main = groups_have(&sh.groups(), id);
            st.check("own_mode_button_on_its_monitor", on_bar && !on_main, format!("secondary {on_bar}, main {on_main}"));
            st.shot(sh, "71-second-taskbar");
            sh.cfg.taskbar.buttons_on = ButtonsOn::MainAndOwn;
            sh.taskbar.invalidate();
            sh.invalidate_bars();
            st.next();
        }
        33 if st.waited(600) => {
            let id = ctx(|c| c.notepad).unwrap_or_default();
            let Some(k) = ctx(|c| c.bar) else { return st.goto(M8 + DONE) };
            let on_bar = groups_have(&sh.bar_groups(k), id);
            let on_main = groups_have(&sh.groups(), id);
            st.check("main_and_own_mode_both_bars", on_bar && on_main, format!("secondary {on_bar}, main {on_main}"));
            // Back to the real monitor's lower half: off the stand-in's bar.
            sh.cfg.taskbar.buttons_on = ButtonsOn::Own;
            let b = ctx(|c| c.bounds);
            move_window(id, b.left + 120, b.bottom + 40);
            sh.taskbar.invalidate();
            sh.invalidate_bars();
            st.next();
        }
        34 if st.waited(900) => {
            let id = ctx(|c| c.notepad).unwrap_or_default();
            let Some(k) = ctx(|c| c.bar) else { return st.goto(M8 + DONE) };
            let on_bar = groups_have(&sh.bar_groups(k), id);
            let on_main = groups_have(&sh.groups(), id);
            st.check("button_follows_window_between_monitors", !on_bar && on_main, format!("secondary {on_bar}, main {on_main}"));
            sh.cfg.taskbar.buttons_on = ButtonsOn::All;
            let tree = sh.with_bar(k, |sh| sh.taskbar_a11y());
            let all_mode = groups_have(&sh.bar_groups(k), id);
            st.check(
                "secondary_bar_shows_all_in_all_mode",
                all_mode && tree.as_ref().is_some_and(|t| t.root().name == "Taskbar (other monitor)" && t.find_by_name("Start").is_some()),
                format!("button {all_mode}; tree {:?}", tree.map(|t| t.nodes.len())),
            );
            let h = sh.bars[k].hwnd;
            ask_uia(st, &[format!("hwnd {}", hex(h)), "dump".into()]);
            st.next();
        }
        35 => {
            if let Some(out) = uia_answer(st) {
                let got = dumps(&out).first().cloned().unwrap_or_default();
                st.check(
                    "uia_sees_secondary_taskbar",
                    got.first().is_some_and(|l| l == "Pane \"Taskbar (other monitor)\"")
                        && got.iter().any(|l| l.contains("Button \"Start\"")),
                    format!("{} elements", got.len()),
                );
                st.goto(M8 + DONE);
            } else if st.waited(30_000) {
                st.check("uia_sees_secondary_taskbar", false, "no answer from the UIA client in 30 s");
                st.goto(M8 + DONE);
            }
        }
        DONE => {
            if let Some(id) = ctx(|c| c.notepad) {
                sysactions::close(tracker::hwnd_of(id));
            }
            sh.remove_simulated_bars();
            if let Some(b) = ctx(|c| c.buttons_on) {
                sh.cfg.taskbar.buttons_on = b;
            }
            sh.apply_work_areas();
            sh.taskbar.invalidate();
            st.next();
        }
        61 if st.waited(800) => {
            st.check(
                "simulated_taskbar_removed",
                sh.bars.iter().all(|b| b.monitor.is_some_and(|m| !m.simulated)),
                format!("{} other bars", sh.bars.len()),
            );
            st.goto(M8 + ACCESS);
        }
        ACCESS => {
            let raw = sh.cfg_raw.clone();
            let ltr = sh.taskbar.last_layout.as_ref().map(|l| (l.launcher, sh.taskbar.rect.width() as f32 / sh.taskbar.scale()));
            ctx(|c| {
                c.raw = Some(raw.clone());
                c.ltr_launcher = ltr;
            });
            let mut hc = raw;
            hc.accessibility.high_contrast = Follow::On;
            sh.set_config(hc);
            sh.open_quick_settings(None, Page::Main);
            st.next();
        }
        71 if st.waited(900) => {
            // The system's high contrast colors, or the built-in black theme when it is off.
            let p = wex_win::access::system().high_contrast.unwrap_or_else(wex_core::access::HcPalette::black);
            let (t, b) = (&sh.cfg.theme, &sh.cfg.taskbar);
            st.check(
                "high_contrast_uses_system_colors",
                t.high_contrast
                    && b.backdrop == Backdrop::None
                    && t.foreground == p.window_text
                    && t.menu_background == p.window
                    && b.background == p.button_face,
                format!("high contrast {}, backdrop {:?}", t.high_contrast, b.backdrop),
            );
            st.check("high_contrast_turns_animations_off", !sh.animations, "");
            st.shot(sh, "72-high-contrast");
            sh.close_flyout();
            let mut rtl = ctx(|c| c.raw.clone()).unwrap_or_default();
            rtl.accessibility.direction = Direction::Rtl;
            sh.set_config(rtl);
            st.next();
        }
        72 if st.waited(900) => {
            let l = sh.taskbar.last_layout.as_ref().map(|l| l.launcher);
            let ltr = ctx(|c| c.ltr_launcher);
            let mirrored = match (l, ltr) {
                (Some(now), Some((before, w))) => (now.x - (w - before.x - before.w)).abs() < 1.0 && now.w == before.w,
                _ => false,
            };
            st.check("rtl_mirrors_taskbar", sh.cfg.theme.rtl && mirrored, format!("launcher {l:?}, left-to-right {ltr:?}"));
            st.shot(sh, "73-right-to-left");
            let mut anim = ctx(|c| c.raw.clone()).unwrap_or_default();
            anim.accessibility.animations = Follow::On;
            sh.set_config(anim);
            ctx(|c| c.played = motion::played());
            sh.open_quick_settings(None, Page::Main);
            st.next();
        }
        73 if st.waited(700) => {
            let before = ctx(|c| c.played);
            st.check(
                "open_animation_plays",
                sh.animations && motion::played() > before && sh.flyout.is_some(),
                format!("animations {}, played {before} -> {}", sh.animations, motion::played()),
            );
            let closed = motion::closed();
            sh.close_flyout();
            // The flyout stays on screen until its exit animation has played.
            st.check(
                "close_animation_plays",
                motion::closed() > closed && !sh.retired.is_empty(),
                format!("closed {closed} -> {}, retired {}", motion::closed(), sh.retired.len()),
            );
            let mut still = ctx(|c| c.raw.clone()).unwrap_or_default();
            still.accessibility.animations = Follow::Off;
            sh.set_config(still);
            ctx(|c| c.played = motion::played());
            sh.open_quick_settings(None, Page::Main);
            st.next();
        }
        74 if st.waited(700) => {
            let before = ctx(|c| c.played);
            st.check(
                "reduced_motion_skips_animation",
                !sh.animations && motion::played() == before && sh.flyout.is_some(),
                format!("animations {}, played {before} -> {}", sh.animations, motion::played()),
            );
            sh.close_flyout();
            if let Some(raw) = ctx(|c| c.raw.take()) {
                sh.set_config(raw);
            }
            st.next();
        }
        75 if st.waited(600) => {
            st.check(
                "accessibility_settings_restored",
                !sh.cfg.theme.high_contrast
                    && !sh.cfg.theme.rtl
                    && (sh.cfg.theme.wallpaper_glass || sh.cfg.taskbar.backdrop != Backdrop::None),
                "",
            );
            st.goto(super::selftest::M10);
        }
        _ => {}
    }
}

/// The Start button's centre on screen, from the taskbar's tree.
fn tree_start_center(sh: &mut Shell) -> Option<(i32, i32)> {
    let t = sh.taskbar_a11y()?;
    t.find_by_name("Start").map(|n| center_of(n.rect))
}
