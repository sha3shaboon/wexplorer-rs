//! UI Automation: the window's tree for screen readers and test clients,
//! and what their requests do.

use wex_core::i18n::{tr, tr_fmt};
use windows::Win32::Foundation::{HWND, POINT};
use windows::Win32::Graphics::Gdi::ClientToScreen;

use wex_core::a11y::{Action, Node, Role, Tree};
use wex_core::geom::PxRect;
use wex_core::taskmgr::{self as tm, Page};
use wex_core::Rect;

use crate::app::{with, App, DialogHit, Hit, View};

const NAV: u32 = 10;
const SETTINGS: u32 = 20;
pub const SEARCH: u32 = 21;
const ACTION: u32 = 22;
const ELEVATE: u32 = 24;
const CAPTION: u32 = 25;
const TABLE: u32 = 100;
const HEADER: u32 = 1100;
const ROW: u32 = 2000;
const ROWS_MAX: u32 = 900;
const DEVICE: u32 = 3000;
const CHOICE: u32 = 4000;
const MENU: u32 = 5000;
const DIALOG_BUTTON: u32 = 6000;
const DIALOG_CHECK: u32 = 6100;
const DIALOG_FIELD: u32 = 6200;
const DIALOG: u32 = 6300;
const SNACK: u32 = 7000;

pub fn row_id(i: usize) -> u32 {
    ROW + i as u32
}

/// A rect of the window (DIPs) on the screen (pixels).
fn px(hwnd: HWND, scale: f32, r: Rect) -> PxRect {
    let mut o = POINT::default();
    unsafe {
        let _ = ClientToScreen(hwnd, &mut o);
    }
    let l = o.x + (r.x * scale).round() as i32;
    let t = o.y + (r.y * scale).round() as i32;
    PxRect::new(l, t, l + (r.w * scale).round() as i32, t + (r.h * scale).round() as i32)
}

pub fn tree(hwnd: HWND) -> Option<Tree> {
    with(|a| if a.hwnd == hwnd { Some(build(a)) } else { None }).flatten()
}

