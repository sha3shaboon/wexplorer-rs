//! Taskbar model (which windows get a button, in what order, in what state)
//! and layout (where everything goes for a given bar size).

use crate::geom::{Point, Rect};

/// Facts about a top-level window, gathered by the platform layer.
#[derive(Debug, Clone, Default)]
pub struct WindowTraits {
    pub visible: bool,
    /// DWM-cloaked: hidden by DWM (suspended UWP apps, other virtual desktops).
    pub cloaked: bool,
    /// `WS_EX_TOOLWINDOW`
    pub tool_window: bool,
    /// `WS_EX_APPWINDOW`: forces a taskbar button.
    pub app_window: bool,
    /// `WS_EX_NOACTIVATE`
    pub no_activate: bool,
    pub has_owner: bool,
    /// One of the shell's own windows.
    pub own: bool,
    pub class_name: String,
}

/// Window classes that never get a button even when they look eligible.
const IGNORED_CLASSES: &[&str] = &["Progman", "WorkerW", "Shell_TrayWnd", "Shell_SecondaryTrayWnd", "Windows.UI.Core.CoreWindow"];

/// The same rules the Windows taskbar uses to decide whether a window has a button.
pub fn wants_button(t: &WindowTraits) -> bool {
    if !t.visible || t.cloaked || t.own {
        return false;
    }
    if IGNORED_CLASSES.contains(&t.class_name.as_str()) {
        return false;
    }
    if t.app_window {
        return true;
    }
    !t.tool_window && !t.has_owner && !t.no_activate
}

pub type WindowId = u64;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TaskItem {
    pub id: WindowId,
    pub title: String,
    pub flashing: bool,
    pub minimized: bool,
}

/// The ordered set of window buttons and the active window.
#[derive(Debug, Default, Clone)]
pub struct TaskbarModel {
    items: Vec<TaskItem>,
    active: Option<WindowId>,
}

impl TaskbarModel {
    pub fn items(&self) -> &[TaskItem] {
        &self.items
    }

    pub fn active(&self) -> Option<WindowId> {
        self.active
    }

    pub fn get(&self, id: WindowId) -> Option<&TaskItem> {
        self.items.iter().find(|i| i.id == id)
    }

    pub fn index_of(&self, id: WindowId) -> Option<usize> {
        self.items.iter().position(|i| i.id == id)
    }

    /// Add a window, or update its title and minimized state. New windows go
    /// to the end. Returns true when something visible changed.
    pub fn upsert(&mut self, id: WindowId, title: &str, minimized: bool) -> bool {
        match self.items.iter_mut().find(|i| i.id == id) {
            Some(item) => {
                let changed = item.title != title || item.minimized != minimized;
                if item.title != title {
                    item.title = title.to_owned();
                }
                item.minimized = minimized;
                changed
            }
            None => {
                self.items.push(TaskItem { id, title: title.to_owned(), flashing: false, minimized });
                true
            }
        }
    }

    pub fn remove(&mut self, id: WindowId) -> bool {
        let before = self.items.len();
        self.items.retain(|i| i.id != id);
        if self.active == Some(id) {
            self.active = None;
        }
        before != self.items.len()
    }

    /// Mark `id` as the foreground window. A window that comes to the front
    /// stops flashing. `None` (or an unknown window) clears the highlight.
    pub fn set_active(&mut self, id: Option<WindowId>) -> bool {
        let id = id.filter(|id| self.get(*id).is_some());
        let mut changed = self.active != id;
        self.active = id;
        if let Some(item) = id.and_then(|id| self.items.iter_mut().find(|i| i.id == id)) {
            changed |= item.flashing;
            item.flashing = false;
        }
        changed
    }

    pub fn set_flashing(&mut self, id: WindowId, flashing: bool) -> bool {
        let is_active = self.active == Some(id);
        match self.items.iter_mut().find(|i| i.id == id) {
            // Like Explorer: the foreground window cannot flash.
            Some(item) if item.flashing != (flashing && !is_active) => {
                item.flashing = flashing && !is_active;
                true
            }
            _ => false,
        }
    }

    /// Replace the whole set from a fresh enumeration, keeping the existing
    /// order for windows that survive. Returns true when anything changed.
    pub fn sync(&mut self, current: &[(WindowId, String, bool)]) -> bool {
        let mut changed = false;
        let before = self.items.len();
        self.items.retain(|i| current.iter().any(|(id, ..)| *id == i.id));
        changed |= before != self.items.len();
        for (id, title, minimized) in current {
            changed |= self.upsert(*id, title, *minimized);
        }
        if self.active.is_some_and(|a| self.get(a).is_none()) {
            self.active = None;
            changed = true;
        }
        changed
    }
}

/// What a click on a window button should do.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ClickAction {
    Minimize,
    Activate,
    RestoreAndActivate,
}

