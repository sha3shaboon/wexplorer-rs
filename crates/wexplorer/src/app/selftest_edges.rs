//! Self-test stage: the taskbar on each edge (M13b). The taskbar goes to
//! the left (islands), the right (bar) and the top (dock); each time the
//! test checks where it is, that it stacks its parts down a side, that the
//! work area leaves it out (shell mode), and that Start, quick settings,
//! the notification center and a taskbar menu open beside it. Then a
//! stand-in second monitor gets its own edge from `[taskbar.edges]`, and
//! Settings' Taskbar page shows the edges card and writes a monitor's edge.

use std::cell::RefCell;

use wex_core::config::{Config, Edge, TaskbarStyle};
use wex_core::geom::PxRect;
use wex_core::settings::PageId;
use wex_win::window;

use super::flyout::Page;
use super::selftest::{SelfTest, EDGES};
use super::shell::{Mode, Shell};

/// The step after every stage (stopping stand-ins, idle CPU, the report).
const AFTER: u32 = 35;

#[derive(Default)]
struct Ctx {
    raw: Option<Config>,
    /// The edge under test now.
    edge: Option<Edge>,
    settings: Option<windows::Win32::Foundation::HWND>,
}

thread_local! {
    static CTX: RefCell<Ctx> = RefCell::new(Ctx::default());
}

fn ctx<R>(f: impl FnOnce(&mut Ctx) -> R) -> R {
    CTX.with(|c| f(&mut c.borrow_mut()))
}

/// The edges in turn, each with a style.
const CASES: [(Edge, TaskbarStyle, &str); 3] =
    [(Edge::Left, TaskbarStyle::Islands, "left"), (Edge::Right, TaskbarStyle::Bar, "right"), (Edge::Top, TaskbarStyle::Dock, "top")];

fn put_taskbar(sh: &mut Shell, edge: Edge, style: TaskbarStyle) {
    let mut raw = sh.cfg_raw.clone();
    raw.taskbar.position = edge;
    raw.taskbar.style = style;
    sh.set_config(raw);
    sh.position_taskbar();
    ctx(|c| c.edge = Some(edge));
}

/// `r` lies beside the taskbar on its edge, on the desktop's side.
fn beside(edge: Edge, bar: PxRect, r: PxRect) -> bool {
    match edge {
        Edge::Bottom => r.bottom <= bar.top + 1,
        Edge::Top => r.top >= bar.bottom - 1,
        Edge::Left => r.left >= bar.right - 1,
        Edge::Right => r.right <= bar.left + 1,
    }
}

