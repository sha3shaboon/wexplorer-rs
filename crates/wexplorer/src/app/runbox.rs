//! The Run box (Win+R): type a program, path, URL or shell: URI and press
//! Enter. It has history (Up/Down), inline completion (Tab or Right), and
//! Ctrl+Shift+Enter to run as administrator.

use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows::Win32::UI::Input::Ime::{ImmGetContext, ImmReleaseContext, ImmSetCompositionWindow, CFS_POINT, COMPOSITIONFORM};
use windows::Win32::UI::Input::KeyboardAndMouse::{GetKeyState, ReleaseCapture, SetCapture, SetFocus, VIRTUAL_KEY, VK_CONTROL, VK_SHIFT};
use windows::Win32::UI::WindowsAndMessaging::*;

use wex_core::config::Edge;
use wex_core::geom::PxRect;
use wex_core::{Point, Rect};
use wex_win::backdrop;
use wex_win::gfx::{Align, Surface, TextStyle, Weight};
use wex_win::textbox::{TextBox, TextInput};
use wex_win::util::{loword, x_of, y_of};
use wex_win::window::{self, CreateSpec};

use super::launch::{self, Origin};
use super::log;
use super::shell::{self, Shell, CLASS_RUN, TIMER_CARET};

const W: f32 = 460.0;
const H: f32 = 184.0;
const MARGIN: f32 = 16.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Button {
    Ok,
    Cancel,
}

pub struct RunBox {
    pub hwnd: HWND,
    surface: Surface,
    pub textbox: TextBox,
    pub error: Option<String>,
    focused: bool,
    caret_on: bool,
    hover: Option<Button>,
    pressed: Option<Button>,
    busy: bool,
}

fn input_rect() -> Rect {
    Rect::new(MARGIN, 72.0, W - 2.0 * MARGIN, 34.0)
}

fn button_rect(b: Button) -> Rect {
    let (bw, bh) = (96.0, 32.0);
    let y = H - MARGIN - bh;
    match b {
        Button::Cancel => Rect::new(W - MARGIN - bw, y, bw, bh),
        Button::Ok => Rect::new(W - MARGIN - 2.0 * bw - 8.0, y, bw, bh),
    }
}

fn button_at(p: Point) -> Option<Button> {
    [Button::Ok, Button::Cancel].into_iter().find(|b| button_rect(*b).contains(p))
}

impl Shell {
    /// Open (or focus) the Run box, optionally prefilled and with an error shown.
    pub fn open_run(&mut self, text: Option<&str>, error: Option<String>) {
        self.close_menu();
        if self.run.is_none() {
            let Some(mon) = window::primary_monitor() else { return };
            let scale = wex_win::gfx::ui_scale(mon.dpi);
            let (w, h) = ((W * scale).round() as i32, (H * scale).round() as i32);
            let m = (12.0 * scale).round() as i32;
            let work = mon.work;
            // In the corner next to where Start opens.
            let edge = self.main_bar().edge;
            let y = if edge == Edge::Top { work.top + m } else { work.bottom - h - m };
            let x = if edge == Edge::Right { work.right - m - w } else { work.left + m };
            let rect = PxRect::new(x, y, x + w, y + h);
            let hwnd = match window::create_window(&CreateSpec {
                class: CLASS_RUN,
                title: "Run",
                style: WS_POPUP,
                ex_style: WS_EX_TOOLWINDOW | WS_EX_TOPMOST | WS_EX_NOREDIRECTIONBITMAP,
                rect,
                owner: None,
            }) {
                Ok(h) => h,
                Err(e) => {
                    log::error(&format!("run window: {e}"));
                    return;
                }
            };
            let surface = match Surface::new(&self.gfx, hwnd, w as u32, h as u32, mon.dpi) {
                Ok(mut s) => {
                    s.set_label("run_box");
                    s
                }
                Err(e) => {
                    log::error(&format!("run surface: {e}"));
                    unsafe {
                        let _ = DestroyWindow(hwnd);
                    }
                    return;
                }
            };
            backdrop::round_corners(hwnd, false);
            backdrop::apply(hwnd, self.cfg.taskbar.backdrop, self.cfg.theme.menu_background, self.cfg.theme.tokens.dark);
            let mut textbox = TextBox::new(TextStyle::new(&self.cfg.theme.font_family, self.cfg.theme.font_size + 2.0));
            textbox.placeholder = "Program, folder, document or website".into();
            textbox.a11y = Some((hwnd, wex_core::a11y::id(2, 0)));
            self.run = Some(RunBox {
                hwnd,
                surface,
                textbox,
                error: None,
                focused: true,
                caret_on: true,
                hover: None,
                pressed: None,
                busy: false,
            });
            if let Some(last) = self.history.entries().first().cloned() {
                if text.is_none() {
                    self.run.as_mut().unwrap().textbox.edit.set_text_selected(&last, true);
                }
            }
        }
        let run = self.run.as_mut().unwrap();
        if let Some(t) = text {
            run.textbox.edit.set_text_selected(t, true);
        }
        run.error = error;
        run.busy = false;
        self.history.reset_cursor();
        self.paint_run();
        let hwnd = self.run.as_ref().unwrap().hwnd;
        unsafe {
            let _ = ShowWindow(hwnd, SW_SHOW);
            let _ = SetForegroundWindow(hwnd);
            let _ = SetFocus(Some(hwnd));
        }
        self.run_focus(true);
    }