fn build(a: &App) -> Tree {
    let s = a.scale();
    let h = a.hwnd;
    let f = &a.frame;
    let r = |x: Rect| px(h, s, a.surface.mirror_rect(x));
    let mut t = Tree::new(Role::Window, tr("Task Manager"), r(Rect::new(0.0, 0.0, f.w, f.h)));
    let current = a.nav_index(a.view);
    for (i, (page, rect)) in Page::ALL.iter().zip(&f.nav).enumerate() {
        t.add(0, Node::item(NAV + i as u32, Role::TabItem, page.title(), r(*rect)).with_selected(i == current));
    }
    t.add(0, Node::item(SETTINGS, Role::TabItem, tr("Settings"), r(f.settings)).with_selected(a.view == View::Settings));
    if f.search.w > 60.0 {
        t.add(
            0,
            Node { focusable: true, ..Node::new(SEARCH, Role::Edit, tr("Search"), r(f.search)) }
                .with_text(a.search.edit.text(), true, a.search.sel_chars())
                .with_focus(a.focus == crate::app::Focus::Search),
        );
    }
    t.add(0, Node::button(ACTION, tr("Run new task"), r(f.actions[0])));
    if let Some((label, _)) = a.main_action() {
        t.add(0, Node::button(ACTION + 1, tr(label), r(f.actions[1])).disabled(a.selected_item().is_none()));
    }
    if f.elevate.w > 0.0 {
        t.add(0, Node::button(ELEVATE, tr("Run as administrator"), r(f.elevate)));
    }
    for (i, name) in [tr("Minimize"), tr("Maximize"), tr("Close")].iter().enumerate() {
        t.add(0, Node::button(CAPTION + i as u32, *name, r(f.caption[i])));
    }
    match a.view {
        View::Settings => {
            let rows = a.settings_rows();
            let lay = crate::paint::settings_layout(f, &rows);
            for (ri, ((title, opts, chosen), rects)) in rows.iter().zip(&lay).enumerate() {
                let g = t.add(0, Node::new(CHOICE + 100 + ri as u32, Role::Group, *title, r(rects.first().copied().unwrap_or_default())));
                for (oi, (o, rect)) in opts.iter().zip(rects).enumerate() {
                    t.add(g, Node::item(CHOICE + (ri * 10 + oi) as u32, Role::ListItem, *o, r(*rect)).with_selected(oi == *chosen));
                }
            }
        }
        View::Page(Page::Performance) => {
            let devices = a.devices();
            let lay = crate::paint::perf_layout(f, devices.len(), crate::paint::uses_second(a.device));
            let list = t.add(0, Node::new(TABLE, Role::List, tr("Devices"), r(lay.list)));
            for (i, (d, rect)) in devices.iter().zip(&lay.devices).enumerate() {
                let name = device_name(a, *d);
                t.add(list, Node::item(DEVICE + i as u32, Role::ListItem, name, r(*rect)).with_selected(*d == a.device));
            }
            t.add(0, Node::new(TABLE + 1, Role::Image, tr("Graph"), r(lay.graph)));
        }
        View::Page(page) => {
            let table = t.add(0, Node::new(TABLE, Role::List, page.title(), r(f.body)));
            let specs: Vec<_> = a.table.cols.iter().map(|c| c.spec).collect();
            for (i, (c, (x, w))) in a.table.cols.iter().zip(tm::columns(f.header, &specs)).enumerate() {
                if w <= 0.0 {
                    continue;
                }
                t.add(
                    0,
                    Node::button(HEADER + i as u32, c.title, r(Rect::new(x, f.header.y, w, f.header.h)))
                        .with_help(tr("Sort by this column")),
                );
            }
            let (first, n) = tm::visible(a.table.rows.len(), a.row_h(), a.scroll(), f.body.h);
            let sel = a.selected_item();
            for i in first..(first + n).min(ROWS_MAX as usize) {
                let row = &a.table.rows[i];
                let y = f.body.y + i as f32 * a.row_h() - a.scroll();
                let rect = Rect::new(f.body.x, y.max(f.body.y), f.body.w, a.row_h());
                let name = row.cells.iter().map(|c| c.text.as_str()).filter(|s| !s.is_empty()).collect::<Vec<_>>().join(", ");
                let mut node = Node::item(row_id(i), Role::DataItem, name, r(rect)).with_selected(sel.as_ref() == Some(&row.item));
                node.focusable = true;
                if let Some(open) = row.expander {
                    node = node.with_expanded(open);
                }
                t.add(table, node);
            }
        }
    }
    if let Some(m) = &a.menu {
        let menu = t.add(0, Node::new(MENU + 999, Role::Menu, tr("Menu"), r(m.rect)));
        for (i, e) in m.items.iter().enumerate() {
            if e.cmd.is_none() {
                continue;
            }
            t.add(
                menu,
                Node { invoke: true, focusable: true, ..Node::new(MENU + i as u32, Role::MenuItem, e.label.clone(), r(m.row_rect(i))) }
                    .disabled(!e.enabled),
            );
        }
    }
    if let Some(d) = &a.dialog {
        let lay = crate::paint::dialog_layout(f, d);
        let g = t.add(0, Node::new(DIALOG, Role::Group, d.title.clone(), r(lay.sheet)).with_help(d.body.clone()));
        if let Some(field) = &d.field {
            t.add(
                g,
                Node { focusable: true, ..Node::new(DIALOG_FIELD, Role::Edit, tr("Open"), r(lay.field)) }
                    .with_value(field.edit.text(), true),
            );
        }
        for (i, ((label, on), rect)) in d.checks.iter().zip(&lay.checks).enumerate() {
            t.add(
                g,
                Node { focusable: true, ..Node::new(DIALOG_CHECK + i as u32, Role::Button, label.clone(), r(*rect)) }.with_toggle(*on),
            );
        }
        for (i, (label, rect)) in d.buttons.iter().zip(&lay.buttons).enumerate() {
            t.add(g, Node::button(DIALOG_BUTTON + i as u32, label.clone(), r(*rect)));
        }
    }
    if let Some(sn) = &a.snack {
        let sr = crate::paint::snack_rect(f);
        let g = t.add(0, Node::new(SNACK, Role::StatusBar, sn.text.clone(), r(sr)));
        if sn.elevate {
            t.add(g, Node::button(SNACK + 1, tr("Run as administrator"), r(crate::paint::snack_action(sr))));
        }
    }
    t
}

