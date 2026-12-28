//! Self-test stage: tiling (M30), with three windows of a test client.
//!
//! Tiling goes on with its key (Win+Shift+E), then each piece is checked
//! with real windows: the tree's even split with its gaps and the
//! outline; the focus and a move by key; tabs, and a click on one; back
//! to splits; the column strip and Win+wheel; main and stack; the spiral;
//! a window floated and tiled again; a drag onto another window that
//! swaps the two; a border dragged; resize mode; a window sent to desktop
//! 2, followed there and brought back; Win+Shift+Q; and tiling off, which
//! puts every window back where it was.
//!
//! In shell mode the keys go through the keyboard hook as a user would
//! press them. In dev mode Explorer owns Win, so the steps call the
//! commands the keys would have sent. The mouse is real in both.

use std::cell::RefCell;
use std::collections::HashMap;

use windows::Win32::Foundation::{HWND, LPARAM, POINT, WPARAM};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    INPUT, INPUT_0, INPUT_MOUSE, MOUSEEVENTF_WHEEL, MOUSEINPUT, VIRTUAL_KEY, VK_1, VK_2, VK_E, VK_LEFT, VK_LSHIFT, VK_LWIN, VK_Q, VK_R,
    VK_RETURN, VK_RIGHT, VK_SPACE, VK_W,
};
use windows::Win32::UI::WindowsAndMessaging::{GetForegroundWindow, IsWindow, IsWindowVisible, PostMessageW, SetCursorPos, WM_CLOSE};

use wex_core::geom::PxRect;
use wex_core::tiling::{Dir, LayoutKind, TileCmd, WinId};
use wex_win::{backdrop, window};

use super::selftest::{click_at, key_event, send, SelfTest, M31 as AFTER, TILING};
use super::selftest_desk::{drag, play};
use super::shell::{Mode, Shell};
use super::sysactions::bring_to_front;
use super::tiler::SpaceKey;
use super::tracker;

const CLIENTS: usize = 3;
const STEP_MS: u64 = 900;

#[derive(Default)]
struct Ctx {
    wins: Vec<HWND>,
    /// Where each was before tiling took it.
    before: HashMap<isize, PxRect>,
    /// The window a step works on, and its frame then.
    subject: Option<HWND>,
    was: Option<PxRect>,
    other_was: Option<(HWND, PxRect)>,
    count: u32,
    shown_before: Vec<isize>,
    desk_count: usize,
    made_desk: bool,
}

thread_local! {
    static CTX: RefCell<Ctx> = RefCell::new(Ctx::default());
}

fn ctx<R>(f: impl FnOnce(&mut Ctx) -> R) -> R {
    CTX.with(|c| f(&mut c.borrow_mut()))
}

fn fg() -> HWND {
    unsafe { GetForegroundWindow() }
}

fn k(h: HWND) -> isize {
    h.0 as isize
}

fn seen(h: HWND) -> Option<PxRect> {
    backdrop::visible_bounds(h)
}

fn near(a: PxRect, b: PxRect, tol: i32) -> bool {
    (a.left - b.left).abs() <= tol && (a.top - b.top).abs() <= tol && (a.right - b.right).abs() <= tol && (a.bottom - b.bottom).abs() <= tol
}

fn overlap(a: PxRect, b: PxRect) -> bool {
    a.left < b.right - 1 && b.left < a.right - 1 && a.top < b.bottom - 1 && b.top < a.bottom - 1
}

fn hooked(sh: &Shell) -> bool {
    sh.mode == Mode::Shell && sh.hook_installed()
}

/// Win plus `keys` through the hook, or `cmd` without one.
fn press(sh: &mut Shell, keys: &[VIRTUAL_KEY], cmd: TileCmd) {
    if hooked(sh) {
        let mut v: Vec<INPUT> = std::iter::once(VK_LWIN).chain(keys.iter().copied()).map(|k| key_event(k, false)).collect();
        v.extend(std::iter::once(VK_LWIN).chain(keys.iter().copied()).rev().map(|k| key_event(k, true)));
        send(&v);
    } else {
        sh.tile_command(cmd);
    }
}

/// A plain key (resize mode takes them without Win).
fn plain(sh: &mut Shell, vk: VIRTUAL_KEY, cmd: TileCmd) {
    if hooked(sh) {
        send(&[key_event(vk, false), key_event(vk, true)]);
    } else {
        sh.tile_command(cmd);
    }
}

