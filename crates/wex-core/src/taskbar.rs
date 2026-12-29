//! Taskbar model (which windows get a button, in what order, in what state)
//! and layout (where everything goes for a given bar size).

use crate::config::Edge;
use crate::geom::{Point, PxRect, Rect};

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
    if !t.visible || t.cloaked {
        return false;
    }
    // The shell's own windows: only its app windows (folder windows) get one.
    if t.own {
        return t.app_window && !t.tool_window;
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

/// The key windows are grouped by: the explicit AppUserModelID when the app
/// sets one, otherwise the executable path. Case-insensitive.
pub fn app_key(aumid: Option<&str>, exe: Option<&str>) -> String {
    match (aumid.map(str::trim).filter(|s| !s.is_empty()), exe.map(str::trim).filter(|s| !s.is_empty())) {
        (Some(id), _) => format!("aumid:{}", id.to_lowercase()),
        (None, Some(exe)) => format!("exe:{}", exe.replace('/', "\\").to_lowercase()),
        (None, None) => String::new(),
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TaskItem {
    pub id: WindowId,
    pub title: String,
    pub flashing: bool,
    pub minimized: bool,
    /// Grouping key from [`app_key`]; empty when unknown (never grouped).
    pub app: String,
}

/// A window as seen by one enumeration pass.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct WindowInfo {
    pub id: WindowId,
    pub title: String,
    pub minimized: bool,
    pub app: String,
}

/// The ordered set of windows with buttons, and the active window.
#[derive(Debug, Default, Clone, PartialEq)]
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

    /// Add a window, or update it. New windows go to the end. Returns true
    /// when something visible changed.
    pub fn upsert(&mut self, w: &WindowInfo) -> bool {
        match self.items.iter_mut().find(|i| i.id == w.id) {
            Some(item) => {
                let changed = item.title != w.title || item.minimized != w.minimized || item.app != w.app;
                if changed {
                    item.title.clone_from(&w.title);
                    item.app.clone_from(&w.app);
                    item.minimized = w.minimized;
                }
                changed
            }
            None => {
                self.items.push(TaskItem { id: w.id, title: w.title.clone(), flashing: false, minimized: w.minimized, app: w.app.clone() });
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
    pub fn sync(&mut self, current: &[WindowInfo]) -> bool {
        let mut changed = false;
        let before = self.items.len();
        self.items.retain(|i| current.iter().any(|w| w.id == i.id));
        changed |= before != self.items.len();
        for w in current {
            changed |= self.upsert(w);
        }
        if self.active.is_some_and(|a| self.get(a).is_none()) {
            self.active = None;
            changed = true;
        }
        changed
    }
}

/// Whether windows of the same app share one button.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Combine {
    /// One button per app, like Windows 11.
    #[default]
    Always,
    /// One button per window.
    Never,
}

/// Which taskbars show a window's button when there is one per monitor.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ButtonsOn {
    /// Every taskbar shows every window (Windows' default).
    #[default]
    All,
    /// The main taskbar shows every window; the others, their monitor's.
    MainAndOwn,
    /// Each taskbar shows the windows on its own monitor.
    Own,
}

/// Whether a taskbar shows a window. `main`: this is the main taskbar;
/// `here`: the window is on this taskbar's monitor.
pub fn shows_window(mode: ButtonsOn, main: bool, here: bool) -> bool {
    match mode {
        ButtonsOn::All => true,
        ButtonsOn::MainAndOwn => main || here,
        ButtonsOn::Own => here,
    }
}

/// Keep the windows `keep` accepts; drop groups left with neither windows
/// nor a pin (pinned apps show on every taskbar).
pub fn filter_groups(groups: Vec<Group>, mut keep: impl FnMut(WindowId) -> bool) -> Vec<Group> {
    groups
        .into_iter()
        .filter_map(|mut g| {
            g.windows.retain(|w| keep(*w));
            (!g.windows.is_empty() || g.pinned.is_some()).then_some(g)
        })
        .collect()
}

/// One taskbar button: a pinned app, an app's windows, or both.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Group {
    pub app: String,
    /// Index into the configured pinned apps.
    pub pinned: Option<usize>,
    /// Windows in taskbar order.
    pub windows: Vec<WindowId>,
}

impl Group {
    pub fn is_active(&self, model: &TaskbarModel) -> bool {
        model.active().is_some_and(|a| self.windows.contains(&a))
    }

    pub fn is_flashing(&self, model: &TaskbarModel) -> bool {
        self.windows.iter().any(|w| model.get(*w).is_some_and(|i| i.flashing))
    }

    pub fn all_minimized(&self, model: &TaskbarModel) -> bool {
        !self.windows.is_empty() && self.windows.iter().all(|w| model.get(*w).is_some_and(|i| i.minimized))
    }

    pub fn contains(&self, id: WindowId) -> bool {
        self.windows.contains(&id)
    }
}

/// What a pinned entry's button holds: the app keys whose windows it
/// carries (one for an app, several for a taskbar group, none for a folder
/// stack), and whether they stay on its one button even when the taskbar
/// shows a button per window.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Pin {
    pub keys: Vec<String>,
    pub whole: bool,
}

impl Pin {
    /// A pinned app (an empty key, unresolved, never matches).
    pub fn app(key: &str) -> Pin {
        Pin { keys: if key.is_empty() { Vec::new() } else { vec![key.to_string()] }, whole: false }
    }

    /// A taskbar group of these apps.
    pub fn group(keys: Vec<String>) -> Pin {
        Pin { keys: keys.into_iter().filter(|k| !k.is_empty()).collect(), whole: true }
    }

    /// A folder stack: no windows.
    pub fn stack() -> Pin {
        Pin { keys: Vec::new(), whole: true }
    }
}

/// Build the buttons: pinned apps first, in their configured order, each
/// carrying its running windows; then the other apps in the order their
/// first window appeared. `pinned_apps` holds the app key of each pinned
/// entry (empty when it could not be resolved; it then never matches).
pub fn build_groups(model: &TaskbarModel, pinned_apps: &[String], combine: Combine) -> Vec<Group> {
    let pins: Vec<Pin> = pinned_apps.iter().map(|k| Pin::app(k)).collect();
    build_pinned(model, &pins, combine)
}

/// [`build_groups`] for pinned entries that may be taskbar groups or
/// folder stacks.
pub fn build_pinned(model: &TaskbarModel, pins: &[Pin], combine: Combine) -> Vec<Group> {
    let mut groups: Vec<Group> = pins
        .iter()
        .enumerate()
        .map(|(i, pin)| {
            let app = match pin.keys.as_slice() {
                [one] if !pin.whole => one.clone(),
                _ => format!("#pin{i}"),
            };
            Group { app, pinned: Some(i), windows: Vec::new() }
        })
        .collect();
    for item in model.items() {
        let pinned = if item.app.is_empty() { None } else { pins.iter().position(|p| p.keys.contains(&item.app)) };
        let existing = match pinned {
            Some(i) => groups.get_mut(i),
            None if item.app.is_empty() => None,
            None => groups.iter_mut().find(|g| g.pinned.is_none() && g.app == item.app),
        };
        match existing {
            Some(g) => g.windows.push(item.id),
            None => groups.push(Group { app: item.app.clone(), pinned: None, windows: vec![item.id] }),
        }
    }
    if combine == Combine::Never {
        // One button per window; the first window of a pinned app takes its slot.
        groups = groups
            .into_iter()
            .flat_map(|g| {
                if g.windows.len() <= 1 || g.pinned.and_then(|i| pins.get(i)).is_some_and(|p| p.whole) {
                    return vec![g];
                }
                g.windows
                    .iter()
                    .enumerate()
                    .map(|(k, w)| Group { app: g.app.clone(), pinned: if k == 0 { g.pinned } else { None }, windows: vec![*w] })
                    .collect()
            })
            .collect();
    }
    groups
}

/// Index of the button that holds window `id`.
pub fn group_of(groups: &[Group], id: WindowId) -> Option<usize> {
    groups.iter().position(|g| g.contains(id))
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

/// What a left click on a group button should do.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GroupAction {
    /// No windows: start the pinned app.
    Launch,
    /// One window: the classic activate/minimize/restore toggle.
    Window(ClickAction, WindowId),
    /// Several windows: pick one from a list.
    ShowList,
    /// Several windows, cycling (Ctrl+click): bring this one to the front.
    Activate(WindowId),
}

