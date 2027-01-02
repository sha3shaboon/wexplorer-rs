//! The island's hub (M35): a click on the glance opens the island into
//! pages (the shelf, the clipboard, the day's arc, prayer times, what
//! plays, focus, devices, a note, the system), and files dragged to the
//! island split it into drop targets (keep, share, copy the path or move,
//! zip and convert). This is the model: which pages, how each layout is
//! laid out, and where each target sits. Painting and the actions are
//! the app's.
//!
//! Sizes are DIPs; rects are in the island window's space.

use serde::{Deserialize, Serialize};

use crate::i18n::tr;
use crate::island::{Anchor, Look};
use crate::{symbols, Point, Rect};

/// How the pages are arranged.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Layout {
    /// Follows the island's look: Liquid a tab row, Frost a deck, Capsules a rail.
    #[default]
    Auto,
    /// A row of page icons along the top; the open one carries its name.
    Tabs,
    /// One card in front, its neighbours peeking at the sides, with a header.
    Deck,
    /// A rail of round page buttons beside the page, a capsule of its own.
    Rail,
}

impl Layout {
    pub const ALL: [Layout; 4] = [Layout::Auto, Layout::Tabs, Layout::Deck, Layout::Rail];

    pub fn key(self) -> &'static str {
        match self {
            Layout::Auto => "auto",
            Layout::Tabs => "tabs",
            Layout::Deck => "deck",
            Layout::Rail => "rail",
        }
    }

    /// Auto becomes the layout that goes with `look`.
    pub fn resolve(self, look: Look) -> Layout {
        match (self, look) {
            (Layout::Auto, Look::Liquid) => Layout::Tabs,
            (Layout::Auto, Look::Frost) => Layout::Deck,
            (Layout::Auto, Look::Capsules) => Layout::Rail,
            (l, _) => l,
        }
    }
}

/// How the drop targets are arranged while files are dragged over.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum DropLayout {
    /// Follows the pages' layout: Tabs four drops, Deck halves, Rail a fan.
    #[default]
    Auto,
    /// The island splits into four drops; Path and Tools open their own.
    Drops,
    /// Keep and Share as two big halves, the rest in a row below.
    Halves,
    /// Capsules fanned out in an arc away from the island.
    Fan,
}

impl DropLayout {
    pub fn resolve(self, pages: Layout) -> DropLayout {
        match (self, pages) {
            (DropLayout::Auto, Layout::Deck) => DropLayout::Halves,
            (DropLayout::Auto, Layout::Rail) => DropLayout::Fan,
            (DropLayout::Auto, _) => DropLayout::Drops,
            (d, _) => d,
        }
    }
}

/// A page of the hub.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Page {
    /// Files and snippets kept on the drop shelf.
    Shelf,
    /// Windows' clipboard history.
    Clipboard,
    /// The sun's arc, sunset, the weather and the next event.
    Day,
    /// Today's prayer times and the next one.
    Prayer,
    /// What plays, with its controls.
    Playing,
    /// Focus, timers and the stopwatch.
    Focus,
    /// Bluetooth devices and their batteries, and this PC's.
    Devices,
    /// A scratch note.
    Note,
    /// Processor, memory and network.
    System,
}

impl Page {
    pub const ALL: [Page; 9] =
        [Page::Shelf, Page::Clipboard, Page::Day, Page::Prayer, Page::Playing, Page::Focus, Page::Devices, Page::Note, Page::System];

