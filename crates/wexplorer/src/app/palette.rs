//! The command palette (Alt+Space): a box in the top third of the screen
//! that finds apps, open windows, commands, settings and files, works out
//! sums, opens addresses and searches Google. The model is
//! `wex_core::palette`; this draws it and does what is chosen.

use std::collections::HashMap;

use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, WPARAM};
use windows::Win32::Graphics::Direct2D::ID2D1Bitmap1;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetKeyState, SetCapture, SetFocus, VIRTUAL_KEY, VK_BACK, VK_DOWN, VK_END, VK_ESCAPE, VK_HOME, VK_NEXT, VK_PRIOR, VK_RETURN, VK_SHIFT,
    VK_TAB, VK_UP,
};
use windows::Win32::UI::WindowsAndMessaging::*;

use wex_core::geom::PxRect;
use wex_core::i18n::tr;
use wex_core::palette::{self, Action, AppRef, Cmd, FileRef, Item, Kind, Mode, Sources, WindowRef};
use wex_core::{symbols, Point, Rect};
use wex_win::gfx::{Align, Surface, TextStyle, Weight};
use wex_win::textbox::{TextBox, TextInput};
use wex_win::util::{loword, x_of, y_of};
use wex_win::window::{self, CreateSpec};

use super::flyout::Page;
use super::launch::{self, Origin};
use super::shell::{self, Shell, CLASS_PALETTE, TIMER_CARET};
use super::sysactions::{self, Power};
use super::{log, mat, tracker};

const W: f32 = 680.0;
const PAD: f32 = 12.0;
const BOX_H: f32 = 56.0;
const ROW_H: f32 = 52.0;
const MAX_ROWS: usize = 8;
const FOOT_H: f32 = 30.0;
/// Files are asked for once typing pauses.
const TIMER_FILES: usize = 40;

pub struct Palette {
    pub hwnd: HWND,
    surface: Surface,
    search: TextBox,
    pub items: Vec<Item>,
    pub sel: usize,
    /// The first row shown.
    top: usize,
    hover: Option<usize>,
    caret_on: bool,
    /// The window that was in front (window commands act on it).
    pub prev: HWND,
    apps: Vec<AppRef>,
    windows: Vec<WindowRef>,
    files: Vec<FileRef>,
    workspaces: Vec<String>,
    notes: Vec<palette::NoteRef>,
    file_query: String,
    dpi: u32,
    work: PxRect,
    /// The top edge (px): the box stays put as the list grows.
    y: i32,
}

fn rows_shown(n: usize) -> usize {
    n.min(MAX_ROWS)
}

fn height_for(n: usize) -> f32 {
    let rows = rows_shown(n);
    PAD + BOX_H + if rows > 0 { 8.0 + rows as f32 * ROW_H } else { 0.0 } + FOOT_H + 4.0
}

fn box_rect() -> Rect {
    Rect::new(PAD, PAD, W - 2.0 * PAD, BOX_H)
}

fn row_rect(v: usize) -> Rect {
    Rect::new(PAD, PAD + BOX_H + 8.0 + v as f32 * ROW_H, W - 2.0 * PAD, ROW_H)
}

impl Shell {
    pub fn palette_is_open(&self) -> bool {
        self.palette.is_some()
    }

    pub fn toggle_palette(&mut self) {
        if self.palette.is_some() {
            return self.close_palette();
        }
        self.open_palette("");
    }

