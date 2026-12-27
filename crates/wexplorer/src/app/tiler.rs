//! Tiling (M30b): the shell side of `wex_core::tiling`.
//!
//! One switch (`[tiling] enabled`, Win+Shift+E, quick settings, the
//! palette) for every desktop and monitor. Each monitor of each virtual
//! desktop is a [`Space`]. Windows join when they appear (on the space
//! that had the focus, as in i3), leave when they close, minimise or are
//! hidden, and follow when moved to another desktop. Placing is
//! asynchronous (`SWP_ASYNCWINDOWPOS`), so a hung app can never stall the
//! shell, and on the visible frame, so windows meet gap to gap. When
//! tiling stops, every window goes back where it was before.

use std::collections::{HashMap, HashSet};

use windows::Win32::Foundation::{HWND, LPARAM, POINT, RECT, WPARAM};
use windows::Win32::Graphics::Gdi::{MonitorFromPoint, MonitorFromWindow, HMONITOR, MONITOR_DEFAULTTONEAREST};
use windows::Win32::UI::WindowsAndMessaging::*;

use wex_core::geom::PxRect;
use wex_core::i18n::tr;
use wex_core::tiling::{self, Deco, Dir, Metrics, Space, TileCmd, TilingConfig, WinId, WinTraits};
use wex_core::Rect;
use wex_win::backdrop;
use wex_win::window::{self, MonitorInfo};

use super::launch::Origin;
use super::osd::OsdKind;
use super::shell::Shell;
use super::{log, sysactions, tracker, winkey};

/// One monitor of one virtual desktop.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct SpaceKey {
    pub desk: u128,
    pub mon: isize,
}

#[derive(Default)]
pub struct TileState {
    pub spaces: HashMap<SpaceKey, Space>,
    /// Each managed window's space.
    pub homes: HashMap<isize, SpaceKey>,
    /// Where each window was before tiling took it.
    before: HashMap<isize, PxRect>,
    /// The visible frame each window was last given.
    placed: HashMap<isize, PxRect>,
    /// Windows last placed behind another (a background tab, a column out
    /// of view): raised when they're shown again.
    behind: HashSet<isize>,
    /// The space that had the focus last: new windows open there.
    pub last: Option<SpaceKey>,
    /// In i3's resize mode.
    pub resize: bool,
    /// The desktop in view, as last seen (asking Windows is a COM call).
    pub cur_desk: u128,
    /// Title bars of tabbed and stacked containers, by space.
    pub decos: HashMap<SpaceKey, Vec<Deco>>,
    /// Windows placed so far (the self-test's count).
    pub moves: u64,
    /// The outline, the title bars and the moves under way.
    pub view: super::tileview::TileView,
}

fn id(h: HWND) -> isize {
    h.0 as isize
}

fn hwnd(k: isize) -> HWND {
    HWND(k as *mut _)
}

fn win(k: isize) -> WinId {
    k as WinId
}

pub fn hwnd_of(w: WinId) -> HWND {
    hwnd(w as isize)
}

fn to_rect(r: PxRect) -> Rect {
    Rect::new(r.left as f32, r.top as f32, r.width() as f32, r.height() as f32)
}

fn to_px(r: Rect) -> PxRect {
    PxRect::new(r.x.round() as i32, r.y.round() as i32, (r.x + r.w).round() as i32, (r.y + r.h).round() as i32)
}

fn near(a: PxRect, b: PxRect, tol: i32) -> bool {
    (a.left - b.left).abs() <= tol && (a.top - b.top).abs() <= tol && (a.right - b.right).abs() <= tol && (a.bottom - b.bottom).abs() <= tol
}

fn mon_info(mon: isize) -> Option<MonitorInfo> {
    window::monitor_info(HMONITOR(mon as *mut _))
}

fn mon_of(h: HWND) -> isize {
    unsafe { MonitorFromWindow(h, MONITOR_DEFAULTTONEAREST) }.0 as isize
}

fn window_rect(h: HWND) -> Option<PxRect> {
    let mut r = RECT::default();
    unsafe { GetWindowRect(h, &mut r) }.ok()?;
    Some(window::px_rect(r))
}

