//! Start: what is pinned, what was used, where everything goes on screen,
//! and how the arrow keys move between items.

use crate::i18n::{tr, tr_fmt};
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
pub const SEARCH_H: f32 = 44.0;
pub const HEADER_H: f32 = 28.0;
pub const CELL_H: f32 = 84.0;
/// A "Jump back in" row.
pub const RECENT_H: f32 = 48.0;
pub const RECENT_COLS: usize = 1;
pub const FOOTER_H: f32 = 68.0;
/// Folder shortcuts next to File Explorer and Settings.
pub const PLACES: usize = 3;
pub const ROW_H: f32 = 40.0;
pub const LETTER_H: f32 = 32.0;
pub const PIN_ROWS: usize = 4;
/// From this width Start has its side panel (today and recent files).
pub const SIDE_MIN_WIDTH: f32 = 600.0;
/// The today card at the top of the side panel.
pub const CARD_H: f32 = 156.0;
/// Round buttons (folders, File Explorer, Settings) and the power buttons.
pub const BUTTON: f32 = 40.0;

/// Where everything goes in a Start window of `width` x `height` DIPs:
/// the main column (greeting, search, pinned apps or a list, the user and
/// the power buttons) and, when wide enough, a side panel (the today card,
/// recent files and folder shortcuts).
#[derive(Debug, Clone, PartialEq)]
pub struct StartLayout {
    pub width: f32,
    pub height: f32,
    /// "Good morning," over the user's name.
    pub greeting: Rect,
    pub name: Rect,
    /// The sparkle button: another colour style.
    pub sparkle: Rect,
    pub search: Rect,
    /// "Pinned" / "All apps" title row.
    pub header: Rect,
    /// "All apps >" (home) or "< Back" (all apps), at the header's right.
    pub header_button: Rect,
    /// Unused in this layout (kept empty).
    pub more_button: Rect,
    pub columns: usize,
    pub pins: Vec<Rect>,
    /// The side panel (empty when Start is too narrow for it).
    pub side: Rect,
    /// Today: the date, the weather and the focus timer.
    pub card: Rect,
    pub focus_chip: Rect,
    /// "Jump back in" and its rows (recent files).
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
    /// Lock, restart and power: one segmented control.
    pub lock: Rect,
    pub restart: Rect,
    pub power: Rect,
    /// Full screen (surface mode): square corners, the content centred.
    pub full: bool,
}

/// The largest Start's content gets when it fills the screen (DIPs).
pub const FULL_MAX_W: f32 = 1180.0;
pub const FULL_MAX_H: f32 = 860.0;
/// A pinned app's cell, roughly, full screen.
pub const FULL_CELL_W: f32 = 112.0;

/// Start filling a `width` x `height` screen (surface mode): the same
/// parts, in a centred area of at most [`FULL_MAX_W`] x [`FULL_MAX_H`],
/// with as many pinned apps to a row as fit.
pub fn layout_full(width: f32, height: f32) -> StartLayout {
    let (w, h) = (width.min(FULL_MAX_W), height.min(FULL_MAX_H));
    let side_w = if w >= SIDE_MIN_WIDTH { (w * 0.36).round().clamp(220.0, 320.0) } else { 0.0 };
    let main_w = w - side_w - 2.0 * PAD;
    let columns = ((main_w / FULL_CELL_W) as usize).clamp(3, 10);
    let mut l = layout(w, h, columns);
    l.offset((width - w) / 2.0, (height - h) / 2.0);
    l.width = width;
    l.height = height;
    l.full = true;
    l
}

impl StartLayout {
    /// Move every part by (dx, dy).
    fn offset(&mut self, dx: f32, dy: f32) {
        let mv = |r: &mut Rect| {
            if r.w > 0.0 || r.h > 0.0 {
                r.x += dx;
                r.y += dy;
            }
        };
        for r in [
            &mut self.greeting,
            &mut self.name,
            &mut self.sparkle,
            &mut self.search,
            &mut self.header,
            &mut self.header_button,
            &mut self.more_button,
            &mut self.side,
            &mut self.card,
            &mut self.focus_chip,
            &mut self.recent_header,
            &mut self.apps_list,
            &mut self.results_list,
            &mut self.footer,
            &mut self.user,
            &mut self.files,
            &mut self.settings,
            &mut self.lock,
            &mut self.restart,
            &mut self.power,
        ] {
            mv(r);
        }
        for r in self.pins.iter_mut().chain(self.recent.iter_mut()).chain(self.places.iter_mut()) {
            mv(r);
        }
    }
}

