//! Self-test stage: the island's hub (M35).
//!
//! A click on the glance opens the hub. It is walked page by page in each
//! layout (tabs, deck, rail), each page shot; the wheel turns the pages,
//! the scratch note takes typing, and leaving the hub closes it back to
//! the glance. The config is put back at the end.

use std::cell::RefCell;

use wex_core::config::Config;
use wex_core::hub::{self, Layout, Page};
use wex_core::island::{Form, Idle, Look, Placement};

use super::island_paint::Part;
use super::selftest::{SelfTest, AFTER, M35};
use super::shell::Shell;

#[derive(Default)]
struct Ctx {
    raw: Option<Config>,
    /// The page being walked.
    page: usize,
    layout: usize,
}

thread_local! {
    static CTX: RefCell<Ctx> = RefCell::new(Ctx::default());
}

fn ctx<R>(f: impl FnOnce(&mut Ctx) -> R) -> R {
    CTX.with(|c| f(&mut c.borrow_mut()))
}

const LAYOUTS: [(Layout, Look); 3] = [(Layout::Tabs, Look::Liquid), (Layout::Deck, Look::Frost), (Layout::Rail, Look::Capsules)];

fn setup(sh: &mut Shell, layout: Layout, look: Look) {
    let mut raw = ctx(|c| c.raw.clone()).unwrap_or_else(|| sh.cfg_raw.clone());
    let i = &mut raw.island;
    i.enabled = true;
    i.placement = Placement::Top;
    i.idle = Idle::Glance;
    i.look = look;
    i.hub = true;
    i.hub_layout = layout;
    i.page_shelf = true;
    i.page_clipboard = true;
    i.page_day = true;
    i.page_prayer = true;
    i.page_playing = true;
    i.page_focus = true;
    i.page_devices = true;
    i.page_note = true;
    i.page_system = true;
    // A fixed place, so the sun's path and the prayer times have something.
    i.prayer_place = "30.04, 31.24".into();
    i.prayer_banner = false;
    sh.set_config(raw);
    sh.island_morph(super::mat::now());
}

fn form(sh: &Shell) -> Option<Form> {
    sh.island_now().map(|(s, _, _)| s.form)
}

fn parts(sh: &Shell, f: impl Fn(&Part) -> bool) -> usize {
    sh.island_now().map_or(0, |(_, _, p)| p.iter().filter(|p| f(p)).count())
}

/// The hub is open on `page`, at its size.
fn on_page(sh: &Shell, layout: Layout, page: Page, n: usize) -> (bool, String) {
    let Some((shape, _, _)) = sh.island_now() else { return (false, "no island".into()) };
    let (w, h) = hub::size(layout, page, n);
    let ok = shape.form == Form::Hub && sh.hub_page() == Some(page) && (shape.w - w).abs() < 1.0 && (shape.h - h).abs() < 1.0;
    (ok, format!("{:?} {:.0}x{:.0} (want {w:.0}x{h:.0}) on {:?}", shape.form, shape.w, shape.h, sh.hub_page()))
}