fn alive(h: HWND) -> bool {
    unsafe { IsWindow(Some(h)).as_bool() }
}

/// What tiling needs to know of a window to decide whether it floats.
pub fn win_traits(h: HWND) -> WinTraits {
    unsafe {
        let style = WINDOW_STYLE(GetWindowLongPtrW(h, GWL_STYLE) as u32);
        let ex = WINDOW_EX_STYLE(GetWindowLongPtrW(h, GWL_EXSTYLE) as u32);
        let owner = GetWindow(h, GW_OWNER).unwrap_or_default();
        let exe = wex_win::icons::window_exe(h)
            .and_then(|p| std::path::Path::new(&p).file_name().map(|f| f.to_string_lossy().to_lowercase()))
            .unwrap_or_default();
        WinTraits {
            exe,
            class: tracker::class_name(h),
            title: tracker::title(h),
            owned: !owner.is_invalid(),
            resizable: style.contains(WS_THICKFRAME),
            tool: ex.contains(WS_EX_TOOLWINDOW),
            popup: style.contains(WS_POPUP) && !style.contains(WS_CAPTION),
            min_w: 0.0,
            min_h: 0.0,
        }
    }
}

thread_local! {
    /// Placements of our own windows, waiting for the shell's state to be
    /// free (placing one sends it WM_SIZE, which it must handle).
    static PENDING: std::cell::RefCell<Vec<(isize, PxRect, bool, bool)>> = const { std::cell::RefCell::new(Vec::new()) };
}

/// Place the shell's own windows tiling moved (see [`PENDING`]).
pub fn apply_pending() {
    let all = PENDING.with(|p| std::mem::take(&mut *p.borrow_mut()));
    for (k, r, shown, raise) in all {
        place_now(hwnd(k), r, shown, raise);
    }
}

fn own_window(h: HWND) -> bool {
    let mut pid = 0u32;
    unsafe { GetWindowThreadProcessId(h, Some(&mut pid)) };
    pid == std::process::id()
}

/// Put `h`'s visible frame at `visible`; behind the others if not `shown`,
/// raised above them if it was behind.
pub fn place(h: HWND, visible: PxRect, shown: bool, raise: bool) {
    if own_window(h) {
        PENDING.with(|p| {
            let mut p = p.borrow_mut();
            p.retain(|x| x.0 != id(h));
            p.push((id(h), visible, shown, raise));
        });
        return;
    }
    place_now(h, visible, shown, raise);
}

fn place_now(h: HWND, visible: PxRect, shown: bool, raise: bool) {
    unsafe {
        if IsZoomed(h).as_bool() {
            let _ = ShowWindow(h, SW_RESTORE);
        }
    }
    let (Some(outer), Some(seen)) = (window_rect(h), backdrop::visible_bounds(h)) else { return };
    // The invisible resize borders round the visible frame.
    let (l, t, r, b) = (seen.left - outer.left, seen.top - outer.top, outer.right - seen.right, outer.bottom - seen.bottom);
    let (after, z) = if !shown {
        (Some(HWND_BOTTOM), SET_WINDOW_POS_FLAGS(0))
    } else if raise {
        (Some(HWND_TOP), SET_WINDOW_POS_FLAGS(0))
    } else {
        (None, SWP_NOZORDER)
    };
    unsafe {
        let _ = SetWindowPos(
            h,
            after,
            visible.left - l,
            visible.top - t,
            visible.width() + l + r,
            visible.height() + t + b,
            SWP_NOACTIVATE | SWP_ASYNCWINDOWPOS | SWP_NOOWNERZORDER | z,
        );
    }
}

/// Whether `exe` is on the PATH (app execution aliases such as wt.exe are:
/// WindowsApps is on it).
fn on_path(exe: &str) -> bool {
    std::env::var_os("PATH").is_some_and(|p| std::env::split_paths(&p).any(|d| d.join(exe).exists()))
}

