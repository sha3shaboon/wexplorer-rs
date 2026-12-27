//! UI Automation: the window's tree for screen readers and test clients,
//! and what their requests do.

use wex_core::i18n::tr;
use windows::Win32::Foundation::{HWND, POINT};
use windows::Win32::Graphics::Gdi::ClientToScreen;

use wex_core::a11y::{Action, Node, Role, Tree};
use wex_core::downloads::State;
use wex_core::geom::PxRect;
use wex_core::Rect;

use crate::app::{with, App, Focus, Hit, View};
use crate::layout::{self as lay, Filter};

const CAPTION: u32 = 10;
const SETTINGS: u32 = 20;
const PAUSE_ALL: u32 = 21;
pub const FIELD: u32 = 22;
const ADD: u32 = 23;
const FILTER: u32 = 30;
const CLEAR: u32 = 40;
const LIST: u32 = 100;
const ROW: u32 = 1000;
const ROWS_MAX: u32 = 3000;
const ROW_BUTTON: u32 = 10_000;
const SETTING: u32 = 30_000;
const CHIP: u32 = 31_000;
const CONTROL: u32 = 32_000;
const MENU: u32 = 33_000;
const SNACK: u32 = 34_000;

pub fn row_id(i: usize) -> u32 {
    ROW + i as u32
}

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
    let mut t = Tree::new(Role::Window, tr("Downloads"), r(Rect::new(0.0, 0.0, f.w, f.h)));
    for (i, name) in [tr("Minimize"), tr("Maximize"), tr("Close")].iter().enumerate() {
        t.add(0, Node::button(CAPTION + i as u32, *name, r(f.caption[i])));
    }
    t.add(0, Node::button(SETTINGS, tr("Settings"), r(f.settings)).with_toggle(a.view == View::Settings));
    if let Some(m) = &a.menu {
        let menu = t.add(0, Node::new(MENU + 100, Role::Menu, tr("Download"), r(m.rect)));
        for (i, (label, _)) in m.items.iter().enumerate() {
            t.add(menu, Node::item(MENU + i as u32, Role::MenuItem, *label, r(App::menu_item_rect(m, i))));
        }
    }
    match a.view {
        View::List => {
            let pending = a.items.iter().any(|d| d.state.pending());
            t.add(0, Node::button(PAUSE_ALL, if pending { tr("Pause all") } else { tr("Resume all") }, r(f.pause_all)));
            t.add(
                0,
                Node { focusable: true, ..Node::new(FIELD, Role::Edit, tr("Link to download"), r(f.field)) }
                    .with_text(a.field.edit.text(), true, a.field.sel_chars())
                    .with_focus(a.focus == Focus::Field),
            );
            t.add(0, Node::button(ADD, tr("Download"), r(f.add)));
            for (i, flt) in Filter::ALL.iter().enumerate() {
                t.add(0, Node::item(FILTER + i as u32, Role::TabItem, flt.label(), r(f.filters[i])).with_selected(a.filter == *flt));
            }
            if a.items.iter().any(|d| d.state == State::Done) {
                t.add(0, Node::button(CLEAR, tr("Clear finished"), r(f.clear)));
            }
            let list = t.add(0, Node::new(LIST, Role::List, tr("Downloads"), r(f.body)).with_help(crate::paint::summary(a)));
            let rows = a.rows();
            let (first, n) = lay::visible(rows.len(), a.scroll, f.body.h);
            for (k, &i) in rows[first..first + n].iter().enumerate() {
                let row = first + k;
                if row as u32 >= ROWS_MAX {
                    break;
                }
                let d = &a.items[i];
                let rr = lay::row_rect(f.body, row, a.scroll);
                // A row cut off by the list's edge is the part that shows.
                let Some(shown) = rr.intersection(&f.body) else { continue };
                let mut node = Node::item(row_id(row), Role::ListItem, d.shown_name(), r(shown))
                    .with_help(crate::paint::status(a, d))
                    .with_selected(a.selected == Some(d.id));
                if let Some(p) = d.progress() {
                    node = node.with_range((p * 100.0).round() as f64, 0.0, 100.0, 1.0);
                }
                let item = t.add(list, node);
                let parts = lay::row_parts(rr);
                for (b, (_, name, _, ok)) in App::row_buttons(d).iter().enumerate() {
                    // Buttons scrolled out of sight are left out until they show.
                    if !f.body.holds(&parts.buttons[b]) {
                        continue;
                    }
                    t.add(item, Node::button(ROW_BUTTON + row as u32 * 3 + b as u32, *name, r(parts.buttons[b])).disabled(!ok));
                }
            }
        }
        View::Settings => {
            let labels = a.chip_labels();
            for (i, row) in a.setting_rows().iter().enumerate() {
                let g = t.add(
                    0,
                    Node::new(SETTING + i as u32, Role::Group, tr(lay::SETTINGS[i]), r(row.rect))
                        .with_help(tr(crate::paint::SETTING_HELP[i])),
                );
                if !row.chips.is_empty() {
                    let chosen = a.chosen_chip(i);
                    for (j, c) in row.chips.iter().enumerate() {
                        t.add(
                            g,
                            Node::item(CHIP + (i * 20 + j) as u32, Role::ListItem, labels[i][j], r(*c)).with_selected(chosen == Some(j)),
                        );
                    }
                    continue;
                }
                match i {
                    5 | 7 => {
                        t.add(g, Node::button(CONTROL + i as u32, tr(lay::SETTINGS[i]), r(row.control)).with_toggle(a.switch_on(i)));
                    }
                    0 | 4 | 6 => {
                        let (b, fo) = match i {
                            0 => (&a.folder, Focus::Folder),
                            4 => (&a.schedule, Focus::Schedule),
                            _ => (&a.exclude, Focus::Exclude),
                        };
                        t.add(
                            g,
                            Node { focusable: true, ..Node::new(CONTROL + i as u32, Role::Edit, tr(lay::SETTINGS[i]), r(row.control)) }
                                .with_text(b.edit.text(), true, b.sel_chars())
                                .with_focus(a.focus == fo),
                        );
                    }
                    _ => {}
                }
            }
        }
    }
    if let Some((msg, _)) = &a.snack {
        t.add(0, Node::new(SNACK, Role::StatusBar, msg.as_str(), r(Rect::new(0.0, f.h - 64.0, f.w, 40.0))));
    }
    t
}

