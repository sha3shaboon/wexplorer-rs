//! The lock screen's window: one borderless window over the whole primary
//! screen, the curtain and the sign-in drawn in it, and what keys, clicks
//! and swipes do.

use std::cell::RefCell;
use std::path::PathBuf;
use std::rc::Rc;
use std::time::Instant;

use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::WindowsAndMessaging::*;

use wex_core::config::Theme;
use wex_core::geom::{Point, PxRect, Rect};
use wex_core::i18n::tr;
use wex_core::lock::{self, Account, Action, Event, Failure, Handoff, LockConfig, LockMedia, LockStatus, Notice, Secret, Stage, Submit};
use wex_win::gfx::{Gfx, GlassPicture, Surface, TextStyle, Weight};
use wex_win::textbox::{TextBox, TextInput};
use wex_win::util::{loword, x_of, y_of};
use wex_win::window::{self, CreateSpec};
use windows::Win32::Graphics::Direct2D::ID2D1Bitmap1;

use crate::theme;

pub const CLASS: &str = "WexLockScreen";
const TIMER_CLOCK: usize = 1;
const TIMER_CARET: usize = 2;
const TIMER_ANSWER: usize = 3;
const TIMER_NOTE: usize = 4;

pub struct Options {
    pub config: Option<PathBuf>,
    /// Sample notifications and media (the self-test, and screenshots).
    pub sample: bool,
    /// On the secure desktop of a locked session, started by the service.
    pub secure: bool,
    /// The locked session's account (from the service).
    pub user: Option<String>,
    /// Its domain (the PC's name for a local account), and the session.
    pub domain: Option<String>,
    pub session: Option<u32>,
}

/// What is under the pointer.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Hit {
    None,
    Field,
    Submit,
    Pin,
    Options,
    Back,
    Prev,
    Play,
    Next,
}

thread_local! {
    pub static APP: RefCell<Option<App>> = const { RefCell::new(None) };
}

/// Runs `f` on the app, or not at all while it is already in use: a UI
/// Automation event raised from inside a handler (a text box announcing a
/// key) reads the tree back synchronously, and then gets the cached one.
pub fn with<R>(f: impl FnOnce(&mut App) -> R) -> Option<R> {
    APP.with(|a| a.try_borrow_mut().ok().and_then(|mut g| g.as_mut().map(f)))
}

thread_local! {
    static START: Instant = Instant::now();
}

/// Seconds since the program started.
pub fn now() -> f64 {
    START.with(|s| s.elapsed().as_secs_f64())
}

/// Where Windows' answer comes from: nothing checks a password in the
/// preview; the credential provider does on the secure desktop (M28d).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Backend {
    Preview,
    /// Over Windows' own lock screen. Until the credential provider
    /// (M28d) takes the password, signing in is Windows' own: leaving the
    /// curtain closes this one, and Windows' sign-in is underneath.
    Secure,
}

