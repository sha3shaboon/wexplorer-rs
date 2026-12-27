//! UI Automation: which surface a window is, and its tree and actions.
//!
//! Every surface builds its own [`Tree`] from what its last frame showed
//! (the same geometry it hit-tests with) and carries out the actions a client
//! asks for by running the code a click or a key would. The generic provider
//! in [`wex_win::uia`] does the rest.

use std::cell::RefCell;
use std::collections::HashMap;

use windows::Win32::Foundation::HWND;

use wex_core::a11y::{Action, Tree};
use wex_core::geom::PxRect;
use wex_core::Rect;

use super::shell::{with_shell, Kind, Shell};

thread_local! {
    /// The surface kind of each window that UIA asked about.
    static KINDS: RefCell<HashMap<isize, Kind>> = RefCell::new(HashMap::new());
}

pub fn note_kind(hwnd: HWND, kind: Kind) {
    KINDS.with(|k| k.borrow_mut().insert(hwnd.0 as isize, kind));
}

fn kind_of(hwnd: HWND) -> Option<Kind> {
    KINDS.with(|k| k.borrow().get(&(hwnd.0 as isize)).copied())
}

pub fn forget(hwnd: HWND) {
    KINDS.with(|k| k.borrow_mut().remove(&(hwnd.0 as isize)));
    wex_win::uia::forget(hwnd);
}

/// [`wex_win::uia::Source`]: the tree of a window, if the state is free.
pub fn source(hwnd: HWND) -> Option<Tree> {
    let kind = kind_of(hwnd)?;
    with_shell(|sh| sh.a11y_tree(kind, hwnd)).flatten()
}

/// Surface-local DIPs to screen pixels, for a surface whose top-left is
/// `origin` and whose scale is `scale`.
pub fn to_px(origin: PxRect, scale: f32, r: Rect) -> PxRect {
    PxRect::new(
        origin.left + (r.x * scale).round() as i32,
        origin.top + (r.y * scale).round() as i32,
        origin.left + (r.right() * scale).round() as i32,
        origin.top + (r.bottom() * scale).round() as i32,
    )
}

/// The centre of a screen rectangle.
pub fn center_of(r: PxRect) -> (i32, i32) {
    ((r.left + r.right) / 2, (r.top + r.bottom) / 2)
}

/// The first line of a text, for names built from multi-line tooltips.
pub fn first_line(s: &str) -> String {
    s.lines().next().unwrap_or("").trim().to_string()
}

impl Shell {
    /// The tree of window `hwnd`, a surface of kind `kind`.
    pub fn a11y_tree(&mut self, kind: Kind, hwnd: HWND) -> Option<Tree> {
        match kind {
            Kind::Taskbar => match self.bar_index_of(hwnd) {
                Some(k) if hwnd != self.taskbar.hwnd => self.with_bar(k, |sh| sh.taskbar_a11y()),
                _ => self.taskbar_a11y(),
            },
            Kind::Menu => self.menu_a11y(hwnd),
            Kind::Start => self.start_a11y(),
            Kind::Flyout => self.quick_a11y(),
            Kind::Center => self.center_a11y(),
            Kind::Toast => self.toast_a11y(hwnd),
            Kind::Osd => self.osd_a11y(),
            Kind::Switch => self.switch_a11y(),
            Kind::TaskView => self.task_view_a11y(),
            Kind::Run => self.run_a11y(),
            Kind::Folder => self.folder_a11y(hwnd),
            Kind::Settings => self.settings_a11y(hwnd),
            Kind::Desktop => self.desktop_a11y(),
            Kind::Clip => self.clip_a11y(),
            Kind::Snip => self.snip_a11y(hwnd),
            Kind::Props => self.props_a11y(hwnd),
            Kind::Conflict => self.conflict_a11y(),
            Kind::Assist => self.assist_a11y(),
            Kind::Palette => self.palette_a11y(),
            Kind::WidgetPanel => self.widget_panel_a11y(),
            Kind::Island => self.island_a11y(),
            Kind::TbPop => self.tbpop_a11y(),
            Kind::Peek => self.peek_a11y(),
            Kind::FileTool => self.file_tool_a11y(),
            Kind::Shelf => self.shelf_a11y(),
            Kind::Note => self.note_a11y(hwnd),
            Kind::Tile => self.tile_a11y(hwnd),
            Kind::Bubble | Kind::Snap | Kind::Controller | Kind::Edge => None,
        }
    }

    /// Carry out what UIA clients asked for since the last call.
    pub fn a11y_actions(&mut self) {
        for (hwnd, id, action) in wex_win::uia::take_actions() {
            let Some(kind) = kind_of(hwnd) else { continue };
            super::log::info(&format!("ui automation: {action:?} on {id:08x} of a {kind:?} window"));
            self.a11y_act(kind, hwnd, id, action);
            wex_win::uia::invalidate(hwnd);
        }
    }

    fn a11y_act(&mut self, kind: Kind, hwnd: HWND, id: u32, action: Action) {
        match kind {
            Kind::Taskbar => match self.bar_index_of(hwnd) {
                Some(k) if hwnd != self.taskbar.hwnd => self.with_bar(k, |sh| sh.taskbar_a11y_act(id, action)),
                _ => self.taskbar_a11y_act(id, action),
            },
            Kind::Menu => self.menu_a11y_act(hwnd, id, action),
            Kind::Start => self.start_a11y_act(id, action),
            Kind::Flyout => self.quick_a11y_act(id, action),
            Kind::Center => self.center_a11y_act(id, action),
            Kind::Toast => self.toast_a11y_act(hwnd, id, action),
            Kind::Switch => self.switch_a11y_act(id, action),
            Kind::TaskView => self.task_view_a11y_act(id, action),
            Kind::Run => self.run_a11y_act(id, action),
            Kind::Folder => self.folder_a11y_act(hwnd, id, action),
            Kind::Settings => self.settings_a11y_act(hwnd, id, action),
            Kind::Desktop => self.desktop_a11y_act(id, action),
            Kind::Clip => self.clip_a11y_act(id, action),
            Kind::Snip => self.snip_a11y_act(hwnd, id, action),
            Kind::Props => self.props_a11y_act(hwnd, id, action),
            Kind::Conflict => self.conflict_a11y_act(id, action),
            Kind::Assist => self.assist_a11y_act(id, action),
            Kind::Palette => self.palette_a11y_act(id, action),
            Kind::WidgetPanel => self.widget_panel_a11y_act(id, action),
            Kind::Island => self.island_a11y_act(id, action),
            Kind::TbPop => self.tbpop_a11y_act(id, action),
            Kind::Peek => self.peek_a11y_act(id, action),
            Kind::FileTool => self.file_tool_a11y_act(id, action),
            Kind::Shelf => self.shelf_a11y_act(id, action),
            Kind::Note => self.note_a11y_act(hwnd, id, action),
            Kind::Tile => self.tile_a11y_act(hwnd, id, action),
            Kind::Osd | Kind::Bubble | Kind::Snap | Kind::Controller | Kind::Edge => {}
        }
    }
}
