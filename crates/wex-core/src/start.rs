//! Start: what is pinned, what was used, where everything goes on screen,
//! and how the arrow keys move between items.

use std::collections::HashMap;

use crate::catalog::App;
use crate::geom::Rect;
use crate::search::normalize;

/// One app's launch history.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Usage {
    pub count: u32,
    /// Unix seconds of the last launch.
    pub last: u64,
}

/// Saved between sessions in a small text file.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct StartState {
    /// Pinned app ids, in order.
    pub pins: Vec<String>,
    /// The user changed the pins; until then the defaults follow the catalog.
    pub custom_pins: bool,
    pub usage: HashMap<String, Usage>,
}

/// Apps pinned until the user pins their own, if installed (by name).
pub const DEFAULT_PINS: &[&str] = &[
    "File Explorer",
    "Settings",
    "Microsoft Edge",
    "Terminal",
    "Command Prompt",
    "Windows PowerShell",
    "Notepad",
    "Calculator",
    "Paint",
    "Snipping Tool",
    "Photos",
    "Task Manager",
    "Control Panel",
    "Microsoft Store",
    "Mail",
    "Calendar",
    "Clock",
    "Media Player",
];

/// Ids of the default pins that `apps` has, in [`DEFAULT_PINS`] order.
pub fn default_pins(apps: &[App]) -> Vec<String> {
    DEFAULT_PINS
        .iter()
        .filter_map(|want| {
            let w = normalize(want);
            apps.iter().find(|a| normalize(&a.name) == w).map(|a| a.id.clone())
        })
        .collect()
}

impl StartState {
    pub fn parse(text: &str) -> StartState {
        let mut s = StartState::default();
        for line in text.lines() {
            let mut f = line.split('\t');
            match (f.next(), f.next()) {
                (Some("custom"), Some(v)) => s.custom_pins = v == "1",
                (Some("pin"), Some(id)) if !id.is_empty() && !s.pins.iter().any(|p| p == id) => s.pins.push(id.to_owned()),
                (Some("use"), Some(id)) if !id.is_empty() => {
                    let count = f.next().and_then(|v| v.parse().ok()).unwrap_or(0);
                    let last = f.next().and_then(|v| v.parse().ok()).unwrap_or(0);
                    s.usage.insert(id.to_owned(), Usage { count, last });
                }
                _ => {}
            }
        }
        s
    }

    pub fn to_text(&self) -> String {
        let mut out = format!("custom\t{}\n", if self.custom_pins { 1 } else { 0 });
        for p in &self.pins {
            out.push_str(&format!("pin\t{p}\n"));
        }
        let mut used: Vec<_> = self.usage.iter().collect();
        used.sort_by(|a, b| b.1.last.cmp(&a.1.last).then_with(|| a.0.cmp(b.0)));
        for (id, u) in used.into_iter().take(200) {
            out.push_str(&format!("use\t{id}\t{}\t{}\n", u.count, u.last));
        }
        out
    }

    /// The pins to show: the user's, or the defaults among `apps`.
    pub fn effective_pins(&self, apps: &[App]) -> Vec<String> {
        if self.custom_pins {
            self.pins.clone()
        } else {
            default_pins(apps)
        }
    }

    pub fn is_pinned(&self, id: &str, apps: &[App]) -> bool {
        self.effective_pins(apps).iter().any(|p| p == id)
    }

    /// Pin at the end. The first change turns the defaults into the user's own list.
    pub fn pin(&mut self, id: &str, apps: &[App]) -> bool {
        let mut pins = self.effective_pins(apps);
        if pins.iter().any(|p| p == id) {
            return false;
        }
        pins.push(id.to_owned());
        self.pins = pins;
        self.custom_pins = true;
        true
    }

    pub fn unpin(&mut self, id: &str, apps: &[App]) -> bool {
        let mut pins = self.effective_pins(apps);
        let before = pins.len();
        pins.retain(|p| p != id);
        if pins.len() == before {
            return false;
        }
        self.pins = pins;
        self.custom_pins = true;
        true
    }

    /// Move a pin to the front.
    pub fn pin_to_front(&mut self, id: &str, apps: &[App]) -> bool {
        let mut pins = self.effective_pins(apps);
        let Some(i) = pins.iter().position(|p| p == id) else { return false };
        let p = pins.remove(i);
        pins.insert(0, p);
        self.pins = pins;
        self.custom_pins = true;
        true
    }

