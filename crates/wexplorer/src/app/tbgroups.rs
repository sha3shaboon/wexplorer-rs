//! Taskbar groups and folder stacks on the shell side: what their buttons
//! do, their menus (New group, Add to group, Rename, Ungroup, Pin and
//! Unpin), dragging a pinned button to move it or onto another to group
//! them, their buttons' look, and writing the pins back to the config.

use wex_core::config::{self, PinKind, PinnedApp};
use wex_core::design::Tokens;
use wex_core::i18n::{tr, tr_fmt};
use wex_core::menu::MenuItem;
use wex_core::taskbar::{Group, Layout};
use wex_core::tbtools::{self, DropAt};
use wex_core::{Point, Rect};
use wex_win::gfx::{Align, Painter, TextStyle, Weight};
use windows::Win32::Graphics::Direct2D::ID2D1Bitmap1;

use super::popup::Purpose;
use super::shell::Shell;
use super::{log, mat};

/// A pinned button pressed with the left button, perhaps being dragged.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PinDrag {
    /// Its pinned entry.
    pub pin: usize,
    pub start: Point,
    pub at: Point,
    /// Past the threshold: a drag, not a click.
    pub active: bool,
}

const DRAG_START: f32 = 8.0;

/// Menu ids (see `popup::ids`).
pub mod ids {
    pub const PIN_TO_TASKBAR: u32 = 33;
    pub const UNPIN: u32 = 34;
    pub const NEW_GROUP: u32 = 35;
    pub const UNGROUP: u32 = 36;
    pub const RENAME: u32 = 37;
    pub const OPEN: u32 = 38;
    pub const OPEN_IN_FILES: u32 = 39;
    pub const START_MEMBER: u32 = 80;
    pub const TAKE_OUT: u32 = 81;
    pub const REMOVE_MEMBER: u32 = 82;
    /// "Add to group" > group: the group's pinned index.
    pub const ADD_TO_GROUP_BASE: u32 = 8000;
}

impl Shell {
    pub(super) fn pin_kind(&self, pin: usize) -> Option<PinKind> {
        self.cfg.taskbar.pinned.get(pin).map(PinnedApp::kind)
    }

    /// Write `pins` as the taskbar's pinned entries and apply them.
    pub(super) fn save_pins(&mut self, pins: Vec<PinnedApp>, what: &str) -> bool {
        self.edit_config_text(|t| config::set_pinned(t, &pins), what)
    }

    pub(super) fn rename_pin(&mut self, pin: usize, name: &str) {
        let mut pins = self.cfg.taskbar.pinned.clone();
        let Some(p) = pins.get_mut(pin) else { return };
        p.name = name.to_string();
        if self.save_pins(pins, &format!("taskbar group {pin} renamed")) {
            // Applying the config closed the pop-up: back to it.
            self.toggle_pin_pop(pin, false);
        }
    }

    /// Whether `folder` is pinned as a stack already.
    pub(super) fn stack_pinned(&self, folder: &str) -> bool {
        self.cfg.taskbar.pinned.iter().any(|p| p.kind() == PinKind::Stack && p.command.eq_ignore_ascii_case(folder))
    }

    /// Pin `folder` to the taskbar as a stack (at the end of the pins).
    pub(super) fn pin_stack(&mut self, folder: &str) {
        if self.stack_pinned(folder) {
            return;
        }
        let mut pins = self.cfg.taskbar.pinned.clone();
        let stack = PinnedApp::stack_of(folder);
        let name = stack.name.clone();
        pins.push(stack);
        self.save_pins(pins, &format!("{name} pinned to the taskbar as a stack"));
    }

    /// A left click on a group's or stack's button: its pop-up. False for
    /// anything else.
    pub(super) fn click_pin_button(&mut self, g: &Group) -> bool {
        match g.pinned.and_then(|p| self.pin_kind(p).map(|k| (p, k))) {
            Some((p, PinKind::Group | PinKind::Stack)) => {
                self.toggle_pin_pop(p, false);
                true
            }
            _ => false,
        }
    }