/// The test windows that are still there.
fn find(sh: &Shell) -> Vec<HWND> {
    tracker::enumerate(sh.own_pid).into_iter().filter(|h| tracker::class_name(*h) == "WexTestTile").collect()
}

fn space_of(sh: &Shell, h: HWND) -> Option<SpaceKey> {
    sh.tiling.homes.get(&k(h)).copied()
}

/// The tiled windows of `h`'s space that are in view, with their frames.
fn shown_of(sh: &Shell, key: SpaceKey) -> Vec<(HWND, PxRect)> {
    let Some(sp) = sh.tiling.spaces.get(&key) else { return Vec::new() };
    sp.layout
        .windows()
        .into_iter()
        .map(super::tiler::hwnd_of)
        .filter(|h| unsafe { IsWindow(Some(*h)).as_bool() && IsWindowVisible(*h).as_bool() } && !backdrop::is_cloaked(*h))
        .filter_map(|h| seen(h).map(|r| (h, r)))
        .collect()
}

fn work_of(key: SpaceKey) -> Option<(PxRect, f32)> {
    window::monitor_info(windows::Win32::Graphics::Gdi::HMONITOR(key.mon as *mut _)).map(|m| (m.work, m.dpi as f32 / 96.0))
}

/// No two tiled windows in view on the space overlap (those placed
/// behind, a background tab or a column out of view, don't count).
fn no_overlap(sh: &Shell, key: SpaceKey) -> (bool, String) {
    let behind: Vec<isize> = shown_of(sh, key).iter().map(|(h, _)| k(*h)).filter(|h| sh.tiling_behind(*h)).collect();
    let rs: Vec<(HWND, PxRect)> = shown_of(sh, key).into_iter().filter(|(h, _)| !behind.contains(&k(*h))).collect();
    for (i, a) in rs.iter().enumerate() {
        for b in &rs[i + 1..] {
            if overlap(a.1, b.1) {
                return (false, format!("{:?} overlaps {:?}", a.1, b.1));
            }
        }
    }
    (true, format!("{} windows in view", rs.len()))
}

fn mid(r: PxRect) -> (i32, i32) {
    ((r.left + r.right) / 2, (r.top + r.bottom) / 2)
}