pub fn click_action(item: &TaskItem, active: Option<WindowId>) -> ClickAction {
    if item.minimized {
        ClickAction::RestoreAndActivate
    } else if active == Some(item.id) {
        ClickAction::Minimize
    } else {
        ClickAction::Activate
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct LayoutInput {
    pub width: f32,
    pub height: f32,
    pub pinned: usize,
    pub items: usize,
    /// Width the clock text needs (measured by the renderer).
    pub clock_width: f32,
    pub show_labels: bool,
    pub button_min_width: f32,
    pub button_max_width: f32,
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct Layout {
    pub launcher: Rect,
    pub pinned: Vec<Rect>,
    /// X of the divider between pinned apps and windows, if both exist.
    pub divider_x: Option<f32>,
    /// Rects for the first `items.len()` windows; the rest overflow.
    pub items: Vec<Rect>,
    pub overflow: Option<Rect>,
    pub clock: Rect,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Hit {
    Launcher,
    Pinned(usize),
    Item(usize),
    Overflow,
    Clock,
    Empty,
}

pub const PAD: f32 = 4.0;
const GAP: f32 = 2.0;
const SECTION_GAP: f32 = 8.0;

pub fn layout(input: &LayoutInput) -> Layout {
    let h = (input.height - 2.0 * PAD).max(1.0);
    let y = PAD;
    let mut x = PAD;
    let mut out = Layout { launcher: Rect::new(x, y, h, h), ..Default::default() };
    x += h + SECTION_GAP;

    for _ in 0..input.pinned {
        out.pinned.push(Rect::new(x, y, h, h));
        x += h + GAP;
    }
    if input.pinned > 0 {
        x += SECTION_GAP - GAP;
        if input.items > 0 {
            out.divider_x = Some(x - SECTION_GAP / 2.0);
        }
    }

    let clock_w = (input.clock_width + 2.0 * 3.0 * PAD).min(input.width / 3.0).max(0.0);
    out.clock = Rect::new(input.width - PAD - clock_w, y, clock_w, h);

    let area_start = x;
    let area_end = (out.clock.x - SECTION_GAP).max(area_start);
    let avail = area_end - area_start;
    let (min_w, max_w) =
        if input.show_labels { (input.button_min_width.max(h.min(input.button_max_width)), input.button_max_width.max(h)) } else { (h, h) };

    let n = input.items;
    if n == 0 {
        return out;
    }
    let fits = |count: usize, w: f32| count as f32 * w + (count.saturating_sub(1)) as f32 * GAP <= avail + 0.01;
    if fits(n, min_w) {
        let w = ((avail - (n - 1) as f32 * GAP) / n as f32).clamp(min_w, max_w).floor();
        for i in 0..n {
            out.items.push(Rect::new(area_start + i as f32 * (w + GAP), y, w, h));
        }
    } else {
        // Reserve a square overflow button at the end and fit what we can.
        let room = (avail - h - GAP).max(0.0);
        let visible = ((room + GAP) / (min_w + GAP)).floor() as usize;
        let visible = visible.min(n);
        for i in 0..visible {
            out.items.push(Rect::new(area_start + i as f32 * (min_w + GAP), y, min_w, h));
        }
        let ox = area_start + visible as f32 * (min_w + GAP);
        out.overflow = Some(Rect::new(ox, y, h, h));
    }
    out
}

impl Layout {
    pub fn hit(&self, p: Point) -> Hit {
        if self.launcher.contains(p) {
            return Hit::Launcher;
        }
        if let Some(i) = self.pinned.iter().position(|r| r.contains(p)) {
            return Hit::Pinned(i);
        }
        if let Some(i) = self.items.iter().position(|r| r.contains(p)) {
            return Hit::Item(i);
        }
        if self.overflow.is_some_and(|r| r.contains(p)) {
            return Hit::Overflow;
        }
        if self.clock.contains(p) {
            return Hit::Clock;
        }
        Hit::Empty
    }

    /// Index of the first window that did not get a button.
    pub fn overflow_start(&self) -> usize {
        self.items.len()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn traits() -> WindowTraits {
        WindowTraits { visible: true, class_name: "Notepad".into(), ..Default::default() }
    }

    #[test]
    fn eligibility_rules() {
        assert!(wants_button(&traits()));
        assert!(!wants_button(&WindowTraits { visible: false, ..traits() }));
        assert!(!wants_button(&WindowTraits { cloaked: true, ..traits() }));
        assert!(!wants_button(&WindowTraits { tool_window: true, ..traits() }));
        assert!(!wants_button(&WindowTraits { has_owner: true, ..traits() }));
        assert!(!wants_button(&WindowTraits { no_activate: true, ..traits() }));
        assert!(!wants_button(&WindowTraits { own: true, app_window: true, ..traits() }));
        // WS_EX_APPWINDOW wins over owner/toolwindow.
        assert!(wants_button(&WindowTraits { has_owner: true, tool_window: true, app_window: true, ..traits() }));
        assert!(!wants_button(&WindowTraits { class_name: "Progman".into(), ..traits() }));
    }

    #[test]
    fn model_lifecycle() {
        let mut m = TaskbarModel::default();
        assert!(m.upsert(1, "a", false));
        assert!(m.upsert(2, "b", false));
        assert!(!m.upsert(1, "a", false), "no-op update reports no change");
        assert!(m.upsert(1, "a2", false));
        assert_eq!(m.items().iter().map(|i| i.id).collect::<Vec<_>>(), vec![1, 2]);

        assert!(m.set_active(Some(2)));
        assert!(!m.set_active(Some(2)));
        assert!(m.set_active(Some(99)), "unknown window clears the highlight");
        assert_eq!(m.active(), None);

        m.set_active(Some(2));
        assert!(m.remove(2));
        assert_eq!(m.active(), None);
        assert!(!m.remove(2));
    }

    #[test]
    fn flashing_rules() {
        let mut m = TaskbarModel::default();
        m.upsert(1, "a", false);
        m.upsert(2, "b", false);
        m.set_active(Some(1));
        assert!(!m.set_flashing(1, true), "foreground window never flashes");
        assert!(m.set_flashing(2, true));
        assert!(m.get(2).unwrap().flashing);
        assert!(m.set_active(Some(2)), "activating stops the flash");
        assert!(!m.get(2).unwrap().flashing);
    }

    #[test]
    fn sync_keeps_order_and_drops_gone_windows() {
        let mut m = TaskbarModel::default();
        m.upsert(1, "a", false);
        m.upsert(2, "b", false);
        m.upsert(3, "c", false);
        m.set_active(Some(2));
        let changed = m.sync(&[(3, "c".into(), true), (1, "a".into(), false), (4, "d".into(), false)]);
        assert!(changed);
        assert_eq!(m.items().iter().map(|i| i.id).collect::<Vec<_>>(), vec![1, 3, 4]);
        assert!(m.get(3).unwrap().minimized);
        assert_eq!(m.active(), None);
        assert!(!m.sync(&[(1, "a".into(), false), (3, "c".into(), true), (4, "d".into(), false)]));
    }

    #[test]
    fn click_actions() {
        let item = TaskItem { id: 1, title: String::new(), flashing: false, minimized: false };
        assert_eq!(click_action(&item, Some(1)), ClickAction::Minimize);
        assert_eq!(click_action(&item, Some(2)), ClickAction::Activate);
        let min = TaskItem { minimized: true, ..item };
        assert_eq!(click_action(&min, Some(1)), ClickAction::RestoreAndActivate);
    }

    fn input(items: usize) -> LayoutInput {
        LayoutInput {
            width: 1000.0,
            height: 48.0,
            pinned: 2,
            items,
            clock_width: 60.0,
            show_labels: true,
            button_min_width: 44.0,
            button_max_width: 200.0,
        }
    }

    #[test]
    fn layout_basic() {
        let l = layout(&input(3));
        assert_eq!(l.pinned.len(), 2);
        assert_eq!(l.items.len(), 3);
        assert!(l.overflow.is_none());
        assert!(l.divider_x.is_some());
        assert_eq!(l.items[0].w, 200.0, "few windows get the max width");
        // Nothing overlaps and everything stays inside the bar.
        let mut all = vec![l.launcher];
        all.extend(&l.pinned);
        all.extend(&l.items);
        all.push(l.clock);
        for w in all.windows(2) {
            assert!(w[0].right() <= w[1].x, "{:?} overlaps {:?}", w[0], w[1]);
        }
        assert!(l.clock.right() <= 1000.0);
    }

    #[test]
    fn layout_shrinks_then_overflows() {
        let l = layout(&input(8));
        assert_eq!(l.items.len(), 8);
        assert!(l.items[0].w < 200.0 && l.items[0].w >= 44.0);
        assert!(l.overflow.is_none());

        let l = layout(&input(100));
        assert!(l.items.len() < 100);
        let o = l.overflow.expect("overflow button");
        assert!(o.right() <= l.clock.x, "overflow must not cover the clock");
        assert_eq!(l.overflow_start(), l.items.len());
    }

    #[test]
    fn layout_icons_only() {
        let l = layout(&LayoutInput { show_labels: false, ..input(5) });
        assert!(l.items.iter().all(|r| r.w == r.h));
    }

    #[test]
    fn layout_tiny_bar_does_not_panic() {
        let l = layout(&LayoutInput { width: 10.0, height: 2.0, ..input(50) });
        assert!(l.items.len() <= 50);
    }

    #[test]
    fn hit_testing() {
        let l = layout(&input(3));
        let c = |r: Rect| Point::new(r.x + r.w / 2.0, r.y + r.h / 2.0);
        assert_eq!(l.hit(c(l.launcher)), Hit::Launcher);
        assert_eq!(l.hit(c(l.pinned[1])), Hit::Pinned(1));
        assert_eq!(l.hit(c(l.items[2])), Hit::Item(2));
        assert_eq!(l.hit(c(l.clock)), Hit::Clock);
        assert_eq!(l.hit(Point::new(l.clock.x - 2.0, 24.0)), Hit::Empty);
    }
}
