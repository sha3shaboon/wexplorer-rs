//! Popup menu widget: drawing and input for a [`wex_core::menu`] model. The
//! shell owns the popup window and forwards its messages here.

use wex_core::config::Theme;
use wex_core::menu::{self, MenuItem, MenuLayout, MenuMetrics};
use wex_core::{Point, Rect};
use windows::Win32::UI::Input::KeyboardAndMouse::*;

use crate::gfx::{Align, Gfx, Painter, TextStyle};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MenuInput {
    None,
    Redraw,
    Choose(u32),
    /// Open the submenu of item `index`.
    Open(usize),
    /// Close this submenu and go back to its parent (closes a top-level menu).
    Back,
    Close,
}

pub struct MenuView {
    pub items: Vec<MenuItem>,
    layout: MenuLayout,
    hover: Option<usize>,
    label: TextStyle,
    hint: TextStyle,
    gutter: f32,
    /// The item whose submenu is open, drawn as selected.
    pub open_child: Option<usize>,
}

impl MenuView {
    pub fn new(gfx: &Gfx, items: Vec<MenuItem>, theme: &Theme) -> Self {
        let label = TextStyle::new(&theme.font_family, wex_core::design::ty::snap(theme.font_size + 1.0));
        let hint = TextStyle::new(&theme.font_family, theme.font_size).align(Align::Trailing);
        let metrics = MenuMetrics { row_height: (theme.font_size * 2.6).round(), ..Default::default() };
        let lw: Vec<f32> = items
            .iter()
            .map(|i| match i {
                MenuItem::Action { .. } => gfx.measure(&i.display_label(), &label).0,
                // Room for the chevron.
                MenuItem::Submenu { .. } => gfx.measure(&i.display_label(), &label).0 + 24.0,
                MenuItem::Separator => 0.0,
                MenuItem::Header(_) => gfx.measure(&i.display_label(), &label).0,
            })
            .collect();
        let hw: Vec<f32> = items
            .iter()
            .map(|i| match i {
                MenuItem::Action { hint: h, .. } if !h.is_empty() => gfx.measure(h, &hint).0,
                _ => 0.0,
            })
            .collect();
        let layout = menu::layout(&items, &lw, &hw, &metrics);
        Self { items, layout, hover: None, label, hint, gutter: metrics.gutter, open_child: None }
    }

    /// Row of item `index`, in menu-local DIPs.
    pub fn item_rect(&self, index: usize) -> Option<Rect> {
        self.layout.rows.get(index).copied()
    }

    /// Size in DIPs.
    pub fn size(&self) -> (f32, f32) {
        (self.layout.width, self.layout.height)
    }

    pub fn paint(&self, p: &mut Painter, theme: &Theme) {
        let (w, h) = self.size();
        let bounds = Rect::new(0.0, 0.0, w, h);
        let radius = theme.corner_radius + 2.0;
        p.glass(bounds, radius, theme.menu_background, theme.tokens.rim, theme.menu_border, theme.tokens.sheen);
        // Right to left: the check mark at the right, hints and chevrons at the left.
        let m = |r: Rect| if theme.rtl { wex_core::access::mirror(r, w) } else { r };
        for (i, (item, row)) in self.items.iter().zip(&self.layout.rows).enumerate() {
            match item {
                MenuItem::Separator => {
                    let y = (row.y + row.h / 2.0).floor() + 0.5;
                    p.line(row.x + 8.0, y, row.right() - 8.0, y, theme.menu_border, 1.0);
                }
                MenuItem::Header(text) => {
                    let r = m(Rect::new(row.x + 12.0, row.y + 4.0, row.w - 24.0, row.h - 4.0));
                    let style = self.hint.clone().align(Align::Leading).weight(crate::gfx::Weight::SemiBold);
                    p.text(text, r, &style, theme.foreground_dim);
                }
                MenuItem::Action { enabled, checked, hint, .. } => {
                    if self.hover == Some(i) && *enabled {
                        p.fill_round(row.inset(0.0, 1.0), (theme.corner_radius - 4.0).max(4.0), theme.menu_hover);
                    }
                    let fg = if *enabled { theme.foreground } else { theme.foreground_dim.with_alpha(theme.foreground_dim.a * 0.6) };
                    if *checked {
                        let c = m(Rect::new(row.x, row.y, self.gutter, row.h));
                        p.text("\u{2713}", c, &self.label.clone().align(Align::Center), theme.accent);
                    }
                    let text_r = m(Rect::new(row.x + self.gutter, row.y, row.w - self.gutter * 1.5, row.h));
                    p.text(&item.display_label(), text_r, &self.label, fg);
                    if !hint.is_empty() {
                        let hr = m(Rect::new(row.x, row.y, row.w - self.gutter / 2.0, row.h));
                        p.text(hint, hr, &self.hint, theme.foreground_dim);
                    }
                }
                MenuItem::Submenu { .. } => {
                    if (self.hover == Some(i) || self.open_child == Some(i)) && item.is_selectable() {
                        p.fill_round(row.inset(0.0, 1.0), (theme.corner_radius - 4.0).max(4.0), theme.menu_hover);
                    }
                    let fg =
                        if item.is_selectable() { theme.foreground } else { theme.foreground_dim.with_alpha(theme.foreground_dim.a * 0.6) };
                    let text_r = m(Rect::new(row.x + self.gutter, row.y, row.w - self.gutter * 1.5, row.h));
                    p.text(&item.display_label(), text_r, &self.label, fg);
                    let ar = m(Rect::new(row.x, row.y, row.w - self.gutter / 3.0, row.h));
                    let chevron = if theme.rtl { "\u{2039}" } else { "\u{203A}" };
                    p.text(chevron, ar, &self.label.clone().align(Align::Trailing), fg);
                }
            }
        }
    }