    pub fn close_run(&mut self) {
        if let Some(r) = self.run.take() {
            unsafe {
                let _ = DestroyWindow(r.hwnd);
            }
        }
    }

    fn run_focus(&mut self, on: bool) {
        let Some(r) = &mut self.run else { return };
        r.focused = on;
        r.caret_on = true;
        unsafe {
            if on {
                SetTimer(Some(r.hwnd), TIMER_CARET, GetCaretBlinkTime().max(200), None);
            } else {
                let _ = KillTimer(Some(r.hwnd), TIMER_CARET);
            }
        }
        shell::invalidate(r.hwnd);
    }

    pub fn paint_run(&mut self) {
        let Some(r) = &mut self.run else { return };
        shell::validate_paint(r.hwnd);
        let theme = &self.cfg.theme;
        let title = TextStyle::new(&theme.font_family, theme.font_size + 5.0).weight(Weight::SemiBold);
        let body = TextStyle::new(&theme.font_family, theme.font_size);
        let btn = TextStyle::new(&theme.font_family, theme.font_size).align(Align::Center);
        let (hover, pressed, focused, caret_on, busy) = (r.hover, r.pressed, r.focused, r.caret_on, r.busy);
        let error = r.error.clone();
        let tb = &mut r.textbox;
        let result = r.surface.draw(|p| {
            let bounds = Rect::new(0.0, 0.0, W, H);
            let radius = theme.corner_radius + 2.0;
            p.glass(bounds, radius, theme.menu_background, theme.tokens.rim, theme.menu_border, theme.tokens.sheen);
            p.text("Run", Rect::new(MARGIN, 12.0, W - 2.0 * MARGIN, 28.0), &title, theme.foreground);
            p.text(
                "Type the name of a program, folder, document or website.",
                Rect::new(MARGIN, 42.0, W - 2.0 * MARGIN, 22.0),
                &body,
                theme.foreground_dim,
            );
            tb.paint(p, input_rect(), theme, focused, caret_on);
            let status_r = Rect::new(MARGIN, 110.0, W - 2.0 * MARGIN, 20.0);
            match &error {
                Some(e) => p.text(e, status_r, &body, theme.error),
                None if busy => p.text("Starting…", status_r, &body, theme.foreground_dim),
                None => p.text("Ctrl+Shift+Enter runs as administrator", status_r, &body, theme.foreground_dim),
            }
            for b in [Button::Ok, Button::Cancel] {
                let r = button_rect(b);
                let primary = b == Button::Ok;
                let base = if primary { theme.accent } else { theme.input_background };
                let fill = if pressed == Some(b) {
                    base.mix(wex_core::Color::BLACK, 0.2)
                } else if hover == Some(b) {
                    base.mix(wex_core::Color::WHITE, 0.12)
                } else {
                    base
                };
                p.fill_round(r, theme.corner_radius, fill);
                if !primary {
                    p.stroke_round(r, theme.corner_radius, theme.input_border, 1.0);
                }
                let fg = if primary { super::flyout::on_color(theme.accent) } else { theme.foreground };
                p.text(if primary { "OK" } else { "Cancel" }, r, &btn, fg);
            }
        });
        if let Err(e) = result {
            self.render_failed("run box", &e);
        }
    }