pub struct App {
    pub hwnd: HWND,
    pub surface: Surface,
    pub gfx: Rc<Gfx>,
    pub theme: Theme,
    pub lock: LockConfig,
    pub backend: Backend,
    pub stage: Stage,
    pub account: Account,
    pub user: String,
    /// The account's domain, and its session (on the secure desktop).
    pub domain: String,
    pub session: u32,
    pub notices: Vec<Notice>,
    pub media: Option<LockMedia>,
    pub status: LockStatus,
    pub time: String,
    pub date: String,
    pub password: TextBox,
    pub caret_on: bool,
    pub hover: Hit,
    pub press: Option<Hit>,
    /// Buttons and the field as last drawn, for the pointer and screen readers.
    pub hits: Vec<(Rect, Hit, &'static str)>,
    /// A drag up the curtain: where it started and where it is.
    pub swipe: Option<(f32, f32)>,
    pub last_input: Instant,
    /// A line the preview shows in place of what Windows would do.
    pub note: Option<&'static str>,
    /// The answer the preview gives to the next try (the self-test sets it).
    pub preview_answer: Option<Failure>,
    pub tries: Vec<String>,
    pub paints: u32,
    /// The desktop's picture at the screen's size, once decoded.
    pub wallpaper: Option<ID2D1Bitmap1>,
    /// The picture is in (or there is none, or it failed): the self-test
    /// waits for it before its screenshots.
    pub picture_done: bool,
    /// The config file it was started with (the look file sits beside it).
    config: Option<PathBuf>,
}

fn text(theme: &Theme, size: f32) -> TextStyle {
    TextStyle::new(&theme.font_family, size).weight(Weight::Normal)
}

impl App {
    pub fn create(opts: &Options) -> Result<HWND, String> {
        let raw = theme::load(opts.config.as_deref());
        // The desktop's picture, colour and mode, as the shell saved them.
        let look = theme::look(opts.config.as_deref());
        let (cfg, th) = theme::resolve(&raw, look.as_ref());
        let picture = if th.tokens.high_contrast { String::new() } else { theme::wallpaper(look.as_ref()) };
        let gfx = Gfx::new().map_err(|e| format!("graphics: {e}"))?;
        window::register_class(&window::ClassSpec { name: CLASS, wndproc: Some(wndproc), style: WNDCLASS_STYLES(0) })
            .map_err(|e| e.to_string())?;
        let mon = window::primary_monitor().ok_or("no monitor")?;
        let b = mon.bounds;
        let hwnd = window::create_window(&CreateSpec {
            class: CLASS,
            title: tr("Lock screen"),
            style: WS_POPUP,
            ex_style: WS_EX_TOPMOST | WS_EX_NOREDIRECTIONBITMAP,
            rect: PxRect::new(b.left, b.top, b.right, b.bottom),
            owner: None,
        })
        .map_err(|e| e.to_string())?;
        let (cw, ch) = window::client_size(hwnd);
        let mut surface = Surface::new(&gfx, hwnd, cw, ch, window::dpi_of_window(hwnd)).map_err(|e| e.to_string())?;
        surface.set_label("lock");
        surface.set_mirror(cfg.theme.rtl);
        let th_dark = th.tokens.dark;
        let mut password = TextBox::new(text(&th, 15.0));
        password.masked = true;
        password.placeholder = tr("Password").into();
        password.a11y = Some((hwnd, crate::access::FIELD));
        let (notices, media) = if opts.sample { sample() } else { (Vec::new(), None) };
        let app = App {
            hwnd,
            surface,
            gfx,
            lock: raw.lock.clone().sanitized(),
            theme: th,
            backend: if opts.secure { Backend::Secure } else { Backend::Preview },
            stage: Stage::Curtain,
            // The preview shows the PIN button; the real one only when a PIN is set up.
            account: Account { has_pin: !opts.secure || crate::signin::pin_set_up() },
            domain: opts.domain.clone().unwrap_or_default(),
            session: opts.session.unwrap_or(0),
            user: opts.user.clone().filter(|u| !u.is_empty()).unwrap_or_else(crate::sys::user_name),
            notices,
            media,
            status: crate::sys::status(),
            time: crate::sys::time_text(),
            date: crate::sys::date_text(),
            password,
            caret_on: true,
            hover: Hit::None,
            press: None,
            hits: Vec::new(),
            swipe: None,
            last_input: Instant::now(),
            note: None,
            preview_answer: Some(Failure::Wrong),
            tries: Vec::new(),
            paints: 0,
            wallpaper: None,
            picture_done: picture.is_empty(),
            config: opts.config.clone(),
        };
        if !picture.is_empty() {
            crate::picture::load(hwnd, picture, b, !th_dark);
        }
        APP.with(|a| *a.borrow_mut() = Some(app));
        wex_win::uia::set_source(crate::access::tree);
        unsafe {
            SetTimer(Some(hwnd), TIMER_CLOCK, 1000, None);
            SetTimer(Some(hwnd), TIMER_CARET, GetCaretBlinkTime().max(300), None);
            let _ = ShowWindow(hwnd, SW_SHOW);
            let _ = SetForegroundWindow(hwnd);
        }
        crate::log(&format!("lock screen shown ({}x{} px)", b.width(), b.height()));
        Ok(hwnd)
    }