/// The height Start needs for `pins` pinned apps, no more: as many rows
/// of pins as there are pins (up to [`PIN_ROWS`]), and room for today's
/// card and three recent files beside them.
pub fn natural_height(width: f32, columns: usize, pins: usize) -> f32 {
    let columns = columns.clamp(3, 10);
    let rows = pins.div_ceil(columns).clamp(1, PIN_ROWS);
    // Greeting, name, search and the Pinned header, as `layout` stacks them.
    let grid_y = PAD + 58.0 + 14.0 + SEARCH_H + 16.0 + HEADER_H + 6.0;
    let main = grid_y + rows as f32 * CELL_H + 4.0 + FOOTER_H;
    let side = if width >= SIDE_MIN_WIDTH { 24.0 + CARD_H + 14.0 + HEADER_H + 4.0 + 3.0 * RECENT_H + 8.0 + BUTTON + 26.0 } else { 0.0 };
    main.max(side).ceil()
}

pub fn layout(width: f32, height: f32, columns: usize) -> StartLayout {
    let columns = columns.clamp(3, 10);
    let side_w = if width >= SIDE_MIN_WIDTH { (width * 0.36).round().clamp(220.0, 320.0) } else { 0.0 };
    let side = if side_w > 0.0 { Rect::new(width - side_w - 12.0, 12.0, side_w, (height - 24.0).max(0.0)) } else { Rect::default() };
    let main_r = if side_w > 0.0 { side.x - 20.0 } else { width - PAD };
    let mw = (main_r - PAD).max(0.0);

    let greeting = Rect::new(PAD, PAD - 2.0, (mw - 56.0).max(0.0), 20.0);
    let name = Rect::new(PAD, greeting.bottom(), (mw - 56.0).max(0.0), 40.0);
    let sparkle = Rect::new(main_r - 44.0, PAD + 2.0, 44.0, 44.0);
    let search = Rect::new(PAD, name.bottom() + 14.0, mw, SEARCH_H);
    let header = Rect::new(PAD, search.bottom() + 16.0, mw, HEADER_H);
    let header_button = Rect::new(header.right() - 96.0, header.y + 1.0, 96.0, HEADER_H - 2.0);
    let footer = Rect::new(0.0, height - FOOTER_H, main_r + if side_w > 0.0 { 8.0 } else { PAD }, FOOTER_H);
    let grid_y = header.bottom() + 6.0;
    let cell_w = mw / columns as f32;
    let pin_rows = (((footer.y - grid_y - 4.0).max(0.0) / CELL_H) as usize).clamp(1, PIN_ROWS);
    let pins = (0..pin_rows * columns)
        .map(|i| Rect::new(PAD + (i % columns) as f32 * cell_w, grid_y + (i / columns) as f32 * CELL_H, cell_w, CELL_H))
        .collect::<Vec<_>>();
    let list_bottom = footer.y - 4.0;
    let apps_list = Rect::new(PAD - 8.0, grid_y, mw + 16.0, (list_bottom - grid_y).max(0.0));
    let results_list = Rect::new(PAD - 8.0, header.y, mw + 16.0, (list_bottom - header.y).max(0.0));

    // Footer: the user, then lock | restart | power.
    let (bw, bh) = (46.0, BUTTON);
    let by = footer.y + (FOOTER_H - bh) / 2.0;
    let power = Rect::new(main_r - bw, by, bw, bh);
    let restart = Rect::new(power.x - bw - 2.0, by, bw, bh);
    let lock = Rect::new(restart.x - bw - 2.0, by, bw, bh);
    let user_x = PAD - 8.0;

    let b = BUTTON;
    let (card, focus_chip, recent_header, recent, places, files, settings, user);
    if side_w > 0.0 {
        card = Rect::new(side.x + 12.0, side.y + 12.0, side.w - 24.0, CARD_H);
        focus_chip = Rect::new(card.x + 16.0, card.bottom() - 16.0 - 34.0, (card.w - 32.0).min(150.0), 34.0);
        recent_header = Rect::new(side.x + 18.0, card.bottom() + 14.0, side.w - 36.0, HEADER_H);
        // Folders, File Explorer and Settings along the bottom.
        let row_y = side.bottom() - 14.0 - b;
        let fit = (((side.w - 28.0 + 6.0) / (b + 6.0)) as usize).saturating_sub(2).min(PLACES);
        let at = |k: usize| Rect::new(side.x + 14.0 + k as f32 * (b + 6.0), row_y, b, b);
        places = (0..fit).map(at).collect::<Vec<_>>();
        files = at(fit);
        settings = at(fit + 1);
        let first = recent_header.bottom() + 4.0;
        let rows = (((row_y - 8.0 - first) / RECENT_H).max(0.0) as usize).min(6);
        recent = (0..rows).map(|i| Rect::new(side.x + 8.0, first + i as f32 * RECENT_H, side.w - 16.0, RECENT_H)).collect();
        user = Rect::new(user_x, footer.y + (FOOTER_H - 48.0) / 2.0, (lock.x - 12.0 - user_x).clamp(0.0, 300.0), 48.0);
    } else {
        // Narrow: no side panel; the shortcuts join the footer.
        card = Rect::default();
        focus_chip = Rect::default();
        recent_header = Rect::default();
        recent = Vec::new();
        settings = Rect::new(lock.x - 8.0 - b, by, b, b);
        files = Rect::new(settings.x - b - 2.0, by, b, b);
        let fit = (((files.x - 2.0 - user_x - 160.0) / (b + 2.0)).max(0.0) as usize).min(PLACES);
        places = (0..fit).rev().map(|k| Rect::new(files.x - (k + 1) as f32 * (b + 2.0), by, b, b)).collect();
        let left = places.first().map_or(files.x, |r| r.x);
        user = Rect::new(user_x, footer.y + (FOOTER_H - 48.0) / 2.0, (left - user_x - 8.0).clamp(0.0, 300.0), 48.0);
    }
    StartLayout {
        width,
        height,
        greeting,
        name,
        sparkle,
        search,
        header,
        header_button,
        more_button: Rect::default(),
        columns,
        pins,
        side,
        card,
        focus_chip,
        recent_header,
        recent,
        apps_list,
        results_list,
        footer,
        user,
        places,
        files,
        settings,
        lock,
        restart,
        power,
        full: false,
    }
}

