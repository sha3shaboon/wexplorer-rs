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

/// Build the buttons: pinned apps first, in their configured order, each
/// carrying its running windows; then the other apps in the order their
/// first window appeared. `pinned_apps` holds the app key of each pinned
/// entry (empty when it could not be resolved; it then never matches).
pub fn build_groups(model: &TaskbarModel, pinned_apps: &[String], combine: Combine) -> Vec<Group> {
    let mut groups: Vec<Group> =
        pinned_apps.iter().enumerate().map(|(i, app)| Group { app: app.clone(), pinned: Some(i), windows: Vec::new() }).collect();
    for item in model.items() {
        let existing = if item.app.is_empty() { None } else { groups.iter_mut().find(|g| g.app == item.app) };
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
                if g.windows.len() <= 1 {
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
    /// Width the weather's text needs (0: no weather island).
    pub weather_width: f32,
    /// Gap between the islands and the screen edge.
    pub margin: f32,
    /// The taskbar is at the top of the screen.
    pub top: bool,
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
    Empty,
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
    if input.islands {
        return islands(input);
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
    let avail_r = end.x - ISLAND_GAP * 2.0;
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
    out.islands = out.weather.into_iter().chain([dock, end]).collect();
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

#[cfg(test)]
mod tests {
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
            weather_width: 0.0,
            margin: 0.0,
            top: false,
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
            weather_width: 0.0,
            margin: 0.0,
            top: false,
        }
    }

    fn all_rects(l: &Layout) -> Vec<Rect> {
        let mut all = vec![l.launcher];
        all.extend(l.search);
        all.extend(&l.buttons);
        all.extend(l.overflow);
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
}
