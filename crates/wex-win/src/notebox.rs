//! A multi-line text box (the notes widget): wrapped text, Enter for a new
//! line, Up and Down by line, Home and End on the line, and vertical
//! scrolling that keeps the caret in view. Editing itself is
//! [`wex_core::textedit`], as in the single-line [`TextBox`](crate::textbox::TextBox).

use windows::Win32::Foundation::HWND;
use windows::Win32::Graphics::DirectWrite::{IDWriteTextLayout, DWRITE_HIT_TEST_METRICS, DWRITE_TEXT_METRICS};
use windows::Win32::UI::Input::KeyboardAndMouse::*;

use wex_core::config::Theme;
use wex_core::textedit::TextEdit;
use wex_core::{Point, Rect};

use crate::clipboard;
use crate::gfx::{Gfx, Painter, TextStyle};
use crate::textbox::TextInput;

pub struct NoteBox {
    pub edit: TextEdit,
    pub style: TextStyle,
    pub placeholder: String,
    /// How far the text is scrolled up, DIPs.
    pub scroll: f32,
    pending_high_surrogate: Option<u16>,
    dragging: bool,
    /// Where the text was last drawn.
    rect: Rect,
    /// The caret's place in the text, last drawn (x, top, height).
    caret: (f32, f32, f32),
    /// Up/Down keep to this x across short lines.
    goal_x: Option<f32>,
    /// The text's height, last drawn.
    content_h: f32,
}

impl NoteBox {
    pub fn new(style: TextStyle) -> Self {
        NoteBox {
            edit: TextEdit::multiline(),
            style: style.wrapped(),
            placeholder: String::new(),
            scroll: 0.0,
            pending_high_surrogate: None,
            dragging: false,
            rect: Rect::default(),
            caret: (0.0, 0.0, 0.0),
            goal_x: None,
            content_h: 0.0,
        }
    }

    fn layout(&self, gfx: &Gfx) -> Option<IDWriteTextLayout> {
        gfx.layout(self.edit.text(), &self.style, self.rect.w.max(1.0), 100_000.0).ok()
    }

    /// The byte offset nearest a point in the text's own coordinates.
    fn hit_local(&self, l: &IDWriteTextLayout, x: f32, y: f32) -> usize {
        let (mut trailing, mut inside) = (Default::default(), Default::default());
        let mut m = DWRITE_HIT_TEST_METRICS::default();
        if unsafe { l.HitTestPoint(x, y, &mut trailing, &mut inside, &mut m) }.is_err() {
            return self.edit.text().len();
        }
        let pos16 = m.textPosition as usize + if trailing.as_bool() { m.length as usize } else { 0 };
        self.edit.byte_of_utf16(pos16)
    }

    fn hit(&self, gfx: &Gfx, pt: Point) -> usize {
        let Some(l) = self.layout(gfx) else { return 0 };
        self.hit_local(&l, pt.x - self.rect.x, pt.y - self.rect.y + self.scroll)
    }

    /// The caret's place (x, top, height) in the text's coordinates.
    fn caret_metrics(&self, l: &IDWriteTextLayout) -> (f32, f32, f32) {
        let (mut x, mut y) = (0f32, 0f32);
        let mut m = DWRITE_HIT_TEST_METRICS::default();
        unsafe {
            let _ = l.HitTestTextPosition(self.edit.utf16_of(self.edit.caret()) as u32, false, &mut x, &mut y, &mut m);
        }
        let h = if m.height > 0.0 { m.height } else { self.style.size * 1.35 };
        (x, y, h)
    }

    /// Caret position in window DIPs (for IME composition windows).
    pub fn caret_point(&self) -> Point {
        Point::new(self.rect.x + self.caret.0, self.rect.y + self.caret.1 - self.scroll)
    }

    pub fn caret_height(&self) -> f32 {
        self.caret.2
    }

