//! Single-line text box widget drawn with DirectWrite: caret, selection,
//! mouse placement and drag-select, clipboard, word movement, and IME
//! positioning. Editing logic lives in [`wex_core::textedit`].

use windows::Win32::Foundation::HWND;
use windows::Win32::Graphics::DirectWrite::{IDWriteTextLayout, DWRITE_HIT_TEST_METRICS, DWRITE_TEXT_METRICS};
use windows::Win32::UI::Input::KeyboardAndMouse::*;

use wex_core::config::Theme;
use wex_core::textedit::TextEdit;
use wex_core::{Point, Rect};

use crate::clipboard;
use crate::gfx::{Gfx, Painter, TextStyle};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TextInput {
    /// Nothing happened.
    None,
    /// Text changed (redraw, refresh suggestions).
    Changed,
    /// Only the caret or selection moved (redraw).
    Moved,
    Submit,
    Cancel,
    HistoryOlder,
    HistoryNewer,
    /// Tab or Right at the end: accept the inline completion.
    AcceptCompletion,
}

pub struct TextBox {
    pub edit: TextEdit,
    pub style: TextStyle,
    pub placeholder: String,
    /// Grayed text drawn after the caret (inline completion).
    pub completion: String,
    /// Draw every character as a dot and keep the text off the clipboard
    /// (passwords).
    pub masked: bool,
    /// Its element in the window's accessibility tree (window, node id):
    /// typing and caret moves are told to UI Automation clients.
    pub a11y: Option<(HWND, u32)>,
    scroll: f32,
    pending_high_surrogate: Option<u16>,
    dragging: bool,
    /// Where the text was last drawn (window DIPs).
    text_rect: Rect,
    caret_x: f32,
    /// The box's rect when it was last drawn in a mirrored window: drawn
    /// the right way round, so points in it are flipped back.
    flipped: Option<Rect>,
}

const PAD_X: f32 = 10.0;

impl TextBox {
    pub fn new(style: TextStyle) -> Self {
        Self {
            edit: TextEdit::default(),
            style,
            placeholder: String::new(),
            completion: String::new(),
            masked: false,
            a11y: None,
            scroll: 0.0,
            pending_high_surrogate: None,
            dragging: false,
            text_rect: Rect::default(),
            caret_x: 0.0,
            flipped: None,
        }
    }

    fn layout(&self, gfx: &Gfx) -> Option<IDWriteTextLayout> {
        // A masked text keeps one dot per UTF-16 unit, so positions match.
        let shown;
        let text = if self.masked {
            shown = "\u{2022}".repeat(self.edit.text().encode_utf16().count());
            shown.as_str()
        } else {
            self.edit.text()
        };
        gfx.layout(text, &self.style, 100_000.0, self.text_rect.h.max(1.0)).ok()
    }

    /// Byte offset of the character boundary closest to window point `pt`.
    /// A point from a mirrored window, as the box (drawn upright) sees it.
    fn unflip(&self, x: f32) -> f32 {
        match self.flipped {
            Some(r) => r.x + r.right() - x,
            None => x,
        }
    }

    fn hit(&self, gfx: &Gfx, pt: Point) -> usize {
        let pt = Point::new(self.unflip(pt.x), pt.y);
        let Some(l) = self.layout(gfx) else { return 0 };
        let x = pt.x - self.text_rect.x + self.scroll;
        let y = self.text_rect.h / 2.0;
        let (mut trailing, mut inside) = (Default::default(), Default::default());
        let mut m = DWRITE_HIT_TEST_METRICS::default();
        unsafe {
            if l.HitTestPoint(x, y, &mut trailing, &mut inside, &mut m).is_err() {
                return self.edit.text().len();
            }
        }
        let pos16 = m.textPosition as usize + if trailing.as_bool() { m.length as usize } else { 0 };
        self.edit.byte_of_utf16(pos16)
    }

    /// Caret position in window DIPs (for IME composition windows).
    pub fn caret_point(&self) -> Point {
        Point::new(self.unflip(self.text_rect.x + self.caret_x - self.scroll), self.text_rect.y)
    }

    pub fn caret_height(&self) -> f32 {
        self.text_rect.h
    }