    pub fn key(self) -> &'static str {
        match self {
            Page::Shelf => "shelf",
            Page::Clipboard => "clipboard",
            Page::Day => "day",
            Page::Prayer => "prayer",
            Page::Playing => "playing",
            Page::Focus => "focus",
            Page::Devices => "devices",
            Page::Note => "note",
            Page::System => "system",
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Page::Shelf => tr("Shelf"),
            Page::Clipboard => tr("Clipboard"),
            Page::Day => tr("Day"),
            Page::Prayer => tr("Prayer"),
            Page::Playing => tr("Playing"),
            Page::Focus => tr("Focus"),
            Page::Devices => tr("Devices"),
            Page::Note => tr("Note"),
            Page::System => tr("System"),
        }
    }

    pub fn symbol(self) -> char {
        match self {
            Page::Shelf => symbols::INBOX,
            Page::Clipboard => symbols::CONTENT_PASTE,
            Page::Day => symbols::WB_SUNNY,
            Page::Prayer => symbols::MOSQUE,
            Page::Playing => symbols::MUSIC_NOTE,
            Page::Focus => symbols::TIMER,
            Page::Devices => symbols::DEVICES,
            Page::Note => symbols::STICKY_NOTE_2,
            Page::System => symbols::MEMORY,
        }
    }

    /// The page's content height (below the tabs or header).
    pub fn body_h(self) -> f32 {
        match self {
            Page::Shelf => 128.0,
            Page::Clipboard => 124.0,
            Page::Day | Page::Prayer => 136.0,
            Page::Playing => 92.0,
            Page::Focus => 108.0,
            Page::Devices => 116.0,
            Page::Note => 112.0,
            Page::System => 108.0,
        }
    }
}

/// Which pages are turned on, in their order, from the config's toggles
/// (in [`Page::ALL`] order).
pub fn pages_from(on: [bool; 9]) -> Vec<Page> {
    Page::ALL.iter().zip(on).filter(|(_, o)| *o).map(|(p, _)| *p).collect()
}

/// The page `delta` steps from `cur` (held at the ends).
pub fn step(n: usize, cur: usize, delta: i32) -> usize {
    if n == 0 {
        return 0;
    }
    (cur as i64 + delta as i64).clamp(0, n as i64 - 1) as usize
}

// ---- The pages' frame --------------------------------------------------

/// Tabs and Deck are this wide (Deck's peeking neighbours included).
pub const TABS_W: f32 = 540.0;
pub const DECK_W: f32 = 548.0;
/// Deck's neighbours peek this far at each side.
pub const DECK_PEEK: f32 = 14.0;
/// Rail: the rail, the gap, the page.
pub const RAIL_W: f32 = 50.0;
pub const RAIL_GAP: f32 = 8.0;
pub const RAIL_PAGE_W: f32 = 470.0;
/// A rail button and the step between them.
pub const RAIL_BUTTON: f32 = 36.0;
pub const RAIL_STEP: f32 = 38.0;
/// The tab row's and header's height.
pub const HEAD_H: f32 = 32.0;
/// The page dots' row.
pub const FOOT_H: f32 = 16.0;

/// The hub's size for `layout` (resolved) showing `page`, with `n` pages.
pub fn size(layout: Layout, page: Page, n: usize) -> (f32, f32) {
    let body = page.body_h();
    match layout {
        Layout::Deck => (DECK_W, 14.0 + HEAD_H + 8.0 + body + 6.0 + FOOT_H + 8.0),
        Layout::Rail => (RAIL_W + RAIL_GAP + RAIL_PAGE_W, rail_h(n).max(16.0 + 24.0 + 6.0 + body + 14.0)),
        _ => (TABS_W, 12.0 + HEAD_H + 8.0 + body + 6.0 + FOOT_H + 8.0),
    }
}

fn rail_h(n: usize) -> f32 {
    n as f32 * RAIL_STEP + 12.0
}

/// Where everything of the hub goes inside its body `r`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Frame {
    /// The glass the page sits on (Deck: the card in front; Rail: the
    /// page's capsule, apart from the rail).
    pub panel: Rect,
    /// The tab row (Tabs), the header (Deck), the page's title (Rail).
    pub head: Rect,
    pub body: Rect,
    /// The page dots (Tabs, Deck).
    pub foot: Option<Rect>,
    /// Rail: the rail's capsule.
    pub rail: Option<Rect>,
}