impl Shell {
    /// Whether tiling decides `h`'s size (tiled, not floating): our own
    /// windows then drop their minimum size, or they would stay wider
    /// than their tile and cover a neighbour.
    pub fn tile_sizes(&self, h: HWND) -> bool {
        let k = h.0 as isize;
        self.tiling_on()
            && self.tiling.homes.get(&k).and_then(|key| self.tiling.spaces.get(key)).is_some_and(|sp| !sp.is_floating(k as WinId))
    }

    pub fn tiling_on(&self) -> bool {
        self.cfg.tiling.enabled
    }

    fn current_desk(&mut self) -> u128 {
        let d = self.vdesks().and_then(|v| v.current()).map(|d| d.id.to_u128()).unwrap_or(0);
        self.tiling.cur_desk = d;
        d
    }

    /// The desktop a window is on (the current one if Windows won't say).
    fn window_desk(&mut self, h: HWND) -> u128 {
        match self.vdesks().and_then(|v| v.window_desktop(h)).map(|g| g.to_u128()) {
            Some(d) => d,
            None => self.current_desk(),
        }
    }

    fn tile_metrics(&self, mi: &MonitorInfo) -> Metrics {
        self.cfg.tiling.metrics(mi.dpi as f32 / 96.0)
    }

    fn tile_note(&mut self, text: String) {
        self.show_osd(OsdKind::Note(wex_core::symbols::SPACE_DASHBOARD, text));
    }

    /// Tiling turned on or off, or its settings changed (from the config).
    pub fn tiling_config_changed(&mut self, was: &TilingConfig) {
        winkey::set_tiling(self.cfg.tiling.enabled);
        match (was.enabled, self.cfg.tiling.enabled) {
            (false, true) => self.tile_start(true),
            (true, false) => self.tile_stop(true),
            (true, true) if *was != self.cfg.tiling => {
                // New rules decide new windows; gaps and the like apply now.
                self.tiling.placed.clear();
                self.tile_arrange_all();
            }
            _ => {}
        }
    }

    /// Turn tiling on or off, through the config file like Settings does.
    pub fn set_tiling_enabled(&mut self, on: bool) {
        let v = if on { "true" } else { "false" };
        if !self.edit_config_text(|t| wex_core::config::set_value(t, "tiling", "enabled", v), &format!("tiling.enabled = {v}")) {
            // No config file to write (a read-only one): for this session.
            let was = self.cfg.tiling.clone();
            self.cfg.tiling.enabled = on;
            self.cfg_raw.tiling.enabled = on;
            self.tiling_config_changed(&was);
        }
    }

    /// Take every window there is (back to front, so the one in front
    /// keeps the focus) and arrange them.
    pub fn tile_start(&mut self, announce: bool) {
        self.tile_view_clear();
        self.tiling = TileState::default();
        self.current_desk();
        let mut hs = tracker::enumerate(self.own_pid);
        hs.reverse();
        let fg = unsafe { GetForegroundWindow() };
        for h in hs {
            self.tile_take(h, false);
        }
        if let Some(key) = self.tiling.homes.get(&id(fg)).copied() {
            if let Some(sp) = self.tiling.spaces.get_mut(&key) {
                sp.focus(win(id(fg)));
            }
            self.tiling.last = Some(key);
        }
        self.tile_arrange_all();
        log::info(&format!("tiling on: {} window(s) in {} space(s)", self.tiling.homes.len(), self.tiling.spaces.len()));
        if announce {
            self.tile_note(tr("Tiling on. Win+Shift+E turns it off").to_string());
        }
    }

    /// Let every window go, back where it was before tiling took it.
    pub fn tile_stop(&mut self, announce: bool) {
        self.tile_view_clear();
        let st = std::mem::take(&mut self.tiling);
        for (k, r) in &st.before {
            let h = hwnd(*k);
            if st.homes.contains_key(k) && alive(h) && !unsafe { IsIconic(h).as_bool() } {
                place(h, *r, true, false);
            }
        }
        log::info(&format!("tiling off: {} window(s) back in place", st.homes.len()));
        if announce {
            self.tile_note(tr("Tiling off").to_string());
        }
    }