    fn run_submit(&mut self, elevate: bool) {
        let Some(r) = &mut self.run else { return };
        let text = r.textbox.edit.text().trim().to_owned();
        if text.is_empty() {
            return;
        }
        let hwnd = r.hwnd;
        match launch::parse(&text, Origin::RunBox, elevate) {
            Some(req) => {
                r.busy = true;
                r.error = None;
                self.launch(req);
            }
            None => r.error = Some("Nothing to run.".into()),
        }
        shell::invalidate(hwnd);
    }

    fn run_update_completion(&mut self) {
        let Some(r) = &mut self.run else { return };
        let text = r.textbox.edit.text();
        r.textbox.completion = self.history.complete(text).map(|full| full[text.len()..].to_owned()).unwrap_or_default();
    }

    fn run_text_input(&mut self, input: TextInput) {
        let ctrl_shift = unsafe { GetKeyState(VK_CONTROL.0 as i32) < 0 && GetKeyState(VK_SHIFT.0 as i32) < 0 };
        match input {
            TextInput::None => return,
            TextInput::Submit => return self.run_submit(ctrl_shift),
            TextInput::Cancel => return self.close_run(),
            TextInput::HistoryOlder | TextInput::HistoryNewer => {
                let entry = if input == TextInput::HistoryOlder { self.history.older() } else { self.history.newer() };
                let entry = entry.map(str::to_owned);
                if let Some(r) = &mut self.run {
                    match entry {
                        Some(e) => r.textbox.edit.set_text_selected(&e, true),
                        None => r.textbox.edit.set_text(""),
                    }
                    r.textbox.completion.clear();
                }
            }
            TextInput::AcceptCompletion => {
                if let Some(r) = &mut self.run {
                    let c = std::mem::take(&mut r.textbox.completion);
                    r.textbox.edit.end(false);
                    r.textbox.edit.insert(&c);
                }
            }
            TextInput::Changed => {
                if let Some(r) = &mut self.run {
                    r.error = None;
                }
                self.history.reset_cursor();
                self.run_update_completion();
            }
            TextInput::Moved => {}
        }
        if let Some(r) = &mut self.run {
            r.caret_on = true;
            shell::invalidate(r.hwnd);
        }
    }

