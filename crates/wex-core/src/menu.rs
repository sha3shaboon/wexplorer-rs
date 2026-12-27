//! Popup menu model: items, layout, keyboard navigation, on-screen placement.

use crate::geom::{Point, Rect};

#[derive(Debug, Clone, PartialEq)]
pub enum MenuItem {
    Action {
        id: u32,
        /// `&` marks the mnemonic character (`"&Run…"`); `&&` is a literal `&`.
        label: String,
        enabled: bool,
        checked: bool,
        /// Right-aligned hint such as `"Win+R"`.
        hint: String,
    },
    /// Opens another menu to the side.
    Submenu {
        label: String,
        enabled: bool,
        items: Vec<MenuItem>,
    },
    Separator,
    /// A section's name, such as an app's "Recent" files or "Tasks".
    Header(String),
}

impl MenuItem {
    pub fn action(id: u32, label: impl Into<String>) -> Self {
        MenuItem::Action { id, label: label.into(), enabled: true, checked: false, hint: String::new() }
    }

    pub fn submenu(label: impl Into<String>, items: Vec<MenuItem>) -> Self {
        MenuItem::Submenu { label: label.into(), enabled: true, items }
    }

    /// The items of a submenu.
    pub fn children(&self) -> Option<&[MenuItem]> {
        match self {
            MenuItem::Submenu { items, .. } => Some(items),
            _ => None,
        }
    }

    pub fn hint(mut self, h: impl Into<String>) -> Self {
        if let MenuItem::Action { hint, .. } = &mut self {
            *hint = h.into();
        }
        self
    }

    pub fn enabled(mut self, on: bool) -> Self {
        if let MenuItem::Action { enabled, .. } | MenuItem::Submenu { enabled, .. } = &mut self {
            *enabled = on;
        }
        self
    }

    pub fn checked(mut self, on: bool) -> Self {
        if let MenuItem::Action { checked, .. } = &mut self {
            *checked = on;
        }
        self
    }

    pub fn is_selectable(&self) -> bool {
        match self {
            MenuItem::Action { enabled, .. } => *enabled,
            MenuItem::Submenu { enabled, items, .. } => *enabled && !items.is_empty(),
            MenuItem::Separator | MenuItem::Header(_) => false,
        }
    }

    pub fn is_submenu(&self) -> bool {
        matches!(self, MenuItem::Submenu { .. })
    }

    pub fn id(&self) -> Option<u32> {
        match self {
            MenuItem::Action { id, .. } => Some(*id),
            _ => None,
        }
    }

    fn label(&self) -> &str {
        match self {
            MenuItem::Action { label, .. } | MenuItem::Submenu { label, .. } => label,
            MenuItem::Separator | MenuItem::Header(_) => "",
        }
    }

    /// Label without mnemonic markers.
    pub fn display_label(&self) -> String {
        match self {
            MenuItem::Header(text) => text.clone(),
            _ => strip_mnemonic(self.label()).0,
        }
    }

    pub fn mnemonic(&self) -> Option<char> {
        strip_mnemonic(self.label()).1
    }
}

/// Drop separators at the ends and in runs, headers with nothing under
/// them, and empty submenus (recursively).
pub fn tidy(items: Vec<MenuItem>) -> Vec<MenuItem> {
    let mut items: Vec<MenuItem> = items
        .into_iter()
        .filter_map(|it| match it {
            MenuItem::Submenu { label, enabled, items } => {
                let items = tidy(items);
                (!items.is_empty()).then_some(MenuItem::Submenu { label, enabled, items })
            }
            other => Some(other),
        })
        .collect();
    // A header followed by nothing, a separator or another header heads
    // nothing; from the end, so a run of them all goes.
    for i in (0..items.len()).rev() {
        if matches!(items[i], MenuItem::Header(_)) && matches!(items.get(i + 1), None | Some(MenuItem::Separator | MenuItem::Header(_))) {
            items.remove(i);
        }
    }
    let mut out: Vec<MenuItem> = Vec::with_capacity(items.len());
    for it in items {
        if it == MenuItem::Separator && matches!(out.last(), None | Some(MenuItem::Separator)) {
            continue;
        }
        out.push(it);
    }
    while out.last() == Some(&MenuItem::Separator) {
        out.pop();
    }
    out
}

/// The item with command `id`, searching submenus too.
pub fn find_id(items: &[MenuItem], id: u32) -> Option<&MenuItem> {
    items.iter().find_map(|it| match it {
        MenuItem::Action { id: i, .. } if *i == id => Some(it),
        MenuItem::Submenu { items, .. } => find_id(items, id),
        _ => None,
    })
}