    pub fn hovered(&self) -> Option<usize> {
        self.hover
    }

    /// Select the first item (a submenu opened from the keyboard).
    pub fn select_first(&mut self) {
        self.hover = menu::next_selectable(&self.items, None, 1);
    }

    pub fn set_hover(&mut self, i: Option<usize>) {
        self.hover = i.filter(|&i| self.items.get(i).is_some_and(MenuItem::is_selectable));
    }

    pub fn mouse_move(&mut self, pt: Point) -> MenuInput {
        let h = self.layout.hit(pt).filter(|&i| self.items[i].is_selectable());
        if h != self.hover {
            self.hover = h;
            MenuInput::Redraw
        } else {
            MenuInput::None
        }
    }

    pub fn mouse_leave(&mut self) -> MenuInput {
        if self.hover.take().is_some() {
            MenuInput::Redraw
        } else {
            MenuInput::None
        }
    }

    pub fn click(&self, pt: Point) -> MenuInput {
        match self.layout.hit(pt).map(|i| &self.items[i]) {
            Some(item) if item.is_submenu() && item.is_selectable() => MenuInput::Open(self.layout.hit(pt).unwrap_or(0)),
            Some(item) if item.is_selectable() => MenuInput::Choose(item.id().unwrap_or(0)),
            // Clicking a separator or disabled item keeps the menu open.
            Some(_) => MenuInput::None,
            None => MenuInput::Close,
        }
    }

    pub fn key(&mut self, vk: VIRTUAL_KEY) -> MenuInput {
        let step = |s: &mut Self, dir: i32| {
            s.hover = menu::next_selectable(&s.items, s.hover, dir);
            MenuInput::Redraw
        };
        match vk {
            VK_DOWN => step(self, 1),
            VK_UP => step(self, -1),
            VK_HOME => {
                self.hover = menu::next_selectable(&self.items, None, 1);
                MenuInput::Redraw
            }
            VK_END => {
                self.hover = menu::next_selectable(&self.items, None, -1);
                MenuInput::Redraw
            }
            VK_RETURN | VK_SPACE | VK_RIGHT => match self.hover.map(|i| (i, &self.items[i])) {
                Some((i, it)) if it.is_submenu() => MenuInput::Open(i),
                Some((_, it)) if vk != VK_RIGHT => it.id().map(MenuInput::Choose).unwrap_or(MenuInput::None),
                _ => MenuInput::None,
            },
            VK_ESCAPE | VK_LEFT => MenuInput::Back,
            VK_MENU => MenuInput::Close,
            _ => MenuInput::None,
        }
    }

    /// Mnemonic keys. A unique mnemonic chooses at once; a shared one cycles.
    pub fn char(&mut self, ch: char) -> MenuInput {
        let Some(i) = menu::find_mnemonic(&self.items, ch, self.hover) else { return MenuInput::None };
        let shared = self.items.iter().filter(|it| it.is_selectable() && it.mnemonic() == ch.to_lowercase().next()).count() > 1;
        if shared {
            self.hover = Some(i);
            MenuInput::Redraw
        } else if self.items[i].is_submenu() {
            self.hover = Some(i);
            MenuInput::Open(i)
        } else {
            MenuInput::Choose(self.items[i].id().unwrap_or(0))
        }
    }
}