    pub fn run_message(&mut self, hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> Option<LRESULT> {
        if self.run.as_ref().map(|r| r.hwnd) != Some(hwnd) {
            return None;
        }
        let scale = self.run.as_ref().map(|r| r.surface.scale()).unwrap_or(1.0);
        let pt = Point::new(x_of(lp) as f32 / scale, y_of(lp) as f32 / scale);
        match msg {
            WM_PAINT => self.paint_run(),
            WM_ACTIVATE => {
                let active = loword(wp) != WA_INACTIVE;
                if active {
                    unsafe {
                        let _ = SetFocus(Some(hwnd));
                    }
                }
                self.run_focus(active);
            }
            WM_SETFOCUS => self.run_focus(true),
            WM_KILLFOCUS => self.run_focus(false),
            WM_TIMER if wp.0 == TIMER_CARET => {
                let r = self.run.as_mut()?;
                r.caret_on = !r.caret_on;
                shell::invalidate(hwnd);
            }
            WM_KEYDOWN => {
                let input = self.run.as_mut()?.textbox.key(hwnd, VIRTUAL_KEY(wp.0 as u16));
                self.run_text_input(input);
            }
            WM_CHAR => {
                let input = self.run.as_mut()?.textbox.char(wp.0 as u16);
                self.run_text_input(input);
            }
            WM_IME_STARTCOMPOSITION => {
                let r = self.run.as_ref()?;
                let c = r.textbox.caret_point();
                unsafe {
                    let himc = ImmGetContext(hwnd);
                    if !himc.is_invalid() {
                        let form = COMPOSITIONFORM {
                            dwStyle: CFS_POINT,
                            ptCurrentPos: POINT { x: (c.x * scale) as i32, y: (c.y * scale) as i32 },
                            rcArea: RECT::default(),
                        };
                        let _ = ImmSetCompositionWindow(himc, &form);
                        let _ = ImmReleaseContext(hwnd, himc);
                    }
                }
                return None;
            }
            WM_LBUTTONDOWN | WM_LBUTTONDBLCLK => {
                if let Some(b) = button_at(pt) {
                    self.run.as_mut()?.pressed = Some(b);
                    unsafe { SetCapture(hwnd) };
                } else if input_rect().contains(pt) {
                    let shift = unsafe { GetKeyState(VK_SHIFT.0 as i32) } < 0;
                    let gfx = self.gfx.clone();
                    let r = self.run.as_mut()?;
                    r.textbox.mouse_down(&gfx, pt, shift, msg == WM_LBUTTONDBLCLK);
                    r.caret_on = true;
                    unsafe { SetCapture(hwnd) };
                } else {
                    // Drag the box by its background. The move loop is modal,
                    // so start it after this message, outside the state borrow.
                    let raw = hwnd.0 as isize;
                    window::defer(move || unsafe {
                        let _ = ReleaseCapture();
                        SendMessageW(HWND(raw as *mut _), WM_NCLBUTTONDOWN, Some(WPARAM(HTCAPTION as usize)), Some(LPARAM(0)));
                    });
                }
                shell::invalidate(hwnd);
            }
            WM_MOUSEMOVE => {
                let gfx = self.gfx.clone();
                let r = self.run.as_mut()?;
                let hover = button_at(pt);
                let moved = r.textbox.mouse_move(&gfx, pt) != TextInput::None;
                if hover != r.hover || moved {
                    r.hover = hover;
                    shell::invalidate(hwnd);
                }
                let cursor = if r.textbox.is_dragging() || input_rect().contains(pt) { IDC_IBEAM } else { IDC_ARROW };
                unsafe {
                    if let Ok(c) = LoadCursorW(None, cursor) {
                        SetCursor(Some(c));
                    }
                }
            }
            WM_SETCURSOR => return Some(LRESULT(1)),
            WM_LBUTTONUP => {
                unsafe {
                    let _ = ReleaseCapture();
                }
                let r = self.run.as_mut()?;
                r.textbox.mouse_up();
                let pressed = r.pressed.take();
                shell::invalidate(hwnd);
                match (pressed, button_at(pt)) {
                    (Some(Button::Ok), Some(Button::Ok)) => self.run_submit(false),
                    (Some(Button::Cancel), Some(Button::Cancel)) => self.close_run(),
                    _ => {}
                }
            }
            WM_CLOSE => self.close_run(),
            _ => return None,
        }
        Some(LRESULT(0))
    }
}

impl Shell {
    pub fn run_a11y(&mut self) -> Option<wex_core::a11y::Tree> {
        use wex_core::a11y::{id, Node, Role, Tree};
        let r = self.run.as_ref()?;
        let origin = wex_win::window::window_rect(r.hwnd);
        let scale = r.surface.scale();
        let px = |x: Rect| super::a11y::to_px(origin, scale, x);
        let mut t = Tree::new(Role::Window, "Run", origin);
        t.add(
            0,
            Node::new(
                id(1, 0),
                Role::Text,
                "Type the name of a program, folder, document or Internet resource, and Windows will open it for you.",
                px(Rect::new(MARGIN, 16.0, W - 2.0 * MARGIN, 48.0)),
            ),
        );
        t.add(
            0,
            Node::new(id(2, 0), Role::Edit, "Open", px(input_rect()))
                .with_text(r.textbox.edit.text(), true, r.textbox.sel_chars())
                .with_focus(r.focused),
        );
        if let Some(e) = &r.error {
            t.add(0, Node::new(id(3, 0), Role::Text, e.clone(), px(Rect::new(MARGIN, 110.0, W - 2.0 * MARGIN, 20.0))));
        }
        t.add(0, Node::button(id(4, 0), "OK", px(button_rect(Button::Ok))).disabled(r.busy));
        t.add(0, Node::button(id(4, 1), "Cancel", px(button_rect(Button::Cancel))));
        Some(t)
    }

    pub fn run_a11y_act(&mut self, node: u32, action: wex_core::a11y::Action) {
        use wex_core::a11y::Action;
        match (wex_core::a11y::split_id(node), action) {
            ((2, _), Action::SetValue(text)) => {
                if let Some(r) = self.run.as_mut() {
                    r.textbox.edit.set_text(&text);
                    r.error = None;
                }
                self.run_update_completion();
                self.paint_run();
            }
            ((2, _), Action::SelectText(a, b)) => {
                if let Some(r) = self.run.as_mut() {
                    r.textbox.select_chars(a, b);
                }
                self.paint_run();
            }
            ((4, 0), Action::Invoke) => self.run_submit(false),
            ((4, 1), Action::Invoke) => self.close_run(),
            _ => {}
        }
    }
}