/// Returns the label without `&` markers and the lowercase mnemonic, if any.
pub fn strip_mnemonic(label: &str) -> (String, Option<char>) {
    let mut out = String::with_capacity(label.len());
    let mut mnemonic = None;
    let mut chars = label.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '&' {
            match chars.next() {
                Some('&') => out.push('&'),
                Some(n) => {
                    if mnemonic.is_none() {
                        mnemonic = n.to_lowercase().next();
                    }
                    out.push(n);
                }
                None => {}
            }
        } else {
            out.push(c);
        }
    }
    (out, mnemonic)
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct MenuMetrics {
    pub row_height: f32,
    pub separator_height: f32,
    /// Padding around the whole menu.
    pub padding: f32,
    /// Horizontal space reserved left of labels (check marks).
    pub gutter: f32,
    pub min_width: f32,
    pub max_width: f32,
    pub hint_gap: f32,
}

impl Default for MenuMetrics {
    fn default() -> Self {
        Self { row_height: 32.0, separator_height: 9.0, padding: 4.0, gutter: 32.0, min_width: 180.0, max_width: 480.0, hint_gap: 32.0 }
    }
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct MenuLayout {
    /// One rect per item, in menu-local DIPs.
    pub rows: Vec<Rect>,
    pub width: f32,
    pub height: f32,
}

/// `label_widths[i]` / `hint_widths[i]` are measured text widths (0 for separators).
pub fn layout(items: &[MenuItem], label_widths: &[f32], hint_widths: &[f32], m: &MenuMetrics) -> MenuLayout {
    let widest = items
        .iter()
        .enumerate()
        .map(|(i, _)| {
            let l = label_widths.get(i).copied().unwrap_or(0.0);
            let h = hint_widths.get(i).copied().unwrap_or(0.0);
            m.gutter + l + if h > 0.0 { m.hint_gap + h } else { 0.0 } + m.gutter / 2.0
        })
        .fold(0.0f32, f32::max);
    let width = (widest + 2.0 * m.padding).clamp(m.min_width, m.max_width);
    let mut y = m.padding;
    let rows = items
        .iter()
        .map(|it| {
            let h = match it {
                MenuItem::Separator => m.separator_height,
                MenuItem::Header(_) => (m.row_height * 0.85).round(),
                _ => m.row_height,
            };
            let r = Rect::new(m.padding, y, width - 2.0 * m.padding, h);
            y += h;
            r
        })
        .collect();
    MenuLayout { rows, width, height: y + m.padding }
}

impl MenuLayout {
    pub fn hit(&self, p: Point) -> Option<usize> {
        self.rows.iter().position(|r| r.contains(p))
    }
}

/// Next selectable item in direction `dir` (+1 down, -1 up), wrapping around.
/// With `from = None`, down starts at the top and up at the bottom.
pub fn next_selectable(items: &[MenuItem], from: Option<usize>, dir: i32) -> Option<usize> {
    let n = items.len();
    if n == 0 || !items.iter().any(MenuItem::is_selectable) {
        return None;
    }
    let mut i = match from {
        Some(i) => i as i64,
        None if dir >= 0 => -1,
        None => n as i64,
    };
    for _ in 0..n {
        i = (i + dir.signum() as i64).rem_euclid(n as i64);
        if items[i as usize].is_selectable() {
            return Some(i as usize);
        }
    }
    None
}

/// Item whose mnemonic is `ch` (case-insensitive), searching after `from` and wrapping.
pub fn find_mnemonic(items: &[MenuItem], ch: char, from: Option<usize>) -> Option<usize> {
    let ch = ch.to_lowercase().next()?;
    let n = items.len();
    let start = from.map(|i| i + 1).unwrap_or(0);
    (0..n).map(|k| (start + k) % n).find(|&i| items[i].is_selectable() && items[i].mnemonic() == Some(ch))
}

/// Place a `w` x `h` popup at `anchor` (top-left corner of the popup) so it
/// stays inside `area`, flipping left/up rather than overlapping the anchor.
pub fn place_popup(anchor: Point, w: f32, h: f32, area: Rect) -> Point {
    let mut x = anchor.x;
    let mut y = anchor.y;
    if x + w > area.right() {
        x = (anchor.x - w).max(area.x);
    }
    if y + h > area.bottom() {
        y = (anchor.y - h).max(area.y);
    }
    Point::new(x.max(area.x).min((area.right() - w).max(area.x)), y.max(area.y))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn items() -> Vec<MenuItem> {
        vec![
            MenuItem::action(1, "&Open"),
            MenuItem::Separator,
            MenuItem::action(2, "Disabled").enabled(false),
            MenuItem::action(3, "&Close window"),
            MenuItem::action(4, "Save && &quit"),
        ]
    }

    #[test]
    fn headers_need_items_under_them() {
        let h = |s: &str| MenuItem::Header(s.into());
        let tidied = tidy(vec![
            h("Empty"),
            MenuItem::Separator,
            h("Tasks"),
            MenuItem::action(1, "Write & mark"),
            h("Also empty"),
            h("Recent"),
            MenuItem::action(2, "a.txt"),
            MenuItem::Separator,
            h("Trailing"),
        ]);
        assert_eq!(tidied, vec![h("Tasks"), MenuItem::action(1, "Write & mark"), h("Recent"), MenuItem::action(2, "a.txt")]);
        // A header is read as written and never selected.
        assert_eq!(h("Q&A").display_label(), "Q&A");
        assert!(!h("x").is_selectable());
        assert_eq!(next_selectable(&tidied, None, 1), Some(1));
    }

    #[test]
    fn mnemonics() {
        assert_eq!(strip_mnemonic("&Run…"), ("Run…".into(), Some('r')));
        assert_eq!(strip_mnemonic("A && B"), ("A & B".into(), None));
        assert_eq!(strip_mnemonic("trailing&"), ("trailing".into(), None));
        let it = items();
        assert_eq!(it[4].display_label(), "Save & quit");
        assert_eq!(find_mnemonic(&it, 'C', None), Some(3));
        assert_eq!(find_mnemonic(&it, 'q', None), Some(4));
        assert_eq!(find_mnemonic(&it, 'd', None), None, "disabled items are skipped");
    }

    #[test]
    fn navigation_skips_separators_and_disabled() {
        let it = items();
        assert_eq!(next_selectable(&it, None, 1), Some(0));
        assert_eq!(next_selectable(&it, Some(0), 1), Some(3));
        assert_eq!(next_selectable(&it, Some(4), 1), Some(0), "wraps");
        assert_eq!(next_selectable(&it, None, -1), Some(4));
        assert_eq!(next_selectable(&it, Some(3), -1), Some(0));
        assert_eq!(next_selectable(&[MenuItem::Separator], None, 1), None);
    }

    #[test]
    fn layout_rows_stack() {
        let it = items();
        let m = MenuMetrics::default();
        let l = layout(&it, &[50.0, 0.0, 60.0, 90.0, 80.0], &[0.0, 0.0, 0.0, 40.0, 0.0], &m);
        assert_eq!(l.rows.len(), 5);
        assert_eq!(l.rows[1].h, m.separator_height);
        assert_eq!(l.rows[2].y, l.rows[1].bottom());
        assert_eq!(l.height, l.rows[4].bottom() + m.padding);
        assert!(l.width >= m.min_width);
        assert_eq!(l.hit(Point::new(10.0, l.rows[3].y + 1.0)), Some(3));
    }

    #[test]
    fn submenus() {
        let sub = MenuItem::submenu("&New", vec![MenuItem::action(7, "Folder")]);
        assert!(sub.is_selectable());
        assert_eq!(sub.id(), None);
        assert_eq!(sub.mnemonic(), Some('n'));
        assert!(!MenuItem::submenu("Empty", vec![]).is_selectable());
        assert!(!sub.clone().enabled(false).is_selectable());
        let items = vec![MenuItem::action(1, "a"), sub];
        assert_eq!(find_id(&items, 7).map(MenuItem::display_label), Some("Folder".into()));
        assert!(find_id(&items, 9).is_none());
    }

    #[test]
    fn tidy_separators() {
        let s = || MenuItem::Separator;
        let items = vec![
            s(),
            MenuItem::action(1, "a"),
            s(),
            s(),
            MenuItem::submenu("x", vec![s()]),
            MenuItem::submenu("y", vec![s(), MenuItem::action(2, "b"), s()]),
            s(),
        ];
        assert_eq!(tidy(items), vec![MenuItem::action(1, "a"), s(), MenuItem::submenu("y", vec![MenuItem::action(2, "b")])]);
    }

    #[test]
    fn popup_stays_on_screen() {
        let area = Rect::new(0.0, 0.0, 1000.0, 800.0);
        assert_eq!(place_popup(Point::new(10.0, 10.0), 200.0, 100.0, area), Point::new(10.0, 10.0));
        // Near the bottom-right: flips up and left.
        assert_eq!(place_popup(Point::new(950.0, 780.0), 200.0, 100.0, area), Point::new(750.0, 680.0));
        // Taller than the screen: pinned to the top.
        assert_eq!(place_popup(Point::new(10.0, 700.0), 200.0, 900.0, area).y, 0.0);
    }
}