    /// Manage `h` if it should be: on the space that had the focus when
    /// `follow_focus` (a window just opened), else its own monitor's.
    fn tile_take(&mut self, h: HWND, follow_focus: bool) -> Option<SpaceKey> {
        let k = id(h);
        if !self.tiling_on() || self.tiling.homes.contains_key(&k) {
            return None;
        }
        if !tracker::eligible(h, self.own_pid) || unsafe { IsIconic(h).as_bool() } || backdrop::is_cloaked(h) {
            return None;
        }
        let desk = self.window_desk(h);
        let own = mon_of(h);
        let mon = if follow_focus {
            self.tiling.last.filter(|l| l.desk == desk && mon_info(l.mon).is_some()).map(|l| l.mon).unwrap_or(own)
        } else {
            own
        };
        let mi = mon_info(mon)?;
        let t = win_traits(h);
        let float = tiling::floats(&t, &self.cfg.tiling.rules);
        let seen = backdrop::visible_bounds(h).or_else(|| window_rect(h));
        if let Some(r) = seen {
            self.tiling.before.insert(k, r);
        }
        let key = SpaceKey { desk, mon };
        let cfg = &self.cfg.tiling;
        let sp = self.tiling.spaces.entry(key).or_insert_with(|| Space::new(cfg.layout, cfg, to_rect(mi.work)));
        if float {
            sp.add_floating(win(k), seen.map(to_rect).unwrap_or_default());
        } else {
            sp.add_tiled(win(k));
        }
        self.tiling.homes.insert(k, key);
        log::info(&format!("tiling: took {:?} ({}){}", t.title, t.exe, if float { ", floating" } else { "" }));
        Some(key)
    }

    /// Forget `h`; the space it was on.
    fn tile_drop(&mut self, h: HWND) -> Option<SpaceKey> {
        let k = id(h);
        let key = self.tiling.homes.remove(&k)?;
        if let Some(sp) = self.tiling.spaces.get_mut(&key) {
            sp.remove(win(k));
        }
        self.tiling.placed.remove(&k);
        self.tiling.before.remove(&k);
        self.tiling.behind.remove(&k);
        self.tiling.view.forget(k);
        Some(key)
    }

    /// Move a managed window to another space, floating or not as it was.
    fn tile_rehome(&mut self, h: HWND, to: SpaceKey) {
        let k = id(h);
        let Some(from) = self.tiling.homes.get(&k).copied() else { return };
        if from == to {
            return;
        }
        let floating = self.tiling.spaces.get(&from).and_then(|sp| sp.floating.iter().find(|f| f.0 == win(k)).map(|f| f.1));
        if let Some(sp) = self.tiling.spaces.get_mut(&from) {
            sp.remove(win(k));
        }
        let Some(mi) = mon_info(to.mon) else { return };
        let cfg = &self.cfg.tiling;
        let sp = self.tiling.spaces.entry(to).or_insert_with(|| Space::new(cfg.layout, cfg, to_rect(mi.work)));
        match floating {
            Some(r) => sp.add_floating(win(k), r),
            None => sp.add_tiled(win(k)),
        }
        self.tiling.homes.insert(k, to);
        self.tiling.placed.remove(&k);
        self.tile_arrange(from);
        self.tile_arrange(to);
    }

    pub fn tile_arrange_all(&mut self) {
        let keys: Vec<SpaceKey> = self.tiling.spaces.keys().copied().collect();
        for k in keys {
            self.tile_arrange(k);
        }
    }

    /// Put every window of a space where its layout says.
    pub fn tile_arrange(&mut self, key: SpaceKey) {
        self.tile_arrange_with(key, true);
    }

    /// Arrange without a move playing (scrolling follows the wheel).
    pub fn tile_arrange_now(&mut self, key: SpaceKey) {
        self.tile_arrange_with(key, false);
    }

    /// Place every window again, even those that seem in place.
    pub fn tile_forget_placed(&mut self) {
        self.tiling.placed.clear();
    }

    /// Whether `k` was last placed behind the others (out of view).
    pub fn tiling_behind(&self, k: isize) -> bool {
        self.tiling.behind.contains(&k)
    }

    pub fn tile_current_desk(&mut self) -> u128 {
        self.current_desk()
    }