    pub fn paint(&mut self, p: &mut Painter, rect: Rect, theme: &Theme, focused: bool, caret_on: bool) {
        p.fill_round(rect, theme.corner_radius, theme.input_background);
        p.stroke_round(rect, theme.corner_radius, theme.input_border, 1.0);
        if focused {
            // Fluent-style focus underline.
            let u = Rect::new(rect.x + 1.0, rect.bottom() - 2.0, rect.w - 2.0, 2.0);
            p.fill_round(u, 1.0, theme.accent);
        }
        self.paint_text(p, rect, theme, focused, caret_on);
    }

    /// The text, selection, caret and placeholder only (the caller draws
    /// the field itself).
    pub fn paint_text(&mut self, p: &mut Painter, rect: Rect, theme: &Theme, focused: bool, caret_on: bool) {
        self.flipped = p.mirrored().then_some(rect);
        p.upright(rect, |p| self.paint_text_upright(p, rect, theme, focused, caret_on));
    }

    fn paint_text_upright(&mut self, p: &mut Painter, rect: Rect, theme: &Theme, focused: bool, caret_on: bool) {
        let inner = Rect::new(rect.x + PAD_X, rect.y, rect.w - 2.0 * PAD_X, rect.h);
        self.text_rect = inner;
        let gfx = p.gfx;
        let Some(layout) = self.layout(gfx) else { return };

        let mut tm = DWRITE_TEXT_METRICS::default();
        let (mut cx, mut cy) = (0f32, 0f32);
        let mut hm = DWRITE_HIT_TEST_METRICS::default();
        unsafe {
            let _ = layout.GetMetrics(&mut tm);
            let _ = layout.HitTestTextPosition(self.edit.utf16_of(self.edit.caret()) as u32, false, &mut cx, &mut cy, &mut hm);
        }
        self.caret_x = cx;
        // Keep the caret in view, and do not scroll past the end of the text.
        let visible = inner.w - 2.0;
        if cx - self.scroll > visible {
            self.scroll = cx - visible;
        }
        if cx < self.scroll {
            self.scroll = cx;
        }
        self.scroll = self.scroll.min((tm.widthIncludingTrailingWhitespace - visible).max(0.0)).max(0.0);
        let ox = inner.x - self.scroll;

        p.push_clip(inner);
        if self.edit.has_selection() {
            let sel = self.edit.selection();
            let (s16, e16) = (self.edit.utf16_of(sel.start) as u32, self.edit.utf16_of(sel.end) as u32);
            let mut rects = [DWRITE_HIT_TEST_METRICS::default(); 16];
            let mut n = 0u32;
            unsafe {
                let _ = layout.HitTestTextRange(s16, e16 - s16, 0.0, 0.0, Some(&mut rects), &mut n);
            }
            for r in &rects[..(n as usize).min(rects.len())] {
                let color = if focused { theme.selection } else { theme.selection.with_alpha(theme.selection.a * 0.5) };
                p.fill_rect(Rect::new(ox + r.left, inner.y + r.top, r.width, r.height), color);
            }
        }
        if self.edit.text().is_empty() && !self.placeholder.is_empty() {
            p.text(&self.placeholder, inner, &self.style, theme.foreground_dim);
        } else {
            p.text_layout(&layout, ox, inner.y, theme.foreground);
        }
        if focused && !self.completion.is_empty() && self.edit.caret() == self.edit.text().len() {
            let r = Rect::new(ox + tm.widthIncludingTrailingWhitespace, inner.y, 10_000.0, inner.h);
            p.text(&self.completion, r, &self.style, theme.foreground_dim);
        }
        if focused && caret_on {
            let h = (self.style.size * 1.4).min(inner.h);
            let x = (ox + cx).round() + 0.5;
            let y = inner.y + (inner.h - h) / 2.0;
            p.line(x, y, x, y + h, theme.foreground, 1.0);
        }
        p.pop_clip();
    }

    /// The selection as character offsets (anchor, caret), for the UIA
    /// text pattern.
    pub fn sel_chars(&self) -> (usize, usize) {
        let t = self.edit.text();
        (wex_core::textunits::char_of(t, self.edit.anchor()), wex_core::textunits::char_of(t, self.edit.caret()))
    }

    /// Selects characters `start..end` (a UIA client's `Select`).
    pub fn select_chars(&mut self, start: usize, end: usize) {
        let t = self.edit.text();
        let (a, b) = (wex_core::textunits::byte_of(t, start), wex_core::textunits::byte_of(t, end));
        self.edit.move_to(a, false);
        self.edit.move_to(b, true);
        self.announce(TextInput::Moved);
    }

