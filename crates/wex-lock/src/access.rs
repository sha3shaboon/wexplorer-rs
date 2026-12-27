//! UI Automation: the lock screen's tree for screen readers and test
//! clients, and what their requests do.

use windows::Win32::Foundation::{HWND, POINT};
use windows::Win32::Graphics::Gdi::ClientToScreen;

use wex_core::a11y::{Action, Node, Role, Tree};
use wex_core::geom::PxRect;
use wex_core::i18n::tr;
use wex_core::lock::{self, Stage};
use wex_core::Rect;

use crate::app::{with, App, Hit};

const CLOCK: u32 = 10;
const DATE: u32 = 11;
const NOTICES: u32 = 20;
const NOTICE: u32 = 21;
const HINT: u32 = 40;
pub const FIELD: u32 = 50;
const BUTTON: u32 = 60;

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
    let h = a.hwnd;
    let (w, ht) = a.size();
    let r = |x: Rect| px(h, s, a.surface.mirror_rect(x));
    let l = a.layout();
    let mut t = Tree::new(Role::Window, tr("Lock screen"), r(Rect::new(0.0, 0.0, w, ht)));
    t.add(0, Node::new(CLOCK, Role::Text, a.time.clone(), r(l.clock)));
    t.add(0, Node::new(DATE, Role::Text, a.date.clone(), r(l.date)));
    if a.stage == Stage::Curtain {
        if a.lock.notifications && !l.notices.is_empty() {
            let group = t.add(0, Node::new(NOTICES, Role::List, tr("Notifications"), r(l.notices[0])));
            let (apps, more) = lock::summarize(&a.notices, 4);
            let mut labels: Vec<String> = apps.iter().map(|x| x.label()).collect();
            labels.extend(lock::more_label(more));
            for (i, (rect, label)) in l.notices.iter().zip(labels).enumerate() {
                t.add(group, Node::item(NOTICE + i as u32, Role::ListItem, label, r(*rect)));
            }
        }
        t.add(0, Node::new(HINT, Role::Text, tr("Press a key, click or swipe up to sign in"), r(l.hint)));
    }
    for (i, (rect, hit, name)) in a.hits.iter().enumerate() {
        if *hit == Hit::Field {
            let text = "\u{2022}".repeat(a.password.edit.text().chars().count());
            let (s0, s1) = a.password.sel_chars();
            t.add(0, Node::item(FIELD, Role::Edit, *name, r(*rect)).with_text(text, true, (s0, s1)).with_focus(true));
        } else {
            t.add(0, Node::button(BUTTON + i as u32, *name, r(*rect)));
        }
    }
    t
}

pub fn act(a: &mut App, id: u32, action: Action) {
    if id == FIELD {
        match action {
            Action::SetValue(v) => {
                a.password.edit.set_text(&v);
                a.invalidate();
            }
            Action::SelectText(s0, s1) => a.password.select_chars(s0, s1),
            _ => {}
        }
        return;
    }
    if id >= BUTTON {
        if let Some((_, hit, _)) = a.hits.get((id - BUTTON) as usize).copied() {
            if matches!(action, Action::Invoke) {
                a.activate(hit);
            }
        }
    }
}