pub fn frame(layout: Layout, n: usize, r: Rect) -> Frame {
    match layout {
        Layout::Deck => {
            let panel = Rect::new(r.x + DECK_PEEK, r.y, r.w - 2.0 * DECK_PEEK, r.h);
            let inner = panel.inset(20.0, 0.0);
            let head = Rect::new(inner.x, panel.y + 14.0, inner.w, HEAD_H);
            let foot = Rect::new(inner.x, panel.bottom() - 8.0 - FOOT_H, inner.w, FOOT_H);
            let body = Rect::new(inner.x, head.bottom() + 8.0, inner.w, (foot.y - 6.0 - head.bottom() - 8.0).max(0.0));
            Frame { panel, head, body, foot: Some(foot), rail: None }
        }
        Layout::Rail => {
            let rail = Rect::new(r.x, r.y, RAIL_W, rail_h(n).min(r.h));
            let panel = Rect::new(r.x + RAIL_W + RAIL_GAP, r.y, r.w - RAIL_W - RAIL_GAP, r.h);
            let inner = panel.inset(20.0, 0.0);
            let head = Rect::new(inner.x, panel.y + 16.0, inner.w, 24.0);
            let body = Rect::new(inner.x, head.bottom() + 6.0, inner.w, (panel.bottom() - 14.0 - head.bottom() - 6.0).max(0.0));
            Frame { panel, head, body, foot: None, rail: Some(rail) }
        }
        _ => {
            let inner = r.inset(18.0, 0.0);
            let head = Rect::new(inner.x, r.y + 12.0, inner.w, HEAD_H);
            let foot = Rect::new(inner.x, r.bottom() - 8.0 - FOOT_H, inner.w, FOOT_H);
            let body = Rect::new(inner.x, head.bottom() + 8.0, inner.w, (foot.y - 6.0 - head.bottom() - 8.0).max(0.0));
            Frame { panel: r, head, body, foot: Some(foot), rail: None }
        }
    }
}

/// The rail's buttons, top to bottom.
pub fn rail_buttons(rail: Rect, n: usize) -> Vec<Rect> {
    (0..n)
        .map(|i| Rect::new(rail.x + (rail.w - RAIL_BUTTON) / 2.0, rail.y + 7.0 + i as f32 * RAIL_STEP, RAIL_BUTTON, RAIL_BUTTON))
        .collect()
}

/// The page dots, centred in `foot`: (rect, is the open one).
pub fn dots(foot: Rect, n: usize, cur: usize) -> Vec<(Rect, bool)> {
    let (dot, open, gap) = (5.0, 16.0, 5.0);
    let w = open + (n.saturating_sub(1)) as f32 * (dot + gap);
    let mut x = foot.x + (foot.w - w) / 2.0;
    let y = foot.y + (foot.h - dot) / 2.0;
    (0..n)
        .map(|i| {
            let on = i == cur;
            let dw = if on { open } else { dot };
            let r = Rect::new(x, y, dw, dot);
            x += dw + gap;
            (r, on)
        })
        .collect()
}

// ---- Drop targets ------------------------------------------------------

/// Where a drop can go.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Target {
    /// Onto the drop shelf.
    Keep,
    /// Windows' share sheet (nearby sharing, mail, apps).
    Share,
    /// Opens Copy path, Move to… and recent folders (four drops).
    PathMove,
    /// Opens Zip, Convert and Resize (four drops).
    Tools,
    CopyPath,
    /// A folder picker, then moved there.
    MoveTo,
    /// A recent Move to… folder.
    Folder(u8),
    /// A .zip beside the files.
    Zip,
    /// Pictures to the other of JPG and PNG, beside them.
    Convert,
    /// Pictures at half their size, beside them.
    Resize,
    /// Out of a group, back to the four drops.
    Back,
}

impl Target {
    /// Groups open their own targets when the pointer rests on them.
    pub fn is_group(self) -> bool {
        matches!(self, Target::PathMove | Target::Tools)
    }