    /// Open the palette holding `text`.
    pub fn open_palette(&mut self, text: &str) {
        let t0 = std::time::Instant::now();
        self.close_menu();
        self.close_flyout();
        if self.start_visible() {
            self.hide_start();
        }
        let prev = unsafe { GetForegroundWindow() };
        let mut cursor = POINT::default();
        unsafe {
            let _ = GetCursorPos(&mut cursor);
        }
        let near = if prev.0.is_null() { None } else { Some(window::window_rect(prev)) };
        let (cx, cy) = near.map(|r| ((r.left + r.right) / 2, (r.top + r.bottom) / 2)).unwrap_or((cursor.x, cursor.y));
        let mon = window::all_monitors().into_iter().find(|m| m.bounds.contains(cx, cy)).or_else(window::primary_monitor);
        let Some(mon) = mon else { return };
        let s = wex_win::gfx::ui_scale(mon.dpi);
        let w = (W * s).round() as i32;
        let h = (height_for(0) * s).round() as i32;
        let work = mon.work;
        let x = work.left + (work.right - work.left - w) / 2;
        let y = work.top + (work.bottom - work.top) / 5;
        let hwnd = match window::create_window(&CreateSpec {
            class: CLASS_PALETTE,
            title: tr("Command palette"),
            style: WS_POPUP,
            ex_style: WS_EX_TOOLWINDOW | WS_EX_TOPMOST | WS_EX_NOREDIRECTIONBITMAP,
            rect: PxRect::new(x, y, x + w, y + h),
            owner: None,
        }) {
            Ok(h) => h,
            Err(e) => return log::error(&format!("palette window: {e}")),
        };
        let surface = match Surface::new(&self.gfx, hwnd, w as u32, h as u32, mon.dpi) {
            Ok(mut s) => {
                s.set_label("palette");
                s
            }
            Err(e) => {
                log::error(&format!("palette surface: {e}"));
                unsafe {
                    let _ = DestroyWindow(hwnd);
                }
                return;
            }
        };
        wex_win::backdrop::round_corners(hwnd, false);
        wex_win::backdrop::apply(hwnd, self.cfg.taskbar.backdrop, self.cfg.theme.menu_background, self.cfg.theme.tokens.dark);
        let mut search =
            TextBox::new(TextStyle::new(&self.cfg.theme.font_family, wex_core::design::ty::snap(self.cfg.theme.font_size + 5.0)));
        search.placeholder = tr("Search apps, windows, commands, settings and files").into();
        search.a11y = Some((hwnd, wex_core::a11y::id(2, 0)));
        search.edit.set_text(text);
        let apps = self.palette_apps();
        // Most recently used first; no icons yet (only the rows shown get them).
        let z: Vec<_> = tracker::enumerate(self.own_pid).into_iter().map(tracker::id_of).collect();
        let windows: Vec<WindowRef> = self
            .mru
            .sort(&z)
            .into_iter()
            .map(|id| {
                let h = tracker::hwnd_of(id);
                WindowRef { title: tracker::title(h), app: String::new(), hwnd: h.0 as isize }
            })
            .filter(|w| !w.title.trim().is_empty())
            .collect();
        self.palette = Some(Palette {
            hwnd,
            surface,
            search,
            items: Vec::new(),
            sel: 0,
            top: 0,
            hover: None,
            caret_on: true,
            prev,
            apps,
            windows,
            files: Vec::new(),
            workspaces: self.workspace_names(),
            notes: self.note_refs(),
            file_query: String::new(),
            dpi: mon.dpi,
            work,
            y,
        });
        self.palette_refilter();
        unsafe {
            let _ = ShowWindow(hwnd, SW_SHOW);
        }
        super::startmenu::force_foreground(hwnd);
        unsafe {
            let _ = SetFocus(Some(hwnd));
            SetTimer(Some(hwnd), TIMER_CARET, GetCaretBlinkTime().max(200), None);
        }
        let ms = t0.elapsed().as_secs_f64() * 1000.0;
        log::info(&format!("palette opened in {ms:.1} ms"));
        wex_win::gfx::record_latency(wex_core::perf::lat::PALETTE_OPEN, ms);
    }

    pub fn close_palette(&mut self) {
        if let Some(p) = self.palette.take() {
            unsafe {
                let _ = KillTimer(Some(p.hwnd), TIMER_CARET);
                let _ = KillTimer(Some(p.hwnd), TIMER_FILES);
                let _ = DestroyWindow(p.hwnd);
            }
        }
    }

    fn palette_apps(&self) -> Vec<AppRef> {
        let now = super::startmenu::unix_now();
        self.catalog
            .apps
            .iter()
            .map(|a| AppRef {
                name: a.name.clone(),
                keywords: a.target.as_deref().map(exe_stem).unwrap_or_default(),
                boost: self.start_state.boost(&a.id, now).min(150),
            })
            .collect()
    }