    pub fn scale(&self) -> f32 {
        self.surface.scale()
    }

    pub fn size(&self) -> (f32, f32) {
        self.surface.size_dip()
    }

    pub fn invalidate(&self) {
        unsafe {
            let _ = windows::Win32::Graphics::Gdi::InvalidateRect(Some(self.hwnd), None, false);
        }
    }

    /// The curtain's layout for this screen.
    pub fn layout(&self) -> lock::LockLayout {
        let (w, h) = self.size();
        let (apps, more) = lock::summarize(&self.notices, 4);
        let rows = if self.lock.notifications { apps.len() + usize::from(more > 0) } else { 0 };
        let shows = lock::Shows { media: self.lock.media && self.media.is_some(), notice_rows: rows, status: self.lock.status };
        // The window itself is mirrored right to left, so the layout is not.
        lock::layout(w, h, shows, false)
    }

    /// Leave it to Windows' own sign-in, right under this curtain.
    fn hand_to_windows(&mut self) {
        crate::log("to Windows' own sign-in");
        unsafe {
            let _ = DestroyWindow(self.hwnd);
        }
    }

    /// Feed the model an event and do what it asks.
    pub fn event(&mut self, ev: Event) {
        let was = self.stage;
        let (next, action) = self.stage.next(ev, &self.lock, self.account);
        self.stage = next;
        if was != next {
            crate::log(&format!("stage: {was:?} -> {next:?} on {ev:?}"));
            if !matches!(next, Stage::Password { .. }) {
                self.password.edit.set_text("");
            }
            wex_win::uia::invalidate(self.hwnd);
            // A PIN, or the other sign-in options, are Windows' own: this
            // curtain goes, and Windows' sign-in is right under it.
            if self.backend == Backend::Secure && matches!(next, Stage::Windows(_)) {
                self.hand_to_windows();
                return;
            }
        }
        match action {
            Some(Action::Try) => {
                let password = Secret::new(self.password.edit.text().encode_utf16().collect());
                // Never logged or kept: only how long it was, for the self-test.
                self.tries.push("•".repeat(self.password.edit.text().chars().count()));
                self.password.edit.wipe();
                match self.backend {
                    Backend::Preview => unsafe {
                        drop(password);
                        SetTimer(Some(self.hwnd), TIMER_ANSWER, 500, None);
                    },
                    Backend::Secure => {
                        let submit = Submit { domain: self.domain.clone(), user: self.user.clone(), password };
                        crate::signin::hand_over(self.hwnd, self.session, submit);
                        // If Windows never answers, its own sign-in takes over.
                        unsafe {
                            SetTimer(Some(self.hwnd), TIMER_ANSWER, 35_000, None);
                        }
                    }
                }
            }
            Some(Action::Windows(h)) => match self.backend {
                Backend::Preview => {
                    self.note = Some(match h {
                        Handoff::Pin => tr("Windows' PIN box opens here."),
                        Handoff::Options => tr("Windows' sign-in options open here."),
                    });
                    unsafe {
                        SetTimer(Some(self.hwnd), TIMER_NOTE, 2500, None);
                    }
                }
                Backend::Secure => {}
            },
            Some(Action::Done) => {
                crate::log("signed in");
                if self.backend == Backend::Secure {
                    unsafe {
                        let _ = DestroyWindow(self.hwnd);
                    }
                }
            }
            None => {}
        }
        self.invalidate();
    }

    fn input(&mut self) {
        self.last_input = Instant::now();
        wex_win::gfx::note_input();
    }

    pub fn hit(&self, p: Point) -> Hit {
        self.hits.iter().rev().find(|(r, _, _)| r.contains(p)).map(|(_, h, _)| *h).unwrap_or(Hit::None)
    }