pub fn group_click(g: &Group, model: &TaskbarModel, cycle: bool) -> GroupAction {
    let windows: Vec<&TaskItem> = g.windows.iter().filter_map(|w| model.get(*w)).collect();
    match windows.as_slice() {
        [] => GroupAction::Launch,
        [one] => GroupAction::Window(click_action(one, model.active()), one.id),
        many if cycle => {
            let next = match many.iter().position(|w| model.active() == Some(w.id)) {
                Some(i) => many[(i + 1) % many.len()].id,
                None => many[0].id,
            };
            GroupAction::Activate(next)
        }
        _ => GroupAction::ShowList,
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct LayoutInput {
    pub width: f32,
    pub height: f32,
    /// One entry per button, in order: true when it may carry a label
    /// (it has windows), false for a square pinned-only launcher.
    pub buttons: Vec<bool>,
    /// Visible (not hidden) notification-area icons.
    pub tray_icons: usize,
    /// Width of each built-in indicator (network, volume, ...).
    pub indicators: Vec<f32>,
    /// Width the clock text needs (measured by the renderer).
    pub clock_width: f32,
    pub show_labels: bool,
    pub button_min_width: f32,
    pub button_max_width: f32,
    /// Start and the buttons in the middle (Windows 11), else from the left.
    pub center: bool,
    /// A search button next to Start.
    pub search: bool,
    /// A floating dock: sized to its content, no show-desktop corner.
    pub dock: bool,
    /// Islands: weather at the start, the dock in the middle, status and
    /// the clock at the end, each its own rounded island (see [`islands`]).
    pub islands: bool,
    /// Lens: one capsule in the middle for everything (see [`lens`]).
    pub lens: bool,
    /// Shelf: no bar; the clock at the start, the apps in the middle and
    /// the status icons at the end, straight on the desktop (see [`shelf`]).
    pub shelf: bool,
    /// Width the weather's text needs (0: no weather island).
    pub weather_width: f32,
    /// Gap between the islands and the screen edge.
    pub margin: f32,
    /// The taskbar is at the top of the screen (or, vertical, the left).
    pub top: bool,
    /// The taskbar runs down the left or right edge: `width` is its
    /// thickness and `height` its length; everything stacks top to bottom.
    pub vertical: bool,
    /// Height the clock's lines need (vertical only; measured by the renderer).
    pub clock_height: f32,
    /// Length the live meters need along the bar (0: no meters).
    pub meters_len: f32,
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct Layout {
    pub launcher: Rect,
    pub search: Option<Rect>,
    /// Rects for the first `buttons.len()` buttons; the rest overflow.
    pub buttons: Vec<Rect>,
    pub overflow: Option<Rect>,
    /// Opens the flyout with the tray icons that did not fit.
    pub tray_chevron: Option<Rect>,
    /// Rects for the first `tray.len()` tray icons.
    pub tray: Vec<Rect>,
    pub indicators: Vec<Rect>,
    pub clock: Rect,
    /// The sliver at the far end (Fitts' corner) that shows the desktop.
    pub show_desktop: Rect,
    /// Islands style: the weather pill, the round notifications button,
    /// the pill around the status icons and each island's outline.
    pub weather: Option<Rect>,
    pub bell: Option<Rect>,
    pub status: Option<Rect>,
    pub islands: Vec<Rect>,
    /// The live meters capsule.
    pub meters: Option<Rect>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Hit {
    Launcher,
    Search,
    Button(usize),
    Overflow,
    TrayChevron,
    Tray(usize),
    Indicator(usize),
    Clock,
    ShowDesktop,
    Weather,
    Bell,
    /// The status pill around the indicators (quick settings).
    Status,
    Meters,
    Empty,
}

/// A key while the taskbar has the keyboard (Win+T, Win+B).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NavKey {
    Prev,
    Next,
    First,
    Last,
    /// Enter or Space: what a click does.
    Activate,
    /// Shift+Enter: a new instance.
    ActivateNew,
    /// The menu key or Shift+F10: its menu (a jump list).
    Menu,
    /// Tab: from the apps to the notification area and back.
    Section,
    /// Esc, or any other key: the keyboard goes back to the window.
    Leave,
}

impl NavKey {
    pub const ALL: [NavKey; 9] = [
        NavKey::Prev,
        NavKey::Next,
        NavKey::First,
        NavKey::Last,
        NavKey::Activate,
        NavKey::ActivateNew,
        NavKey::Menu,
        NavKey::Section,
        NavKey::Leave,
    ];
}

/// The two parts of the taskbar the keyboard moves through.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NavSection {
    /// Start, search and the app buttons (Win+T).
    Apps,
    /// The notification area: tray icons, indicators, clock (Win+B).
    Tray,
}

/// The items of `section` in the order they are drawn.
pub fn nav_order(l: &Layout, section: NavSection) -> Vec<Hit> {
    let mut v = Vec::new();
    match section {
        NavSection::Apps => {
            v.push(Hit::Launcher);
            if l.search.is_some() {
                v.push(Hit::Search);
            }
            v.extend((0..l.buttons.len()).map(Hit::Button));
            if l.overflow.is_some() {
                v.push(Hit::Overflow);
            }
        }
        NavSection::Tray => {
            if l.weather.is_some() {
                v.push(Hit::Weather);
            }
            if l.meters.is_some() {
                v.push(Hit::Meters);
            }
            if l.tray_chevron.is_some() {
                v.push(Hit::TrayChevron);
            }
            v.extend((0..l.tray.len()).map(Hit::Tray));
            if l.status.is_some() {
                v.push(Hit::Status);
            } else {
                v.extend((0..l.indicators.len()).map(Hit::Indicator));
            }
            v.push(Hit::Clock);
            if l.bell.is_some() {
                v.push(Hit::Bell);
            }
        }
    }
    v
}

impl Layout {
    /// Where `hit` is drawn.
    pub fn hit_rect(&self, hit: Hit) -> Option<Rect> {
        match hit {
            Hit::Launcher => Some(self.launcher),
            Hit::Search => self.search,
            Hit::Button(i) => self.buttons.get(i).copied(),
            Hit::Overflow => self.overflow,
            Hit::TrayChevron => self.tray_chevron,
            Hit::Tray(i) => self.tray.get(i).copied(),
            Hit::Indicator(i) => self.indicators.get(i).copied(),
            Hit::Clock => Some(self.clock),
            Hit::ShowDesktop => Some(self.show_desktop),
            Hit::Weather => self.weather,
            Hit::Bell => self.bell,
            Hit::Status => self.status,
            Hit::Meters => self.meters,
            Hit::Empty => None,
        }
    }
}

/// Where the keyboard is on the taskbar.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct NavFocus {
    pub section: NavSection,
    pub index: usize,
}

impl NavFocus {
    /// Win+T starts on the first app button (or Start when there is
    /// none); Win+B on the chevron or the first tray item.
    pub fn enter(l: &Layout, section: NavSection) -> NavFocus {
        let order = nav_order(l, section);
        let index = match section {
            NavSection::Apps => order.iter().position(|h| matches!(h, Hit::Button(_))).unwrap_or(0),
            NavSection::Tray => 0,
        };
        NavFocus { section, index }
    }

    /// The item it is on (None if the layout has shrunk under it).
    pub fn hit(&self, l: &Layout) -> Option<Hit> {
        nav_order(l, self.section).get(self.index).copied()
    }

    /// Move for `key`; activation, menus and leaving are the caller's.
    pub fn step(&mut self, l: &Layout, key: NavKey) {
        let n = nav_order(l, self.section).len();
        if n == 0 {
            return;
        }
        self.index = match key {
            NavKey::Prev => (self.index + n - 1) % n,
            NavKey::Next => (self.index + 1) % n,
            NavKey::First => 0,
            NavKey::Last => n - 1,
            NavKey::Section => {
                let other = if self.section == NavSection::Apps { NavSection::Tray } else { NavSection::Apps };
                *self = NavFocus::enter(l, other);
                return;
            }
            _ => self.index.min(n - 1),
        };
    }
}

pub const PAD: f32 = 4.0;
const GAP: f32 = 2.0;
const SECTION_GAP: f32 = 8.0;
/// Width of one notification-area icon slot.
pub const TRAY_SLOT: f32 = 24.0;
pub const SHOW_DESKTOP_W: f32 = 8.0;
/// The tray never takes more than this share of the bar.
const TRAY_MAX_SHARE: f32 = 0.3;

pub fn layout(input: &LayoutInput) -> Layout {
    if input.vertical {
        // Down a side, the lens is the islands' column; the shelf is a bar.
        return if input.islands || input.lens { vertical_islands(input) } else { vertical(input) };
    }
    if input.islands {
        return islands(input);
    }
    if input.lens {
        return lens(input);
    }
    if input.shelf {
        return shelf(input);
    }
    let h = (input.height - 2.0 * PAD).max(1.0);
    let y = PAD;
    let mut out = Layout { launcher: Rect::new(PAD, y, h, h), ..Default::default() };

    if input.search {
        out.search = Some(Rect::new(out.launcher.right() + GAP, y, h, h));
    }
    let start_end = out.search.unwrap_or(out.launcher).right();

    // Right side, from the corner inwards.
    let sd_w = if input.dock { 0.0 } else { SHOW_DESKTOP_W.min(input.width / 4.0).max(0.0) };
    out.show_desktop = Rect::new(input.width - sd_w, 0.0, sd_w, input.height);
    let mut right = if input.dock { input.width - PAD } else { out.show_desktop.x - GAP };
    let clock_w = (input.clock_width + 2.0 * 3.0 * PAD).min(input.width / 3.0).max(0.0);
    out.clock = Rect::new(right - clock_w, y, clock_w, h);
    right = out.clock.x - GAP;
    let mut indicators = Vec::with_capacity(input.indicators.len());
    for w in input.indicators.iter().rev() {
        let w = w.max(0.0);
        indicators.push(Rect::new(right - w, y, w, h));
        right -= w;
    }
    indicators.reverse();
    out.indicators = indicators;
    if !input.indicators.is_empty() {
        right -= GAP;
    }

    let n_tray = input.tray_icons;
    if n_tray > 0 {
        let max_w = if input.dock { f32::MAX } else { (input.width * TRAY_MAX_SHARE).max(TRAY_SLOT * 2.0) };
        let (shown, chevron) = if n_tray as f32 * TRAY_SLOT <= max_w + 0.01 {
            (n_tray, false)
        } else {
            ((((max_w - TRAY_SLOT) / TRAY_SLOT).floor() as usize).min(n_tray), true)
        };
        let start = right - shown as f32 * TRAY_SLOT - if chevron { TRAY_SLOT } else { 0.0 };
        let mut x = start;
        if chevron {
            out.tray_chevron = Some(Rect::new(x, y, TRAY_SLOT, h));
            x += TRAY_SLOT;
        }
        for _ in 0..shown {
            out.tray.push(Rect::new(x, y, TRAY_SLOT, h));
            x += TRAY_SLOT;
        }
        right = start - GAP;
    }
    if input.meters_len > 0.0 {
        let m = Rect::new(right - input.meters_len, y, input.meters_len, h);
        out.meters = Some(m);
        right = m.x - GAP;
    }

    // Buttons fill the space between the launcher and the tray.
    let area_start = start_end + SECTION_GAP;
    let area_end = (right - SECTION_GAP).max(area_start);
    let avail = area_end - area_start;
    let (min_w, max_w) =
        if input.show_labels { (input.button_min_width.max(h.min(input.button_max_width)), input.button_max_width.max(h)) } else { (h, h) };

    let n = input.buttons.len();
    if n == 0 {
        if input.center {
            center_group(&mut out, input.width, area_end);
        }
        return out;
    }
    let n_wide = input.buttons.iter().filter(|w| **w).count();
    let fixed = (n - n_wide) as f32 * h + (n - 1) as f32 * GAP;
    if fixed + n_wide as f32 * min_w <= avail + 0.01 {
        let w = if n_wide > 0 { ((avail - fixed) / n_wide as f32).clamp(min_w, max_w).floor() } else { h };
        let mut x = area_start;
        for &wide in &input.buttons {
            let bw = if wide { w } else { h };
            out.buttons.push(Rect::new(x, y, bw, h));
            x += bw + GAP;
        }
    } else {
        // Reserve a square overflow button at the end and fit what we can.
        let limit = area_start + (avail - h - GAP).max(0.0);
        let mut x = area_start;
        for &wide in &input.buttons {
            let bw = if wide { min_w } else { h };
            if x + bw > limit + 0.01 {
                break;
            }
            out.buttons.push(Rect::new(x, y, bw, h));
            x += bw + GAP;
        }
        out.overflow = Some(Rect::new(x, y, h, h));
    }
    if input.center {
        center_group(&mut out, input.width, area_end);
    }
    out
}

/// Inner padding of an island and the gap between its items.
pub const ISLAND_PAD: f32 = 6.0;
const ISLAND_GAP: f32 = 6.0;
/// The search pill's width in the dock island.
pub const SEARCH_PILL_W: f32 = 116.0;

/// The islands layout: a weather pill at the start, the dock (Start,
/// search, the apps) centred, and the status pill, the clock and the
/// notifications button at the end. Islands float `margin` off the screen
/// edge; between them the desktop shows.
fn islands(input: &LayoutInput) -> Layout {
    let margin = input.margin.max(0.0);
    let ih = (input.height - margin - 4.0).max(24.0);
    let y0 = if input.top { margin } else { input.height - margin - ih };
    let s = ih - 2.0 * ISLAND_PAD;
    let y = y0 + ISLAND_PAD;
    let mut out = Layout::default();

    // End island: [status pill][clock][bell].
    let n_tray = input.tray_icons;
    let ind: f32 = input.indicators.iter().map(|w| w.max(0.0)).sum();
    let tray_shown = n_tray.min(6);
    let tray_chevron = n_tray > tray_shown;
    let status_inner = ind + (tray_shown + tray_chevron as usize) as f32 * TRAY_SLOT;
    let status_w = if status_inner > 0.0 { status_inner + 2.0 * ISLAND_PAD } else { 0.0 };
    let clock_w = input.clock_width + 2.0 * ISLAND_PAD;
    let end_w = ISLAND_PAD + status_w + if status_w > 0.0 { ISLAND_GAP } else { 0.0 } + clock_w + ISLAND_GAP + s + ISLAND_PAD;
    let end = Rect::new(input.width - margin - end_w, y0, end_w, ih);
    let mut x = end.x + ISLAND_PAD;
    if status_w > 0.0 {
        let pill = Rect::new(x, y, status_w, s);
        out.status = Some(pill);
        let mut ix = x + ISLAND_PAD;
        if tray_chevron {
            out.tray_chevron = Some(Rect::new(ix, y, TRAY_SLOT, s));
            ix += TRAY_SLOT;
        }
        for _ in 0..tray_shown {
            out.tray.push(Rect::new(ix, y, TRAY_SLOT, s));
            ix += TRAY_SLOT;
        }
        for w in &input.indicators {
            let w = w.max(0.0);
            out.indicators.push(Rect::new(ix, y, w, s));
            ix += w;
        }
        x += status_w + ISLAND_GAP;
    }
    out.clock = Rect::new(x, y0, clock_w, ih);
    x += clock_w + ISLAND_GAP;
    out.bell = Some(Rect::new(x, y, s, s));
    out.show_desktop = Rect::new(input.width, 0.0, 0.0, 0.0);
    // The meters: an island of their own before the end island.
    let mut meters_island = None;
    let mut end_start = end.x;
    if input.meters_len > 0.0 {
        let w = input.meters_len + 2.0 * ISLAND_PAD;
        let r = Rect::new(end.x - ISLAND_GAP * 2.0 - w, y0, w, ih);
        out.meters = Some(Rect::new(r.x + ISLAND_PAD, y, input.meters_len, s));
        meters_island = Some(r);
        end_start = r.x;
    }

    // Start island: the weather.
    let mut start_end = margin;
    if input.weather_width > 0.0 {
        let w = ISLAND_PAD + s + 8.0 + input.weather_width + 2.0 * ISLAND_PAD;
        let r = Rect::new(margin, y0, w, ih);
        out.weather = Some(r);
        start_end = r.right();
    }

    // The dock, centred between them if it can be.
    let avail_l = start_end + ISLAND_GAP * 2.0;
    let avail_r = end_start - ISLAND_GAP * 2.0;
    let fixed = ISLAND_PAD + s + if input.search { ISLAND_GAP + SEARCH_PILL_W } else { 0.0 } + ISLAND_PAD;
    let n = input.buttons.len();
    let per = s + ISLAND_GAP;
    let room = (avail_r - avail_l - fixed).max(0.0);
    let fits = ((room + 0.01) / per).floor() as usize;
    let (shown, overflow) = if n <= fits { (n, false) } else { (fits.saturating_sub(1), true) };
    let dock_w = fixed + (shown + overflow as usize) as f32 * per;
    let dx = ((input.width - dock_w) / 2.0).clamp(avail_l, (avail_r - dock_w).max(avail_l)).floor();
    let dock = Rect::new(dx, y0, dock_w, ih);
    let mut x = dock.x + ISLAND_PAD;
    out.launcher = Rect::new(x, y, s, s);
    x += s;
    if input.search {
        x += ISLAND_GAP;
        out.search = Some(Rect::new(x, y, SEARCH_PILL_W, s));
        x += SEARCH_PILL_W;
    }
    for _ in 0..shown {
        x += ISLAND_GAP;
        out.buttons.push(Rect::new(x, y, s, s));
        x += s;
    }
    if overflow {
        out.overflow = Some(Rect::new(x + ISLAND_GAP, y, s, s));
    }
    out.islands = out.weather.into_iter().chain([dock]).chain(meters_island).chain([end]).collect();
    out
}

/// Lens: the gap between the apps and the status chip.
pub const LENS_SPLIT: f32 = 10.0;
/// Most tray icons the lens's chip shows before a chevron.
const LENS_TRAY: usize = 4;

/// The lens: one capsule in the middle of the edge, `margin` off it, sized
/// to what it holds: Start, search and the apps, then a chip with the
/// weather, the tray icons, the status icons, the clock and the bell.
/// Too many apps overflow behind a "+n" button; the rest of the strip is
/// the desktop.
fn lens(input: &LayoutInput) -> Layout {
    let margin = input.margin.max(0.0);
    let ih = (input.height - margin - 4.0).max(24.0);
    let y0 = if input.top { margin } else { input.height - margin - ih };
    let s = ih - 2.0 * ISLAND_PAD;
    let y = y0 + ISLAND_PAD;
    let mut out = Layout::default();

    // The chip: [weather][tray][indicators][clock][bell].
    let weather_w = if input.weather_width > 0.0 { (s * 0.75).round() + 4.0 + input.weather_width + ISLAND_PAD } else { 0.0 };
    let n_tray = input.tray_icons;
    let tray_shown = n_tray.min(LENS_TRAY);
    let tray_chevron = n_tray > tray_shown;
    let ind: f32 = input.indicators.iter().map(|w| w.max(0.0)).sum();
    let tray_w = (tray_shown + tray_chevron as usize) as f32 * TRAY_SLOT;
    let clock_w = input.clock_width + 2.0 * ISLAND_PAD;
    let chip_w = ISLAND_PAD + weather_w + tray_w + ind + clock_w + s;
    let meters_w = if input.meters_len > 0.0 { input.meters_len + ISLAND_GAP } else { 0.0 };

    // Start and search, then as many apps as fit.
    let fixed_l = ISLAND_PAD + s + if input.search { ISLAND_GAP + s } else { 0.0 };
    let fixed_r = LENS_SPLIT + meters_w + chip_w + ISLAND_PAD;
    let per = s + ISLAND_GAP;
    let room = (input.width - 2.0 * margin - fixed_l - fixed_r).max(0.0);
    let n = input.buttons.len();
    let fits = ((room + 0.01) / per).floor() as usize;
    let (shown, overflow) = if n <= fits { (n, false) } else { (fits.saturating_sub(1), true) };
    let w = fixed_l + (shown + overflow as usize) as f32 * per + fixed_r;
    let x0 = ((input.width - w) / 2.0).max(margin).floor();
    let capsule = Rect::new(x0, y0, w.min(input.width - 2.0 * margin).max(ih), ih);

    let mut x = x0 + ISLAND_PAD;
    out.launcher = Rect::new(x, y, s, s);
    x += s;
    if input.search {
        x += ISLAND_GAP;
        out.search = Some(Rect::new(x, y, s, s));
        x += s;
    }
    for _ in 0..shown {
        x += ISLAND_GAP;
        out.buttons.push(Rect::new(x, y, s, s));
        x += s;
    }
    if overflow {
        x += ISLAND_GAP;
        out.overflow = Some(Rect::new(x, y, s, s));
        x += s;
    }
    x += LENS_SPLIT;
    if input.meters_len > 0.0 {
        out.meters = Some(Rect::new(x, y, input.meters_len, s));
        x += meters_w;
    }
    let chip = Rect::new(x, y, chip_w, s);
    out.status = Some(chip);
    let mut x = chip.x + ISLAND_PAD;
    if weather_w > 0.0 {
        out.weather = Some(Rect::new(x - ISLAND_PAD, y, weather_w + ISLAND_PAD, s));
        x += weather_w;
    }
    if tray_chevron {
        out.tray_chevron = Some(Rect::new(x, y, TRAY_SLOT, s));
        x += TRAY_SLOT;
    }
    for _ in 0..tray_shown {
        out.tray.push(Rect::new(x, y, TRAY_SLOT, s));
        x += TRAY_SLOT;
    }
    for w in &input.indicators {
        let w = w.max(0.0);
        out.indicators.push(Rect::new(x, y, w, s));
        x += w;
    }
    out.clock = Rect::new(x, y, clock_w, s);
    x += clock_w;
    out.bell = Some(Rect::new(x, y, s, s));
    out.show_desktop = Rect::new(input.width, 0.0, 0.0, 0.0);
    out.islands = vec![capsule];
    out
}

/// The shelf: no bar at all. The clock (with the date) at the start, Start,
/// the apps and search in the middle, the tray, the status icons and the
/// bell at the end, each straight on the desktop over a soft shade.
fn shelf(input: &LayoutInput) -> Layout {
    let h = input.height;
    let s = (h - 2.0 * SHELF_PAD).max(16.0);
    let y = (h - s) / 2.0;
    let mut out = Layout::default();
    let edge = SHELF_EDGE;

    // Start: the clock.
    let clock_w = (input.clock_width + 2.0 * PAD).min(input.width / 3.0).max(0.0);
    out.clock = Rect::new(edge, 0.0, clock_w, h);

    // End, from the corner in: the bell, the status icons, the tray.
    let mut right = input.width - edge;
    let bell = Rect::new(right - s, y, s, s);
    out.bell = Some(bell);
    right = bell.x - GAP;
    let mut indicators = Vec::with_capacity(input.indicators.len());
    for w in input.indicators.iter().rev() {
        let w = w.max(0.0);
        indicators.push(Rect::new(right - w, y, w, s));
        right -= w;
    }
    indicators.reverse();
    out.indicators = indicators;
    let n_tray = input.tray_icons;
    if n_tray > 0 {
        let max_w = (input.width * TRAY_MAX_SHARE).max(TRAY_SLOT * 2.0);
        let (shown, chevron) = if n_tray as f32 * TRAY_SLOT <= max_w + 0.01 {
            (n_tray, false)
        } else {
            ((((max_w - TRAY_SLOT) / TRAY_SLOT).floor() as usize).min(n_tray), true)
        };
        let start = right - GAP - shown as f32 * TRAY_SLOT - if chevron { TRAY_SLOT } else { 0.0 };
        let mut x = start;
        if chevron {
            out.tray_chevron = Some(Rect::new(x, y, TRAY_SLOT, s));
            x += TRAY_SLOT;
        }
        for _ in 0..shown {
            out.tray.push(Rect::new(x, y, TRAY_SLOT, s));
            x += TRAY_SLOT;
        }
        right = start;
    }
    if input.meters_len > 0.0 {
        let m = Rect::new(right - GAP - input.meters_len, y, input.meters_len, s);
        out.meters = Some(m);
        right = m.x;
    }
    out.show_desktop = Rect::new(input.width, 0.0, 0.0, 0.0);

    // The middle: Start, the apps, search; centred on the screen if there is room.
    let avail_l = out.clock.right() + SECTION_GAP * 2.0;
    let avail_r = right - SECTION_GAP * 2.0;
    let per = s + SHELF_GAP;
    // Start, a wider gap, the apps (each with its gap after it), search.
    let fixed = s + SHELF_GAP * 2.0 + if input.search { s } else { -SHELF_GAP };
    let room = (avail_r - avail_l - fixed).max(0.0);
    let n = input.buttons.len();
    let fits = ((room + 0.01) / per).floor() as usize;
    let (shown, overflow) = if n <= fits { (n, false) } else { (fits.saturating_sub(1), true) };
    let mid_w = fixed + (shown + overflow as usize) as f32 * per;
    let x0 = ((input.width - mid_w) / 2.0).clamp(avail_l, (avail_r - mid_w).max(avail_l)).floor();
    let mut x = x0;
    out.launcher = Rect::new(x, y, s, s);
    x += s + SHELF_GAP * 2.0;
    for _ in 0..shown {
        out.buttons.push(Rect::new(x, y, s, s));
        x += per;
    }
    if overflow {
        out.overflow = Some(Rect::new(x, y, s, s));
        x += per;
    }
    if input.search {
        out.search = Some(Rect::new(x, y, s, s));
    }
    out
}

/// The shelf's room above and below its icons, its gap between apps, and
/// how far its ends stay off the screen's corners.
const SHELF_PAD: f32 = 5.0;
const SHELF_GAP: f32 = 8.0;
pub const SHELF_EDGE: f32 = 20.0;

/// Height of a tray icon's row on a vertical bar.
pub const TRAY_ROW: f32 = 28.0;

/// The clock's height on a vertical bar.
fn vertical_clock_h(input: &LayoutInput, s: f32) -> f32 {
    input.clock_height.max(s * 0.75).min(input.height / 3.0).max(0.0)
}

/// A bar down the left or right edge: Start, search and the buttons
/// (squares, no labels) from the top, the tray, the indicators and the
/// clock from the bottom, the show-desktop sliver at the very bottom.
fn vertical(input: &LayoutInput) -> Layout {
    let s = (input.width - 2.0 * PAD).max(1.0);
    let x = PAD;
    let mut out = Layout { launcher: Rect::new(x, PAD, s, s), ..Default::default() };
    if input.search {
        out.search = Some(Rect::new(x, out.launcher.bottom() + GAP, s, s));
    }
    let start_end = out.search.unwrap_or(out.launcher).bottom();

    let sd_h = if input.dock { 0.0 } else { SHOW_DESKTOP_W.min(input.height / 4.0).max(0.0) };
    out.show_desktop = Rect::new(0.0, input.height - sd_h, input.width, sd_h);
    let mut bottom = if input.dock { input.height - PAD } else { out.show_desktop.y - GAP };
    let clock_h = vertical_clock_h(input, s);
    out.clock = Rect::new(x, bottom - clock_h, s, clock_h);
    bottom = out.clock.y - GAP;
    let mut indicators = Vec::with_capacity(input.indicators.len());
    for w in input.indicators.iter().rev() {
        let h = w.max(0.0).min(s);
        indicators.push(Rect::new(x, bottom - h, s, h));
        bottom -= h;
    }
    indicators.reverse();
    out.indicators = indicators;
    if !input.indicators.is_empty() {
        bottom -= GAP;
    }
    let n_tray = input.tray_icons;
    if n_tray > 0 {
        let max_h = if input.dock { f32::MAX } else { (input.height * TRAY_MAX_SHARE).max(TRAY_ROW * 2.0) };
        let (shown, chevron) = if n_tray as f32 * TRAY_ROW <= max_h + 0.01 {
            (n_tray, false)
        } else {
            ((((max_h - TRAY_ROW) / TRAY_ROW).floor() as usize).min(n_tray), true)
        };
        let top = bottom - shown as f32 * TRAY_ROW - if chevron { TRAY_ROW } else { 0.0 };
        let mut y = top;
        if chevron {
            out.tray_chevron = Some(Rect::new(x, y, s, TRAY_ROW));
            y += TRAY_ROW;
        }
        for _ in 0..shown {
            out.tray.push(Rect::new(x, y, s, TRAY_ROW));
            y += TRAY_ROW;
        }
        bottom = top - GAP;
    }
    if input.meters_len > 0.0 {
        let m = Rect::new(x, bottom - input.meters_len, s, input.meters_len);
        out.meters = Some(m);
        bottom = m.y - GAP;
    }

    let area_start = start_end + SECTION_GAP;
    let area_end = (bottom - SECTION_GAP).max(area_start);
    let avail = area_end - area_start;
    let n = input.buttons.len();
    let per = s + GAP;
    let fits = ((avail + GAP + 0.01) / per).floor() as usize;
    let (shown, overflow) = if n <= fits { (n, false) } else { (fits.saturating_sub(1), true) };
    let mut y = area_start;
    for _ in 0..shown {
        out.buttons.push(Rect::new(x, y, s, s));
        y += per;
    }
    if overflow {
        out.overflow = Some(Rect::new(x, y, s, s));
    }
    if input.center {
        let first = out.launcher.y;
        let end = out.overflow.or(out.buttons.last().copied()).or(out.search).unwrap_or(out.launcher).bottom();
        let dy = ((input.height - (end - first)) / 2.0 - first).min(area_end - end).max(0.0).floor();
        if dy > 0.0 {
            let mv = |r: &mut Rect| r.y += dy;
            mv(&mut out.launcher);
            out.search.as_mut().map(mv);
            out.buttons.iter_mut().for_each(mv);
            out.overflow.as_mut().map(mv);
        }
    }
    out
}

/// Height of the weather's text under its icon on a vertical bar.
pub const WEATHER_TEXT_H: f32 = 18.0;

/// Islands down the left or right edge: the weather at the top, the dock
/// in the middle, the status pill, the clock and the bell at the bottom.
/// They float `margin` off the screen edge (and off the ends).
fn vertical_islands(input: &LayoutInput) -> Layout {
    let margin = input.margin.max(0.0);
    let iw = (input.width - margin - 4.0).max(24.0);
    let x0 = if input.top { margin } else { input.width - margin - iw };
    let s = iw - 2.0 * ISLAND_PAD;
    let x = x0 + ISLAND_PAD;
    let mut out = Layout::default();

    // End island: [status pill][clock][bell], from the top down.
    let n_tray = input.tray_icons;
    let ind: f32 = input.indicators.iter().map(|w| w.max(0.0).min(s)).sum();
    let tray_shown = n_tray.min(6);
    let tray_chevron = n_tray > tray_shown;
    let status_inner = ind + (tray_shown + tray_chevron as usize) as f32 * TRAY_ROW;
    let status_h = if status_inner > 0.0 { status_inner + 2.0 * ISLAND_PAD } else { 0.0 };
    let clock_h = input.clock_height.max(s * 0.75) + 2.0 * ISLAND_PAD;
    let end_h = ISLAND_PAD + status_h + if status_h > 0.0 { ISLAND_GAP } else { 0.0 } + clock_h + ISLAND_GAP + s + ISLAND_PAD;
    let end = Rect::new(x0, input.height - margin - end_h, iw, end_h);
    let mut y = end.y + ISLAND_PAD;
    if status_h > 0.0 {
        out.status = Some(Rect::new(x, y, s, status_h));
        let mut iy = y + ISLAND_PAD;
        if tray_chevron {
            out.tray_chevron = Some(Rect::new(x, iy, s, TRAY_ROW));
            iy += TRAY_ROW;
        }
        for _ in 0..tray_shown {
            out.tray.push(Rect::new(x, iy, s, TRAY_ROW));
            iy += TRAY_ROW;
        }
        for w in &input.indicators {
            let h = w.max(0.0).min(s);
            out.indicators.push(Rect::new(x, iy, s, h));
            iy += h;
        }
        y += status_h + ISLAND_GAP;
    }
    out.clock = Rect::new(x0, y, iw, clock_h);
    y += clock_h + ISLAND_GAP;
    out.bell = Some(Rect::new(x, y, s, s));
    out.show_desktop = Rect::new(0.0, input.height, 0.0, 0.0);
    let mut meters_island = None;
    let mut end_start = end.y;
    if input.meters_len > 0.0 {
        let h = input.meters_len + 2.0 * ISLAND_PAD;
        let r = Rect::new(x0, end.y - ISLAND_GAP * 2.0 - h, iw, h);
        out.meters = Some(Rect::new(x, r.y + ISLAND_PAD, s, input.meters_len));
        meters_island = Some(r);
        end_start = r.y;
    }

    // Start island: the weather, its icon over its temperature.
    let mut start_end = margin;
    if input.weather_width > 0.0 {
        let h = ISLAND_PAD + s + WEATHER_TEXT_H + ISLAND_PAD;
        let r = Rect::new(x0, margin, iw, h);
        out.weather = Some(r);
        start_end = r.bottom();
    }

    // The dock, centred between them if it can be.
    let avail_t = start_end + ISLAND_GAP * 2.0;
    let avail_b = end_start - ISLAND_GAP * 2.0;
    let fixed = ISLAND_PAD + s + if input.search { ISLAND_GAP + s } else { 0.0 } + ISLAND_PAD;
    let n = input.buttons.len();
    let per = s + ISLAND_GAP;
    let room = (avail_b - avail_t - fixed).max(0.0);
    let fits = ((room + 0.01) / per).floor() as usize;
    let (shown, overflow) = if n <= fits { (n, false) } else { (fits.saturating_sub(1), true) };
    let dock_h = fixed + (shown + overflow as usize) as f32 * per;
    let dy = ((input.height - dock_h) / 2.0).clamp(avail_t, (avail_b - dock_h).max(avail_t)).floor();
    let dock = Rect::new(x0, dy, iw, dock_h);
    let mut y = dock.y + ISLAND_PAD;
    out.launcher = Rect::new(x, y, s, s);
    y += s;
    if input.search {
        y += ISLAND_GAP;
        out.search = Some(Rect::new(x, y, s, s));
        y += s;
    }
    for _ in 0..shown {
        y += ISLAND_GAP;
        out.buttons.push(Rect::new(x, y, s, s));
        y += s;
    }
    if overflow {
        out.overflow = Some(Rect::new(x, y + ISLAND_GAP, s, s));
    }
    out.islands = out.weather.into_iter().chain([dock]).chain(meters_island).chain([end]).collect();
    out
}

/// Move Start, search and the buttons to the middle of the bar, as far as
/// they can go without running into the tray (which ends at `limit`).
fn center_group(out: &mut Layout, width: f32, limit: f32) {
    let start = out.launcher.x;
    let end = out.overflow.or(out.buttons.last().copied()).or(out.search).unwrap_or(out.launcher).right();
    let dx = ((width - (end - start)) / 2.0 - start).min(limit - end).max(0.0).floor();
    if dx <= 0.0 {
        return;
    }
    let mv = |r: &mut Rect| r.x += dx;
    mv(&mut out.launcher);
    out.search.as_mut().map(mv);
    out.buttons.iter_mut().for_each(mv);
    out.overflow.as_mut().map(mv);
}

/// The length a dock needs along its edge: its width, or on a vertical
/// bar its height (`input.width` is then the thickness).
pub fn natural_length(input: &LayoutInput) -> f32 {
    if !input.vertical {
        return natural_width(input);
    }
    let s = (input.width - 2.0 * PAD).max(1.0);
    let mut h = PAD + s;
    if input.search {
        h += GAP + s;
    }
    let n = input.buttons.len() as f32;
    if n > 0.0 {
        h += n * s + (n - 1.0) * GAP;
    }
    h += 2.0 * SECTION_GAP;
    if input.tray_icons > 0 {
        h += input.tray_icons as f32 * TRAY_ROW + GAP;
    }
    let ind: f32 = input.indicators.iter().map(|w| w.max(0.0).min(s)).sum();
    if ind > 0.0 {
        h += ind + GAP;
    }
    if input.meters_len > 0.0 {
        h += input.meters_len + GAP;
    }
    h + GAP + input.clock_height.max(s * 0.75) + PAD + 1.0
}

/// The width a dock needs to show everything without labels or overflow.
pub fn natural_width(input: &LayoutInput) -> f32 {
    let h = (input.height - 2.0 * PAD).max(1.0);
    let mut w = PAD + h;
    if input.search {
        w += GAP + h;
    }
    let n = input.buttons.len() as f32;
    if n > 0.0 {
        w += n * h + (n - 1.0) * GAP;
    }
    w += 2.0 * SECTION_GAP;
    if input.tray_icons > 0 {
        w += input.tray_icons as f32 * TRAY_SLOT + GAP;
    }
    let ind: f32 = input.indicators.iter().map(|w| w.max(0.0)).sum();
    if ind > 0.0 {
        w += ind + GAP;
    }
    if input.meters_len > 0.0 {
        w += input.meters_len + GAP;
    }
    // Slack for rounding to whole pixels.
    w + GAP + input.clock_width + 2.0 * 3.0 * PAD + PAD + 1.0
}

impl Layout {
    /// The same layout for right-to-left: Start at the right end, the clock
    /// and the show-desktop corner at the left.
    pub fn mirrored(&self, width: f32) -> Layout {
        let m = |r: Rect| crate::access::mirror(r, width);
        Layout {
            launcher: m(self.launcher),
            search: self.search.map(m),
            buttons: self.buttons.iter().map(|r| m(*r)).collect(),
            overflow: self.overflow.map(m),
            tray_chevron: self.tray_chevron.map(m),
            tray: self.tray.iter().map(|r| m(*r)).collect(),
            indicators: self.indicators.iter().map(|r| m(*r)).collect(),
            clock: m(self.clock),
            show_desktop: m(self.show_desktop),
            weather: self.weather.map(m),
            bell: self.bell.map(m),
            status: self.status.map(m),
            islands: self.islands.iter().map(|r| m(*r)).collect(),
            meters: self.meters.map(m),
        }
    }

    pub fn hit(&self, p: Point) -> Hit {
        let find = |rs: &[Rect]| rs.iter().position(|r| r.contains(p));
        if self.launcher.contains(p) {
            Hit::Launcher
        } else if self.search.is_some_and(|r| r.contains(p)) {
            Hit::Search
        } else if let Some(i) = find(&self.buttons) {
            Hit::Button(i)
        } else if self.overflow.is_some_and(|r| r.contains(p)) {
            Hit::Overflow
        } else if self.tray_chevron.is_some_and(|r| r.contains(p)) {
            Hit::TrayChevron
        } else if let Some(i) = find(&self.tray) {
            Hit::Tray(i)
        } else if let Some(i) = find(&self.indicators) {
            Hit::Indicator(i)
        } else if self.clock.contains(p) {
            Hit::Clock
        } else if self.show_desktop.contains(p) {
            Hit::ShowDesktop
        } else if self.weather.is_some_and(|r| r.contains(p)) {
            Hit::Weather
        } else if self.bell.is_some_and(|r| r.contains(p)) {
            Hit::Bell
        } else if self.status.is_some_and(|r| r.contains(p)) {
            Hit::Status
        } else if self.meters.is_some_and(|r| r.contains(p)) {
            Hit::Meters
        } else {
            Hit::Empty
        }
    }

    /// Index of the first button that did not fit.
    pub fn overflow_start(&self) -> usize {
        self.buttons.len()
    }

    /// Index of the first tray icon that did not fit.
    pub fn tray_overflow_start(&self) -> usize {
        self.tray.len()
    }
}

/// Where along the bar a popup goes: a coordinate on the bar's axis (x on
/// a horizontal bar, y on a vertical one) where the popup starts, is
/// centred or ends.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Along {
    Start(i32),
    Center(i32),
    End(i32),
}