    /// The text, selection, caret and placeholder in `rect` (the caller
    /// draws any field behind it).
    pub fn paint(&mut self, p: &mut Painter, rect: Rect, theme: &Theme, focused: bool, caret_on: bool) {
        self.rect = rect;
        let gfx = p.gfx;
        let Some(layout) = self.layout(gfx) else { return };
        let mut tm = DWRITE_TEXT_METRICS::default();
        unsafe {
            let _ = layout.GetMetrics(&mut tm);
        }
        self.content_h = tm.height;
        self.caret = self.caret_metrics(&layout);
        if focused {
            // Keep the caret in view.
            let (_, cy, ch) = self.caret;
            if cy + ch - self.scroll > rect.h {
                self.scroll = cy + ch - rect.h;
            }
            if cy < self.scroll {
                self.scroll = cy;
            }
        }
        self.scroll = self.scroll.min((self.content_h - rect.h).max(0.0)).max(0.0);
        let oy = rect.y - self.scroll;

        p.push_clip(rect);
        if self.edit.has_selection() {
            let sel = self.edit.selection();
            let (s16, e16) = (self.edit.utf16_of(sel.start) as u32, self.edit.utf16_of(sel.end) as u32);
            let mut n = 0u32;
            unsafe {
                let _ = layout.HitTestTextRange(s16, e16 - s16, 0.0, 0.0, None, &mut n);
            }
            let mut rects = vec![DWRITE_HIT_TEST_METRICS::default(); n.max(1) as usize];
            unsafe {
                let _ = layout.HitTestTextRange(s16, e16 - s16, 0.0, 0.0, Some(&mut rects), &mut n);
            }
            let color = if focused { theme.selection } else { theme.selection.with_alpha(theme.selection.a * 0.5) };
            for r in &rects[..(n as usize).min(rects.len())] {
                // An empty line in the selection still shows a sliver.
                let w = r.width.max(4.0);
                p.fill_rect(Rect::new(rect.x + r.left, oy + r.top, w, r.height), color);
            }
        }
        if self.edit.text().is_empty() && !self.placeholder.is_empty() {
            p.text(&self.placeholder, rect, &self.style, theme.foreground_dim);
        } else {
            p.text_layout(&layout, rect.x, oy, theme.foreground);
        }
        if focused && caret_on {
            let (cx, cy, ch) = self.caret;
            let x = (rect.x + cx).round() + 0.5;
            p.line(x, oy + cy, x, oy + cy + ch, theme.foreground, 1.0);
        }
        p.pop_clip();
    }

    /// Scrolls by a mouse wheel's `delta` (120 a notch). True if it moved.
    pub fn wheel(&mut self, delta: i32) -> bool {
        let before = self.scroll;
        let max = (self.content_h - self.rect.h).max(0.0);
        self.scroll = (self.scroll - delta as f32 / 120.0 * self.style.size * 3.0).clamp(0.0, max);
        self.scroll != before
    }

    /// Moves the caret a line up (-1) or down (1), keeping to its column.
    fn vertical(&mut self, gfx: &Gfx, dir: i32, extend: bool) {
        let Some(l) = self.layout(gfx) else { return };
        let (x, y, h) = self.caret_metrics(&l);
        let goal = *self.goal_x.get_or_insert(x);
        let target_y = if dir < 0 { y - h * 0.5 } else { y + h * 1.5 };
        let pos = if target_y < 0.0 {
            0
        } else if target_y > self.content_h.max(h) {
            self.edit.text().len()
        } else {
            self.hit_local(&l, goal, target_y)
        };
        self.edit.move_to(pos, extend);
    }

    /// Home or End of the caret's line (as wrapped).
    fn line_edge(&mut self, gfx: &Gfx, end: bool, extend: bool) {
        let Some(l) = self.layout(gfx) else { return };
        let (_, y, h) = self.caret_metrics(&l);
        let x = if end { self.rect.w + 10_000.0 } else { -10_000.0 };
        let mut pos = self.hit_local(&l, x, y + h * 0.5);
        // End lands after a wrapped line's trailing space, or after its
        // line break: step back over a break.
        if end {
            let t = self.edit.text();
            if pos > 0 && t[..pos].ends_with('\n') {
                pos -= 1;
            }
        }
        self.edit.move_to(pos, extend);
    }