    /// A pinned app (or a group's first app) to start for a middle click
    /// or Shift+click: a stack opens its folder instead.
    pub(super) fn launch_pin(&mut self, pin: usize) -> bool {
        let Some(entry) = self.cfg.taskbar.pinned.get(pin).cloned() else { return false };
        match entry.kind() {
            PinKind::App => false,
            PinKind::Stack => {
                self.open_folder_window(&entry.command);
                true
            }
            PinKind::Group => {
                self.toggle_pin_pop(pin, false);
                true
            }
        }
    }

    /// The menu of a group's or stack's button; None for an app's.
    pub(super) fn pin_entry_menu(&self, g: &Group) -> Option<Vec<MenuItem>> {
        use ids::*;
        let pin = g.pinned?;
        let entry = self.cfg.taskbar.pinned.get(pin)?;
        let mut items = Vec::new();
        match entry.kind() {
            PinKind::App => return None,
            PinKind::Group => {
                items.push(MenuItem::action(OPEN, tr_fmt("Open {name}", &[("name", &entry.name.replace('&', "&&"))])));
                if !g.windows.is_empty() {
                    items.push(MenuItem::action(
                        super::popup::ids::GROUP_CLOSE_ALL,
                        tr_fmt("&Close all {n} windows", &[("n", &g.windows.len())]),
                    ));
                }
                items.push(MenuItem::Separator);
                items.push(MenuItem::action(RENAME, tr("&Rename group")));
                items.push(MenuItem::action(UNGROUP, tr("&Ungroup")));
                items.push(MenuItem::action(UNPIN, tr("Unpin &group from taskbar")));
            }
            PinKind::Stack => {
                items.push(MenuItem::action(OPEN, tr("Show &files")));
                items.push(MenuItem::action(OPEN_IN_FILES, tr("&Open in Files")));
                items.push(MenuItem::Separator);
                items.push(MenuItem::action(UNPIN, tr("Unpin &stack from taskbar")));
            }
        }
        Some(items)
    }

    /// What an app's button menu adds: pinning, and groups.
    pub(super) fn pin_app_items(&mut self, g: &Group) -> Vec<MenuItem> {
        use ids::*;
        let groups: Vec<MenuItem> = self
            .cfg
            .taskbar
            .pinned
            .iter()
            .enumerate()
            .filter(|(i, p)| p.kind() == PinKind::Group && Some(*i) != g.pinned)
            .map(|(i, p)| MenuItem::action(ADD_TO_GROUP_BASE + i as u32, p.name.replace('&', "&&")))
            .collect();
        let mut items = vec![MenuItem::Separator];
        let pinnable = g.pinned.is_some() || self.app_of_group(g).is_some();
        if pinnable {
            items.push(MenuItem::action(NEW_GROUP, tr("New &group")));
            if !groups.is_empty() {
                items.push(MenuItem::submenu(tr("&Add to group"), groups));
            }
        }
        match g.pinned {
            Some(_) => items.push(MenuItem::action(UNPIN, tr("Un&pin from taskbar"))),
            None if pinnable => items.push(MenuItem::action(PIN_TO_TASKBAR, tr("&Pin to taskbar"))),
            None => {}
        }
        items
    }

    /// A running app's pinnable form (its program or AppUserModelID).
    fn app_of_group(&mut self, g: &Group) -> Option<PinnedApp> {
        let info = g.windows.iter().find_map(|w| self.window_apps.get(w)).cloned()?;
        let name = match &info.exe {
            Some(e) => self.app_names.name_for_exe(e),
            None => String::new(),
        };
        let packaged = info.exe.as_deref().is_some_and(|e| e.to_ascii_lowercase().contains("\\windowsapps\\"));
        match (&info.exe, &info.aumid) {
            (Some(_), Some(id)) if packaged => Some(PinnedApp {
                name: if name.is_empty() { id.clone() } else { name },
                command: format!("shell:AppsFolder\\{id}"),
                app_id: Some(id.clone()),
                ..Default::default()
            }),
            (Some(exe), _) => Some(PinnedApp::app(&if name.is_empty() { exe_stem(exe) } else { name }, exe)),
            (None, Some(id)) => Some(PinnedApp {
                name: id.clone(),
                command: format!("shell:AppsFolder\\{id}"),
                app_id: Some(id.clone()),
                ..Default::default()
            }),
            (None, None) => None,
        }
    }