/// The top-left of a `w` x `h` popup beside a bar on `edge` (`bar` its
/// screen rect), `gap` away from it, placed `along` the bar.
pub fn beside(edge: Edge, bar: PxRect, w: i32, h: i32, gap: i32, along: Along) -> (i32, i32) {
    let len = if edge.vertical() { h } else { w };
    let a = match along {
        Along::Start(c) => c,
        Along::Center(c) => c - len / 2,
        Along::End(c) => c - len,
    };
    match edge {
        Edge::Bottom => (a, bar.top - gap - h),
        Edge::Top => (a, bar.bottom + gap),
        Edge::Left => (bar.right + gap, a),
        Edge::Right => (bar.left - gap - w, a),
    }
}

/// `pos` moved so a `w` x `h` rect stays inside `area` (as far as it fits).
pub fn clamp_into(pos: (i32, i32), w: i32, h: i32, area: PxRect) -> (i32, i32) {
    (pos.0.clamp(area.left, (area.right - w).max(area.left)), pos.1.clamp(area.top, (area.bottom - h).max(area.top)))
}

/// What is left of a monitor (`bounds`) beside a taskbar's `band` on `edge`.
pub fn free_area(bounds: PxRect, band: PxRect, edge: Edge) -> PxRect {
    let b = bounds;
    match edge {
        Edge::Bottom => PxRect::new(b.left, b.top, b.right, band.top.clamp(b.top, b.bottom)),
        Edge::Top => PxRect::new(b.left, band.bottom.clamp(b.top, b.bottom), b.right, b.bottom),
        Edge::Left => PxRect::new(band.right.clamp(b.left, b.right), b.top, b.right, b.bottom),
        Edge::Right => PxRect::new(b.left, b.top, band.left.clamp(b.left, b.right), b.bottom),
    }
}