    /// `WM_KEYDOWN`. Enter and Tab go into the text; Esc is `Cancel`.
    pub fn key(&mut self, gfx: &Gfx, hwnd: HWND, vk: VIRTUAL_KEY) -> TextInput {
        let down = |k: VIRTUAL_KEY| unsafe { GetKeyState(k.0 as i32) } < 0;
        let (ctrl, shift) = (down(VK_CONTROL), down(VK_SHIFT));
        let before = (self.edit.text().to_owned(), self.edit.caret(), self.edit.anchor());
        if vk != VK_UP && vk != VK_DOWN {
            self.goal_x = None;
        }
        match vk {
            VK_LEFT => self.edit.left(shift, ctrl),
            VK_RIGHT => self.edit.right(shift, ctrl),
            VK_UP => self.vertical(gfx, -1, shift),
            VK_DOWN => self.vertical(gfx, 1, shift),
            VK_HOME if ctrl => self.edit.home(shift),
            VK_END if ctrl => self.edit.end(shift),
            VK_HOME => self.line_edge(gfx, false, shift),
            VK_END => self.line_edge(gfx, true, shift),
            VK_PRIOR | VK_NEXT => {
                let lines = ((self.rect.h / (self.style.size * 1.35)).floor() as i32 - 1).max(1);
                for _ in 0..lines {
                    self.vertical(gfx, if vk == VK_PRIOR { -1 } else { 1 }, shift);
                }
            }
            VK_BACK => self.edit.backspace(ctrl),
            VK_DELETE if shift => {
                clipboard::set_text(hwnd, self.edit.selected_text());
                self.edit.delete(false)
            }
            VK_DELETE => self.edit.delete(ctrl),
            VK_RETURN => self.edit.insert("\n"),
            VK_TAB => self.edit.insert("    "),
            VK_ESCAPE => return TextInput::Cancel,
            VK_A if ctrl => self.edit.select_all(),
            VK_C | VK_INSERT if ctrl => {
                if self.edit.has_selection() {
                    clipboard::set_text(hwnd, self.edit.selected_text());
                }
            }
            VK_X if ctrl => {
                if self.edit.has_selection() {
                    clipboard::set_text(hwnd, self.edit.selected_text());
                    self.edit.backspace(false);
                }
            }
            VK_V if ctrl => self.paste(hwnd),
            VK_INSERT if shift => self.paste(hwnd),
            _ => return TextInput::None,
        }
        if before.0 != self.edit.text() {
            TextInput::Changed
        } else if before.1 != self.edit.caret() || before.2 != self.edit.anchor() {
            TextInput::Moved
        } else {
            TextInput::None
        }
    }

    fn paste(&mut self, hwnd: HWND) {
        if let Some(t) = clipboard::get_text(hwnd) {
            self.edit.insert(&t.replace("\r\n", "\n").replace('\r', "\n"));
        }
    }

    /// `WM_CHAR`. Control characters come through [`key`](Self::key).
    pub fn char(&mut self, unit: u16) -> TextInput {
        if (0xD800..0xDC00).contains(&unit) {
            self.pending_high_surrogate = Some(unit);
            return TextInput::None;
        }
        let s = if (0xDC00..0xE000).contains(&unit) {
            match self.pending_high_surrogate.take() {
                Some(high) => String::from_utf16_lossy(&[high, unit]),
                None => return TextInput::None,
            }
        } else {
            self.pending_high_surrogate = None;
            if unit < 0x20 || unit == 0x7F {
                return TextInput::None;
            }
            String::from_utf16_lossy(&[unit])
        };
        self.goal_x = None;
        self.edit.insert(&s);
        TextInput::Changed
    }

    pub fn mouse_down(&mut self, gfx: &Gfx, pt: Point, shift: bool, double: bool) -> TextInput {
        let pos = self.hit(gfx, pt);
        self.goal_x = None;
        if double {
            self.edit.select_word_at(pos);
        } else {
            self.edit.move_to(pos, shift);
            self.dragging = true;
        }
        TextInput::Moved
    }

    pub fn mouse_move(&mut self, gfx: &Gfx, pt: Point) -> TextInput {
        if !self.dragging {
            return TextInput::None;
        }
        let pos = self.hit(gfx, pt);
        if pos == self.edit.caret() {
            return TextInput::None;
        }
        self.edit.move_to(pos, true);
        TextInput::Moved
    }

    pub fn mouse_up(&mut self) {
        self.dragging = false;
    }

    pub fn is_dragging(&self) -> bool {
        self.dragging
    }

    pub fn contains(&self, pt: Point) -> bool {
        self.rect.contains(pt)
    }
}