    /// The box changed: list again, and ask for files a moment later.
    fn palette_refilter(&mut self) {
        let web = self.cfg.tools.web_search;
        let Some(p) = &mut self.palette else { return };
        let text = p.search.edit.text().to_owned();
        let src = Sources { apps: &p.apps, windows: &p.windows, files: &p.files, workspaces: &p.workspaces, notes: &p.notes };
        let mut items = palette::results(&text, &src);
        if !web {
            items.retain(|i| !matches!(i.action, Action::Web(_)));
        }
        p.items = items;
        p.sel = 0;
        p.top = 0;
        let (mode, q) = Mode::parse(&text);
        let wants_files = matches!(mode, Mode::All | Mode::Files) && q.chars().count() >= 2;
        unsafe {
            let _ = KillTimer(Some(p.hwnd), TIMER_FILES);
            if wants_files && q != p.file_query {
                SetTimer(Some(p.hwnd), TIMER_FILES, 150, None);
            }
        }
        if !wants_files {
            p.files.clear();
            p.file_query.clear();
        }
        self.palette_fit();
    }

    /// Size the window to its rows.
    fn palette_fit(&mut self) {
        let Some(p) = &mut self.palette else { return };
        let s = wex_win::gfx::ui_scale(p.dpi);
        let (w, h) = ((W * s).round() as i32, (height_for(p.items.len()) * s).round() as i32);
        let (_, cur_h) = p.surface.size_px();
        if cur_h as i32 != h {
            let x = p.work.left + (p.work.right - p.work.left - w) / 2;
            unsafe {
                let _ = SetWindowPos(p.hwnd, None, x, p.y, w, h, SWP_NOZORDER | SWP_NOACTIVATE);
            }
            if let Err(e) = p.surface.resize(w as u32, h as u32, p.dpi) {
                log::error(&format!("palette resize: {e}"));
            }
        }
        shell::invalidate(p.hwnd);
    }

    fn palette_move(&mut self, delta: isize) {
        let Some(p) = &mut self.palette else { return };
        if p.items.is_empty() {
            return;
        }
        let n = p.items.len() as isize;
        p.sel = (p.sel as isize + delta).rem_euclid(n) as usize;
        if p.sel < p.top {
            p.top = p.sel;
        } else if p.sel >= p.top + MAX_ROWS {
            p.top = p.sel + 1 - MAX_ROWS;
        }
        shell::invalidate(p.hwnd);
    }

    /// Do what row `i` stands for.
    pub fn palette_choose(&mut self, i: usize, elevate: bool) {
        let Some(p) = &self.palette else { return };
        let Some(item) = p.items.get(i).cloned() else { return };
        let prev = p.prev;
        log::info(&format!("palette: {:?} ({})", item.action, item.title));
        self.close_palette();
        match item.action {
            Action::App(idx) => {
                // The palette's list is the catalog's, in order.
                self.start_launch_app(idx, elevate);
            }
            Action::Window(h) => sysactions::bring_to_front(HWND(h as *mut _)),
            Action::Cmd(c) => self.palette_command(c, prev),
            Action::SettingsPage(page) => {
                self.open_settings(Some(page));
            }
            Action::Uri(u) | Action::Web(u) => self.launch_simple(&u, "", Origin::Menu),
            Action::File(path) => self.launch_simple(&path, "", Origin::Menu),
            Action::Run(line) => match launch::parse(&line, Origin::RunBox, elevate) {
                Some(req) => self.launch(req),
                None => log::warn(&format!("palette: nothing to run in {line:?}")),
            },
            Action::Copy(text) => {
                let ok = wex_win::clipboard::set_text(self.controller, &text);
                log::info(&format!("palette: copied {text} ({ok})"));
            }
            Action::Timer(secs, label) => self.island_start_timer(secs, &label),
            Action::Alarm(text) => {
                let now = self.cfg.island.alarms.trim().to_string();
                let all = if now.is_empty() { text } else { format!("{now}; {text}") };
                self.island_set_alarms(&all);
            }
            Action::Stopwatch => {
                self.island.clocks.stopwatch.toggle(super::island::now_ms());
                self.island_save_clocks();
                self.island_sync();
            }
            Action::Workspace(name) => {
                self.open_workspace(&name);
            }
            Action::SaveWorkspace(name) => {
                self.save_workspace(&name);
            }
            Action::Awake(min) => self.keep_awake_for(min),
            Action::AwakeUntil(at) => self.keep_awake_until(at),
            Action::Note(text) => self.add_note_here(Some((prev, text))),
            Action::Download(link) => self.open_downloads((!link.is_empty()).then_some(link.as_str())),
            Action::OpenNote(id) => self.open_note(id),
        }
    }