    pub fn symbol(self) -> char {
        match self {
            Target::Keep => symbols::INBOX,
            Target::Share => symbols::SHARE,
            Target::PathMove => symbols::LINK,
            Target::Tools => symbols::FOLDER_ZIP,
            Target::CopyPath => symbols::CONTENT_COPY,
            Target::MoveTo => symbols::DRIVE_FILE_MOVE,
            Target::Folder(_) => symbols::FOLDER,
            Target::Zip => symbols::FOLDER_ZIP,
            Target::Convert => symbols::TRANSFORM,
            Target::Resize => symbols::PHOTO_SIZE_SELECT_LARGE,
            Target::Back => symbols::ARROW_BACK,
        }
    }

    /// Its label (a folder's is its name, from the app).
    pub fn name(self) -> &'static str {
        match self {
            Target::Keep => tr("Keep"),
            Target::Share => tr("Share"),
            Target::PathMove => tr("Path \u{00B7} Move"),
            Target::Tools => tr("Tools"),
            Target::CopyPath => tr("Copy path"),
            Target::MoveTo => tr("Move to\u{2026}"),
            Target::Folder(_) => "",
            Target::Zip => tr("Zip"),
            Target::Convert => tr("Convert"),
            Target::Resize => tr("Resize 50%"),
            Target::Back => tr("Back"),
        }
    }

    /// A line under the label, where there is room for one.
    pub fn hint(self) -> &'static str {
        match self {
            Target::Keep => tr("On the shelf"),
            Target::Share => tr("Nearby, mail, apps"),
            Target::PathMove => tr("Copy path or move"),
            Target::Tools => tr("Zip \u{00B7} convert"),
            Target::Convert => tr("JPG \u{2194} PNG"),
            _ => "",
        }
    }
}

/// What is being dragged, as far as the targets care.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Dragged {
    /// Files or folders (not only text, a link or a picture's bytes).
    pub files: bool,
    /// At least one picture file (for Convert and Resize).
    pub pictures: bool,
}

/// The targets for `layout` (resolved), inside `group` if one is open,
/// with `folders` recent Move to… folders.
pub fn targets(layout: DropLayout, group: Option<Target>, folders: usize, what: Dragged) -> Vec<Target> {
    let mut out = Vec::new();
    let pics = what.files && what.pictures;
    match (layout, group) {
        (DropLayout::Drops, Some(Target::PathMove)) if what.files => {
            out.extend([Target::Back, Target::CopyPath, Target::MoveTo]);
            out.extend((0..folders.min(3)).map(|i| Target::Folder(i as u8)));
        }
        (DropLayout::Drops, Some(Target::Tools)) if what.files => {
            out.extend([Target::Back, Target::Zip]);
            if pics {
                out.extend([Target::Convert, Target::Resize]);
            }
        }
        (DropLayout::Drops, _) => {
            out.extend([Target::Keep, Target::Share]);
            if what.files {
                out.extend([Target::PathMove, Target::Tools]);
            }
        }
        _ => {
            out.extend([Target::Keep, Target::Share]);
            if what.files {
                out.extend([Target::CopyPath, Target::MoveTo, Target::Zip]);
                if pics {
                    out.extend([Target::Convert, Target::Resize]);
                }
            }
        }
    }
    out
}

/// Four drops: the row's width and each drop's height.
pub const DROPS_W: f32 = 590.0;
pub const DROP_H: f32 = 96.0;
pub const DROP_GAP: f32 = 10.0;
/// Halves: the halves' and the row's heights.
pub const HALF_H: f32 = 112.0;
pub const CHIP_H: f32 = 50.0;
/// The fan's capsules.
pub const FAN_W: f32 = 120.0;
pub const FAN_H: f32 = 44.0;

/// The island's size while showing the drop targets.
pub fn drop_size(layout: DropLayout) -> (f32, f32) {
    match layout {
        DropLayout::Halves => (560.0, 12.0 + HALF_H + 10.0 + CHIP_H + 12.0),
        DropLayout::Fan => (640.0, 220.0),
        _ => (DROPS_W, DROP_H + 8.0),
    }
}

