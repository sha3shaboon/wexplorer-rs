//! Self-test stage: the island's hub (M35).
//!
//! A click on the glance opens the hub. It is walked page by page in each
//! layout (tabs, deck, rail), each page shot; the wheel turns the pages,
//! the scratch note takes typing, and leaving the hub closes it back to
//! the glance. The config is put back at the end.

use std::cell::RefCell;

use wex_core::config::Config;
use wex_core::hub::{self, Dragged, DropLayout, Layout, Page, Target};
use wex_core::i18n::tr_fmt;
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
            // Drops: files made for it, the targets as four drops.
            let dir = drop_dir();
            let _ = std::fs::remove_dir_all(&dir);
            let made = std::fs::create_dir_all(dir.join("dest")).is_ok()
                && std::fs::write(dir.join("notes.txt"), "island drop self-test").is_ok()
                && std::fs::write(dir.join("photo.bmp"), bmp(8, 6)).is_ok();
            st.check("drop_files_made", made, dir.display().to_string());
            drop_layout(sh, DropLayout::Drops);
            sh.hub_drag_enter(Dragged { files: true, pictures: true }, 2);
            st.next();
        }
        8 if st.waited(900) => {
            let targets = sh.island.drop.targets.clone();
            st.check(
                "drop_targets_show",
                form(sh) == Some(Form::Drop) && targets == [Target::Keep, Target::Share, Target::PathMove, Target::Tools],
                format!("{:?} with {targets:?}", form(sh)),
            );
            st.shot(sh, "m35-drop-drops");
            // Resting on Path · Move opens it.
            let on = sh.hub_drop_point(2).and_then(|p| sh.hub_drag_over(p));
            st.check("drop_hover_finds_target", on == Some(Target::PathMove), format!("{on:?}"));
            st.next();
        }
        9 if st.waited(hub::SPRING_MS as u64 + 400) => {
            let t = sh.island.drop.targets.clone();
            st.check("drop_group_springs_open", t.first() == Some(&Target::Back) && t.contains(&Target::CopyPath), format!("{t:?}"));
            st.shot(sh, "m35-drop-group");
            let i = t.iter().position(|x| *x == Target::CopyPath).unwrap_or(0);
            let on = sh.hub_drop_point(i).and_then(|p| sh.hub_drag_over(p));
            sh.hub_drop(on, files());
            st.next();
        }
        10 if st.waited(600) => {
            let clip = wex_win::clipboard::get_text(sh.controller).unwrap_or_default();
            let want = drop_dir().join("notes.txt").display().to_string();
            st.check("drop_copies_path", clip.contains(&want), clip.chars().take(200).collect::<String>());
            // The targets are gone, and the island says what was done.
            let banner = match &sh.island.osd {
                Some(super::osd::OsdKind::Note(_, t)) => t.clone(),
                _ => String::new(),
            };
            st.check(
                "drop_closes_to_banner",
                form(sh) != Some(Form::Drop) && banner == tr_fmt("{n} paths copied", &[("n", &2)]),
                format!("{:?}, banner {banner:?}", form(sh)),
            );
            sh.hub_run(Target::Zip, files());
            sh.hub_run(Target::Convert, files());
            sh.hub_run(Target::Resize, files());
            ctx(|c| c.page = sh.shelf_count());
            sh.hub_run(Target::Keep, super::shelfwin::Dropped { text: Some("Island drop self-test".into()), ..Default::default() });
            st.next();
        }
        11 if st.waited(3000) => {
            let dir = drop_dir();
            let zip = dir.join("drop-self-test.zip");
            let zipped = zip.exists() || dir.join("notes.zip").exists();
            st.check(
                "drop_zips",
                zipped,
                std::fs::read_dir(&dir)
                    .map(|d| d.flatten().map(|e| e.file_name().to_string_lossy().into_owned()).collect::<Vec<_>>().join(", "))
                    .unwrap_or_default(),
            );
            st.check("drop_converts_picture", dir.join("photo.png").exists(), "photo.png".to_string());
            st.check("drop_halves_picture", dir.join("photo (50%).bmp").exists(), "photo (50%).bmp".to_string());
            let before = ctx(|c| c.page);
            let n = sh.shelf_count();
            st.check("drop_keeps_on_shelf", n == before + 1, format!("{before} -> {n}"));
            if n > before {
                if let Some(id) = sh.shelf_items().items.last().map(|i| i.id) {
                    sh.shelf_remove(&[id]);
                }
            }
            let key = dir.join("notes.txt").display().to_string();
            sh.hub_move(vec![key], dir.join("dest").display().to_string());
            st.next();
        }
        12 if st.waited(2500) => {
            let dir = drop_dir();
            st.check(
                "drop_moves_to_folder",
                dir.join("dest").join("notes.txt").exists() && !dir.join("notes.txt").exists(),
                "notes.txt into dest".to_string(),
            );
            st.check("drop_share_sheet_reachable", sh.hub_share_ready(), String::new());
            drop_layout(sh, DropLayout::Halves);
            sh.hub_drag_enter(Dragged { files: true, pictures: true }, 2);
            st.next();
        }
        13 if st.waited(900) => {
            let n = sh.island.drop.targets.len();
            st.check("drop_halves", form(sh) == Some(Form::Drop) && n == 7, format!("{:?} with {n} targets", form(sh)));
            st.shot(sh, "m35-drop-halves");
            sh.hub_drop_close();
            drop_layout(sh, DropLayout::Fan);
            sh.hub_drag_enter(Dragged { files: true, pictures: false }, 1);
            st.next();
        }
        14 if st.waited(900) => {
            let n = sh.island.drop.targets.len();
            // The fan reaches: a little off a capsule still finds it.
            let near = sh.hub_drop_point(0).map(|p| windows::Win32::Foundation::POINT { x: p.x, y: p.y + 30 });
            let on = near.and_then(|p| sh.hub_drag_over(p));
            st.check(
                "drop_fan",
                form(sh) == Some(Form::Drop) && n == 5 && on.is_some(),
                format!("{:?} with {n} targets; near the first: {on:?}", form(sh)),
            );
            st.shot(sh, "m35-drop-fan");
            sh.hub_drop_close();
            let _ = std::fs::remove_dir_all(drop_dir());
            if let Some(raw) = ctx(|c| c.raw.take()) {
                sh.set_config(raw);
            }
            sh.island_sync();
            sh.island_morph(super::mat::now());
            st.next();
        }
        15 if st.waited(800) => st.goto(AFTER),
        _ => {}
    }
}