    /// Move a tiled window to another space (a drag onto another monitor).
    pub fn tile_move_tiled(&mut self, k: isize, _from: SpaceKey, to: SpaceKey) {
        self.tile_rehome(hwnd(k), to);
    }

    fn tile_arrange_with(&mut self, key: SpaceKey, animate: bool) {
        let Some(mi) = mon_info(key.mon) else { return };
        let m = self.tile_metrics(&mi);
        let area = to_rect(mi.work);
        let Some(sp) = self.tiling.spaces.get_mut(&key) else { return };
        sp.layout.settle(area, &m);
        let a = sp.arrange(area, to_rect(mi.bounds), &m);
        let tiled: HashSet<WinId> = sp.layout.windows().into_iter().collect();
        let full = sp.fullscreen;
        // (window, where it is, where it goes, shown, raise)
        let mut moves: Vec<(isize, Option<PxRect>, PxRect, bool, bool)> = Vec::new();
        for p in &a.places {
            // Floating windows stay where they float.
            if !tiled.contains(&p.win) && full != Some(p.win) {
                continue;
            }
            let k = p.win as isize;
            let h = hwnd(k);
            if !alive(h) {
                continue;
            }
            let target = to_px(p.rect);
            let was_behind = self.tiling.behind.contains(&k);
            let raise = p.shown && was_behind;
            let seen = backdrop::visible_bounds(h);
            let same = self.tiling.placed.get(&k) == Some(&target) && seen.is_some_and(|v| near(v, target, 2));
            if same && !raise && (p.shown || was_behind) {
                continue;
            }
            // Only a window in view, staying in view, slides.
            let from = if p.shown && !was_behind && !unsafe { IsZoomed(h).as_bool() } { seen } else { None };
            moves.push((k, from, target, p.shown, raise));
        }
        let slide = animate && self.tile_anim_cap(moves.iter().filter(|m| m.1.is_some()).count());
        for (k, from, target, shown, raise) in moves {
            let h = hwnd(k);
            let slid = slide && from.is_some_and(|f| !near(f, target, 2) && self.tile_animate(k, f, target));
            if !slid {
                place(h, target, shown, raise);
            }
            self.tiling.placed.insert(k, target);
            if shown {
                self.tiling.behind.remove(&k);
            } else {
                self.tiling.behind.insert(k);
            }
            self.tiling.moves += 1;
        }
        self.tiling.decos.insert(key, a.decos);
        self.tile_sync_view();
    }

    /// The space keys act on: the window in front's, else the monitor
    /// under the pointer on this desktop.
    fn tile_focus_key(&mut self) -> SpaceKey {
        let fg = unsafe { GetForegroundWindow() };
        if let Some(k) = self.tiling.homes.get(&id(fg)) {
            return *k;
        }
        let mut p = POINT::default();
        unsafe {
            let _ = windows::Win32::UI::WindowsAndMessaging::GetCursorPos(&mut p);
        }
        let mon = unsafe { MonitorFromPoint(p, MONITOR_DEFAULTTONEAREST) }.0 as isize;
        SpaceKey { desk: self.current_desk(), mon }
    }