    pub fn record_launch(&mut self, id: &str, now: u64) {
        let u = self.usage.entry(id.to_owned()).or_default();
        u.count = u.count.saturating_add(1);
        u.last = now;
    }

    /// Most recently launched ids, newest first.
    pub fn recent(&self, n: usize) -> Vec<String> {
        let mut used: Vec<_> = self.usage.iter().filter(|(_, u)| u.count > 0).collect();
        used.sort_by(|a, b| b.1.last.cmp(&a.1.last).then_with(|| a.0.cmp(b.0)));
        used.into_iter().take(n).map(|(id, _)| id.clone()).collect()
    }

    /// Search ranking bonus: frequent and recent apps come first among equal matches.
    pub fn boost(&self, id: &str, now: u64) -> i32 {
        let Some(u) = self.usage.get(id) else { return 0 };
        let freq = (40.0 * (1.0 + u.count as f64).ln()).min(150.0) as i32;
        let recent = if now.saturating_sub(u.last) < 24 * 3600 { 40 } else { 0 };
        freq + recent
    }
}

pub const PAD: f32 = 24.0;
pub const SEARCH_H: f32 = 36.0;
pub const HEADER_H: f32 = 28.0;
pub const CELL_H: f32 = 84.0;
pub const RECENT_H: f32 = 52.0;
pub const RECENT_COLS: usize = 2;
pub const FOOTER_H: f32 = 72.0;
/// Folder shortcuts in the footer, left of File Explorer.
pub const PLACES: usize = 3;
pub const ROW_H: f32 = 40.0;
pub const LETTER_H: f32 = 32.0;
pub const PIN_ROWS: usize = 3;

/// Where everything goes in a Start window of `width` x `height` DIPs.
#[derive(Debug, Clone, PartialEq)]
pub struct StartLayout {
    pub width: f32,
    pub height: f32,
    pub search: Rect,
    /// "Pinned" / "All apps" title row.
    pub header: Rect,
    /// "All apps >" (home) or "< Back" (all apps), at the header's right.
    pub header_button: Rect,
    /// "More >" at the Recommended header's right.
    pub more_button: Rect,
    pub columns: usize,
    pub pins: Vec<Rect>,
    pub recent_header: Rect,
    pub recent: Vec<Rect>,
    /// Scrolling list area of the All apps view.
    pub apps_list: Rect,
    /// Scrolling list area of search results.
    pub results_list: Rect,
    pub footer: Rect,
    pub user: Rect,
    /// Folder shortcuts (Documents, Downloads, Pictures), left to right.
    pub places: Vec<Rect>,
    pub files: Rect,
    pub settings: Rect,
    pub power: Rect,
}