    pub fn activate(&mut self, h: Hit) {
        match h {
            Hit::Submit => self.event(Event::Submit),
            Hit::Pin => self.event(Event::UsePin),
            Hit::Options => self.event(Event::MoreOptions),
            Hit::Back => self.event(Event::Back),
            Hit::Play => {
                if let Some(m) = self.media.as_mut() {
                    m.playing = !m.playing;
                }
                self.invalidate();
            }
            Hit::Prev | Hit::Next | Hit::Field | Hit::None => {}
        }
    }

    /// The desktop's look changed (the self-test's dark round): the theme,
    /// the language and the picture again, read as `create` reads them.
    pub fn relook(&mut self) {
        let raw = theme::load(self.config.as_deref());
        let look = theme::look(self.config.as_deref());
        let (cfg, th) = theme::resolve(&raw, look.as_ref());
        let picture = if th.tokens.high_contrast { String::new() } else { theme::wallpaper(look.as_ref()) };
        let light = !th.tokens.dark;
        self.surface.set_mirror(cfg.theme.rtl);
        self.theme = th;
        self.wallpaper = None;
        *self.gfx.glass.borrow_mut() = None;
        self.picture_done = picture.is_empty();
        if !picture.is_empty() {
            let b = window::primary_monitor().map(|m| m.bounds).unwrap_or_default();
            crate::picture::load(self.hwnd, picture, b, light);
        }
        self.invalidate();
    }

    /// The wallpaper is decoded: the curtain shows it, and glass blurs it.
    fn picture_in(&mut self, d: crate::picture::Decoded) {
        self.picture_done = true;
        let (sharp, soft) = match d.result {
            Ok(p) => p,
            Err(e) => {
                crate::log(&format!("wallpaper {:?} failed to load: {e}", d.path));
                self.invalidate();
                return;
            }
        };
        match (self.gfx.bitmap_from_pixels(&sharp), self.gfx.bitmap_from_pixels(&soft)) {
            (Ok(a), Ok(g)) => {
                let b = window::primary_monitor().map(|m| m.bounds).unwrap_or_default();
                let mon = PxRect::new(b.left, b.top, b.right, b.bottom);
                let tk = self.theme.tokens;
                *self.gfx.glass.borrow_mut() = Some(GlassPicture {
                    bitmap: g,
                    other: None,
                    light: !tk.dark,
                    background: tk.accent.mix(wex_core::Color::BLACK, 0.6),
                    pieces: wex_core::glass::pieces(&[mon], mon, wex_core::config::WallpaperMode::Fill, soft.source_size),
                });
                self.wallpaper = Some(a);
                crate::log(&format!("wallpaper {:?} in ({}x{}, {:.0} ms)", d.path, sharp.width, sharp.height, d.ms));
            }
            (Err(e), _) | (_, Err(e)) => crate::log(&format!("wallpaper upload failed: {e}")),
        }
        self.invalidate();
    }

    fn tick(&mut self) {
        let (t, d) = (crate::sys::time_text(), crate::sys::date_text());
        let status = crate::sys::status();
        let idle = self.last_input.elapsed().as_secs() as u32;
        if idle > 0 && matches!(self.stage, Stage::Password { .. } | Stage::Windows(_)) {
            self.event(Event::Idle(idle));
        }
        if t != self.time || d != self.date || status != self.status {
            self.time = t;
            self.date = d;
            self.status = status;
            self.invalidate();
        }
    }

    fn key(&mut self, vk: VIRTUAL_KEY) -> bool {
        self.input();
        let media_key = matches!(
            vk,
            VK_VOLUME_UP
                | VK_VOLUME_DOWN
                | VK_VOLUME_MUTE
                | VK_MEDIA_PLAY_PAUSE
                | VK_MEDIA_NEXT_TRACK
                | VK_MEDIA_PREV_TRACK
                | VK_MEDIA_STOP
        );
        let modifier = matches!(vk, VK_SHIFT | VK_CONTROL | VK_MENU | VK_LWIN | VK_RWIN | VK_CAPITAL);
        match self.stage {
            Stage::Curtain => {
                if vk == VK_ESCAPE {
                    // Only the preview can be closed; the real one waits for a sign-in.
                    if self.backend == Backend::Preview {
                        unsafe {
                            let _ = DestroyWindow(self.hwnd);
                        }
                    }
                    return true;
                }
                if media_key || modifier {
                    return false;
                }
                let digit = (VK_0.0..=VK_9.0).contains(&vk.0) || (VK_NUMPAD0.0..=VK_NUMPAD9.0).contains(&vk.0);
                self.event(Event::Key { digit });
                true
            }
            Stage::Password { .. } => {
                if vk == VK_ESCAPE {
                    self.event(Event::Back);
                    return true;
                }
                match self.password.key(self.hwnd, vk) {
                    TextInput::Submit => self.event(Event::Submit),
                    TextInput::None => return false,
                    _ => self.invalidate(),
                }
                true
            }
            Stage::Windows(_) => {
                if vk == VK_ESCAPE {
                    self.event(Event::Back);
                }
                true
            }
        }
    }