    /// A tiling key (or the same from the palette or a self-test).
    pub fn tile_command(&mut self, cmd: TileCmd) {
        if cmd == TileCmd::Exit {
            return self.set_tiling_enabled(!self.tiling_on());
        }
        if !self.tiling_on() {
            return;
        }
        log::info(&format!("tiling: {cmd:?}"));
        match cmd {
            TileCmd::Terminal => return self.tile_terminal(),
            TileCmd::Launcher => return self.open_palette(""),
            TileCmd::Reload => return self.reload_config(),
            TileCmd::Restart => {
                self.tile_stop(false);
                return self.tile_start(false);
            }
            TileCmd::ResizeMode => {
                self.tiling.resize = true;
                self.tile_sync_border();
                return self.tile_note(tr("Resize: arrows or j k l ;, Enter when done").to_string());
            }
            TileCmd::ResizeEnd => {
                self.tiling.resize = false;
                return self.tile_sync_border();
            }
            TileCmd::Workspace(n) => return self.tile_workspace(n),
            TileCmd::MoveToWorkspace(n) => return self.tile_move_to_workspace(n),
            _ => {}
        }
        let key = self.tile_focus_key();
        let Some(mi) = mon_info(key.mon) else { return };
        let (m, area) = (self.tile_metrics(&mi), to_rect(mi.work));
        let cfg = self.cfg.tiling.clone();
        let sp = self.tiling.spaces.entry(key).or_insert_with(|| Space::new(cfg.layout, &cfg, area));
        let mut activate: Option<WinId> = None;
        let mut cross: Option<(Dir, bool)> = None;
        let mut note: Option<String> = None;
        let mut close: Vec<WinId> = Vec::new();
        match cmd {
            TileCmd::Focus(d) if sp.focus_floating => {
                let rects: Vec<(WinId, Rect)> = sp.floating.clone();
                if let Some(f) = sp.focused().and_then(|f| rects.iter().find(|r| r.0 == f).map(|r| r.1)) {
                    activate = tiling::neighbour(&rects, f, d);
                }
            }
            TileCmd::Focus(d) => match sp.layout.focus_dir(d, area, &m) {
                Some(w) => activate = Some(w),
                None => cross = Some((d, false)),
            },
            TileCmd::Move(d) if sp.focus_floating => {
                // i3 nudges a floating window.
                if let Some(f) = sp.focused() {
                    if let Some(mut r) = sp.floating.iter().find(|x| x.0 == f).map(|x| x.1) {
                        let step = 40.0 * mi.dpi as f32 / 96.0;
                        match d {
                            Dir::Left => r.x -= step,
                            Dir::Right => r.x += step,
                            Dir::Up => r.y -= step,
                            Dir::Down => r.y += step,
                        }
                        sp.float_moved(f, r);
                        place(hwnd_of(f), to_px(r), true, false);
                    }
                }
            }
            TileCmd::Move(d) => {
                if !sp.layout.move_dir(d, area, &m) {
                    cross = Some((d, true));
                }
            }
            TileCmd::Resize(d) => {
                sp.layout.resize(d, cfg.resize_step, area, &m);
            }
            TileCmd::SplitH => sp.layout.split(false),
            TileCmd::SplitV => sp.layout.split(true),
            TileCmd::Stacked => sp.layout.tabbed(true),
            TileCmd::Tabbed => sp.layout.tabbed(false),
            TileCmd::ToggleSplit => sp.layout.toggle_split(),
            TileCmd::FocusParent => {
                sp.layout.focus_parent();
            }
            TileCmd::Fullscreen => sp.toggle_fullscreen(),
            TileCmd::ToggleFloating => {
                if let Some(w) = sp.focused() {
                    let now = backdrop::visible_bounds(hwnd_of(w)).map(to_rect);
                    sp.toggle_floating(w, now, area);
                    if let Some(r) = sp.floating.iter().find(|f| f.0 == w).map(|f| f.1) {
                        place(hwnd_of(w), to_px(r), true, true);
                    }
                    activate = Some(w);
                }
            }
            TileCmd::FocusModeToggle => activate = sp.focus_mode_toggle(),
            TileCmd::Kill => {
                close = if sp.focus_floating { sp.focused().into_iter().collect() } else { sp.layout.focused_group() };
            }
            TileCmd::NextLayout => {
                let k = sp.kind().next();
                sp.set_kind(k, &cfg);
                note = Some(k.label().to_string());
            }
            _ => {}
        }
        if matches!(cmd, TileCmd::Fullscreen | TileCmd::NextLayout | TileCmd::ToggleFloating) {
            // Every window may change: place them all afresh.
            self.tiling.placed.clear();
        }
        self.tile_arrange(key);
        if let Some((d, mv)) = cross {
            self.tile_cross(key, d, mv);
        }
        if let Some(w) = activate {
            sysactions::bring_to_front(hwnd_of(w));
        }
        for w in close {
            unsafe {
                let _ = PostMessageW(Some(hwnd_of(w)), WM_CLOSE, WPARAM(0), LPARAM(0));
            }
        }
        if let Some(n) = note {
            self.tile_note(n);
        }
    }