    fn palette_command(&mut self, c: Cmd, prev: HWND) {
        use wex_core::keys::Command;
        match c {
            Cmd::Lock => self.power(Power::Lock),
            Cmd::SignOut => self.power(Power::SignOut),
            Cmd::Restart => self.power(Power::Restart),
            Cmd::ShutDown => self.power(Power::Shutdown),
            Cmd::Sleep => sysactions::sleep(),
            Cmd::TaskManager => {
                let ours = std::env::current_exe().ok().map(|p| p.with_file_name("wex-taskmgr.exe")).filter(|p| p.exists());
                let target = ours.map(|p| p.to_string_lossy().into_owned()).unwrap_or_else(|| "taskmgr.exe".into());
                self.launch_simple(&target, "", Origin::Menu);
            }
            Cmd::Files => {
                self.open_folder_window("");
            }
            Cmd::Settings => {
                self.open_settings(None);
            }
            Cmd::QuickSettings => self.open_quick_settings(None, Page::Main),
            Cmd::Notifications => self.toggle_center(),
            Cmd::Screenshot => self.key_command(Command::Screenshot),
            Cmd::Record => self.key_command(Command::Record),
            Cmd::TextFromScreen => self.key_command(Command::TextFromScreen),
            Cmd::Clipboard => self.key_command(Command::Clipboard),
            Cmd::Emoji => self.key_command(Command::Emoji),
            Cmd::DarkMode => {
                let on = super::sysset::dark_mode().unwrap_or(false);
                super::sysset::set_dark_mode(!on);
            }
            Cmd::NightLight => {
                let on = super::sysset::night_light().unwrap_or(false);
                super::sysset::set_night_light(!on);
            }
            Cmd::Wifi | Cmd::Bluetooth => {
                let b = self.quick.ensure_backends(self.controller, self.cfg.quick.media);
                let r = b.radios.snapshot();
                if c == Cmd::Wifi {
                    b.radios.set_wifi(r.wifi != Some(true));
                } else {
                    b.radios.set_bluetooth(r.bluetooth != Some(true));
                }
            }
            Cmd::DoNotDisturb => {
                let on = self.quick.focus;
                self.set_focus_mode(!on);
            }
            Cmd::ShowDesktop => self.toggle_show_desktop(),
            Cmd::TaskView => self.key_command(Command::TaskView),
            Cmd::SnapLayouts => {
                sysactions::bring_to_front(prev);
                self.key_command(Command::SnapLayouts);
            }
            Cmd::WindowMenu => {
                // The window's own system menu, as Alt+Space used to open it.
                sysactions::bring_to_front(prev);
                unsafe {
                    let _ = PostMessageW(Some(prev), WM_SYSCOMMAND, WPARAM(SC_KEYMENU as usize), LPARAM(' ' as isize));
                }
            }
            Cmd::AlwaysOnTop => self.toggle_on_top(prev),
            Cmd::ColorPicker => self.key_command(Command::ColorPicker),
            Cmd::Ruler => self.key_command(Command::Ruler),
            Cmd::Shelf => self.open_shelf(super::shelfwin::Opened::Asked, None),
            Cmd::Note => self.add_note_here(Some((prev, String::new()))),
            Cmd::Notes => self.open_notes_list(),
            Cmd::EmptyRecycleBin => sysactions::empty_recycle_bin(),
            Cmd::CheckForUpdates => self.check_for_updates(true),
            Cmd::Tiling => self.tile_command(wex_core::tiling::TileCmd::Exit),
            Cmd::TilingLayout => self.tile_command(wex_core::tiling::TileCmd::NextLayout),
            Cmd::Run => self.open_run(None, None),
        }
    }

    fn palette_key(&mut self, vk: VIRTUAL_KEY) {
        let hwnd = match &self.palette {
            Some(p) => p.hwnd,
            None => return,
        };
        let shift = unsafe { GetKeyState(VK_SHIFT.0 as i32) } < 0;
        match vk {
            VK_ESCAPE => {
                let empty = self.palette.as_ref().is_some_and(|p| p.search.edit.text().is_empty());
                if empty {
                    self.close_palette();
                } else if let Some(p) = &mut self.palette {
                    p.search.edit.set_text("");
                    self.palette_refilter();
                }
            }
            VK_DOWN => self.palette_move(1),
            VK_UP => self.palette_move(-1),
            VK_TAB => self.palette_move(if shift { -1 } else { 1 }),
            VK_NEXT => self.palette_move(MAX_ROWS as isize),
            VK_PRIOR => self.palette_move(-(MAX_ROWS as isize)),
            VK_HOME | VK_END if self.palette.as_ref().is_some_and(|p| p.search.edit.text().is_empty()) => {
                let n = self.palette.as_ref().map(|p| p.items.len()).unwrap_or(0) as isize;
                let sel = self.palette.as_ref().map(|p| p.sel).unwrap_or(0) as isize;
                self.palette_move(if vk == VK_HOME { -sel } else { n - 1 - sel });
            }
            VK_RETURN => {
                let sel = self.palette.as_ref().map(|p| p.sel).unwrap_or(0);
                self.palette_choose(sel, shift);
            }
            _ => {
                let input = self.palette.as_mut().map(|p| p.search.key(hwnd, vk)).unwrap_or(TextInput::None);
                self.palette_input(input);
            }
        }
    }