    /// A pin command from a button's menu. True when it was one.
    pub(super) fn pin_menu_command(&mut self, g: &Group, id: u32) -> bool {
        use ids::*;
        let mut pins = self.cfg.taskbar.pinned.clone();
        let pin = g.pinned;
        match id {
            OPEN => {
                if let Some(p) = pin {
                    self.toggle_pin_pop(p, false);
                }
            }
            OPEN_IN_FILES => {
                if let Some(e) = pin.and_then(|p| pins.get(p)) {
                    let folder = e.command.clone();
                    self.open_folder_window(&folder);
                }
            }
            RENAME => {
                if let Some(p) = pin {
                    self.toggle_pin_pop(p, true);
                }
            }
            UNGROUP => {
                if let Some(p) = pin {
                    tbtools::ungroup(&mut pins, p);
                    self.save_pins(pins, &format!("taskbar group {p} ungrouped"));
                }
            }
            UNPIN => {
                if let Some(p) = pin.filter(|p| *p < pins.len()) {
                    let gone = pins.remove(p);
                    self.save_pins(pins, &format!("{} unpinned from the taskbar", gone.name));
                }
            }
            PIN_TO_TASKBAR => {
                if let Some(app) = self.app_of_group(g) {
                    let name = app.name.clone();
                    pins.push(app);
                    self.save_pins(pins, &format!("{name} pinned to the taskbar"));
                }
            }
            NEW_GROUP => {
                let name = tbtools::new_group_name(&pins);
                let app = match pin {
                    Some(p) if p < pins.len() => pins.remove(p),
                    _ => match self.app_of_group(g) {
                        Some(a) => a,
                        None => return true,
                    },
                };
                let at = pin.unwrap_or(pins.len()).min(pins.len());
                pins.insert(at, PinnedApp { name: name.clone(), group: vec![app], ..Default::default() });
                if self.save_pins(pins, &format!("new taskbar group {name}")) {
                    self.toggle_pin_pop(at, true);
                }
            }
            k if (ADD_TO_GROUP_BASE..ADD_TO_GROUP_BASE + 1000).contains(&k) => {
                let onto = (k - ADD_TO_GROUP_BASE) as usize;
                let done = match pin {
                    Some(p) => tbtools::merge(&mut pins, p, onto),
                    None => match self.app_of_group(g) {
                        Some(a) => tbtools::drop_into(&mut pins, a, onto),
                        None => false,
                    },
                };
                if done {
                    self.save_pins(pins, "an app joined a taskbar group");
                }
            }
            _ => return false,
        }
        true
    }

    /// The menu of app `member` in group `pin`'s pop-up.
    pub(super) fn open_member_menu(&mut self, pin: usize, member: usize) {
        use ids::*;
        let Some(name) = self.cfg.taskbar.pinned.get(pin).and_then(|p| p.group.get(member)).map(|a| a.name.replace('&', "&&")) else {
            return;
        };
        let items = vec![
            MenuItem::action(START_MEMBER, tr_fmt("Start {name}", &[("name", &name)])),
            MenuItem::Separator,
            MenuItem::action(TAKE_OUT, tr("&Take out of group")),
            MenuItem::action(REMOVE_MEMBER, tr("&Remove from taskbar")),
        ];
        let at = super::taskbar::cursor_pos();
        self.show_menu(Purpose::PinMember(pin, member), items, at, super::popup::AnchorKind::AtPoint);
    }