pub fn step(sh: &mut Shell, st: &mut SelfTest) {
    let s = st.step - EDGES;
    match s {
        0 if st.waited(800) => {
            ctx(|c| *c = Ctx { raw: Some(sh.cfg_raw.clone()), ..Default::default() });
            sh.close_flyout();
            sh.close_center();
            sh.hide_start();
            st.goto(EDGES + 10);
        }
        // Each case: 10 + 10 * k: move the taskbar; +1 check it, open Start;
        // +2 check Start, open quick settings; +3 check, open the center;
        // +4 check, open the taskbar menu; +5 check, next case.
        n if (10..40).contains(&n) => {
            let k = (n / 10 - 1) as usize;
            let (edge, style, name) = CASES[k];
            let base = EDGES + 10 * (k as u32 + 1);
            match n % 10 {
                0 => {
                    put_taskbar(sh, edge, style);
                    st.next();
                }
                1 if st.waited(1500) => {
                    let tb = &sh.taskbar;
                    let (r, band) = (tb.rect, tb.band);
                    let Some(mon) = window::primary_monitor() else {
                        st.check(&format!("taskbar_{name}"), false, "no monitor");
                        st.goto(base + 5);
                        return;
                    };
                    let b = mon.bounds;
                    let on_edge = match edge {
                        Edge::Left => band.left == b.left && r.left >= b.left && r.right <= b.left + b.width() / 4,
                        Edge::Right => band.right == b.right && r.right <= b.right && r.left >= b.right - b.width() / 4,
                        Edge::Top => band.top == b.top && r.top >= b.top && r.bottom <= b.top + b.height() / 4,
                        Edge::Bottom => band.bottom == b.bottom,
                    };
                    let upright = if edge.vertical() { r.height() > r.width() } else { r.width() > r.height() };
                    st.check(
                        &format!("taskbar_on_{name}_edge"),
                        on_edge && upright && sh.taskbar.edge == edge,
                        format!("window {r:?}, band {band:?} on {b:?}"),
                    );
                    let l = sh.taskbar.last_layout.clone().unwrap_or_default();
                    let stacked = if edge.vertical() {
                        l.launcher.y < l.clock.y
                            && l.buttons.windows(2).all(|p| p[1].y > p[0].y && (p[1].x - p[0].x).abs() < 0.5)
                            && l.launcher.w <= r.width() as f32
                    } else {
                        l.launcher.x < l.clock.x || sh.cfg.theme.rtl
                    };
                    st.check(
                        &format!("taskbar_{name}_layout"),
                        stacked,
                        format!("Start {:?}, clock {:?}, {} buttons {:?}", l.launcher, l.clock, l.buttons.len(), l.buttons.first()),
                    );
                    if style == TaskbarStyle::Islands {
                        let m = (sh.cfg.taskbar.dock_margin * sh.taskbar.scale()).round();
                        let off = l.islands.iter().all(|i| (i.x - sh.cfg.taskbar.dock_margin).abs() < 1.5);
                        st.check(
                            "taskbar_left_islands_float",
                            l.islands.len() >= 2 && off,
                            format!(
                                "{} islands {:?}, margin {m} px",
                                l.islands.len(),
                                l.islands.iter().map(|i| (i.x, i.y)).collect::<Vec<_>>()
                            ),
                        );
                    }
                    if sh.mode == Mode::Shell {
                        let work = super::shellreg::work_area();
                        let ok = match edge {
                            Edge::Left => work.left == band.right,
                            Edge::Right => work.right == band.left,
                            Edge::Top => work.top == band.bottom,
                            Edge::Bottom => work.bottom == band.top,
                        };
                        st.check(&format!("work_area_beside_{name}_taskbar"), ok, format!("work {work:?}, band {band:?}"));
                    }
                    st.shot(sh, &format!("80-taskbar-{name}"));
                    sh.show_start(false);
                    st.next();
                }
                2 if st.waited(900) => {
                    let start = sh.start.as_ref().filter(|s| s.visible).map(|s| window::window_rect(s.hwnd));
                    let bar = sh.taskbar.rect;
                    st.check(
                        &format!("start_beside_{name}_taskbar"),
                        start.is_some_and(|r| beside(edge, bar, r)),
                        format!("Start {start:?}, taskbar {bar:?}"),
                    );
                    if k == 0 {
                        st.shot(sh, "81-start-left");
                    }
                    sh.hide_start();
                    sh.open_quick_settings(None, Page::Main);
                    st.next();
                }
                3 if st.waited(900) => {
                    let fly = sh.flyout.as_ref().map(|f| window::window_rect(f.hwnd));
                    let bar = sh.taskbar.rect;
                    st.check(
                        &format!("quick_settings_beside_{name}_taskbar"),
                        fly.is_some_and(|r| beside(edge, bar, r) && r.height() > 50),
                        format!("flyout {fly:?}, taskbar {bar:?}"),
                    );
                    if k == 0 {
                        st.shot(sh, "82-quick-left");
                    }
                    sh.close_flyout();
                    sh.open_center();
                    st.next();
                }
                4 if st.waited(900) => {
                    let center = sh.quick.center.as_ref().map(|c| window::window_rect(c.hwnd));
                    let bar = sh.taskbar.rect;
                    st.check(
                        &format!("center_beside_{name}_taskbar"),
                        center.is_some_and(|r| beside(edge, bar, r)),
                        format!("center {center:?}, taskbar {bar:?}"),
                    );
                    sh.close_center();
                    let r = sh.taskbar.rect;
                    let at = ((r.left + r.right) / 2, (r.top + r.bottom) / 2);
                    sh.open_taskbar_menu(at);
                    st.next();
                }
                5 if st.waited(700) => {
                    if let Some(menu) = sh.menu.as_ref().map(|m| window::window_rect(m.hwnd)) {
                        let bar = sh.taskbar.rect;
                        st.check(
                            &format!("menu_beside_{name}_taskbar"),
                            beside(edge, bar, menu),
                            format!("menu {menu:?}, taskbar {bar:?}"),
                        );
                    } else {
                        st.check(&format!("menu_beside_{name}_taskbar"), false, "no menu opened");
                    }
                    sh.close_menu();
                    st.goto(if k + 1 < CASES.len() { base + 10 } else { EDGES + 50 });
                }
                _ => {}
            }
        }
        // Another monitor's own edge.
        50 => {
            put_taskbar(sh, Edge::Bottom, TaskbarStyle::Islands);
            let mut raw = sh.cfg_raw.clone();
            raw.taskbar.edges.insert("SIMULATED".into(), "left".into());
            sh.set_config(raw);
            let Some(mon) = window::primary_monitor() else {
                st.goto(EDGES + 60);
                return;
            };
            let b = mon.bounds;
            sh.add_simulated_bar(PxRect::new(b.left, b.top, b.right, b.top + b.height() / 2));
            st.next();
        }
        51 if st.waited(1200) => {
            let sim =
                sh.bars.iter().find(|b| b.monitor.is_some_and(|m| m.simulated)).map(|b| (b.rect, b.edge, b.monitor.map(|m| m.bounds)));
            let main = (sh.taskbar.rect, sh.taskbar.edge);
            st.check(
                "other_monitor_own_edge",
                sim.is_some_and(|(r, e, bounds)| {
                    e == Edge::Left && r.height() > r.width() && bounds.is_some_and(|bb| r.left == bb.left && r.bottom <= bb.bottom)
                }) && main.1 == Edge::Bottom,
                format!("stand-in bar {sim:?}, main {main:?}"),
            );
            st.shot(sh, "83-taskbar-per-monitor");
            sh.remove_simulated_bars();
            st.goto(EDGES + 60);
        }
        // Settings: the edges card.
        60 => {
            if let Some(raw) = ctx(|c| c.raw.clone()) {
                sh.set_config(raw);
                sh.position_taskbar();
            }
            let h = sh.open_settings(Some(PageId::Taskbar));
            ctx(|c| c.settings = h);
            st.next();
        }
        61 if st.waited(1200) => {
            let h = ctx(|c| c.settings);
            let card = h.and_then(|h| sh.settings.iter().find(|w| w.hwnd == h)).map(|w| (w.edges_card, w.monitors.clone()));
            st.check(
                "settings_edges_card",
                card.as_ref().is_some_and(|(r, m)| r.h > 0.0 && m.iter().any(|x| x.primary)),
                format!("{:?}", card.as_ref().map(|(r, m)| (r, m.iter().map(|x| x.label.clone()).collect::<Vec<_>>()))),
            );
            if let Some(h) = h {
                if let Some(sw) = sh.sw(h) {
                    let to = sw.edges_card.y - 40.0;
                    sw.scroll = to.max(0.0);
                    sw.clamp_scroll();
                }
                super::shell::invalidate(h);
            }
            let wrote = sh.set_monitor_edge("DISPLAY9", 4);
            st.check(
                "settings_writes_monitor_edge",
                wrote && sh.cfg.taskbar.edges.get("DISPLAY9").map(String::as_str) == Some("right"),
                format!("{:?}", sh.cfg.taskbar.edges),
            );
            st.next();
        }
        62 if st.waited(800) => {
            st.shot(sh, "84-settings-edges");
            sh.set_monitor_edge("DISPLAY9", 0);
            if let Some(h) = ctx(|c| c.settings.take()) {
                unsafe {
                    use windows::Win32::Foundation::{LPARAM, WPARAM};
                    use windows::Win32::UI::WindowsAndMessaging::{PostMessageW, WM_CLOSE};
                    let _ = PostMessageW(Some(h), WM_CLOSE, WPARAM(0), LPARAM(0));
                }
            }
            if let Some(raw) = ctx(|c| c.raw.take()) {
                sh.set_config(raw);
                sh.position_taskbar();
            }
            st.next();
        }
        63 if st.waited(800) => {
            let back = sh.taskbar.edge == sh.cfg.taskbar.position;
            st.check("taskbar_back_on_its_edge", back, format!("{:?}", sh.taskbar.edge));
            st.goto(AFTER);
        }
        _ => {}
    }
}