pub fn layout(width: f32, height: f32, columns: usize) -> StartLayout {
    let columns = columns.clamp(3, 10);
    let inner_w = width - 2.0 * PAD;
    let search = Rect::new(PAD, PAD, inner_w, SEARCH_H);
    let header = Rect::new(PAD, search.bottom() + 16.0, inner_w, HEADER_H);
    let header_button = Rect::new(header.right() - 100.0, header.y + 1.0, 100.0, HEADER_H - 2.0);
    let footer = Rect::new(0.0, height - FOOTER_H, width, FOOTER_H);
    let grid_y = header.bottom() + 8.0;
    let cell_w = inner_w / columns as f32;
    let pin_rows = {
        // Leave room for at least the recent header and one recent row when it fits.
        let room = (footer.y - grid_y - 8.0).max(0.0);
        ((room / CELL_H) as usize).clamp(1, PIN_ROWS)
    };
    let pins = (0..pin_rows * columns)
        .map(|i| Rect::new(PAD + (i % columns) as f32 * cell_w, grid_y + (i / columns) as f32 * CELL_H, cell_w, CELL_H))
        .collect::<Vec<_>>();
    let recent_header = Rect::new(PAD, grid_y + pin_rows as f32 * CELL_H + 12.0, inner_w, HEADER_H);
    let more_button = Rect::new(recent_header.right() - 80.0, recent_header.y + 1.0, 80.0, HEADER_H - 2.0);
    let recent_y = recent_header.bottom() + 4.0;
    let recent_rows = (((footer.y - 8.0 - recent_y) / RECENT_H).max(0.0) as usize).min(3);
    let rw = inner_w / RECENT_COLS as f32;
    let recent = (0..recent_rows * RECENT_COLS)
        .map(|i| Rect::new(PAD + (i % RECENT_COLS) as f32 * rw, recent_y + (i / RECENT_COLS) as f32 * RECENT_H, rw, RECENT_H))
        .collect();
    let list_bottom = footer.y - 4.0;
    let apps_list = Rect::new(PAD - 8.0, grid_y, inner_w + 16.0, (list_bottom - grid_y).max(0.0));
    let results_list = Rect::new(PAD - 8.0, header.y, inner_w + 16.0, (list_bottom - header.y).max(0.0));
    let btn = 36.0;
    let by = footer.y + (FOOTER_H - btn) / 2.0;
    let power = Rect::new(width - PAD - btn, by, btn, btn);
    let settings = Rect::new(power.x - btn - 2.0, by, btn, btn);
    let files = Rect::new(settings.x - btn - 2.0, by, btn, btn);
    let user_h = 56.0;
    let user_x = PAD - 8.0;
    // Folder shortcuts only where they leave the user's name some room.
    let fit = (((files.x - 2.0 - user_x - 180.0) / (btn + 2.0)).max(0.0) as usize).min(PLACES);
    let places: Vec<Rect> = (0..fit).rev().map(|k| Rect::new(files.x - (k + 1) as f32 * (btn + 2.0), by, btn, btn)).collect();
    let left_of_buttons = places.first().map_or(files.x, |r| r.x);
    let user = Rect::new(user_x, footer.y + (FOOTER_H - user_h) / 2.0, (left_of_buttons - user_x - 8.0).clamp(0.0, 300.0), user_h);
    StartLayout {
        width,
        height,
        search,
        header,
        header_button,
        more_button,
        columns,
        pins,
        recent_header,
        recent,
        apps_list,
        results_list,
        footer,
        user,
        places,
        files,
        settings,
        power,
    }
}

/// A scrolling list of rows of two heights (letter headers and items).
#[derive(Debug, Clone, PartialEq, Default)]
pub struct ListLayout {
    /// Top of each row from the start of the list, and its height.
    pub rows: Vec<(f32, f32)>,
    pub total: f32,
}

impl ListLayout {
    pub fn new(headers: impl IntoIterator<Item = bool>) -> ListLayout {
        let mut rows = Vec::new();
        let mut y = 0.0;
        for is_header in headers {
            let h = if is_header { LETTER_H } else { ROW_H };
            rows.push((y, h));
            y += h;
        }
        ListLayout { rows, total: y }
    }

    pub fn max_scroll(&self, viewport: f32) -> f32 {
        (self.total - viewport).max(0.0)
    }

    pub fn clamp(&self, scroll: f32, viewport: f32) -> f32 {
        scroll.clamp(0.0, self.max_scroll(viewport))
    }

    /// The row at `y` within the viewport.
    pub fn row_at(&self, y: f32, scroll: f32) -> Option<usize> {
        let y = y + scroll;
        self.rows.iter().position(|&(top, h)| y >= top && y < top + h)
    }