    fn palette_input(&mut self, input: TextInput) {
        match input {
            TextInput::Changed => self.palette_refilter(),
            TextInput::Moved => {
                if let Some(p) = &mut self.palette {
                    p.caret_on = true;
                    shell::invalidate(p.hwnd);
                }
            }
            _ => {}
        }
    }

    fn palette_hit(&self, pt: Point) -> Option<usize> {
        let p = self.palette.as_ref()?;
        (0..rows_shown(p.items.len())).find(|&v| row_rect(v).contains(pt)).map(|v| v + p.top)
    }

    /// Icons for the rows shown: apps' own, windows' own.
    fn palette_icons(&mut self) -> HashMap<usize, ID2D1Bitmap1> {
        let Some(p) = &self.palette else { return HashMap::new() };
        let shown: Vec<(usize, Action)> = (p.top..(p.top + MAX_ROWS).min(p.items.len())).map(|i| (i, p.items[i].action.clone())).collect();
        let gfx = self.gfx.clone();
        let px = (28.0 * wex_win::gfx::ui_scale(p.dpi)).round() as u32;
        let mut out = HashMap::new();
        for (i, a) in shown {
            let icon = match a {
                Action::App(idx) => {
                    let id = self.catalog.apps.get(idx).map(|a| a.id.clone());
                    id.and_then(|id| self.catalog.bitmap(&gfx, &id))
                }
                Action::Window(h) => self.window_icon(tracker::id_of(HWND(h as *mut _)), px),
                _ => None,
            };
            if let Some(b) = icon {
                out.insert(i, b);
            }
        }
        out
    }