/// How long ago, for "Edited 12 min ago": seconds since.
pub fn ago(secs: u64) -> String {
    let m = secs / 60;
    match secs {
        0..=59 => tr("Just now").into(),
        60..=3599 => tr_fmt("{n} min ago", &[("n", &m)]),
        3600..=86399 => tr_fmt("{n} h ago", &[("n", &(m / 60))]),
        86400..=172799 => tr("Yesterday").into(),
        _ => tr_fmt("{n} days ago", &[("n", &(secs / 86400))]),
    }
}

/// A greeting for the hour of the day.
pub fn greeting(hour: u32) -> &'static str {
    match hour {
        5..=11 => tr("Good morning,"),
        12..=17 => tr("Good afternoon,"),
        _ => tr("Good evening,"),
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

    #[test]
    fn start_is_as_tall_as_its_pins_need() {
        let two = natural_height(760.0, 5, 8);
        let four = natural_height(760.0, 5, 40);
        assert!(two < four && two < 620.0, "{two} {four}");
        // Every pin fits, and the footer stays clear of the last row.
        for n in [1, 5, 6, 12, 20] {
            let h = natural_height(760.0, 5, n);
            let l = layout(760.0, h, 5);
            assert!(l.pins.len() >= n.min(PIN_ROWS * 5), "{n}: {}", l.pins.len());
            assert!(l.pins.last().unwrap().bottom() <= l.footer.y, "{n}");
            assert!(l.recent.len() >= 3, "{n}: {}", l.recent.len());
        }
    }

    #[test]
    fn full_screen_start_centres_its_content() {
        let l = layout_full(1600.0, 1000.0);
        assert!(l.full && l.width == 1600.0 && l.height == 1000.0);
        // The content sits in a centred area of at most FULL_MAX_W x FULL_MAX_H.
        let ox = (1600.0 - FULL_MAX_W) / 2.0;
        assert!(l.search.x >= ox && l.side.right() <= 1600.0 - ox + 0.5);
        assert!(l.footer.bottom() <= 1000.0 - (1000.0 - FULL_MAX_H) / 2.0 + 0.5);
        // More pinned apps to a row than the usual six.
        assert!(l.columns > 6, "{} columns", l.columns);
        // Small screens: no larger than the screen, all on it.
        let s = layout_full(700.0, 500.0);
        assert!(s.pins.iter().all(|r| r.right() <= 700.0 && r.bottom() <= 500.0));
        assert!(!layout(600.0, 700.0, 6).full);
    }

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
        let l = layout(760.0, 620.0, 5);
        assert!(l.side.w > 200.0 && l.side.right() <= 760.0 - 11.9);
        assert!(l.pins.iter().all(|r| r.x >= PAD - 0.01 && r.right() <= l.side.x - 19.9), "pins stay left of the side panel");
        assert!(l.pins.len() >= 15, "{}", l.pins.len());
        assert!(l.pins.iter().all(|r| r.bottom() <= l.footer.y + 0.01));
        assert!(l.search.y > l.name.bottom() && l.header.y > l.search.bottom());
        assert!(l.sparkle.right() <= l.side.x && l.sparkle.x > l.name.x);
        // Side panel: the card, then recent rows, then the shortcuts.
        assert!(l.card.bottom() < l.recent_header.y && l.focus_chip.bottom() <= l.card.bottom());
        assert!(l.recent.len() >= 3, "{}", l.recent.len());
        assert!(l.recent.iter().all(|r| r.bottom() <= l.files.y && l.side.contains(crate::Point::new(r.x + 1.0, r.y + 1.0))));
        assert_eq!(l.places.len(), PLACES);
        assert!(
            l.places.windows(2).all(|w| w[0].right() < w[1].x)
                && l.places[PLACES - 1].right() < l.files.x
                && l.files.right() < l.settings.x
        );
        assert!(l.settings.right() <= l.side.right());
        // Footer: the user, then lock | restart | power.
        assert!(l.user.right() < l.lock.x && l.lock.right() < l.restart.x && l.restart.right() < l.power.x);
        assert!(l.power.right() <= l.side.x);
        assert!(l.apps_list.bottom() <= l.footer.y && l.apps_list.right() <= l.side.x);
        // Narrow: no side panel; the shortcuts join the footer.
        let n = layout(460.0, 700.0, 4);
        assert_eq!(n.side.w, 0.0);
        assert!(n.recent.is_empty());
        assert!(
            n.user.right() <= n.places.first().map_or(n.files.x, |r| r.x)
                && n.files.right() < n.settings.x
                && n.settings.right() < n.lock.x
        );
        // Short screens: fewer rows, nothing overlaps the footer.
        let s = layout(760.0, 380.0, 5);
        assert!(s.pins.len() < l.pins.len());
        assert!(s.pins.iter().all(|r| r.bottom() <= s.footer.y + 0.01), "{s:?}");
    }

    #[test]
    fn times_and_greetings() {
        assert_eq!(ago(5), "Just now");
        assert_eq!(ago(12 * 60 + 5), "12 min ago");
        assert_eq!(ago(3 * 3600), "3 h ago");
        assert_eq!(ago(90_000), "Yesterday");
        assert_eq!(ago(5 * 86400), "5 days ago");
        assert_eq!(greeting(8), "Good morning,");
        assert_eq!(greeting(14), "Good afternoon,");
        assert_eq!(greeting(23), "Good evening,");
        assert_eq!(crate::symbols::for_file("PDF"), crate::symbols::PICTURE_AS_PDF);
        assert_eq!(crate::symbols::for_file(""), crate::symbols::FOLDER);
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
        // 8 pins in rows of 6 (6 + 2), then 3 recent files in one column.
        let m = |sel, d| home_move(sel, 8, 6, 3, d);
        assert_eq!(m(0, Dir::Left), 0);
        assert_eq!(m(0, Dir::Right), 1);
        assert_eq!(m(1, Dir::Down), 7);
        assert_eq!(m(4, Dir::Down), 7); // no pin below: last pin
        assert_eq!(m(7, Dir::Down), 8); // into the recent files
        assert_eq!(m(8, Dir::Down), 9);
        assert_eq!(m(10, Dir::Down), 10);
        assert_eq!(m(8, Dir::Up), 6); // back to the last pin row
        assert_eq!(m(9, Dir::Up), 8);
        assert_eq!(m(7, Dir::Up), 1);
        assert_eq!(m(2, Dir::Up), 2);
        assert_eq!(m(10, Dir::Right), 10);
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