pub fn step(sh: &mut Shell, st: &mut SelfTest) {
    let s = st.step - M35;
    match s {
        0 => {
            sh.close_flyout();
            sh.close_menu();
            ctx(|c| {
                c.raw = Some(sh.cfg_raw.clone());
                c.layout = 0;
            });
            // Something copied, for the clipboard page.
            let _ = wex_win::clipboard::set_text(sh.controller, "Hub self-test: copied text");
            let (layout, look) = LAYOUTS[0];
            setup(sh, layout, look);
            st.next();
        }
        // Each layout: open from the glance, then walk the pages.
        1 if st.waited(900) => {
            let (layout, _) = LAYOUTS[ctx(|c| c.layout)];
            st.check(&format!("hub_{}_glance_first", layout.key()), form(sh) == Some(Form::Glance), format!("{:?}", form(sh)));
            sh.island.hub.page = 0;
            sh.island_click(Part::Body, None);
            ctx(|c| c.page = 0);
            st.next();
        }
        2 if st.waited(900) => {
            let (layout, _) = LAYOUTS[ctx(|c| c.layout)];
            let pages = sh.hub_pages();
            let i = ctx(|c| c.page);
            let page = pages[i];
            let (ok, why) = on_page(sh, layout, page, pages.len());
            st.check(&format!("hub_{}_{}", layout.key(), page.key()), ok, why);
            if i == 0 {
                let tabs = parts(sh, |p| matches!(p, Part::HubPage(_)));
                let (want, what) = match layout {
                    Layout::Tabs => (pages.len() * 2, "tabs and dots"),
                    Layout::Deck => (pages.len(), "dots"),
                    _ => (pages.len(), "rail buttons"),
                };
                st.check(&format!("hub_{}_page_buttons", layout.key()), tabs >= want, format!("{tabs} page buttons ({what}; want {want})"));
            }
            if layout == Layout::Deck && i == 1 {
                let turns = parts(sh, |p| matches!(p, Part::HubPrev | Part::HubNext));
                st.check("hub_deck_turns_both_ways", turns >= 4, format!("{turns} prev/next targets (chevrons and peeking cards)"));
            }
            st.shot(sh, &format!("m35-hub-{}-{}", layout.key(), page.key()));
            if i + 1 < pages.len() {
                ctx(|c| c.page += 1);
                sh.hub_go(i + 1);
                st.goto(M35 + 2);
            } else {
                st.next();
            }
        }
        3 => {
            // The wheel: back one page.
            let n = sh.hub_pages().len();
            sh.hub_step(-1);
            let ok = sh.island.hub.page + 2 == n;
            st.check(&format!("hub_{}_wheel_turns", LAYOUTS[ctx(|c| c.layout)].0.key()), ok, format!("page {} of {n}", sh.island.hub.page));
            sh.hub_close();
            st.next();
        }
        4 if st.waited(900) => {
            let l = ctx(|c| c.layout);
            st.check(&format!("hub_{}_closes_to_glance", LAYOUTS[l].0.key()), form(sh) == Some(Form::Glance), format!("{:?}", form(sh)));
            if l + 1 < LAYOUTS.len() {
                ctx(|c| c.layout += 1);
                let (layout, look) = LAYOUTS[l + 1];
                setup(sh, layout, look);
                st.goto(M35 + 1);
            } else {
                st.next();
            }
        }
        // The scratch note takes typing and keeps it.
        5 => {
            let pages = sh.hub_pages();
            let Some(i) = pages.iter().position(|p| *p == Page::Note) else {
                st.check("hub_note_types", false, "no note page");
                st.goto(M35 + 7);
                return;
            };
            sh.island.hub.page = i;
            sh.hub_open();
            st.next();
        }
        6 if st.waited(900) => {
            let before = sh.hub_note_text();
            sh.hub_click(Part::NoteEdit, None);
            for u in " hub".encode_utf16() {
                if let Some(w) = sh.island.win.as_ref().map(|w| w.hwnd) {
                    sh.hub_char(w, u);
                }
            }
            let after = sh.hub_note_text();
            let saved = std::fs::read_to_string(super::hubwin::note_path()).unwrap_or_default();
            st.check(
                "hub_note_types",
                sh.island.hub.typing && after.ends_with(" hub") && saved == after,
                format!(
                    "typing {}, {} -> {} chars, saved {}",
                    sh.island.hub.typing,
                    before.chars().count(),
                    after.chars().count(),
                    saved.chars().count()
                ),
            );
            st.shot(sh, "m35-hub-note-typing");
            sh.hub_set_note(&before);
            sh.hub_close();
            st.next();
        }
        7 if st.waited(900) => {
            st.check("hub_closes_after_typing", form(sh) == Some(Form::Glance) && !sh.island.hub.typing, format!("{:?}", form(sh)));
            if let Some(raw) = ctx(|c| c.raw.take()) {
                sh.set_config(raw);
            }
            sh.island_sync();
            sh.island_morph(super::mat::now());
            st.next();
        }
        8 if st.waited(800) => st.goto(AFTER),
        _ => {}
    }
}