    pub(super) fn member_menu_command(&mut self, pin: usize, member: usize, id: u32) {
        use ids::*;
        let mut pins = self.cfg.taskbar.pinned.clone();
        let Some(app) = pins.get(pin).and_then(|p| p.group.get(member)).cloned() else { return };
        match id {
            START_MEMBER => {
                self.close_tbpop();
                self.launch_simple(&app.command, &app.args, super::launch::Origin::Pinned);
            }
            TAKE_OUT => {
                tbtools::take_out(&mut pins, pin, member);
                self.save_pins(pins, &format!("{} taken out of its taskbar group", app.name));
            }
            REMOVE_MEMBER => {
                if let Some(g) = pins.get_mut(pin) {
                    g.group.remove(member);
                    if g.group.len() == 1 {
                        pins[pin] = pins[pin].group.remove(0);
                    } else if g.group.is_empty() {
                        pins.remove(pin);
                    }
                }
                self.save_pins(pins, &format!("{} removed from the taskbar", app.name));
            }
            _ => {}
        }
    }

    // ---- Dragging pinned buttons ----

    /// A left press on button `i`: perhaps the start of a drag.
    pub(super) fn pin_press(&mut self, i: usize, at: Point) {
        let pin = self.taskbar.last_groups.get(i).and_then(|g| g.pinned);
        self.taskbar.drag = pin.map(|pin| PinDrag { pin, start: at, at, active: false });
    }

    /// The pointer moved with the button down. True while dragging.
    pub(super) fn pin_drag_move(&mut self, at: Point) -> bool {
        let Some(d) = &mut self.taskbar.drag else { return false };
        d.at = at;
        let started = !d.active && (at.x - d.start.x).hypot(at.y - d.start.y) > DRAG_START;
        if started {
            d.active = true;
        }
        let active = d.active;
        if started {
            self.hide_tip();
        }
        if active {
            self.taskbar.invalidate();
        }
        active
    }

    /// Where a drag would land now, in pinned entries.
    fn pin_drop(&self) -> Option<(usize, DropAt)> {
        let d = self.taskbar.drag.filter(|d| d.active)?;
        let layout = self.taskbar.last_layout.as_ref()?;
        let groups = &self.taskbar.last_groups;
        let n = layout.buttons.len().min(groups.iter().take_while(|g| g.pinned.is_some()).count());
        let at = tbtools::drop_at(&layout.buttons[..n], d.at, self.taskbar.edge.vertical())?;
        let pin_of = |b: usize| groups.get(b).and_then(|g| g.pinned);
        let pinned = self.cfg.taskbar.pinned.len();
        Some((
            d.pin,
            match at {
                DropAt::Onto(b) => DropAt::Onto(pin_of(b)?),
                DropAt::Before(b) => DropAt::Before(pin_of(b).unwrap_or(pinned)),
            },
        ))
    }

    /// The button came up: a drag drops (true); a press is a click (false).
    pub(super) fn pin_release(&mut self) -> bool {
        let drop = self.pin_drop();
        let Some(d) = self.taskbar.drag.take() else { return false };
        self.taskbar.invalidate();
        if !d.active {
            return false;
        }
        let mut pins = self.cfg.taskbar.pinned.clone();
        match drop {
            Some((from, DropAt::Onto(onto))) if from != onto => {
                if tbtools::merge(&mut pins, from, onto) {
                    log::info(&format!("pinned entry {from} dropped onto {onto}: grouped"));
                    self.save_pins(pins, "taskbar apps grouped");
                }
            }
            Some((from, DropAt::Before(before))) if before != from && before != from + 1 => {
                tbtools::move_pin(&mut pins, from, before);
                self.save_pins(pins, "taskbar pins reordered");
            }
            _ => {}
        }
        true
    }

    pub(super) fn pin_drag_cancel(&mut self) {
        if self.taskbar.drag.take().is_some_and(|d| d.active) {
            self.taskbar.invalidate();
        }
    }