/// Each target's rect in the island's body `r`, the island hanging from
/// `anchor` (a fan opens away from it).
pub fn drop_rects(layout: DropLayout, n: usize, r: Rect, anchor: Anchor) -> Vec<Rect> {
    if n == 0 {
        return Vec::new();
    }
    match layout {
        DropLayout::Halves => {
            let pad = 12.0;
            let halves = n.min(2);
            let hw = (r.w - 2.0 * pad - DROP_GAP) / 2.0;
            let mut out: Vec<Rect> =
                (0..halves).map(|i| Rect::new(r.x + pad + i as f32 * (hw + DROP_GAP), r.y + pad, hw, HALF_H)).collect();
            let rest = n - halves;
            if rest > 0 {
                let cw = (r.w - 2.0 * pad - DROP_GAP * (rest - 1) as f32) / rest as f32;
                let y = r.y + pad + HALF_H + DROP_GAP;
                out.extend((0..rest).map(|i| Rect::new(r.x + pad + i as f32 * (cw + DROP_GAP), y, cw, CHIP_H)));
            }
            out
        }
        DropLayout::Fan => {
            // An arc like a smile under the island (a frown above it at the bottom).
            let (cx, rx, ry) = (r.x + r.w / 2.0, (r.w - FAN_W) / 2.0, r.h - FAN_H - 52.0);
            (0..n)
                .map(|i| {
                    let f = if n == 1 { 0.5 } else { i as f32 / (n - 1) as f32 };
                    let a = (180.0 - f * 180.0_f32).to_radians();
                    let x = cx + a.cos() * rx * (0.55 + 0.45 * (n as f32 / 7.0).min(1.0));
                    let dy = 44.0 + a.sin() * ry;
                    let y = match anchor {
                        Anchor::Top => r.y + dy,
                        Anchor::Bottom => r.bottom() - dy - FAN_H,
                    };
                    Rect::new(x - FAN_W / 2.0, y, FAN_W, FAN_H)
                })
                .collect()
        }
        _ => {
            let w = (r.w - DROP_GAP * (n - 1) as f32) / n as f32;
            (0..n).map(|i| Rect::new(r.x + i as f32 * (w + DROP_GAP), r.y + 4.0, w, DROP_H)).collect()
        }
    }
}

/// The target under `pt`: the one it is in, or (a fan) the nearest one
/// within reach, so the pointer hardly has to move.
pub fn hit(layout: DropLayout, rects: &[Rect], pt: Point) -> Option<usize> {
    if let Some(i) = rects.iter().position(|r| r.contains(pt)) {
        return Some(i);
    }
    if layout != DropLayout::Fan {
        return None;
    }
    let reach = 70.0_f32;
    rects
        .iter()
        .enumerate()
        .map(|(i, r)| {
            let (dx, dy) = ((pt.x - (r.x + r.w / 2.0)).abs() - r.w / 2.0, (pt.y - (r.y + r.h / 2.0)).abs() - r.h / 2.0);
            (i, dx.max(0.0).hypot(dy.max(0.0)))
        })
        .filter(|(_, d)| *d <= reach)
        .min_by(|a, b| a.1.total_cmp(&b.1))
        .map(|(i, _)| i)
}

/// How long the pointer rests on a group before it opens (ms).
pub const SPRING_MS: u32 = 550;

/// Remember `dest` first among the recent Move to… folders (three kept).
pub fn remember(recent: &mut Vec<String>, dest: &str) {
    recent.retain(|d| !d.eq_ignore_ascii_case(dest));
    recent.insert(0, dest.to_owned());
    recent.truncate(3);
}

/// Whether a file name is a picture Convert and Resize work on.
pub fn is_picture(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    [".jpg", ".jpeg", ".png", ".bmp", ".gif", ".tif", ".tiff", ".webp", ".heic"].iter().any(|e| lower.ends_with(e))
}