/// Where the drop self-test's files go.
fn drop_dir() -> std::path::PathBuf {
    std::env::temp_dir().join("drop-self-test")
}

/// The test's two files, as a drop brings them.
fn files() -> super::shelfwin::Dropped {
    let d = drop_dir();
    let paths = ["notes.txt", "photo.bmp"].iter().map(|n| (d.join(n).display().to_string(), false)).collect();
    super::shelfwin::Dropped { paths, ..Default::default() }
}

fn drop_layout(sh: &mut Shell, l: DropLayout) {
    let mut raw = sh.cfg_raw.clone();
    raw.island.drops = true;
    raw.island.drop_layout = l;
    sh.set_config(raw);
}

/// A small 24-bit picture (a gradient), as a .bmp file.
fn bmp(w: u32, h: u32) -> Vec<u8> {
    let row = (w * 3).div_ceil(4) * 4;
    let size = 54 + row * h;
    let mut b = Vec::with_capacity(size as usize);
    b.extend_from_slice(b"BM");
    b.extend_from_slice(&size.to_le_bytes());
    b.extend_from_slice(&[0; 4]);
    b.extend_from_slice(&54u32.to_le_bytes());
    b.extend_from_slice(&40u32.to_le_bytes());
    b.extend_from_slice(&(w as i32).to_le_bytes());
    b.extend_from_slice(&(h as i32).to_le_bytes());
    b.extend_from_slice(&1u16.to_le_bytes());
    b.extend_from_slice(&24u16.to_le_bytes());
    b.extend_from_slice(&[0; 24]);
    for y in 0..h {
        for x in 0..w {
            b.extend_from_slice(&[(x * 255 / w) as u8, (y * 255 / h) as u8, 160]);
        }
        b.resize(b.len() + (row - w * 3) as usize, 0);
    }
    b
}
