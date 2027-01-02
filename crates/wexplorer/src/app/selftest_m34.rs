//! Self-test stage: Start's styles and the island's looks (M34).
//!
//! Start opens in Mosaic (live tiles and pin groups), Spotlight and Deck,
//! each quickly; a search there groups its results, previews the chosen
//! one with its actions, and Tab moves between the filters. The island
//! rests as the glance, opens into a card and closes again, in Liquid and
//! Frost; in Live, two activities sit side by side as Capsules. The
//! config is put back at the end.

use std::cell::RefCell;

use windows::Win32::UI::Input::KeyboardAndMouse::VK_TAB;

use wex_core::config::{Config, StartStyle};
use wex_core::island::{Form, Idle, Look, Placement};
use wex_core::startstyle::Filter;

use super::island_paint::Part;
use super::selftest::{key, SelfTest, M34, M35};
use super::shell::Shell;
use super::startmenu::{Row, Target, View};

#[derive(Default)]
struct Ctx {
    raw: Option<Config>,
}

thread_local! {
    static CTX: RefCell<Ctx> = RefCell::new(Ctx::default());
}

fn ctx<R>(f: impl FnOnce(&mut Ctx) -> R) -> R {
    CTX.with(|c| f(&mut c.borrow_mut()))
}

/// Start in `style`, opened afresh.
fn open_start(sh: &mut Shell, style: StartStyle) {
    sh.hide_start();
    let mut raw = ctx(|c| c.raw.clone()).unwrap_or_else(|| sh.cfg_raw.clone());
    raw.start.style = style;
    raw.start.live_tiles = true;
    raw.start.suggestions = true;
    sh.set_config(raw);
    sh.show_start(false);
}

fn island(sh: &mut Shell, idle: Idle, look: Look) {
    let mut raw = sh.cfg_raw.clone();
    raw.island.enabled = true;
    raw.island.placement = Placement::Top;
    raw.island.idle = idle;
    raw.island.look = look;
    // The card (the hub, when on, takes the click; M35 tests it).
    raw.island.hub = false;
    sh.set_config(raw);
    sh.island_morph(super::mat::now());
}

fn form(sh: &Shell) -> Option<Form> {
    sh.island_now().map(|(s, _, _)| s.form)
}

/// The style open and how long it took (show and first paint).
fn opened(sh: &Shell, style: StartStyle) -> (bool, f64) {
    let s = sh.start.as_ref();
    let ok = sh.start_visible() && s.is_some_and(|s| s.layout.style == style && s.view == View::Home);
    (ok, s.map_or(-1.0, |s| s.last_open_ms))
}