fn device_name(a: &App, d: tm::Device) -> String {
    let Some(t) = &a.tick else { return String::new() };
    match d {
        tm::Device::Cpu => format!("CPU {}", tm::fmt_pct(t.cpu)),
        tm::Device::Memory => tr_fmt("Memory {size}", &[("size", &tm::fmt_size(t.mem.used()))]),
        tm::Device::Disk(i) => {
            t.disks.get(i).map(|x| tr_fmt("Disk {name} {pct}", &[("name", &x.title), ("pct", &tm::fmt_pct(x.active))])).unwrap_or_default()
        }
        tm::Device::Net(i) => t.nets.get(i).map(|x| format!("{} {}", x.alias, tm::fmt_bits(x.received))).unwrap_or_default(),
        tm::Device::Gpu(i) => t.gpus.get(i).map(|x| format!("GPU {i} {}", x.name)).unwrap_or_default(),
    }
}

/// What a client asked of element `id`: the click it stands for.
pub fn act(a: &mut App, id: u32, action: Action) {
    let hit = match id {
        x if (NAV..NAV + Page::ALL.len() as u32).contains(&x) => Hit::Nav((x - NAV) as usize),
        SETTINGS => Hit::Settings,
        ACTION => Hit::Action(0),
        x if x == ACTION + 1 => Hit::Action(1),
        ELEVATE => Hit::Elevate,
        x if (CAPTION..CAPTION + 3).contains(&x) => Hit::Caption((x - CAPTION) as usize),
        x if (HEADER..HEADER + 50).contains(&x) => Hit::Header((x - HEADER) as usize),
        x if (DEVICE..DEVICE + 100).contains(&x) => Hit::Device((x - DEVICE) as usize),
        x if (CHOICE..CHOICE + 100).contains(&x) => Hit::Choice(((x - CHOICE) / 10) as usize, ((x - CHOICE) % 10) as usize),
        x if (MENU..MENU + 100).contains(&x) => Hit::Menu((x - MENU) as usize),
        x if (DIALOG_BUTTON..DIALOG_BUTTON + 10).contains(&x) => Hit::Dialog(DialogHit::Button((x - DIALOG_BUTTON) as usize)),
        x if (DIALOG_CHECK..DIALOG_CHECK + 100).contains(&x) => Hit::Dialog(DialogHit::Check((x - DIALOG_CHECK) as usize)),
        x if x == SNACK + 1 => Hit::SnackAction,
        x if (ROW..ROW + ROWS_MAX).contains(&x) => {
            let i = (x - ROW) as usize;
            match action {
                Action::Expand | Action::Collapse => {
                    let open = matches!(action, Action::Expand);
                    if a.table.rows.get(i).and_then(|r| r.expander) == Some(!open) {
                        if let Some(item) = a.table.rows.get(i).map(|r| r.item.clone()) {
                            a.run_cmd(crate::app::Cmd::Expand, item);
                        }
                    }
                }
                Action::Invoke => a.activate_row(i),
                _ => a.select_row(i),
            }
            a.invalidate();
            return;
        }
        SEARCH => {
            match action {
                Action::SetValue(v) => {
                    a.search.edit.set_text(&v);
                    a.rebuild();
                }
                Action::SelectText(s, e) => a.search.select_chars(s, e),
                _ => {}
            }
            a.focus = crate::app::Focus::Search;
            a.invalidate();
            return;
        }
        DIALOG_FIELD => {
            if let (Action::SetValue(v), Some(f)) = (action, a.dialog.as_mut().and_then(|d| d.field.as_mut())) {
                f.edit.set_text(&v);
            }
            a.invalidate();
            return;
        }
        _ => return,
    };
    a.activate(hit);
}