pub fn act(a: &mut App, id: u32, action: Action) {
    let hit = match id {
        x if (CAPTION..CAPTION + 3).contains(&x) => Hit::Caption((x - CAPTION) as usize),
        SETTINGS => Hit::Settings,
        PAUSE_ALL => Hit::PauseAll,
        ADD => Hit::Add,
        CLEAR => Hit::Clear,
        x if (FILTER..FILTER + 3).contains(&x) => Hit::Filter((x - FILTER) as usize),
        x if (MENU..MENU + 50).contains(&x) => Hit::Menu((x - MENU) as usize),
        x if (ROW_BUTTON..ROW_BUTTON + ROWS_MAX * 3).contains(&x) => {
            let k = x - ROW_BUTTON;
            Hit::RowButton((k / 3) as usize, (k % 3) as usize)
        }
        x if (ROW..ROW + ROWS_MAX).contains(&x) => {
            let i = (x - ROW) as usize;
            if let Some(d) = a.row_item(i).cloned() {
                a.selected = Some(d.id);
                if matches!(action, Action::Invoke) {
                    let cmd = if d.state == State::Done { crate::app::Cmd::Open } else { App::row_buttons(&d)[0].2 };
                    a.run(cmd, d.id);
                }
            }
            a.invalidate();
            return;
        }
        x if (CHIP..CHIP + 1000).contains(&x) => Hit::Chip(((x - CHIP) / 20) as usize, ((x - CHIP) % 20) as usize),
        x if (CONTROL..CONTROL + 10).contains(&x) => {
            let i = (x - CONTROL) as usize;
            if let Action::SetValue(v) = &action {
                let fo = match i {
                    0 => Focus::Folder,
                    4 => Focus::Schedule,
                    6 => Focus::Exclude,
                    _ => return,
                };
                a.set_focus(fo);
                if let Some(b) = a.textbox(fo) {
                    b.edit.set_text(v);
                }
                // Saved when focus leaves, like typing it.
                a.set_focus(Focus::None);
                return;
            }
            Hit::Control(i)
        }
        FIELD => {
            match action {
                Action::SetValue(v) => a.field.edit.set_text(&v),
                Action::SelectText(s, e) => a.field.select_chars(s, e),
                _ => {}
            }
            a.set_focus(Focus::Field);
            a.invalidate();
            return;
        }
        _ => return,
    };
    a.activate(hit);
}