/// The strip of `bounds` a bar `thickness` pixels thick takes on `edge`.
pub fn band_of(bounds: PxRect, edge: Edge, thickness: i32) -> PxRect {
    let b = bounds;
    match edge {
        Edge::Bottom => PxRect::new(b.left, b.bottom - thickness, b.right, b.bottom),
        Edge::Top => PxRect::new(b.left, b.top, b.right, b.top + thickness),
        Edge::Left => PxRect::new(b.left, b.top, b.left + thickness, b.bottom),
        Edge::Right => PxRect::new(b.right - thickness, b.top, b.right, b.bottom),
    }
}

/// A dock `len` long and `thickness` thick, `margin` off `edge`, centred
/// along it within `band`.
pub fn dock_rect(band: PxRect, edge: Edge, len: i32, thickness: i32, margin: i32) -> PxRect {
    if edge.vertical() {
        let y = band.top + (band.height() - len) / 2;
        let x = if edge == Edge::Left { band.left + margin } else { band.right - margin - thickness };
        PxRect::new(x, y, x + thickness, y + len)
    } else {
        let x = band.left + (band.width() - len) / 2;
        let y = if edge == Edge::Top { band.top + margin } else { band.bottom - margin - thickness };
        PxRect::new(x, y, x + len, y + thickness)
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn the_keyboard_walks_the_taskbar_in_drawn_order() {
        let r = Rect::new(0.0, 0.0, 10.0, 10.0);
        let l = Layout {
            launcher: r,
            search: Some(r),
            buttons: vec![r; 3],
            overflow: None,
            tray_chevron: Some(r),
            tray: vec![r; 2],
            indicators: vec![r; 2],
            clock: r,
            show_desktop: r,
            weather: None,
            bell: None,
            status: None,
            islands: vec![],
            meters: None,
        };
        let mut f = NavFocus::enter(&l, NavSection::Apps);
        assert_eq!(f.hit(&l), Some(Hit::Button(0)), "Win+T starts on the first app");
        f.step(&l, NavKey::Prev);
        f.step(&l, NavKey::Prev);
        assert_eq!(f.hit(&l), Some(Hit::Launcher));
        f.step(&l, NavKey::Prev);
        assert_eq!(f.hit(&l), Some(Hit::Button(2)), "it wraps round");
        f.step(&l, NavKey::Section);
        assert_eq!(f.hit(&l), Some(Hit::TrayChevron), "Tab goes to the notification area");
        f.step(&l, NavKey::Last);
        assert_eq!(f.hit(&l), Some(Hit::Clock));
        assert_eq!(
            nav_order(&l, NavSection::Tray),
            vec![Hit::TrayChevron, Hit::Tray(0), Hit::Tray(1), Hit::Indicator(0), Hit::Indicator(1), Hit::Clock]
        );
        f.step(&l, NavKey::Section);
        assert_eq!(f, NavFocus { section: NavSection::Apps, index: 2 });
    }

    use super::*;

    #[test]
    fn buttons_on_monitors() {
        use ButtonsOn::*;
        assert!(shows_window(All, false, false));
        assert!(shows_window(MainAndOwn, true, false));
        assert!(!shows_window(MainAndOwn, false, false));
        assert!(shows_window(MainAndOwn, false, true));
        assert!(!shows_window(Own, true, false));
        assert!(shows_window(Own, true, true));
        let groups = vec![
            Group { app: "a".into(), pinned: Some(0), windows: vec![1, 2] },
            Group { app: "b".into(), pinned: None, windows: vec![3] },
            Group { app: "c".into(), pinned: None, windows: vec![4, 5] },
        ];
        let kept = filter_groups(groups, |w| w == 2 || w == 5);
        assert_eq!(kept.len(), 2);
        assert_eq!(kept[0].windows, vec![2]);
        assert_eq!(kept[1].windows, vec![5]);
        let none = filter_groups(kept, |_| false);
        assert_eq!(none.len(), 1, "the pinned app stays");
        assert!(none[0].windows.is_empty());
    }

    #[test]
    fn mirrored_layout_for_rtl() {
        let l = layout(&LayoutInput {
            width: 1000.0,
            height: 48.0,
            buttons: vec![true, true],
            tray_icons: 2,
            indicators: vec![32.0],
            clock_width: 80.0,
            show_labels: false,
            button_min_width: 44.0,
            button_max_width: 200.0,
            center: false,
            search: false,
            dock: false,
            islands: false,
            lens: false,
            shelf: false,
            weather_width: 0.0,
            margin: 0.0,
            top: false,
            vertical: false,
            clock_height: 0.0,
            meters_len: 0.0,
        });
        let m = l.mirrored(1000.0);
        assert!(m.launcher.right() > 990.0 - PAD, "Start at the right end: {:?}", m.launcher);
        assert!(m.show_desktop.x < 1.0);
        assert!(m.clock.right() < l.clock.x);
        assert!(m.buttons[1].x < m.buttons[0].x, "buttons run right to left");
        let p = Point::new(m.launcher.x + 2.0, 24.0);
        assert_eq!(m.hit(p), Hit::Launcher);
        assert_eq!(m.mirrored(1000.0), l);
    }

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
        assert!(!wants_button(&WindowTraits { own: true, ..traits() }));
        assert!(wants_button(&WindowTraits { own: true, app_window: true, ..traits() }));
        assert!(!wants_button(&WindowTraits { own: true, app_window: true, tool_window: true, ..traits() }));
        // WS_EX_APPWINDOW wins over owner/toolwindow.
        assert!(wants_button(&WindowTraits { has_owner: true, tool_window: true, app_window: true, ..traits() }));
        assert!(!wants_button(&WindowTraits { class_name: "Progman".into(), ..traits() }));
    }

    fn win(id: WindowId, app: &str) -> WindowInfo {
        WindowInfo { id, title: format!("w{id}"), minimized: false, app: app.into() }
    }

    #[test]
    fn app_keys() {
        assert_eq!(app_key(Some("Contoso.App"), Some("C:\\x.exe")), "aumid:contoso.app");
        assert_eq!(app_key(None, Some("C:\\Windows\\System32\\Notepad.exe")), "exe:c:\\windows\\system32\\notepad.exe");
        assert_eq!(app_key(Some("  "), Some("c:/a/B.exe")), "exe:c:\\a\\b.exe");
        assert_eq!(app_key(None, None), "");
    }

    #[test]
    fn model_lifecycle() {
        let mut m = TaskbarModel::default();
        assert!(m.upsert(&win(1, "a")));
        assert!(m.upsert(&win(2, "b")));
        assert!(!m.upsert(&win(1, "a")), "no-op update reports no change");
        assert!(m.upsert(&WindowInfo { title: "new".into(), ..win(1, "a") }));
        assert!(m.upsert(&WindowInfo { title: "new".into(), ..win(1, "a2") }), "app key change is a change");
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
        m.upsert(&win(1, "a"));
        m.upsert(&win(2, "b"));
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
        m.upsert(&win(1, "a"));
        m.upsert(&win(2, "a"));
        m.upsert(&win(3, "a"));
        m.set_active(Some(2));
        let changed = m.sync(&[WindowInfo { minimized: true, ..win(3, "a") }, win(1, "a"), win(4, "a")]);
        assert!(changed);
        assert_eq!(m.items().iter().map(|i| i.id).collect::<Vec<_>>(), vec![1, 3, 4]);
        assert!(m.get(3).unwrap().minimized);
        assert_eq!(m.active(), None);
        assert!(!m.sync(&[win(1, "a"), WindowInfo { minimized: true, ..win(3, "a") }, win(4, "a")]));
    }

    #[test]
    fn groups_merge_with_pinned_and_keep_order() {
        let mut m = TaskbarModel::default();
        m.upsert(&win(1, "exe:b"));
        m.upsert(&win(2, "exe:notepad"));
        m.upsert(&win(3, "exe:b"));
        m.upsert(&win(4, ""));
        m.upsert(&win(5, ""));
        let pinned = vec!["exe:cmd".to_owned(), "exe:notepad".to_owned()];
        let g = build_groups(&m, &pinned, Combine::Always);
        let summary: Vec<(Option<usize>, Vec<WindowId>)> = g.iter().map(|g| (g.pinned, g.windows.clone())).collect();
        assert_eq!(
            summary,
            vec![(Some(0), vec![]), (Some(1), vec![2]), (None, vec![1, 3]), (None, vec![4]), (None, vec![5])],
            "pinned first; unknown apps never group"
        );
        assert_eq!(group_of(&g, 3), Some(2));
        assert_eq!(group_of(&g, 99), None);
    }

    #[test]
    fn unresolved_pin_never_matches_unknown_windows() {
        let mut m = TaskbarModel::default();
        m.upsert(&win(1, ""));
        let g = build_groups(&m, &[String::new()], Combine::Always);
        assert_eq!(g.len(), 2);
        assert!(g[0].windows.is_empty());
    }

    #[test]
    fn never_combine_splits_but_keeps_pinned_slot() {
        let mut m = TaskbarModel::default();
        m.upsert(&win(1, "exe:a"));
        m.upsert(&win(2, "exe:a"));
        let g = build_groups(&m, &["exe:a".to_owned()], Combine::Never);
        assert_eq!(g.len(), 2);
        assert_eq!((g[0].pinned, g[0].windows.clone()), (Some(0), vec![1]));
        assert_eq!((g[1].pinned, g[1].windows.clone()), (None, vec![2]));
    }

    #[test]
    fn group_states() {
        let mut m = TaskbarModel::default();
        m.upsert(&win(1, "exe:a"));
        m.upsert(&WindowInfo { minimized: true, ..win(2, "exe:a") });
        let g = &build_groups(&m, &[], Combine::Always)[0];
        assert!(!g.is_active(&m));
        assert!(!g.all_minimized(&m));
        m.set_active(Some(1));
        assert!(g.is_active(&m));
        m.set_flashing(2, true);
        assert!(g.is_flashing(&m));
    }

    #[test]
    fn click_actions() {
        let item = TaskItem { id: 1, title: String::new(), flashing: false, minimized: false, app: String::new() };
        assert_eq!(click_action(&item, Some(1)), ClickAction::Minimize);
        assert_eq!(click_action(&item, Some(2)), ClickAction::Activate);
        let min = TaskItem { minimized: true, ..item };
        assert_eq!(click_action(&min, Some(1)), ClickAction::RestoreAndActivate);
    }

    #[test]
    fn group_click_actions() {
        let mut m = TaskbarModel::default();
        let pinned_only = Group { app: "exe:x".into(), pinned: Some(0), windows: vec![] };
        assert_eq!(group_click(&pinned_only, &m, false), GroupAction::Launch);

        m.upsert(&win(1, "exe:a"));
        let one = Group { app: "exe:a".into(), pinned: None, windows: vec![1] };
        assert_eq!(group_click(&one, &m, false), GroupAction::Window(ClickAction::Activate, 1));
        m.set_active(Some(1));
        assert_eq!(group_click(&one, &m, false), GroupAction::Window(ClickAction::Minimize, 1));

        m.upsert(&win(2, "exe:a"));
        m.upsert(&win(3, "exe:a"));
        let many = Group { app: "exe:a".into(), pinned: None, windows: vec![1, 2, 3] };
        assert_eq!(group_click(&many, &m, false), GroupAction::ShowList);
        assert_eq!(group_click(&many, &m, true), GroupAction::Activate(2), "Ctrl+click cycles to the next window");
        m.set_active(Some(3));
        assert_eq!(group_click(&many, &m, true), GroupAction::Activate(1), "and wraps around");
        m.set_active(None);
        assert_eq!(group_click(&many, &m, true), GroupAction::Activate(1));
    }

    fn input(buttons: Vec<bool>) -> LayoutInput {
        LayoutInput {
            width: 1000.0,
            height: 48.0,
            buttons,
            tray_icons: 3,
            indicators: vec![28.0, 28.0],
            clock_width: 60.0,
            show_labels: true,
            button_min_width: 44.0,
            button_max_width: 200.0,
            center: false,
            search: false,
            dock: false,
            islands: false,
            lens: false,
            shelf: false,
            weather_width: 0.0,
            margin: 0.0,
            top: false,
            vertical: false,
            clock_height: 0.0,
            meters_len: 0.0,
        }
    }

    fn all_rects(l: &Layout) -> Vec<Rect> {
        let mut all = vec![l.launcher];
        all.extend(l.search);
        all.extend(&l.buttons);
        all.extend(l.overflow);
        all.extend(l.meters);
        all.extend(l.tray_chevron);
        all.extend(&l.tray);
        all.extend(&l.indicators);
        all.push(l.clock);
        all.push(l.show_desktop);
        all
    }

    fn assert_ordered(l: &Layout, width: f32) {
        let all = all_rects(l);
        for w in all.windows(2) {
            assert!(w[0].right() <= w[1].x + 0.01, "{:?} overlaps {:?}", w[0], w[1]);
        }
        assert!(l.show_desktop.right() <= width + 0.01);
    }

    #[test]
    fn layout_basic() {
        let l = layout(&input(vec![false, true, true, true]));
        assert_eq!(l.buttons.len(), 4);
        assert!(l.overflow.is_none());
        assert_eq!(l.buttons[0].w, l.buttons[0].h, "pinned-only buttons are square");
        assert_eq!(l.buttons[1].w, 200.0, "few windows get the max width");
        assert_eq!(l.tray.len(), 3);
        assert!(l.tray_chevron.is_none());
        assert_eq!(l.indicators.len(), 2);
        assert_eq!(l.show_desktop.right(), 1000.0);
        assert_eq!(l.show_desktop.h, 48.0, "show-desktop strip spans the full height");
        assert_ordered(&l, 1000.0);
    }

    #[test]
    fn layout_shrinks_then_overflows() {
        let l = layout(&input(vec![true; 8]));
        assert_eq!(l.buttons.len(), 8);
        assert!(l.buttons[0].w < 200.0 && l.buttons[0].w >= 44.0);
        assert!(l.overflow.is_none());

        let l = layout(&input(vec![true; 100]));
        assert!(l.buttons.len() < 100);
        let o = l.overflow.expect("overflow button");
        assert!(o.right() <= l.tray[0].x, "overflow must not cover the tray");
        assert_eq!(l.overflow_start(), l.buttons.len());
        assert_ordered(&l, 1000.0);
    }

    #[test]
    fn layout_tray_overflows_into_chevron() {
        let l = layout(&LayoutInput { tray_icons: 40, ..input(vec![true; 3]) });
        let chevron = l.tray_chevron.expect("chevron");
        assert!(l.tray.len() < 40 && !l.tray.is_empty());
        assert!(chevron.right() <= l.tray[0].x + 0.01, "chevron sits left of the icons");
        assert!(l.tray.len() as f32 * TRAY_SLOT <= 1000.0 * TRAY_MAX_SHARE);
        assert_eq!(l.tray_overflow_start(), l.tray.len());
        assert_ordered(&l, 1000.0);
    }

    #[test]
    fn layout_no_tray_no_indicators() {
        let l = layout(&LayoutInput { tray_icons: 0, indicators: vec![], ..input(vec![true]) });
        assert!(l.tray.is_empty() && l.tray_chevron.is_none() && l.indicators.is_empty());
        assert_ordered(&l, 1000.0);
    }

    #[test]
    fn layout_icons_only() {
        let l = layout(&LayoutInput { show_labels: false, ..input(vec![true; 5]) });
        assert!(l.buttons.iter().all(|r| r.w == r.h));
    }

    #[test]
    fn layout_centered() {
        let i = LayoutInput { show_labels: false, center: true, search: true, ..input(vec![false, true, true]) };
        let l = layout(&i);
        let s = l.search.expect("search button");
        assert_eq!(s.x, l.launcher.right() + GAP);
        let (a, b) = (l.launcher.x, l.buttons[2].right());
        assert!(((a + b) / 2.0 - 500.0).abs() <= 1.0, "group in the middle: {a}..{b}");
        assert_eq!(l.hit(Point::new(s.x + 2.0, 24.0)), Hit::Search);
        assert_ordered(&l, 1000.0);
        // A crowded bar cannot center; it stays clear of the tray.
        let l = layout(&LayoutInput { center: true, ..input(vec![true; 100]) });
        assert!(l.overflow.unwrap().right() <= l.tray[0].x);
        assert_ordered(&l, 1000.0);
        // Nothing open: Start alone in the middle.
        let l = layout(&LayoutInput { center: true, ..input(vec![]) });
        assert!((l.launcher.x + l.launcher.w / 2.0 - 500.0).abs() <= 1.0);
    }

    #[test]
    fn dock_fits_its_content() {
        for n in [0usize, 1, 4, 9] {
            let i = LayoutInput { show_labels: false, search: true, dock: true, ..input(vec![true; n]) };
            let w = natural_width(&i);
            let l = layout(&LayoutInput { width: w.floor(), ..i.clone() });
            assert_eq!(l.buttons.len(), n, "{n} buttons fit in {w}");
            assert!(l.overflow.is_none() && l.tray_chevron.is_none());
            assert_eq!(l.show_desktop.w, 0.0, "no show-desktop corner on a dock");
            assert!(l.clock.right() <= w.floor() - PAD + 0.01);
            let last = l.buttons.last().copied().or(l.search).unwrap();
            assert!(l.tray[0].x - last.right() < 3.0 * SECTION_GAP, "no hole in the middle: {last:?} {:?}", l.tray[0]);
            assert_ordered(&l, w);
        }
    }

    #[test]
    fn islands_float_apart() {
        let i = LayoutInput {
            width: 1280.0,
            height: 56.0,
            islands: true,
            weather_width: 100.0,
            margin: 8.0,
            search: true,
            show_labels: false,
            ..input(vec![true; 6])
        };
        let l = layout(&i);
        assert_eq!(l.islands.len(), 3, "weather, dock, status");
        let (w, dock, end) = (l.islands[0], l.islands[1], l.islands[2]);
        assert_eq!(l.weather, Some(w));
        assert!((w.x - 8.0).abs() < 0.01 && (end.right() - 1272.0).abs() < 0.01, "8 off the edges");
        assert!((dock.bottom() - 48.0).abs() < 0.01, "8 off the bottom");
        assert!(w.right() < dock.x && dock.right() < end.x, "apart: {w:?} {dock:?} {end:?}");
        assert!((dock.x + dock.w / 2.0 - 640.0).abs() <= 1.0, "dock centred");
        assert_eq!(l.buttons.len(), 6);
        assert!(l.launcher.right() < l.search.unwrap().x && l.search.unwrap().right() < l.buttons[0].x);
        let (st, bell) = (l.status.unwrap(), l.bell.unwrap());
        assert!(st.right() < l.clock.x && l.clock.right() < bell.x && bell.right() <= end.right());
        assert!(l.indicators.iter().all(|r| st.contains(Point::new(r.x + r.w / 2.0, r.y + r.h / 2.0))));
        assert_eq!(l.hit(Point::new(w.x + 10.0, w.y + 20.0)), Hit::Weather);
        assert_eq!(l.hit(Point::new(bell.x + 5.0, bell.y + 5.0)), Hit::Bell);
        assert_eq!(l.hit(Point::new(st.x + 2.0, st.y + 5.0)), Hit::Status);
        assert_eq!(l.hit(Point::new(dock.right() + 4.0, 30.0)), Hit::Empty);
        // Top edge: 8 off the top.
        let t = layout(&LayoutInput { top: true, ..i.clone() });
        assert!((t.islands[1].y - 8.0).abs() < 0.01);
        // Too many apps: the dock stops before the end island and overflows.
        let l = layout(&LayoutInput { buttons: vec![true; 80], ..i.clone() });
        assert!(l.overflow.is_some() && l.islands[1].right() < l.islands[2].x);
        // No weather: two islands.
        let l = layout(&LayoutInput { weather_width: 0.0, ..i });
        assert_eq!(l.islands.len(), 2);
        assert!(l.weather.is_none());
    }

    #[test]
    fn lens_is_one_capsule_in_the_middle() {
        let i = LayoutInput {
            width: 1280.0,
            height: 56.0,
            lens: true,
            weather_width: 30.0,
            margin: 8.0,
            search: true,
            show_labels: false,
            ..input(vec![true; 6])
        };
        let l = layout(&i);
        assert_eq!(l.islands.len(), 1, "one capsule");
        let c = l.islands[0];
        assert!((c.x + c.w / 2.0 - 640.0).abs() <= 1.0, "centred: {c:?}");
        assert!((c.bottom() - 48.0).abs() < 0.01, "8 off the bottom");
        assert!(c.w < 700.0, "sized to its content: {c:?}");
        // Everything inside it, in order.
        let chip = l.status.unwrap();
        let inside = |r: Rect| c.contains(Point::new(r.x + 0.5, r.y + 0.5)) && r.right() <= c.right() + 0.01;
        assert!(inside(l.launcher) && inside(chip) && l.buttons.iter().all(|r| inside(*r)));
        assert!(l.launcher.right() < l.search.unwrap().x && l.search.unwrap().right() < l.buttons[0].x);
        assert!(l.buttons[5].right() + LENS_SPLIT <= chip.x + 0.01, "the apps, then the chip");
        let (w, bell) = (l.weather.unwrap(), l.bell.unwrap());
        assert!(chip.x <= w.x && w.right() <= l.indicators[0].x + 0.01, "weather first in the chip");
        assert!(l.indicators[1].right() <= l.clock.x + 0.01 && l.clock.right() <= bell.x + 0.01);
        assert!(bell.right() <= chip.right() + 0.01);
        assert_eq!(l.hit(Point::new(w.x + 8.0, w.y + 8.0)), Hit::Weather);
        assert_eq!(l.hit(Point::new(bell.x + 5.0, bell.y + 5.0)), Hit::Bell);
        assert_eq!(l.hit(Point::new(l.clock.x + 5.0, l.clock.y + 5.0)), Hit::Clock);
        assert_eq!(l.hit(Point::new(c.right() + 20.0, 30.0)), Hit::Empty, "the desktop beside it");
        // Top edge: 8 off the top.
        assert!((layout(&LayoutInput { top: true, ..i.clone() }).islands[0].y - 8.0).abs() < 0.01);
        // Too many apps: it stops at the margins and overflows.
        let l = layout(&LayoutInput { buttons: vec![true; 80], ..i.clone() });
        assert!(l.overflow.is_some());
        assert!(l.islands[0].x >= 8.0 - 0.01 && l.islands[0].right() <= 1272.01, "{:?}", l.islands[0]);
        assert!(l.bell.unwrap().right() <= l.islands[0].right() + 0.01);
        // Many tray icons: a chevron, four shown.
        let l = layout(&LayoutInput { tray_icons: 9, ..i.clone() });
        assert!(l.tray_chevron.is_some() && l.tray.len() == LENS_TRAY);
        // No weather: none in the chip. Right to left: mirrored as a whole.
        assert!(layout(&LayoutInput { weather_width: 0.0, ..i.clone() }).weather.is_none());
        let m = layout(&i).mirrored(1280.0);
        assert!(m.launcher.x > m.bell.unwrap().x, "Start at the right end of the lens");
    }

    #[test]
    fn shelf_has_the_clock_at_the_start_and_the_apps_in_the_middle() {
        let i = LayoutInput { width: 1280.0, height: 56.0, shelf: true, search: true, show_labels: false, ..input(vec![true; 5]) };
        let l = layout(&i);
        assert!(l.islands.is_empty(), "no islands, no bar");
        assert!((l.clock.x - SHELF_EDGE).abs() < 0.01, "clock at the start");
        let first = l.launcher.x;
        let last = l.search.unwrap().right();
        assert!(((first + last) / 2.0 - 640.0).abs() <= 2.0, "apps centred: {first} {last}");
        assert!(l.launcher.right() < l.buttons[0].x && l.buttons[4].right() < l.search.unwrap().x);
        let bell = l.bell.unwrap();
        assert!((bell.right() - (1280.0 - SHELF_EDGE)).abs() < 0.01, "the bell in the far corner");
        assert!(l.tray[2].right() <= l.indicators[0].x + 0.01 && l.indicators[1].right() <= bell.x + 0.01);
        assert!(l.status.is_none() && l.weather.is_none());
        assert_eq!(l.hit(Point::new(l.clock.x + 4.0, 28.0)), Hit::Clock);
        assert_eq!(l.hit(Point::new(bell.x + 4.0, bell.y + 4.0)), Hit::Bell);
        // Crowded: it overflows before reaching the tray.
        let l = layout(&LayoutInput { buttons: vec![true; 90], ..i.clone() });
        assert!(l.overflow.is_some() && l.search.unwrap().right() < l.tray[0].x);
        // Down a side it is a bar.
        let v = layout(&LayoutInput { vertical: true, width: 56.0, height: 900.0, ..i });
        assert!(v.launcher.y < v.clock.y);
    }

    #[test]
    fn layout_tiny_bar_does_not_panic() {
        let l = layout(&LayoutInput { width: 10.0, height: 2.0, tray_icons: 30, ..input(vec![true; 50]) });
        assert!(l.buttons.len() <= 50);
    }

    #[test]
    fn hit_testing() {
        let l = layout(&input(vec![false, true, true]));
        let c = |r: Rect| Point::new(r.x + r.w / 2.0, r.y + r.h / 2.0);
        assert_eq!(l.hit(c(l.launcher)), Hit::Launcher);
        assert_eq!(l.hit(c(l.buttons[2])), Hit::Button(2));
        assert_eq!(l.hit(c(l.tray[1])), Hit::Tray(1));
        assert_eq!(l.hit(c(l.indicators[0])), Hit::Indicator(0));
        assert_eq!(l.hit(c(l.clock)), Hit::Clock);
        assert_eq!(l.hit(Point::new(999.0, 1.0)), Hit::ShowDesktop);
        assert_eq!(l.hit(Point::new(l.buttons[2].right() + 30.0, 24.0)), Hit::Empty);
    }

    fn vertical_input(buttons: usize) -> LayoutInput {
        LayoutInput {
            width: 56.0,
            height: 1000.0,
            show_labels: false,
            vertical: true,
            clock_height: 36.0,
            search: true,
            ..input(vec![true; buttons])
        }
    }

    fn inside(r: Rect, w: f32, h: f32) -> bool {
        r.x >= -0.01 && r.y >= -0.01 && r.right() <= w + 0.01 && r.bottom() <= h + 0.01
    }

    #[test]
    fn vertical_bar_stacks_top_to_bottom() {
        let i = vertical_input(4);
        let l = layout(&i);
        assert!(l.launcher.y < 10.0 && l.launcher.w == l.launcher.h, "Start at the top, square: {:?}", l.launcher);
        let search = l.search.unwrap();
        assert!(search.y > l.launcher.bottom() - 0.01);
        assert_eq!(l.buttons.len(), 4);
        for pair in l.buttons.windows(2) {
            assert!(pair[1].y >= pair[0].bottom(), "buttons stack: {pair:?}");
            assert_eq!(pair[0].x, pair[1].x);
        }
        assert!(l.clock.bottom() <= l.show_desktop.y + 0.01 && l.show_desktop.bottom() > 999.0, "clock above the corner");
        assert!(l.tray.iter().all(|t| t.bottom() <= l.indicators[0].y + 0.01), "tray above the indicators");
        assert!(l.indicators.last().unwrap().bottom() <= l.clock.y + 0.01);
        assert!(l.buttons.last().unwrap().bottom() < l.tray_chevron.or(l.tray.first().copied()).unwrap().y);
        for r in all_rects(&l) {
            assert!(inside(r, i.width, i.height), "{r:?} outside the bar");
        }
        assert!(l.clock.h >= 36.0);
        // Hits land where things are.
        assert_eq!(l.hit(Point::new(28.0, l.buttons[2].y + 5.0)), Hit::Button(2));
        assert_eq!(l.hit(Point::new(28.0, l.clock.y + 5.0)), Hit::Clock);
    }

    #[test]
    fn vertical_bar_overflows_and_centres() {
        let many = layout(&LayoutInput { height: 500.0, ..vertical_input(30) });
        let o = many.overflow.expect("an overflow button");
        assert!(many.buttons.len() < 30 && o.y >= many.buttons.last().unwrap().bottom());
        assert!(o.bottom() < many.tray.first().map_or(many.clock.y, |t| t.y.min(many.tray_chevron.map_or(t.y, |c| c.y))));
        let few = layout(&LayoutInput { center: true, ..vertical_input(2) });
        let mid = (few.launcher.y + few.buttons[1].bottom()) / 2.0;
        assert!((mid - 500.0).abs() < 2.0, "centred along the edge: {mid}");
    }

    #[test]
    fn vertical_tray_gets_a_chevron() {
        let l = layout(&LayoutInput { tray_icons: 40, ..vertical_input(3) });
        assert!(l.tray_chevron.is_some());
        let tray_h: f32 = l.tray.iter().map(|r| r.h).sum::<f32>() + TRAY_ROW;
        assert!(tray_h <= 1000.0 * TRAY_MAX_SHARE + TRAY_ROW + 0.01);
    }

    #[test]
    fn vertical_islands_float_off_their_edge() {
        let base = LayoutInput { width: 64.0, islands: true, margin: 8.0, weather_width: 40.0, ..vertical_input(5) };
        let left = layout(&LayoutInput { top: true, ..base.clone() });
        let right = layout(&LayoutInput { top: false, ..base.clone() });
        assert_eq!(left.islands.len(), 3);
        assert!(left.islands.iter().all(|r| (r.x - 8.0).abs() < 0.01), "8 DIP off the left edge");
        assert!(right.islands.iter().all(|r| (r.right() - 56.0).abs() < 0.01), "8 DIP off the right edge");
        let w = left.weather.unwrap();
        assert!(w.y >= 8.0 && w.bottom() < left.islands[1].y, "weather at the top");
        let end = left.islands[2];
        assert!(end.bottom() <= 992.01, "end island at the bottom");
        assert!(left.bell.unwrap().y > left.clock.y && left.clock.y > left.status.unwrap().y);
        assert_eq!(left.buttons.len(), 5);
        for pair in left.buttons.windows(2) {
            assert!(pair[1].y > pair[0].y);
        }
        let dock = left.islands[1];
        let mid = dock.y + dock.h / 2.0;
        assert!((mid - 500.0).abs() < 2.0, "dock centred: {mid}");
        for r in all_rects(&left) {
            assert!(inside(r, base.width, base.height), "{r:?}");
        }
    }

    #[test]
    fn vertical_dock_length() {
        let i = LayoutInput { dock: true, ..vertical_input(4) };
        let need = natural_length(&i);
        let l = layout(&LayoutInput { height: need, ..i.clone() });
        assert_eq!(l.buttons.len(), 4);
        assert!(l.overflow.is_none());
        assert!(l.buttons.last().unwrap().bottom() <= l.tray[0].y);
        assert!(natural_length(&LayoutInput { vertical: false, ..i.clone() }) == natural_width(&LayoutInput { vertical: false, ..i }));
    }

    #[test]
    fn popups_beside_each_edge() {
        let mon = PxRect::new(0, 0, 1920, 1080);
        let bottom = band_of(mon, Edge::Bottom, 48);
        assert_eq!(bottom, PxRect::new(0, 1032, 1920, 1080));
        assert_eq!(beside(Edge::Bottom, bottom, 300, 200, 12, Along::Start(10)), (10, 1032 - 12 - 200));
        let left = band_of(mon, Edge::Left, 56);
        assert_eq!(beside(Edge::Left, left, 300, 200, 12, Along::Start(10)), (56 + 12, 10));
        assert_eq!(beside(Edge::Left, left, 300, 200, 12, Along::End(1068)), (68, 868));
        let right = band_of(mon, Edge::Right, 56);
        assert_eq!(right.left, 1864);
        assert_eq!(beside(Edge::Right, right, 300, 200, 12, Along::Center(540)), (1864 - 12 - 300, 440));
        let top = band_of(mon, Edge::Top, 48);
        assert_eq!(beside(Edge::Top, top, 300, 200, 12, Along::End(1900)), (1600, 60));
        assert_eq!(clamp_into((-5, 1000), 300, 200, mon), (0, 880));
        assert_eq!(free_area(mon, left, Edge::Left), PxRect::new(56, 0, 1920, 1080));
        assert_eq!(free_area(mon, right, Edge::Right), PxRect::new(0, 0, 1864, 1080));
        assert_eq!(free_area(mon, top, Edge::Top), PxRect::new(0, 48, 1920, 1080));
        assert_eq!(free_area(mon, bottom, Edge::Bottom), PxRect::new(0, 0, 1920, 1032));
        let d = dock_rect(left, Edge::Left, 400, 48, 8);
        assert_eq!(d, PxRect::new(8, 340, 56, 740));
        let d = dock_rect(bottom, Edge::Bottom, 400, 40, 8);
        assert_eq!(d, PxRect::new(760, 1032, 1160, 1072));
    }

    #[test]
    fn groups_hold_their_apps_windows_and_stacks_none() {
        let mut m = TaskbarModel::default();
        for (id, app) in [(1, "cmd"), (2, "notepad"), (3, "cmd"), (4, "paint")] {
            m.upsert(&win(id, app));
        }
        let pins = vec![Pin::app("paint"), Pin::group(vec!["cmd".into(), "notepad".into(), String::new()]), Pin::stack()];
        let g = build_pinned(&m, &pins, Combine::Always);
        assert_eq!(g.len(), 3, "{g:?}");
        assert_eq!(g[0].windows, vec![4]);
        assert_eq!(g[1].windows, vec![1, 2, 3], "the group carries every member's windows");
        assert!(g[2].windows.is_empty() && g[2].pinned == Some(2));
        // Per-window buttons split apps, not groups.
        let never = build_pinned(&m, &[Pin::group(vec!["cmd".into(), "notepad".into()]), Pin::app("paint")], Combine::Never);
        assert_eq!(never[0].windows.len(), 3);
        // An app that is not pinned still gets its own button.
        let only = build_pinned(&m, &[Pin::group(vec!["notepad".into()])], Combine::Always);
        assert_eq!(only.iter().map(|g| g.windows.len()).collect::<Vec<_>>(), vec![1, 2, 1]);
        // The plain form is unchanged.
        assert_eq!(build_groups(&m, &["cmd".to_string()], Combine::Always)[0].windows, vec![1, 3]);
    }

    #[test]
    fn meters_get_a_place_in_every_style() {
        let base = LayoutInput { meters_len: 120.0, ..input(vec![true; 3]) };
        let bar = layout(&base);
        let m = bar.meters.expect("bar meters");
        assert_ordered(&bar, 1000.0);
        assert!(m.right() <= bar.tray_chevron.or(bar.tray.first().copied()).unwrap().x + 0.01);
        assert_eq!(bar.hit(Point::new(m.x + m.w / 2.0, m.y + m.h / 2.0)), Hit::Meters);
        assert!(natural_width(&base) >= natural_width(&input(vec![true; 3])) + 120.0);

        let isl = layout(&LayoutInput { islands: true, margin: 8.0, ..base.clone() });
        let m = isl.meters.expect("island meters");
        assert_eq!(isl.islands.len(), 3, "dock, meters, end");
        assert!(isl.buttons.iter().all(|b| b.right() < m.x), "{:?} {m:?}", isl.buttons);
        assert!(m.right() < isl.status.unwrap().x);

        let v = layout(&LayoutInput { meters_len: 90.0, ..vertical_input(4) });
        let m = v.meters.expect("vertical meters");
        assert!((m.h - 90.0).abs() < 0.01 && v.buttons.iter().all(|b| b.bottom() <= m.y));
        let vi = layout(&LayoutInput { meters_len: 90.0, islands: true, margin: 8.0, ..vertical_input(4) });
        assert!(vi.meters.is_some() && vi.islands.len() == 3);

        let mirrored = bar.mirrored(1000.0);
        assert!(mirrored.meters.unwrap().x < 500.0);
        assert!(layout(&input(vec![true])).meters.is_none());
    }
}