    pub fn paint_palette(&mut self) {
        let icons = self.palette_icons();
        let theme = self.cfg.theme.clone();
        let Some(p) = &mut self.palette else { return };
        shell::validate_paint(p.hwnd);
        let t = &theme.tokens;
        let m = &t.m;
        let (w, h) = p.surface.size_dip();
        let title = TextStyle::new(&theme.font_family, wex_core::design::ty::snap(theme.font_size + 1.0));
        let sel_title = title.clone().weight(Weight::Medium);
        let small = TextStyle::new(&theme.font_family, wex_core::design::ty::snap(theme.font_size - 1.0));
        let chip = TextStyle::new(&theme.font_family, wex_core::design::ty::snap(theme.font_size - 2.0)).align(Align::Center);
        let (sel, top, hover, caret_on) = (p.sel, p.top, p.hover, p.caret_on);
        let text = p.search.edit.text().to_owned();
        let mode = Mode::parse(&text).0;
        let items = &p.items;
        let search = &mut p.search;
        let result = p.surface.draw(|pt| {
            let bounds = Rect::new(0.0, 0.0, w, h);
            pt.glass(bounds, wex_core::design::shape::SURFACE, theme.menu_background, t.rim, theme.menu_border, t.sheen);
            // The box: a field with the mode's symbol, a hairline under it.
            let b = box_rect();
            pt.line(PAD, b.bottom() + 5.5, w - PAD, b.bottom() + 5.5, t.divider, 1.0);
            let glyph = match mode {
                Mode::Run => symbols::TERMINAL,
                Mode::Calc => symbols::CALCULATE,
                Mode::Web => symbols::TRAVEL_EXPLORE,
                Mode::Windows => symbols::SELECT_WINDOW,
                Mode::Files => symbols::FOLDER,
                Mode::All => symbols::SEARCH,
            };
            pt.text(&glyph.to_string(), Rect::new(b.x + 10.0, b.y, 40.0, b.h), &mat::sym(22.0), t.text_accent);
            let field = Rect::new(b.x + 56.0, b.y + 10.0, b.w - 72.0, b.h - 20.0);
            search.paint_text(pt, field, &theme, true, caret_on);
            // The rows.
            for (v, i) in (top..(top + MAX_ROWS).min(items.len())).enumerate() {
                let it = &items[i];
                let r = row_rect(v);
                let selected = i == sel;
                let rr = wex_core::design::shape::CONTROL + 2.0;
                if selected {
                    pt.fill_round(r, rr, t.group_hover);
                    pt.stroke_round(r.inset(0.5, 0.5), rr - 0.5, t.stroke, 1.0);
                } else if hover == Some(i) {
                    pt.fill_round(r, rr, t.subtle_hover);
                }
                let fg = theme.foreground;
                let icon = Rect::new(r.x + 12.0, r.y + 10.0, 32.0, 32.0);
                match icons.get(&i) {
                    Some(bmp) => pt.bitmap(bmp, icon.inset(2.0, 2.0), 1.0),
                    None => {
                        let (bg, fg) = match it.kind {
                            Kind::Answer => (wex_win::calm::accent_veil(t), wex_win::calm::on_accent_veil(t)),
                            Kind::Command => (t.tints[4].container, t.tints[4].on_container),
                            Kind::Setting => (t.tints[1].container, t.tints[1].on_container),
                            _ => (t.group_hover, m.on_surface),
                        };
                        pt.fill_round(icon, wex_core::design::shape::SMALL + 1.0, bg);
                        pt.text(&it.symbol.to_string(), icon, &mat::sym(19.0), fg);
                    }
                }
                let tx = icon.right() + 14.0;
                let kind_w = 72.0;
                let tw = r.right() - tx - kind_w - 12.0;
                pt.text(&it.title, Rect::new(tx, r.y + 7.0, tw, 22.0), if selected { &sel_title } else { &title }, fg);
                pt.text(&it.subtitle, Rect::new(tx, r.y + 28.0, tw, 18.0), &small, m.on_surface_variant);
                let k = Rect::new(r.right() - kind_w - 8.0, r.y + 14.0, kind_w, 24.0);
                pt.text(it.kind.label(), k, &chip, m.on_surface_variant.with_alpha(if selected { 1.0 } else { 0.8 }));
            }
            // The hint, and where the list is.
            let f = Rect::new(PAD + 12.0, h - FOOT_H - 2.0, w - 2.0 * PAD - 24.0, FOOT_H);
            let hint = if items.len() > MAX_ROWS {
                format!("{}   ·   {} of {}", mode.hint(), sel + 1, items.len())
            } else {
                mode.hint().to_owned()
            };
            pt.text(&hint, f, &small, m.on_surface_variant);
        });
        if let Err(e) = result {
            self.render_failed("palette", &e);
        }
    }