    fn char(&mut self, unit: u16) {
        if !matches!(self.stage, Stage::Password { busy: false, .. }) {
            return;
        }
        // Enter and Esc come as keys.
        if unit == 13 || unit == 27 {
            return;
        }
        if self.password.char(unit) != TextInput::None {
            self.invalidate();
        }
    }

    pub fn message(&mut self, msg: u32, wp: WPARAM, lp: LPARAM) -> Option<LRESULT> {
        let scale = self.scale();
        match msg {
            WM_PAINT => crate::paint::paint(self),
            crate::picture::WM_WEX_PICTURE if lp.0 != 0 => {
                let d = unsafe { Box::from_raw(lp.0 as *mut crate::picture::Decoded) };
                self.picture_in(*d);
            }
            WM_SIZE => {
                let (w, h) = (loword(WPARAM(lp.0 as usize)), (lp.0 as u32 >> 16) & 0xFFFF);
                if w > 0 && h > 0 {
                    let _ = self.surface.resize(w, h, window::dpi_of_window(self.hwnd));
                    crate::paint::paint(self);
                }
            }
            WM_DPICHANGED => {
                let (w, h) = window::client_size(self.hwnd);
                let _ = self.surface.resize(w, h, window::dpi_of_window(self.hwnd));
                self.invalidate();
            }
            WM_SETTINGCHANGE | WM_THEMECHANGED => {
                self.time = crate::sys::time_text();
                self.date = crate::sys::date_text();
                self.invalidate();
                return None;
            }
            WM_TIMER => match wp.0 {
                TIMER_CLOCK => self.tick(),
                TIMER_CARET => {
                    if matches!(self.stage, Stage::Password { .. }) {
                        self.caret_on = !self.caret_on;
                        self.invalidate();
                    }
                }
                TIMER_ANSWER => {
                    unsafe {
                        let _ = KillTimer(Some(self.hwnd), TIMER_ANSWER);
                    }
                    if self.backend == Backend::Secure {
                        crate::log("Windows didn't answer in time");
                        self.hand_to_windows();
                        return Some(LRESULT(0));
                    }
                    let answer = self.preview_answer;
                    self.event(Event::Answer(answer));
                }
                TIMER_NOTE => {
                    unsafe {
                        let _ = KillTimer(Some(self.hwnd), TIMER_NOTE);
                    }
                    self.note = None;
                    // In the preview Windows' screen never comes: back to the curtain.
                    if matches!(self.stage, Stage::Windows(_)) {
                        self.event(Event::Back);
                    }
                    self.invalidate();
                }
                _ => return None,
            },
            WM_MOUSEMOVE => {
                let pt = Point::new(self.surface.mirror_x(x_of(lp) as f32 / scale), y_of(lp) as f32 / scale);
                if let Some((y0, _)) = self.swipe {
                    self.swipe = Some((y0, pt.y));
                    self.invalidate();
                }
                let h = self.hit(pt);
                if h != self.hover {
                    self.hover = h;
                    self.invalidate();
                }
                if self.password.is_dragging() && self.password.mouse_move(&self.gfx, pt) != TextInput::None {
                    self.invalidate();
                }
            }
            WM_LBUTTONDOWN => {
                self.input();
                let pt = Point::new(self.surface.mirror_x(x_of(lp) as f32 / scale), y_of(lp) as f32 / scale);
                unsafe {
                    let _ = windows::Win32::UI::Input::KeyboardAndMouse::SetCapture(self.hwnd);
                }
                let h = self.hit(pt);
                if self.stage == Stage::Curtain && !matches!(h, Hit::Prev | Hit::Play | Hit::Next) {
                    self.swipe = Some((pt.y, pt.y));
                    return Some(LRESULT(0));
                }
                if h == Hit::Field {
                    let shift = unsafe { GetKeyState(VK_SHIFT.0 as i32) } < 0;
                    self.password.mouse_down(&self.gfx, pt, shift, false);
                }
                self.press = Some(h);
                self.invalidate();
            }
            WM_LBUTTONUP => {
                let pt = Point::new(self.surface.mirror_x(x_of(lp) as f32 / scale), y_of(lp) as f32 / scale);
                unsafe {
                    let _ = windows::Win32::UI::Input::KeyboardAndMouse::ReleaseCapture();
                }
                self.password.mouse_up();
                if let Some((y0, y1)) = self.swipe.take() {
                    let (_, h) = self.size();
                    let up = (y0 - y1).max(0.0) / h.max(1.0);
                    // A click (hardly moved) opens it too.
                    self.event(if up < 0.01 { Event::Click } else { Event::SwipeUp(up) });
                    return Some(LRESULT(0));
                }
                let h = self.hit(pt);
                if self.press.take() == Some(h) {
                    self.activate(h);
                }
                self.invalidate();
            }
            WM_KEYDOWN | WM_SYSKEYDOWN => {
                if self.key(VIRTUAL_KEY(wp.0 as u16)) {
                    return Some(LRESULT(0));
                }
                return None;
            }
            WM_CHAR => self.char(wp.0 as u16),
            wex_win::uia::WM_WEX_UIA => {
                for (_, id, action) in wex_win::uia::take_actions() {
                    crate::access::act(self, id, action);
                }
            }
            crate::signin::WM_WEX_ANSWER => {
                unsafe {
                    let _ = KillTimer(Some(self.hwnd), TIMER_ANSWER);
                }
                if wp.0 == crate::signin::NO_PROVIDER {
                    self.hand_to_windows();
                } else {
                    let failure = lock::failure_of(wp.0 as u32 as i32, lp.0 as i32);
                    crate::log(match failure {
                        None => "Windows signed in",
                        Some(Failure::Wrong) => "Windows says the password is wrong",
                        Some(Failure::LockedOut) => "Windows says the account is locked out",
                        Some(Failure::Other) => "Windows couldn't sign in",
                    });
                    self.event(Event::Answer(failure));
                }
            }
            WM_DESTROY => {
                wex_win::uia::forget(self.hwnd);
                unsafe { PostQuitMessage(0) }
            }
            _ => return None,
        }
        Some(LRESULT(0))
    }
}

/// Notifications and media for screenshots and the self-test.
fn sample() -> (Vec<Notice>, Option<LockMedia>) {
    let n = |app: &str, at| Notice { app: app.into(), at };
    let notices = vec![n("Mail", 5), n("Mail", 9), n("Mail", 2), n("Teams", 7), n("Calendar", 1)];
    let media = LockMedia { title: "Northern Lights".into(), artist: "Aurora Trio".into(), playing: true, can_prev: true, can_next: true };
    (notices, Some(media))
}

unsafe extern "system" fn wndproc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    if msg == WM_GETOBJECT {
        if let Some(r) = wex_win::uia::on_getobject(hwnd, wp, lp) {
            return r;
        }
    }
    if msg == wex_win::uia::WM_WEX_UIA_CALL {
        return wex_win::uia::on_call(lp);
    }
    let r = with(|a| if a.hwnd == hwnd { a.message(msg, wp, lp) } else { None }).flatten();
    window::run_deferred();
    match r {
        Some(v) => v,
        None => unsafe { DefWindowProcW(hwnd, msg, wp, lp) },
    }
}