/// "latitude, longitude" (or with spaces or a semicolon) from the prayer
/// place setting.
pub fn parse_place(text: &str) -> Option<(f64, f64)> {
    let mut it = text.split(|c: char| c == ',' || c == ';' || c.is_whitespace()).filter(|s| !s.is_empty());
    let lat: f64 = it.next()?.parse().ok()?;
    let lon: f64 = it.next()?.parse().ok()?;
    ((-90.0..=90.0).contains(&lat) && (-180.0..=180.0).contains(&lon) && it.next().is_none()).then_some((lat, lon))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn layouts_follow_the_look() {
        assert_eq!(Layout::Auto.resolve(Look::Liquid), Layout::Tabs);
        assert_eq!(Layout::Auto.resolve(Look::Frost), Layout::Deck);
        assert_eq!(Layout::Auto.resolve(Look::Capsules), Layout::Rail);
        assert_eq!(Layout::Rail.resolve(Look::Liquid), Layout::Rail);
        assert_eq!(DropLayout::Auto.resolve(Layout::Tabs), DropLayout::Drops);
        assert_eq!(DropLayout::Auto.resolve(Layout::Deck), DropLayout::Halves);
        assert_eq!(DropLayout::Auto.resolve(Layout::Rail), DropLayout::Fan);
        assert_eq!(DropLayout::Fan.resolve(Layout::Tabs), DropLayout::Fan);
    }

    #[test]
    fn pages_and_steps() {
        let mut on = [true; 9];
        on[3] = false;
        let p = pages_from(on);
        assert_eq!(p.len(), 8);
        assert!(!p.contains(&Page::Prayer));
        assert_eq!(p[0], Page::Shelf);
        assert_eq!(step(8, 0, -1), 0);
        assert_eq!(step(8, 6, 3), 7);
        assert_eq!(step(0, 3, 1), 0);
        for k in Page::ALL.iter().map(|p| p.key()) {
            assert!(!k.is_empty());
        }
    }

    #[test]
    fn frames_fit_their_size() {
        for layout in [Layout::Tabs, Layout::Deck, Layout::Rail] {
            for page in Page::ALL {
                let (w, h) = size(layout, page, 9);
                let r = Rect::new(10.0, 8.0, w, h);
                let f = frame(layout, 9, r);
                assert!(f.body.h >= page.body_h() - 0.5, "{layout:?} {page:?} {} < {}", f.body.h, page.body_h());
                assert!(f.panel.x >= r.x - 0.1 && f.panel.right() <= r.right() + 0.1);
                assert!(f.body.bottom() <= f.panel.bottom());
                if let Some(rail) = f.rail {
                    let b = rail_buttons(rail, 9);
                    assert!(b.last().unwrap().bottom() <= rail.bottom() + 0.1);
                    assert!(rail.right() < f.panel.x);
                }
            }
        }
        // Deck leaves room for the neighbours at the sides.
        let f = frame(Layout::Deck, 3, Rect::new(0.0, 0.0, DECK_W, 200.0));
        assert_eq!(f.panel.x, DECK_PEEK);
        let d = dots(Rect::new(0.0, 0.0, 200.0, 16.0), 4, 1);
        assert!(d[1].1 && d[1].0.w > d[0].0.w);
        assert!((d[0].0.x - (200.0 - d[3].0.right())).abs() < 0.01, "centred");
    }

    #[test]
    fn targets_by_layout_and_what() {
        let files = Dragged { files: true, pictures: false };
        let pics = Dragged { files: true, pictures: true };
        let text = Dragged::default();
        assert_eq!(targets(DropLayout::Drops, None, 0, files), [Target::Keep, Target::Share, Target::PathMove, Target::Tools]);
        assert_eq!(targets(DropLayout::Drops, None, 0, text), [Target::Keep, Target::Share]);
        assert_eq!(
            targets(DropLayout::Drops, Some(Target::PathMove), 5, files),
            [Target::Back, Target::CopyPath, Target::MoveTo, Target::Folder(0), Target::Folder(1), Target::Folder(2)]
        );
        assert_eq!(targets(DropLayout::Drops, Some(Target::Tools), 0, files), [Target::Back, Target::Zip]);
        assert_eq!(targets(DropLayout::Drops, Some(Target::Tools), 0, pics).len(), 4);
        assert_eq!(targets(DropLayout::Halves, None, 2, pics).len(), 7);
        assert_eq!(targets(DropLayout::Fan, None, 0, files).len(), 5);
        assert!(Target::Tools.is_group() && !Target::Zip.is_group());
    }

    #[test]
    fn drop_rects_stay_inside_and_hit() {
        for layout in [DropLayout::Drops, DropLayout::Halves, DropLayout::Fan] {
            let (w, h) = drop_size(layout);
            let r = Rect::new(20.0, 8.0, w, h);
            for anchor in [Anchor::Top, Anchor::Bottom] {
                for n in 1..=7 {
                    let rects = drop_rects(layout, n, r, anchor);
                    assert_eq!(rects.len(), n);
                    for x in &rects {
                        assert!(x.x >= r.x - 0.5 && x.right() <= r.right() + 0.5, "{layout:?} {n} {x:?}");
                        assert!(x.y >= r.y - 0.5 && x.bottom() <= r.bottom() + 0.5, "{layout:?} {n} {anchor:?} {x:?}");
                    }
                    for (i, a) in rects.iter().enumerate() {
                        for b in &rects[i + 1..] {
                            let overlap =
                                a.x < b.right() - 1.0 && b.x < a.right() - 1.0 && a.y < b.bottom() - 1.0 && b.y < a.bottom() - 1.0;
                            assert!(!overlap, "{layout:?} {n} {a:?} {b:?}");
                        }
                    }
                    let c = Point::new(rects[0].x + 4.0, rects[0].y + 4.0);
                    assert_eq!(hit(layout, &rects, c), Some(0));
                }
            }
        }
        // The fan reaches a little past its capsules; the drops don't.
        let r = Rect::new(0.0, 0.0, 640.0, 220.0);
        let rects = drop_rects(DropLayout::Fan, 7, r, Anchor::Top);
        let near = Point::new(rects[3].x + rects[3].w / 2.0, rects[3].bottom() + 30.0);
        assert_eq!(hit(DropLayout::Fan, &rects, near), Some(3));
        let rects = drop_rects(DropLayout::Drops, 4, Rect::new(0.0, 0.0, DROPS_W, 104.0), Anchor::Top);
        assert_eq!(hit(DropLayout::Drops, &rects, Point::new(10.0, 200.0)), None);
        // The fan opens away from the island.
        let top = drop_rects(DropLayout::Fan, 5, r, Anchor::Top);
        let bottom = drop_rects(DropLayout::Fan, 5, r, Anchor::Bottom);
        assert!(top[2].y > top[0].y && bottom[2].y < bottom[0].y);
    }

    #[test]
    fn small_helpers() {
        let mut recent = vec!["C:\\A".to_string(), "C:\\B".to_string()];
        remember(&mut recent, "c:\\b");
        assert_eq!(recent, ["c:\\b", "C:\\A"]);
        remember(&mut recent, "C:\\C");
        remember(&mut recent, "C:\\D");
        assert_eq!(recent.len(), 3);
        assert!(is_picture("Hero shot.PNG") && !is_picture("Roadmap.pdf"));
        assert_eq!(parse_place("30.04, 31.24"), Some((30.04, 31.24)));
        assert_eq!(parse_place("51.5 -0.12"), Some((51.5, -0.12)));
        assert_eq!(parse_place("91, 0"), None);
        assert_eq!(parse_place(""), None);
        assert_eq!(parse_place("1,2,3"), None);
    }
}