pub fn step(sh: &mut Shell, st: &mut SelfTest) {
    let s = st.step - M34;
    match s {
        0 => {
            sh.close_flyout();
            sh.close_menu();
            ctx(|c| c.raw = Some(sh.cfg_raw.clone()));
            open_start(sh, StartStyle::Mosaic);
            st.next();
        }
        1 if st.waited(900) => {
            let (ok, ms) = opened(sh, StartStyle::Mosaic);
            let (pins, live) = sh.start.as_ref().map_or((0, 0), |s| (s.pins_shown(), s.live_tiles_shown()));
            st.check("start_mosaic", ok && pins >= 3 && live >= 2, format!("{pins} pins, {live} live tiles"));
            st.check("start_mosaic_opens_fast", ok && ms < 100.0, format!("{ms:.1} ms (show + first paint)"));
            let tile = sh.start_target_rect(Target::Tile(0));
            st.check("start_mosaic_tiles_on_screen", tile.is_some(), format!("first tile {tile:?}"));
            st.shot(sh, "m34-start-mosaic");
            if let Some(s) = sh.start.as_mut() {
                s.textbox.edit.set_text("note");
            }
            sh.start_search();
            st.next();
        }
        2 if st.waited(800) => {
            let (view, headers, items) = sh.start.as_ref().map_or((None, 0, 0), |s| {
                let h = s.rows.iter().filter(|r| matches!(r, Row::Header(_))).count();
                (Some(s.view), h, s.rows.len() - h)
            });
            st.check(
                "start_styled_search_groups_results",
                view == Some(View::Search) && headers >= 1 && items >= 1,
                format!("{headers} headings, {items} results"),
            );
            let action = sh.start_target_rect(Target::Action(0));
            st.check("start_search_preview_has_actions", action.is_some(), format!("first action {action:?}"));
            st.shot(sh, "m34-start-search");
            key(VK_TAB);
            st.next();
        }
        3 if st.waited(500) => {
            let filter = sh.start.as_ref().map(|s| s.search_filter());
            st.check("start_tab_moves_filter", filter.is_some_and(|f| f != Filter::All), format!("{filter:?}"));
            open_start(sh, StartStyle::Spotlight);
            st.next();
        }
        4 if st.waited(900) => {
            let (ok, ms) = opened(sh, StartStyle::Spotlight);
            let tabs = sh.start.as_ref().map_or(0.0, |s| s.layout.tabs.w);
            st.check("start_spotlight", ok && tabs > 0.0, format!("tabs {tabs:.0} DIPs wide"));
            st.check("start_spotlight_opens_fast", ok && ms < 100.0, format!("{ms:.1} ms"));
            st.shot(sh, "m34-start-spotlight");
            open_start(sh, StartStyle::Deck);
            st.next();
        }
        5 if st.waited(900) => {
            let (ok, ms) = opened(sh, StartStyle::Deck);
            let now = sh.start.as_ref().map_or(0.0, |s| s.layout.now.w);
            st.check("start_deck", ok && now > 0.0, format!("Now pane {now:.0} DIPs wide"));
            st.check("start_deck_opens_fast", ok && ms < 100.0, format!("{ms:.1} ms"));
            st.shot(sh, "m34-start-deck");
            sh.hide_start();
            if let Some(raw) = ctx(|c| c.raw.clone()) {
                sh.set_config(raw);
            }
            island(sh, Idle::Glance, Look::Liquid);
            st.next();
        }
        6 if st.waited(900) => {
            let f = form(sh);
            st.check("island_rests_as_glance", f == Some(Form::Glance), format!("{f:?}"));
            st.shot(sh, "m34-island-glance-liquid");
            sh.island_click(Part::Body, None);
            st.next();
        }
        7 if st.waited(900) => {
            let f = form(sh);
            st.check("island_glance_opens_card", f == Some(Form::Card), format!("{f:?}"));
            st.shot(sh, "m34-island-card");
            sh.island_click(Part::Body, None);
            st.next();
        }
        8 if st.waited(800) => {
            let f = form(sh);
            st.check("island_card_closes", f == Some(Form::Glance), format!("{f:?}"));
            island(sh, Idle::Glance, Look::Frost);
            st.next();
        }
        9 if st.waited(800) => {
            let f = form(sh);
            st.check("island_frost_glance", f == Some(Form::Glance) && sh.cfg.island.look == Look::Frost, format!("{f:?}"));
            st.shot(sh, "m34-island-glance-frost");
            island(sh, Idle::Live, Look::Capsules);
            sh.island_start_timer(5 * 60, "Tea");
            let ms = super::island::now_ms();
            sh.island.clocks.stopwatch.toggle(ms);
            sh.island_sync();
            sh.island_morph(super::mat::now());
            st.next();
        }
        10 if st.waited(1200) => {
            let shape = sh.island_now().map(|(s, _, _)| s);
            let n = shape.map_or(0, |s| s.kinds().count());
            st.check(
                "island_live_strip",
                shape.is_some_and(|s| s.form == Form::Strip) && n >= 2,
                format!("{:?} with {n} activities", shape.map(|s| s.form)),
            );
            st.shot(sh, "m34-island-strip-capsules");
            sh.island.clocks.timers.clear();
            sh.island.clocks.stopwatch.reset();
            sh.island_save_clocks();
            if let Some(raw) = ctx(|c| c.raw.take()) {
                sh.set_config(raw);
            }
            sh.island_sync();
            sh.island_morph(super::mat::now());
            st.next();
        }
        11 if st.waited(800) => st.goto(M35),
        _ => {}
    }
}