    /// Off the edge of a space: focus (or move the focused windows) into
    /// the monitor beside it, at the near edge.
    fn tile_cross(&mut self, from: SpaceKey, d: Dir, mv: bool) {
        let Some(fi) = mon_info(from.mon) else { return };
        let mons: Vec<(WinId, Rect)> = window::all_monitors().iter().map(|m| (m.handle.0 as isize as WinId, to_rect(m.bounds))).collect();
        let Some(to) = tiling::neighbour(&mons, to_rect(fi.bounds), d) else { return };
        let to_key = SpaceKey { desk: from.desk, mon: to as isize };
        let Some(ti) = mon_info(to_key.mon) else { return };
        let (m, area) = (self.tile_metrics(&ti), to_rect(ti.work));
        let cfg = self.cfg.tiling.clone();
        let moving = if mv { self.tiling.spaces.get(&from).map(|sp| sp.layout.focused_group()).unwrap_or_default() } else { Vec::new() };
        if let Some(sp) = self.tiling.spaces.get_mut(&from) {
            for w in &moving {
                sp.remove(*w);
            }
        }
        let sp = self.tiling.spaces.entry(to_key).or_insert_with(|| Space::new(cfg.layout, &cfg, area));
        let entered = sp.focus_entry(d, area, &m);
        for w in &moving {
            sp.add_tiled(*w);
            self.tiling.homes.insert(*w as isize, to_key);
            self.tiling.placed.remove(&(*w as isize));
        }
        self.tiling.last = Some(to_key);
        if mv {
            self.tile_arrange(from);
        }
        self.tile_arrange(to_key);
        match moving.last().copied().or(entered) {
            Some(w) => sysactions::bring_to_front(hwnd_of(w)),
            None => unsafe {
                // An empty monitor: the pointer goes there, so the next
                // window opens on it.
                let c = ti.work;
                let _ = windows::Win32::UI::WindowsAndMessaging::SetCursorPos((c.left + c.right) / 2, (c.top + c.bottom) / 2);
            },
        }
    }

    /// $mod+number: virtual desktop N, made if it isn't there yet.
    fn tile_workspace(&mut self, n: u8) {
        let Some(v) = self.vdesks() else { return };
        let mut all = v.desktops();
        while all.len() < n as usize {
            if v.create().is_none() {
                break;
            }
            all = v.desktops();
        }
        if let Some(d) = all.get(n as usize - 1) {
            let ok = v.switch(d);
            log::info(&format!("tiling: workspace {n}: {ok}"));
        }
    }

    /// $mod+Shift+number: the focused window (or container) to desktop N.
    fn tile_move_to_workspace(&mut self, n: u8) {
        let key = self.tile_focus_key();
        let group: Vec<WinId> = match self.tiling.spaces.get(&key) {
            Some(sp) if sp.focus_floating => sp.focused().into_iter().collect(),
            Some(sp) => sp.layout.focused_group(),
            None => return,
        };
        let target = {
            let Some(v) = self.vdesks() else { return };
            let mut all = v.desktops();
            while all.len() < n as usize {
                if v.create().is_none() {
                    break;
                }
                all = v.desktops();
            }
            let Some(d) = all.get(n as usize - 1).cloned() else { return };
            if d.id.to_u128() == key.desk {
                return;
            }
            for w in &group {
                v.move_window(hwnd_of(*w), &d);
            }
            d.id.to_u128()
        };
        for w in group {
            self.tile_rehome(hwnd_of(w), SpaceKey { desk: target, mon: key.mon });
        }
    }

    /// $mod+Enter: the terminal (`[tiling] terminal`), else PowerShell.
    fn tile_terminal(&mut self) {
        let t = self.cfg.tiling.terminal.trim().to_string();
        let (file, params) = match t.split_once(' ') {
            Some((f, p)) if !t.starts_with('"') => (f.to_string(), p.to_string()),
            _ => (t.trim_matches('"').to_string(), String::new()),
        };
        let file = if file.eq_ignore_ascii_case("wt.exe") && !on_path("wt.exe") { "powershell.exe".to_string() } else { file };
        self.launch_simple(&file, &params, Origin::Menu);
    }