    pub fn palette_message(&mut self, hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> Option<LRESULT> {
        if self.palette.as_ref().map(|p| p.hwnd) != Some(hwnd) {
            return None;
        }
        let scale = self.palette.as_ref().map(|p| p.surface.scale()).unwrap_or(1.0);
        let pt = Point::new(x_of(lp) as f32 / scale, y_of(lp) as f32 / scale);
        match msg {
            WM_PAINT => self.paint_palette(),
            WM_ACTIVATE => {
                if loword(wp) == WA_INACTIVE {
                    // Clicked elsewhere: gone.
                    self.close_palette();
                } else {
                    unsafe {
                        let _ = SetFocus(Some(hwnd));
                    }
                }
            }
            WM_TIMER if wp.0 == TIMER_CARET => {
                let p = self.palette.as_mut()?;
                p.caret_on = !p.caret_on;
                shell::invalidate(hwnd);
            }
            WM_TIMER if wp.0 == TIMER_FILES => {
                unsafe {
                    let _ = KillTimer(Some(hwnd), TIMER_FILES);
                }
                let p = self.palette.as_ref()?;
                let q = Mode::parse(p.search.edit.text()).1.to_owned();
                if !q.is_empty() {
                    super::filesearch::ask(hwnd, &q, 12);
                }
            }
            super::filesearch::WM_WEX_FILEHITS => {
                let got = unsafe { Box::from_raw(lp.0 as *mut super::filesearch::FileHits) };
                let p = self.palette.as_mut()?;
                // Only for what the box still holds.
                if Mode::parse(p.search.edit.text()).1 == got.query {
                    p.file_query = got.query.clone();
                    p.files = got.hits.iter().map(|h| FileRef { name: h.name().to_owned(), path: h.path.clone(), folder: h.dir }).collect();
                    let sel_action = p.items.get(p.sel).map(|i| i.action.clone());
                    let text = p.search.edit.text().to_owned();
                    let src = Sources { apps: &p.apps, windows: &p.windows, files: &p.files, workspaces: &p.workspaces, notes: &p.notes };
                    let mut items = palette::results(&text, &src);
                    if !self.cfg.tools.web_search {
                        items.retain(|i| !matches!(i.action, Action::Web(_)));
                    }
                    // Keep the choice where it was if it is still there.
                    p.sel = sel_action.and_then(|a| items.iter().position(|i| i.action == a)).unwrap_or(0);
                    p.items = items;
                    p.top = p.top.min(p.sel);
                    self.palette_fit();
                }
            }
            WM_KEYDOWN | WM_SYSKEYDOWN => self.palette_key(VIRTUAL_KEY(wp.0 as u16)),
            WM_CHAR => {
                let unit = wp.0 as u16;
                if unit < 0x20 && unit != VK_BACK.0 {
                    return Some(LRESULT(0));
                }
                let input = self.palette.as_mut()?.search.char(unit);
                self.palette_input(input);
            }
            WM_MOUSEMOVE => {
                let hover = self.palette_hit(pt);
                let p = self.palette.as_mut()?;
                if hover != p.hover {
                    p.hover = hover;
                    shell::invalidate(hwnd);
                }
            }
            WM_MOUSEWHEEL => {
                let delta = ((wp.0 >> 16) & 0xFFFF) as u16 as i16;
                self.palette_move(if delta > 0 { -1 } else { 1 });
            }
            WM_LBUTTONDOWN => {
                if box_rect().contains(pt) {
                    let gfx = self.gfx.clone();
                    let p = self.palette.as_mut()?;
                    p.search.mouse_down(&gfx, pt, false, false);
                    unsafe { SetCapture(hwnd) };
                    shell::invalidate(hwnd);
                }
            }
            WM_LBUTTONUP => {
                unsafe {
                    let _ = windows::Win32::UI::Input::KeyboardAndMouse::ReleaseCapture();
                }
                if let Some(p) = self.palette.as_mut() {
                    p.search.mouse_up();
                }
                if let Some(i) = self.palette_hit(pt) {
                    self.palette_choose(i, false);
                }
            }
            WM_CLOSE => self.close_palette(),
            _ => return None,
        }
        Some(LRESULT(0))
    }

    pub fn palette_a11y(&mut self) -> Option<wex_core::a11y::Tree> {
        use wex_core::a11y::{id, Node, Role, Tree};
        let p = self.palette.as_ref()?;
        let origin = window::window_rect(p.hwnd);
        let scale = p.surface.scale();
        let mut t = Tree::new(Role::Window, tr("Command palette"), origin);
        let to_px = |r: Rect| super::a11y::to_px(origin, scale, r);
        t.add(0, Node::new(id(2, 0), Role::Edit, tr("Search"), to_px(box_rect())).with_value(p.search.edit.text(), false).with_focus(true));
        for (v, i) in (p.top..(p.top + MAX_ROWS).min(p.items.len())).enumerate() {
            let it = &p.items[i];
            let name = format!("{}, {}, {}", it.title, it.kind.label(), it.subtitle);
            t.add(0, Node::item(id(3, i), Role::ListItem, name, to_px(row_rect(v))).with_selected(i == p.sel));
        }
        Some(t)
    }

    pub fn palette_a11y_act(&mut self, node: u32, action: wex_core::a11y::Action) {
        use wex_core::a11y::Action as A;
        let (cat, i) = wex_core::a11y::split_id(node);
        match (cat, action) {
            (2, A::SetValue(text)) => {
                if let Some(p) = &mut self.palette {
                    p.search.edit.set_text(&text);
                }
                self.palette_refilter();
            }
            (3, A::Invoke | A::Select) => self.palette_choose(i, false),
            _ => {}
        }
    }
}

/// "C:\…\Code.exe" -> "code", so the program's name finds it too.
fn exe_stem(target: &str) -> String {
    std::path::Path::new(target).file_stem().map(|s| s.to_string_lossy().to_lowercase()).filter(|s| !s.contains("{")).unwrap_or_default()
}