pub fn step(sh: &mut Shell, st: &mut SelfTest) {
    let s = st.step - TILING;
    match s {
        0 => {
            ctx(|c| *c = Ctx::default());
            if sh.tiling_on() {
                sh.set_tiling_enabled(false);
            }
            for _ in 0..CLIENTS {
                st.start_client("tile");
            }
            st.next();
        }
        1 => {
            let found = find(sh);
            if found.len() >= CLIENTS && st.waited(1200) {
                let before: HashMap<isize, PxRect> = found.iter().filter_map(|h| seen(*h).map(|r| (k(*h), r))).collect();
                ctx(|c| {
                    c.wins = found[..CLIENTS].to_vec();
                    c.before = before;
                });
                press(sh, &[VK_LSHIFT, VK_E], TileCmd::Exit);
                st.next();
            } else if st.waited(20_000) {
                st.check("tiling_windows_open", false, format!("{} test windows after 20 s", found.len()));
                st.goto(AFTER);
            }
        }
        2 if st.waited(1500) => {
            let wins = ctx(|c| c.wins.clone());
            st.check("tiling_turns_on", sh.tiling_on(), "Win+Shift+E");
            let taken = wins.iter().filter(|h| space_of(sh, **h).is_some()).count();
            st.check("tiling_takes_windows", taken == CLIENTS, format!("{taken} of {CLIENTS} test windows managed"));
            let Some(key) = wins.first().and_then(|h| space_of(sh, *h)) else {
                st.goto(TILING + 40);
                return;
            };
            let (ok, why) = no_overlap(sh, key);
            st.check("tiling_no_overlap", ok, why);
            if let Some((work, scale)) = work_of(key) {
                let outer = (sh.cfg.tiling.gaps_outer * scale).round() as i32;
                let rs = shown_of(sh, key);
                let l = rs.iter().map(|r| r.1.left).min().unwrap_or(0);
                let r = rs.iter().map(|r| r.1.right).max().unwrap_or(0);
                let t = rs.iter().map(|r| r.1.top).min().unwrap_or(0);
                let b = rs.iter().map(|r| r.1.bottom).max().unwrap_or(0);
                let want = PxRect::new(work.left + outer, work.top + outer, work.right - outer, work.bottom - outer);
                st.check(
                    "tiling_fills_the_screen",
                    near(PxRect::new(l, t, r, b), want, 4),
                    format!("{l},{t} - {r},{b}; work area less gaps {want:?}"),
                );
                // Side by side: neighbours one inner gap apart.
                let inner = (sh.cfg.tiling.gaps_inner * scale).round() as i32;
                let mut xs: Vec<PxRect> = rs.iter().map(|r| r.1).collect();
                xs.sort_by_key(|r| r.left);
                let gaps: Vec<i32> = xs.windows(2).map(|p| p[1].left - p[0].right).collect();
                st.check(
                    "tiling_gaps",
                    !gaps.is_empty() && gaps.iter().all(|g| (g - inner).abs() <= 3),
                    format!("gaps {gaps:?}, configured {inner}"),
                );
            }
            let border = sh.tiling.view.border.as_ref().map(|b| b.hwnd);
            let shown = border.is_some_and(|b| unsafe { IsWindowVisible(b).as_bool() });
            let round = border
                .and_then(window_rect)
                .zip(seen(fg()))
                .is_some_and(|(b, f)| b.left < f.left && b.right > f.right && b.top < f.top && b.bottom > f.bottom);
            st.check("tiling_outline", shown && round, format!("outline shown {shown}, round the window in front {round}"));
            st.shot(sh, "m30-tiling-tree");
            // The newest window has the focus: one to its left gets it.
            let f = fg();
            ctx(|c| {
                c.subject = Some(f);
                c.was = seen(f);
            });
            press(sh, &[VK_LEFT], TileCmd::Focus(Dir::Left));
            st.next();
        }
        3 if st.waited(STEP_MS) => {
            let (was_h, was) = ctx(|c| (c.subject, c.was));
            let now = fg();
            let left = seen(now).zip(was).is_some_and(|(n, w)| n.right <= w.left);
            st.check("tiling_focus_left", Some(now) != was_h && left, format!("{:?} in front, was {:?}", seen(now), was));
            ctx(|c| {
                c.subject = Some(now);
                c.was = seen(now);
            });
            press(sh, &[VK_LSHIFT, VK_RIGHT], TileCmd::Move(Dir::Right));
            st.next();
        }
        4 if st.waited(STEP_MS) => {
            let (h, was) = ctx(|c| (c.subject.unwrap_or_default(), c.was));
            let now = seen(h);
            let moved = now.zip(was).is_some_and(|(n, w)| n.left > w.left);
            st.check("tiling_move_right", moved, format!("{now:?}, was {was:?}"));
            press(sh, &[VK_W], TileCmd::Tabbed);
            st.next();
        }
        5 if st.waited(STEP_MS) => {
            let bars: Vec<HWND> = sh.tiling.view.decos.iter().map(|d| d.ov.hwnd).collect();
            let up = bars.iter().any(|b| unsafe { IsWindowVisible(*b).as_bool() });
            st.check("tiling_tabbed", up, format!("{} title bar(s)", bars.len()));
            st.shot(sh, "m30-tiling-tabbed");
            // Click a tab that isn't in front.
            let pick = sh.tiling.view.decos.first().and_then(|d| d.deco.tabs.iter().find(|t| !t.focused).map(|t| (t.win, t.rect)));
            match pick {
                Some((w, r)) => {
                    ctx(|c| c.subject = Some(super::tiler::hwnd_of(w)));
                    click_at((r.x + r.w / 2.0) as i32, (r.y + r.h / 2.0) as i32);
                }
                None => ctx(|c| c.subject = None),
            }
            st.next();
        }
        6 if st.waited(STEP_MS) => {
            let want = ctx(|c| c.subject);
            let behind = want.is_some_and(|w| sh.tiling_behind(k(w)));
            st.check("tiling_tab_click", want.is_some() && want == Some(fg()) && !behind, format!("front {:?}, clicked {want:?}", fg()));
            press(sh, &[VK_E], TileCmd::ToggleSplit);
            st.next();
        }
        7 if st.waited(STEP_MS) => {
            let wins = ctx(|c| c.wins.clone());
            let key = wins.first().and_then(|h| space_of(sh, *h));
            let bars = sh.tiling.view.decos.len();
            let (ok, why) = key.map(|k| no_overlap(sh, k)).unwrap_or((false, "no space".into()));
            st.check("tiling_split_again", bars == 0 && ok, format!("{bars} title bars; {why}"));
            press(sh, &[VK_LSHIFT, VK_W], TileCmd::NextLayout);
            st.next();
        }
        8 if st.waited(STEP_MS) => {
            let wins = ctx(|c| c.wins.clone());
            let Some(key) = wins.first().and_then(|h| space_of(sh, *h)) else { return st.goto(TILING + 40) };
            let kind = sh.tiling.spaces.get(&key).map(|sp| sp.kind());
            let in_view: Vec<isize> =
                sh.tiling.spaces[&key].layout.windows().iter().map(|w| *w as isize).filter(|w| !sh.tiling_behind(*w)).collect();
            let all = sh.tiling.spaces[&key].layout.windows().len();
            st.check(
                "tiling_columns",
                kind == Some(LayoutKind::Columns) && (all < 3 || in_view.len() < all),
                format!("{kind:?}: {} of {all} columns in view", in_view.len()),
            );
            st.shot(sh, "m30-tiling-columns");
            ctx(|c| c.shown_before = in_view);
            // Win+wheel scrolls the strip.
            let (x, y) = work_of(key).map(|(w, _)| mid(w)).unwrap_or((400, 300));
            if hooked(sh) {
                unsafe {
                    let _ = SetCursorPos(x, y);
                }
                let wheel = INPUT {
                    r#type: INPUT_MOUSE,
                    Anonymous: INPUT_0 {
                        mi: MOUSEINPUT { dx: 0, dy: 0, mouseData: (-240i32) as _, dwFlags: MOUSEEVENTF_WHEEL, time: 0, dwExtraInfo: 0 },
                    },
                };
                send(&[key_event(VK_LWIN, false), wheel, key_event(VK_LWIN, true)]);
            } else {
                sh.tile_wheel(-240, false, POINT { x, y });
            }
            st.next();
        }
        9 if st.waited(STEP_MS) => {
            let wins = ctx(|c| c.wins.clone());
            let Some(key) = wins.first().and_then(|h| space_of(sh, *h)) else { return st.goto(TILING + 40) };
            let all = sh.tiling.spaces[&key].layout.windows().len();
            let in_view: Vec<isize> =
                sh.tiling.spaces[&key].layout.windows().iter().map(|w| *w as isize).filter(|w| !sh.tiling_behind(*w)).collect();
            let before = ctx(|c| c.shown_before.clone());
            st.check("tiling_columns_scroll", all < 3 || in_view != before, format!("in view {in_view:?}, before {before:?}"));
            // The wheel was ours: Windows must not take the Win release for
            // a tap on its own and open its Start or Search.
            if hooked(sh) {
                let fg = unsafe { windows::Win32::UI::WindowsAndMessaging::GetForegroundWindow() };
                let exe = wex_win::icons::window_exe(fg).unwrap_or_default();
                let windows_own = ["SearchHost.exe", "StartMenuExperienceHost.exe"].iter().any(|n| exe.ends_with(n));
                st.check("tiling_wheel_no_windows_start", !windows_own, format!("in front: {exe:?}"));
            }
            press(sh, &[VK_LSHIFT, VK_W], TileCmd::NextLayout);
            st.next();
        }
        10 if st.waited(STEP_MS) => {
            let wins = ctx(|c| c.wins.clone());
            let Some(key) = wins.first().and_then(|h| space_of(sh, *h)) else { return st.goto(TILING + 40) };
            let kind = sh.tiling.spaces.get(&key).map(|sp| sp.kind());
            let rs = shown_of(sh, key);
            let widest = rs.iter().map(|r| r.1.width()).max().unwrap_or(0);
            let (ok, why) = no_overlap(sh, key);
            let want = work_of(key).map(|(w, scale)| {
                let inner = sh.cfg.tiling.gaps_inner * scale;
                let outer = sh.cfg.tiling.gaps_outer * scale;
                ((w.width() as f32 - 2.0 * outer + inner) * sh.cfg.tiling.master_ratio - inner).round() as i32
            });
            st.check(
                "tiling_master",
                kind == Some(LayoutKind::Master) && ok && want.is_some_and(|w| rs.len() < 2 || (widest - w).abs() <= 6),
                format!("{kind:?}: widest {widest}, main share {want:?}; {why}"),
            );
            st.shot(sh, "m30-tiling-master");
            press(sh, &[VK_LSHIFT, VK_W], TileCmd::NextLayout);
            st.next();
        }
        11 if st.waited(STEP_MS) => {
            let wins = ctx(|c| c.wins.clone());
            let Some(key) = wins.first().and_then(|h| space_of(sh, *h)) else { return st.goto(TILING + 40) };
            let kind = sh.tiling.spaces.get(&key).map(|sp| sp.kind());
            let (ok, why) = no_overlap(sh, key);
            let rs = shown_of(sh, key);
            let tallest = rs.iter().map(|r| r.1.height()).max().unwrap_or(0);
            let full = work_of(key)
                .is_some_and(|(w, scale)| (tallest - (w.height() - 2 * (sh.cfg.tiling.gaps_outer * scale).round() as i32)).abs() <= 4);
            st.check("tiling_spiral", kind == Some(LayoutKind::Spiral) && ok && full, format!("{kind:?}: tallest {tallest}; {why}"));
            st.shot(sh, "m30-tiling-spiral");
            // Round to the tree again.
            press(sh, &[VK_LSHIFT, VK_W], TileCmd::NextLayout);
            st.next();
        }
        12 if st.waited(STEP_MS) => {
            let wins = ctx(|c| c.wins.clone());
            let key = wins.first().and_then(|h| space_of(sh, *h));
            let kind = key.and_then(|k| sh.tiling.spaces.get(&k)).map(|sp| sp.kind());
            st.check("tiling_layouts_cycle", kind == Some(LayoutKind::Tree), format!("{kind:?} after four presses"));
            let f = wins[0];
            bring_to_front(f);
            ctx(|c| c.subject = Some(f));
            st.next();
        }
        13 if st.waited(500) => {
            press(sh, &[VK_LSHIFT, VK_SPACE], TileCmd::ToggleFloating);
            st.next();
        }
        14 if st.waited(STEP_MS) => {
            let h = ctx(|c| c.subject.unwrap_or_default());
            let key = space_of(sh, h);
            let floating = key.and_then(|k| sh.tiling.spaces.get(&k)).is_some_and(|sp| sp.is_floating(k(h) as WinId));
            st.check("tiling_float", floating, "Win+Shift+Space floats the window");
            st.shot(sh, "m30-tiling-floating");
            press(sh, &[VK_LSHIFT, VK_SPACE], TileCmd::ToggleFloating);
            st.next();
        }
        15 if st.waited(STEP_MS) => {
            let wins = ctx(|c| c.wins.clone());
            let h = wins[0];
            let key = space_of(sh, h);
            let floating = key.and_then(|k| sh.tiling.spaces.get(&k)).is_some_and(|sp| sp.is_floating(k(h) as WinId));
            let (ok, why) = key.map(|k| no_overlap(sh, k)).unwrap_or((false, "no space".into()));
            st.check("tiling_float_back", !floating && ok, why);
            // Drag the first window by its caption onto the second.
            let (a, b) = (wins[0], wins[1]);
            match (seen(a), seen(b)) {
                (Some(ra), Some(rb)) => {
                    bring_to_front(a);
                    let scale = work_of(key.unwrap_or(SpaceKey { desk: 0, mon: 0 })).map(|w| w.1).unwrap_or(1.0);
                    // On the title, clear of the icon and of the caption
                    // buttons (the middle of a narrow window is Minimize).
                    let grip = (ra.left + (60.0 * scale) as i32, ra.top + (14.0 * scale) as i32);
                    ctx(|c| {
                        c.subject = Some(a);
                        c.was = Some(ra);
                        c.other_was = Some((b, rb));
                        c.count = sh.tiling.view.swaps;
                    });
                    play(drag(grip, mid(rb)));
                    st.next();
                }
                _ => {
                    st.check("tiling_drag_swaps", false, "no frames for the test windows");
                    st.goto(TILING + 17);
                }
            }
        }
        16 if st.waited(3500) => {
            let (a, was, other, n) = ctx(|c| (c.subject.unwrap_or_default(), c.was, c.other_was, c.count));
            let now = seen(a);
            let into = now.zip(other).is_some_and(|(n, (_, rb))| near(n, rb, 4));
            let back = other.and_then(|(b, _)| seen(b)).zip(was).is_some_and(|(n, ra)| near(n, ra, 4));
            st.check(
                "tiling_drag_swaps",
                sh.tiling.view.swaps > n && into && back,
                format!("{} swaps (was {n}); dragged now {now:?}, its target was {:?}", sh.tiling.view.swaps, other.map(|o| o.1)),
            );
            st.next();
        }
        17 if st.waited(400) => {
            // Drag a border that faces a neighbour.
            let wins = ctx(|c| c.wins.clone());
            let a = wins[0];
            let Some(key) = space_of(sh, a) else { return st.goto(TILING + 19) };
            let Some(ra) = seen(a) else { return st.goto(TILING + 19) };
            let right_free = shown_of(sh, key).iter().any(|(h, r)| *h != a && r.left >= ra.right && r.top < ra.bottom && r.bottom > ra.top);
            let scale = work_of(key).map(|w| w.1).unwrap_or(1.0);
            let edge = (3.0 * scale) as i32;
            let (from, to) = if right_free {
                ((ra.right + edge, (ra.top + ra.bottom) / 2), (ra.right + edge + (110.0 * scale) as i32, (ra.top + ra.bottom) / 2))
            } else {
                ((ra.left - edge, (ra.top + ra.bottom) / 2), (ra.left - edge - (110.0 * scale) as i32, (ra.top + ra.bottom) / 2))
            };
            bring_to_front(a);
            ctx(|c| {
                c.subject = Some(a);
                c.was = Some(ra);
                c.count = sh.tiling.view.drag_resizes;
            });
            play(drag(from, to));
            st.next();
        }
        18 if st.waited(3500) => {
            let (a, was, n) = ctx(|c| (c.subject.unwrap_or_default(), c.was, c.count));
            let now = seen(a);
            let grew = now.zip(was).is_some_and(|(n, w)| n.width() - w.width() > 30);
            let key = space_of(sh, a);
            let (ok, why) = key.map(|k| no_overlap(sh, k)).unwrap_or((false, "no space".into()));
            st.check(
                "tiling_border_drag",
                sh.tiling.view.drag_resizes > n && grew && ok,
                format!("{} border drags (was {n}); {now:?}, was {was:?}; {why}", sh.tiling.view.drag_resizes),
            );
            st.next();
        }
        19 if st.waited(400) => {
            let a = ctx(|c| c.wins[0]);
            bring_to_front(a);
            ctx(|c| {
                c.subject = Some(a);
                c.was = seen(a);
            });
            st.next();
        }
        20 if st.waited(400) => {
            press(sh, &[VK_R], TileCmd::ResizeMode);
            st.next();
        }
        21 if st.waited(500) => {
            let on = sh.tiling.resize || !hooked(sh);
            st.check("tiling_resize_mode_on", on, "Win+R enters resize mode");
            plain(sh, VK_RIGHT, TileCmd::Resize(Dir::Right));
            plain(sh, VK_RIGHT, TileCmd::Resize(Dir::Right));
            plain(sh, VK_RETURN, TileCmd::ResizeEnd);
            st.next();
        }
        22 if st.waited(STEP_MS) => {
            let (a, was) = ctx(|c| (c.subject.unwrap_or_default(), c.was));
            let now = seen(a);
            let changed = now.zip(was).is_some_and(|(n, w)| (n.width() - w.width()).abs() > 20);
            st.check(
                "tiling_resize_mode",
                changed && !sh.tiling.resize,
                format!("{now:?}, was {was:?}; still resizing {}", sh.tiling.resize),
            );
            // To desktop 2 with Win+Shift+2, if there are virtual desktops.
            let n = sh.vdesks().map(|v| v.count());
            match n {
                Some(n) => {
                    ctx(|c| {
                        c.desk_count = n;
                        c.made_desk = n < 2;
                    });
                    bring_to_front(a);
                    st.next();
                }
                None => {
                    st.check("tiling_workspaces", true, "skipped: no virtual desktops here");
                    st.goto(TILING + 27);
                }
            }
        }
        23 if st.waited(400) => {
            press(sh, &[VK_LSHIFT, VK_2], TileCmd::MoveToWorkspace(2));
            st.next();
        }
        24 if st.waited(1200) => {
            let a = ctx(|c| c.subject.unwrap_or_default());
            let d2 = sh.vdesks().and_then(|v| v.desktops().get(1).map(|d| d.id.to_u128()));
            let home = space_of(sh, a).map(|k| k.desk);
            st.check(
                "tiling_move_to_desktop",
                d2.is_some() && home == d2 && backdrop::is_cloaked(a),
                format!("home {home:?}, desktop 2 {d2:?}"),
            );
            press(sh, &[VK_2], TileCmd::Workspace(2));
            st.next();
        }
        25 if st.waited(1500) => {
            let a = ctx(|c| c.subject.unwrap_or_default());
            let cur = sh.vdesks().and_then(|v| v.current_index());
            let alone = space_of(sh, a).map(|key| shown_of(sh, key).len());
            let fills = space_of(sh, a).and_then(work_of).zip(seen(a)).is_some_and(|((w, scale), r)| {
                let o = (sh.cfg.tiling.gaps_outer * scale).round() as i32;
                near(r, PxRect::new(w.left + o, w.top + o, w.right - o, w.bottom - o), 4)
            });
            st.check(
                "tiling_desktop_switch",
                cur == Some(1) && (alone != Some(1) || fills),
                format!("on {cur:?}; {alone:?} window(s) there, fills {fills}"),
            );
            st.shot(sh, "m30-tiling-desktop-2");
            press(sh, &[VK_1], TileCmd::Workspace(1));
            st.next();
        }
        26 if st.waited(1500) => {
            let (a, made) = ctx(|c| (c.subject.unwrap_or_default(), c.made_desk));
            let cur = sh.vdesks().and_then(|v| v.current_index());
            // Bring it back here, and take away the desktop the test made.
            let back = sh.vdesks().and_then(|v| {
                let all = v.desktops();
                let (d1, d2) = (all.first()?.clone(), all.get(1)?.clone());
                let moved = v.move_window(a, &d1);
                if made {
                    v.remove(&d2, &d1);
                }
                Some(moved)
            });
            st.check("tiling_desktop_back", cur == Some(0) && back == Some(true), format!("on {cur:?}; moved back {back:?}"));
            st.next();
        }
        27 if st.waited(1500) => {
            let a = ctx(|c| c.wins[0]);
            let cur = sh.tiling.cur_desk;
            let home = space_of(sh, a).map(|k| k.desk);
            st.check("tiling_window_comes_back", home == Some(cur), format!("home {home:?}, this desktop {cur}"));
            bring_to_front(a);
            ctx(|c| c.subject = Some(a));
            st.next();
        }
        28 if st.waited(500) => {
            press(sh, &[VK_LSHIFT, VK_Q], TileCmd::Kill);
            st.next();
        }
        29 if st.waited(1500) => {
            let a = ctx(|c| c.subject.unwrap_or_default());
            let gone = !unsafe { IsWindow(Some(a)).as_bool() };
            let rest: Vec<HWND> = ctx(|c| c.wins[1..].to_vec());
            let key = rest.first().and_then(|h| space_of(sh, *h));
            let (ok, why) = key.map(|k| no_overlap(sh, k)).unwrap_or((false, "no space".into()));
            st.check("tiling_kill", gone && space_of(sh, a).is_none() && ok, format!("closed {gone}; {why}"));
            press(sh, &[VK_LSHIFT, VK_E], TileCmd::Exit);
            st.next();
        }
        30 if st.waited(1500) => {
            let (rest, before) = ctx(|c| (c.wins[1..].to_vec(), c.before.clone()));
            let back: Vec<bool> = rest.iter().map(|h| seen(*h).zip(before.get(&k(*h))).is_some_and(|(n, b)| near(n, *b, 4))).collect();
            let outline = sh.tiling.view.border.is_some();
            st.check("tiling_turns_off", !sh.tiling_on() && !outline, format!("on {}, outline {outline}", sh.tiling_on()));
            st.check("tiling_off_restores", back.iter().all(|b| *b), format!("back where they were: {back:?}"));
            st.goto(TILING + 40);
        }
        // Clean up, whatever happened above.
        40 => {
            if sh.tiling_on() {
                sh.set_tiling_enabled(false);
            }
            for h in find(sh) {
                unsafe {
                    let _ = PostMessageW(Some(h), WM_CLOSE, WPARAM(0), LPARAM(0));
                }
            }
            st.next();
        }
        41 if st.waited(800) => st.goto(AFTER),
        _ => {}
    }
}

fn window_rect(h: HWND) -> Option<PxRect> {
    Some(window::window_rect(h))
}