    /// Scroll just enough to show row `i` whole.
    pub fn reveal(&self, i: usize, scroll: f32, viewport: f32) -> f32 {
        let Some(&(top, h)) = self.rows.get(i) else { return scroll };
        let s = if top < scroll {
            top
        } else if top + h > scroll + viewport {
            top + h - viewport
        } else {
            scroll
        };
        self.clamp(s, viewport)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Dir {
    Left,
    Right,
    Up,
    Down,
}

/// Arrow-key movement on the home view: the pin grid (`cols` wide) followed
/// by the recent list (two columns). `sel` indexes pins then recents.
pub fn home_move(sel: usize, pins: usize, cols: usize, recent: usize, dir: Dir) -> usize {
    let total = pins + recent;
    if total == 0 {
        return 0;
    }
    let sel = sel.min(total - 1);
    let cols = cols.max(1);
    match dir {
        Dir::Left => sel.saturating_sub(1),
        Dir::Right => (sel + 1).min(total - 1),
        Dir::Up if sel < pins => sel.checked_sub(cols).unwrap_or(sel),
        Dir::Up => {
            let r = sel - pins;
            if r >= RECENT_COLS {
                sel - RECENT_COLS
            } else if pins > 0 {
                let last_row = (pins - 1) / cols * cols;
                (last_row + r * cols / RECENT_COLS).min(pins - 1)
            } else {
                sel
            }
        }
        Dir::Down if sel < pins => {
            if sel + cols < pins {
                sel + cols
            } else if sel / cols < (pins - 1) / cols {
                pins - 1
            } else if recent > 0 {
                pins + ((sel % cols) * RECENT_COLS / cols).min(recent - 1)
            } else {
                sel
            }
        }
        Dir::Down => {
            if sel - pins + RECENT_COLS < recent {
                sel + RECENT_COLS
            } else {
                sel
            }
        }
    }
}

/// Up/Down in a list that has headers: skip them.
pub fn list_move(sel: Option<usize>, is_header: &[bool], down: bool) -> Option<usize> {
    let n = is_header.len();
    let items: Vec<usize> = (0..n).filter(|&i| !is_header[i]).collect();
    if items.is_empty() {
        return None;
    }
    let Some(cur) = sel else { return Some(if down { items[0] } else { items[items.len() - 1] }) };
    let pos = items.iter().position(|&i| i >= cur).unwrap_or(items.len() - 1);
    let pos = if items.get(pos) == Some(&cur) {
        if down {
            (pos + 1).min(items.len() - 1)
        } else {
            pos.saturating_sub(1)
        }
    } else if down {
        pos
    } else {
        pos.saturating_sub(1)
    };
    Some(items[pos])
}

#[cfg(test)]
mod tests {
    use super::*;

    fn app(id: &str, name: &str) -> App {
        App { id: id.into(), name: name.into(), target: None, packaged: false }
    }

    #[test]
    fn defaults_follow_the_catalog_until_customized() {
        let apps = vec![app("n", "Notepad"), app("c", "Calculator"), app("x", "Other"), app("s", "Settings")];
        let mut st = StartState::default();
        assert_eq!(st.effective_pins(&apps), ["s", "n", "c"]);
        assert!(st.is_pinned("n", &apps));
        assert!(st.pin("x", &apps));
        assert!(!st.pin("x", &apps));
        assert!(st.custom_pins);
        assert_eq!(st.effective_pins(&apps), ["s", "n", "c", "x"]);
        assert!(st.unpin("n", &apps));
        assert!(!st.unpin("n", &apps));
        assert!(st.pin_to_front("x", &apps));
        assert_eq!(st.effective_pins(&apps), ["x", "s", "c"]);
        // A new default app no longer appears by itself.
        let more = [apps.clone(), vec![app("p", "Paint")]].concat();
        assert_eq!(st.effective_pins(&more), ["x", "s", "c"]);
    }

    #[test]
    fn state_round_trip() {
        let apps = vec![app("a", "A")];
        let mut st = StartState::default();
        st.pin("a", &apps);
        st.pin("b\\c", &apps);
        st.record_launch("a", 100);
        st.record_launch("a", 200);
        st.record_launch("z", 150);
        let back = StartState::parse(&st.to_text());
        assert_eq!(back, st);
        assert_eq!(back.usage["a"], Usage { count: 2, last: 200 });
        assert_eq!(back.recent(5), ["a", "z"]);
        assert_eq!(
            StartState::parse("garbage\npin\t\nuse\tq\tx\t1"),
            StartState { usage: [("q".to_owned(), Usage { count: 0, last: 1 })].into(), ..Default::default() }
        );
    }

    #[test]
    fn boost_grows_with_use_and_recency() {
        let mut st = StartState::default();
        assert_eq!(st.boost("a", 0), 0);
        st.record_launch("a", 1000);
        let once = st.boost("a", 1000);
        for _ in 0..20 {
            st.record_launch("a", 1000);
        }
        assert!(st.boost("a", 1000) > once);
        assert!(st.boost("a", 1000 + 2 * 24 * 3600) < st.boost("a", 1000));
        assert!(st.boost("a", 1000) <= 190);
    }

    #[test]
    fn layout_fits() {
        let l = layout(640.0, 700.0, 6);
        assert_eq!(l.pins.len(), 18);
        assert!(l.pins.iter().all(|r| r.x >= PAD - 0.01 && r.right() <= 640.0 - PAD + 0.01));
        assert!(l.recent.len() >= 4, "{}", l.recent.len());
        assert!(l.recent.iter().all(|r| r.bottom() <= l.footer.y));
        assert!(l.user.right() < l.files.x && l.files.right() < l.settings.x && l.settings.right() < l.power.x);
        assert_eq!(l.places.len(), PLACES);
        assert!(l.user.right() < l.places[0].x && l.places.windows(2).all(|w| w[0].right() < w[1].x));
        assert!(l.places[PLACES - 1].right() < l.files.x);
        assert!(l.more_button.right() <= 640.0 - PAD + 0.01 && l.more_button.y >= l.recent_header.y);
        // Narrow: the folder shortcuts give way to the user's name.
        let n = layout(400.0, 700.0, 4);
        assert!(n.places.len() < PLACES && n.user.w >= 150.0, "{:?} {:?}", n.places, n.user);
        assert!(l.apps_list.bottom() <= l.footer.y);
        // Short screens: fewer rows, nothing overlaps the footer.
        let s = layout(640.0, 380.0, 6);
        assert!(s.pins.len() < 18);
        assert!(s.pins.iter().all(|r| r.bottom() <= s.footer.y + 0.01), "{s:?}");
        assert!(s.recent.iter().all(|r| r.bottom() <= s.footer.y));
    }

    #[test]
    fn list_scrolling() {
        let l = ListLayout::new([true, false, false, true, false]);
        assert_eq!(l.total, LETTER_H * 2.0 + ROW_H * 3.0);
        assert_eq!(l.row_at(0.0, 0.0), Some(0));
        assert_eq!(l.row_at(LETTER_H + 1.0, 0.0), Some(1));
        assert_eq!(l.row_at(1.0, LETTER_H + ROW_H), Some(2));
        assert_eq!(l.row_at(10_000.0, 0.0), None);
        let vp = 100.0;
        assert_eq!(l.clamp(-5.0, vp), 0.0);
        assert_eq!(l.clamp(10_000.0, vp), l.total - vp);
        let s = l.reveal(4, 0.0, vp);
        assert_eq!(s, l.total - vp);
        assert_eq!(l.reveal(0, s, vp), 0.0);
        assert_eq!(l.reveal(1, 0.0, vp), 0.0);
    }

    #[test]
    fn home_navigation() {
        // 8 pins in rows of 6 (6 + 2), then 4 recents in two columns.
        let m = |sel, d| home_move(sel, 8, 6, 4, d);
        assert_eq!(m(0, Dir::Left), 0);
        assert_eq!(m(0, Dir::Right), 1);
        assert_eq!(m(1, Dir::Down), 7);
        assert_eq!(m(4, Dir::Down), 7); // no pin below: last pin
        assert_eq!(m(7, Dir::Down), 8); // into recents (left column)
        assert_eq!(m(6, Dir::Down), 8);
        assert_eq!(m(8, Dir::Down), 10);
        assert_eq!(m(11, Dir::Down), 11);
        assert_eq!(m(9, Dir::Up), 7); // right recent column -> right part of the last pin row (clamped)
        assert_eq!(m(10, Dir::Up), 8);
        assert_eq!(m(7, Dir::Up), 1);
        assert_eq!(m(2, Dir::Up), 2);
        assert_eq!(m(11, Dir::Right), 11);
        assert_eq!(home_move(5, 0, 6, 0, Dir::Down), 0);
        assert_eq!(home_move(0, 0, 6, 3, Dir::Up), 0);
    }

    #[test]
    fn list_navigation_skips_headers() {
        let h = [true, false, false, true, false];
        assert_eq!(list_move(None, &h, true), Some(1));
        assert_eq!(list_move(None, &h, false), Some(4));
        assert_eq!(list_move(Some(1), &h, true), Some(2));
        assert_eq!(list_move(Some(2), &h, true), Some(4));
        assert_eq!(list_move(Some(4), &h, true), Some(4));
        assert_eq!(list_move(Some(4), &h, false), Some(2));
        assert_eq!(list_move(Some(1), &h, false), Some(1));
        assert_eq!(list_move(Some(0), &h, true), Some(1));
        assert_eq!(list_move(Some(3), &h, false), Some(2));
        assert_eq!(list_move(Some(0), &[true], true), None);
    }
}