    /// A window appeared, changed or went (from `refresh_window`).
    pub fn tile_refresh(&mut self, h: HWND, eligible: bool) {
        if !self.tiling_on() {
            return;
        }
        let k = id(h);
        let cloaked = alive(h) && backdrop::is_cloaked(h);
        match self.tiling.homes.get(&k).copied() {
            Some(key) => {
                // Shown on the desktop in view though filed under another
                // (moved back by Task View or a key): it tiles here now.
                if !cloaked && eligible && key.desk != self.tiling.cur_desk {
                    let desk = self.current_desk();
                    if desk != key.desk && self.window_desk(h) == desk {
                        self.tile_rehome(h, SpaceKey { desk, mon: key.mon });
                        return;
                    }
                }
                if cloaked && !unsafe { IsIconic(h).as_bool() } {
                    // On another desktop now: keep it (with that desktop).
                    let desk = self.window_desk(h);
                    if desk != self.current_desk() {
                        if desk != key.desk {
                            self.tile_rehome(h, SpaceKey { desk, mon: key.mon });
                        }
                        return;
                    }
                }
                if !eligible || unsafe { IsIconic(h).as_bool() } || cloaked {
                    self.tile_drop(h);
                    self.tile_arrange(key);
                }
            }
            None if eligible => {
                if let Some(key) = self.tile_take(h, true) {
                    self.tile_arrange(key);
                }
            }
            None => {}
        }
    }

    pub fn tile_destroyed(&mut self, h: HWND) {
        if let Some(key) = self.tile_drop(h) {
            self.tile_arrange(key);
        }
    }

    /// A window came to the front.
    pub fn tile_foreground(&mut self, h: HWND) {
        if !self.tiling_on() {
            return;
        }
        let k = id(h);
        self.current_desk();
        match self.tiling.homes.get(&k).copied() {
            Some(key) => {
                // Task View may have moved it to another desktop.
                let desk = self.window_desk(h);
                let key = if desk != key.desk {
                    let to = SpaceKey { desk, mon: key.mon };
                    self.tile_rehome(h, to);
                    to
                } else {
                    key
                };
                let changed = self.tiling.spaces.get_mut(&key).is_some_and(|sp| sp.focused() != Some(win(k)) && sp.focus(win(k)));
                self.tiling.last = Some(key);
                if changed {
                    self.tile_arrange(key);
                } else {
                    self.tile_sync_view();
                }
            }
            None => match self.tile_take(h, true) {
                Some(key) => {
                    self.tiling.last = Some(key);
                    self.tile_arrange(key);
                }
                // Something tiling doesn't manage came up: no outline.
                None => self.tile_sync_view(),
            },
        }
    }

    /// The user finished moving or sizing a window by hand.
    pub fn tile_moved(&mut self, h: HWND) {
        if self.tile_drag_end(h) {
            return;
        }
        let k = id(h);
        let Some(key) = self.tiling.homes.get(&k).copied() else { return };
        let floating = self.tiling.spaces.get(&key).is_some_and(|sp| sp.is_floating(win(k)));
        if floating {
            if let Some(r) = backdrop::visible_bounds(h) {
                if let Some(sp) = self.tiling.spaces.get_mut(&key) {
                    sp.float_moved(win(k), to_rect(r));
                }
            }
            let mon = mon_of(h);
            if mon != key.mon {
                self.tile_rehome(h, SpaceKey { desk: key.desk, mon });
            }
            return;
        }
        // A tiled window dragged by hand goes back to its tile.
        self.tiling.placed.remove(&k);
        self.tile_arrange(key);
    }

    /// Monitors came, went or changed: every window on its monitor again.
    pub fn tile_displays_changed(&mut self) {
        if self.tiling_on() {
            let before = std::mem::take(&mut self.tiling.before);
            self.tile_start(false);
            // Where windows were before tiling still holds.
            for (k, r) in before {
                self.tiling.before.entry(k).or_insert(r);
            }
        }
    }
}
