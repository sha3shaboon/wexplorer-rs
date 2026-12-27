//! UI Automation: the window's tree, made from the controls `paint` drew
//! (`App::targets`), and what a screen reader's or test client's requests
//! do (the same as a click).

use wex_core::i18n::tr;
use windows::Win32::Foundation::{HWND, POINT};
use windows::Win32::Graphics::Gdi::ClientToScreen;

use wex_core::a11y::{Action, Node, Role, Tree};
use wex_core::geom::PxRect;
use wex_core::{Point, Rect};

use crate::app::{with, App, Hit};
use crate::online::On;

/// A target's id: its place in this frame's list, past the low ids.
const TARGET: u32 = 100;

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

pub fn build(a: &App) -> Tree {
    let s = a.scale();
    let (w, h) = a.size();
    let title = if a.is_peek() { tr("Quick Look") } else { tr("Media") };
    let mut t = Tree::new(Role::Window, title, px(a.hwnd, s, Rect::new(0.0, 0.0, w, h)));
    let window = Rect::new(0.0, 0.0, w, h);
    for (i, tg) in a.targets.iter().enumerate() {
        // Scrolled out of the window: not there until it is scrolled back.
        if tg.r.w > 0.0 && tg.r.h > 0.0 && !tg.r.intersects(&window) {
            continue;
        }
        let id = TARGET + i as u32;
        let r = px(a.hwnd, s, a.surface.mirror_rect(tg.r));
        let interactive = tg.hit != Hit::None;
        let mut n = if interactive { Node::item(id, tg.role, tg.label.clone(), r) } else { Node::new(id, tg.role, tg.label.clone(), r) };
        match tg.role {
            Role::ToggleButton | Role::MenuItem => {
                if let Some(on) = tg.on {
                    n = n.with_toggle(on);
                }
            }
            Role::TabItem | Role::ListItem => {
                if let Some(on) = tg.on {
                    n = n.with_selected(on);
                }
            }
            Role::Slider => {
                n.invoke = false;
                if let Some((v, lo, hi)) = tg.range {
                    n = n.with_range(v, lo, hi, (hi - lo) / 20.0);
                }
            }
            Role::Edit => {
                n.invoke = false;
                let (text, focus) = match tg.hit {
                    Hit::Search => (a.search.edit.text().to_string(), a.search_focus),
                    Hit::On(On::Field(f)) => {
                        let t = a.online.fields.get(f as usize).map(|b| b.edit.text().to_string()).unwrap_or_default();
                        // The secret is not read out.
                        let t = if f == 1 { "•".repeat(t.chars().count().min(24)) } else { t };
                        (t, a.online.field_focus == Some(f))
                    }
                    _ => (a.dialog.as_ref().map(|d| d.field.edit.text().to_string()).unwrap_or_default(), a.dialog.is_some()),
                };
                n = n.with_value(text, true).with_focus(focus);
                if tg.hit == Hit::Search {
                    let (anchor, caret) = a.search.sel_chars();
                    n.text_sel = Some((anchor.min(caret), anchor.max(caret)));
                }
            }
            _ => {}
        }
        if tg.hit == Hit::Canvas {
            n.invoke = false;
        }
        t.add(0, n);
    }
    t
}

pub fn act(a: &mut App, id: u32, action: Action) {
    let Some(i) = id.checked_sub(TARGET) else { return };
    let Some(tg) = a.targets.get(i as usize).cloned() else { return };
    match action {
        Action::SelectText(s, e) if tg.hit == Hit::Search => {
            a.search.select_chars(s, e);
            a.invalidate();
        }
        Action::SetRange(v) => {
            if let Some((_, lo, hi)) = tg.range {
                let f = if hi > lo { ((v - lo) / (hi - lo)).clamp(0.0, 1.0) } else { 0.0 } as f32;
                a.drag(tg.hit, Point::new(tg.r.x + f * tg.r.w, tg.r.y + tg.r.h / 2.0), true);
            }
        }
        Action::SetValue(v) => {
            if let Hit::On(On::Field(f)) = tg.hit {
                if let Some(b) = a.online.fields.get_mut(f as usize) {
                    b.edit.set_text(&v);
                    a.online_fields_done();
                }
            } else if tg.hit == Hit::Search {
                a.search.edit.set_text(&v);
                a.search_focus = true;
                a.refilter();
            } else if let Some(d) = a.dialog.as_mut() {
                d.field.edit.set_text(&v);
            }
        }
        Action::Focus => {
            if tg.hit == Hit::Search {
                a.search_focus = true;
            } else if let Hit::On(On::Field(f)) = tg.hit {
                a.online.field_focus = Some(f);
            }
        }
        _ => {
            if tg.hit != Hit::None && tg.hit != Hit::Canvas {
                a.activate(tg.hit);
            }
        }
    }
    a.invalidate();
}