    /// Tells UIA clients what an input did.
    fn announce(&self, r: TextInput) -> TextInput {
        if let Some((hwnd, id)) = self.a11y {
            match r {
                TextInput::Changed => crate::uia::text_changed(hwnd, id, true),
                TextInput::Moved => crate::uia::text_changed(hwnd, id, false),
                _ => {}
            }
        }
        r
    }

    /// `WM_KEYDOWN`. Clipboard keys need the window that owns the clipboard.
    pub fn key(&mut self, hwnd: HWND, vk: VIRTUAL_KEY) -> TextInput {
        let r = self.key_inner(hwnd, vk);
        self.announce(r)
    }

    fn key_inner(&mut self, hwnd: HWND, vk: VIRTUAL_KEY) -> TextInput {
        let down = |k: VIRTUAL_KEY| unsafe { GetKeyState(k.0 as i32) } < 0;
        let (ctrl, shift) = (down(VK_CONTROL), down(VK_SHIFT));
        let before = (self.edit.text().to_owned(), self.edit.caret(), self.edit.anchor());
        if self.masked && ((ctrl && (vk == VK_C || vk == VK_X || vk == VK_INSERT)) || (shift && vk == VK_DELETE)) {
            return TextInput::None;
        }
        match vk {
            VK_LEFT => self.edit.left(shift, ctrl),
            VK_RIGHT => {
                let at_end = self.edit.caret() == self.edit.text().len() && !self.edit.has_selection();
                if at_end && !self.completion.is_empty() {
                    return TextInput::AcceptCompletion;
                }
                self.edit.right(shift, ctrl)
            }
            VK_HOME => self.edit.home(shift),
            VK_END => self.edit.end(shift),
            VK_BACK => self.edit.backspace(ctrl),
            VK_DELETE if shift => {
                clipboard::set_text(hwnd, self.edit.selected_text());
                self.edit.delete(false)
            }
            VK_DELETE => self.edit.delete(ctrl),
            VK_INSERT if ctrl => {
                clipboard::set_text(hwnd, self.edit.selected_text());
            }
            VK_INSERT if shift => self.paste(hwnd),
            VK_RETURN => return TextInput::Submit,
            VK_ESCAPE => return TextInput::Cancel,
            VK_UP => return TextInput::HistoryOlder,
            VK_DOWN => return TextInput::HistoryNewer,
            VK_TAB if !self.completion.is_empty() => return TextInput::AcceptCompletion,
            VK_A if ctrl => self.edit.select_all(),
            VK_C if ctrl => {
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
            _ => return TextInput::None,
        }
        self.classify(before)
    }

    fn paste(&mut self, hwnd: HWND) {
        if let Some(t) = clipboard::get_text(hwnd) {
            self.edit.insert(&t);
        }
    }

    fn classify(&self, before: (String, usize, usize)) -> TextInput {
        if before.0 != self.edit.text() {
            TextInput::Changed
        } else if before.1 != self.edit.caret() || before.2 != self.edit.anchor() {
            TextInput::Moved
        } else {
            TextInput::None
        }
    }

    /// `WM_CHAR` (UTF-16 code unit). Control characters are handled in [`key`](Self::key).
    pub fn char(&mut self, unit: u16) -> TextInput {
        let r = self.char_inner(unit);
        self.announce(r)
    }

    fn char_inner(&mut self, unit: u16) -> TextInput {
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
        self.edit.insert(&s);
        TextInput::Changed
    }

    pub fn mouse_down(&mut self, gfx: &Gfx, pt: Point, shift: bool, double: bool) -> TextInput {
        let pos = self.hit(gfx, pt);
        if double {
            self.edit.select_word_at(pos);
        } else {
            self.edit.move_to(pos, shift);
            self.dragging = true;
        }
        self.announce(TextInput::Moved)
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
        self.announce(TextInput::Moved)
    }

    pub fn mouse_up(&mut self) {
        self.dragging = false;
    }

    pub fn is_dragging(&self) -> bool {
        self.dragging
    }

    pub fn contains(&self, pt: Point) -> bool {
        self.text_rect.inset(-PAD_X, 0.0).contains(pt)
    }
}