    /// What a drag shows on the taskbar: (dragged button, drop place) in
    /// button indices.
    pub(super) fn drag_view(&self) -> Option<DragView> {
        let d = self.taskbar.drag.filter(|d| d.active)?;
        let groups = &self.taskbar.last_groups;
        let from = groups.iter().position(|g| g.pinned == Some(d.pin))?;
        let button_of = |pin: usize| groups.iter().position(|g| g.pinned == Some(pin));
        let at = match self.pin_drop() {
            Some((_, DropAt::Onto(p))) if p != d.pin => button_of(p).map(DropAt::Onto),
            Some((_, DropAt::Before(p))) => {
                Some(DropAt::Before(button_of(p).unwrap_or(groups.iter().take_while(|g| g.pinned.is_some()).count())))
            }
            _ => None,
        };
        Some(DragView { from, at, point: d.at })
    }
}

/// A drag in progress, as the taskbar draws it.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct DragView {
    pub from: usize,
    pub at: Option<DropAt>,
    pub point: Point,
}

/// The four small icons of a group's button on its rounded square.
pub(super) fn paint_quad(p: &mut Painter, r: Rect, icons: &[Option<ID2D1Bitmap1>], names: &[String], t: &Tokens, family: &str, alpha: f32) {
    let back = tbtools::quad_back(r);
    p.fill_round(back, (back.h * 0.28).round(), t.group.with_alpha(t.group.a * alpha));
    p.stroke_round(back.inset(0.5, 0.5), (back.h * 0.28).round() - 0.5, t.stroke, 1.0);
    for (k, cell) in tbtools::quad(r).iter().enumerate() {
        match (icons.get(k).cloned().flatten(), names.get(k)) {
            (Some(b), _) => p.icon(&b, *cell, alpha),
            (None, Some(n)) => {
                let tint = mat::tint_of(t, &n.to_lowercase());
                p.fill_round(*cell, 3.0, tint.container.with_alpha(tint.container.a * alpha));
                let ch = n.chars().next().map(|c| c.to_uppercase().to_string()).unwrap_or_default();
                let st = TextStyle::new(family, (cell.h * 0.62).round()).align(Align::Center).weight(Weight::SemiBold);
                p.text(&ch, *cell, &st, tint.on_container.with_alpha(alpha));
            }
            _ => {}
        }
    }
}

/// A drag's marks: a ring on the button it would group with, or a bar
/// where it would go, and the dragged button faded.
pub(super) fn paint_drag(p: &mut Painter, layout: &Layout, v: &DragView, vertical: bool, t: &Tokens) {
    if let Some(r) = layout.buttons.get(v.from) {
        p.fill_round(*r, (r.h * 0.28).round(), t.m.surface_container.with_alpha(0.55));
    }
    match v.at {
        Some(DropAt::Onto(i)) => {
            if let Some(r) = layout.buttons.get(i) {
                let ring = r.inset(-1.0, -1.0);
                p.fill_round(ring, (ring.h * 0.3).round(), t.accent.with_alpha(0.16));
                p.stroke_round(ring, (ring.h * 0.3).round(), t.accent, 2.0);
            }
        }
        Some(DropAt::Before(i)) => {
            let edge = match (layout.buttons.get(i), layout.buttons.get(i.wrapping_sub(1))) {
                (Some(r), _) => {
                    if vertical {
                        r.y
                    } else {
                        r.x
                    }
                }
                (None, Some(r)) => {
                    if vertical {
                        r.bottom()
                    } else {
                        r.right()
                    }
                }
                _ => return,
            };
            let first = layout.buttons[0];
            let bar = if vertical {
                Rect::new(first.x + 6.0, edge - 1.5, first.w - 12.0, 3.0)
            } else {
                Rect::new(edge - 1.5, first.y + 6.0, 3.0, first.h - 12.0)
            };
            p.fill_round(bar, 1.5, t.accent);
        }
        None => {}
    }
}

fn exe_stem(path: &str) -> String {
    std::path::Path::new(path).file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_else(|| path.to_string())
}
