//! Notes that stick to things (M22): a note belongs to a document, a
//! folder, an app or a website, and hangs from the top edge of the window
//! in front whenever that window has its thing open, as a small coloured
//! tab with the note's first line. A click opens it as a card to edit;
//! the card folds back into the tab.
//!
//! Notes show on the window in front only, so the screen never fills with
//! paper. Which window shows what: its taskbar app, its title (documents
//! are recognised by name, as editors show them in their title), the
//! folder of a Files window, and for browsers the address in the address
//! bar, read with UI Automation on a thread of its own.

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, AtomicIsize, Ordering};
use std::sync::mpsc::{channel, Sender};

use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::UI::Accessibility::{SetWinEventHook, UnhookWinEvent, HWINEVENTHOOK};
use windows::Win32::UI::Input::KeyboardAndMouse::{GetKeyState, ReleaseCapture, SetCapture, SetFocus, VIRTUAL_KEY, VK_ESCAPE, VK_SHIFT};
use windows::Win32::UI::WindowsAndMessaging::*;

use wex_core::geom::PxRect;
use wex_core::i18n::{tr, tr_fmt};
use wex_core::sticky::{self, Note, Notes, Target, Tint, WindowFacts};
use wex_core::{symbols, Color, Point, Rect};
use wex_win::calm::{self, State};
use wex_win::gfx::{Align, Surface, Weight};
use wex_win::notebox::NoteBox;
use wex_win::textbox::TextInput;
use wex_win::util::{x_of, y_of};
use wex_win::window::{self, CreateSpec};

use super::shell::{self, Shell, CLASS_NOTE, TIMER_CARET};
use super::{log, mat, tracker};

/// The window the notes are on moved or changed size (coalesced).
pub const WM_WEX_NOTEMOVE: u32 = WM_APP + 0x73;
/// A browser's address, read: `lParam` is a `Box<UrlRead>`.
pub const WM_WEX_NOTEURL: u32 = WM_APP + 0x74;

/// The target chooser's menu ids.
const MENU_TARGET: u32 = 9700;

/// Ink on note paper (the paper is light in light and dark mode).
const INK: Color = Color::rgba(0.13, 0.12, 0.10, 1.0);

pub struct UrlRead {
    pub hwnd: isize,
    pub title: String,
    pub url: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Part {
    Tab,
    Fold,
    Delete,
    Tint(usize),
    Text,
}

pub struct NoteWin {
    pub hwnd: HWND,
    surface: Surface,
    pub id: u64,
    /// Shown as the card (else the tab).
    pub open: bool,
    hover: Option<Part>,
    press: Option<Part>,
    editor: NoteBox,
    focused: bool,
    caret_on: bool,
    scale: f32,
}

/// The notes' state in the shell.
#[derive(Default)]
pub struct NotesState {
    model: Option<Notes>,
    pub wins: Vec<NoteWin>,
    /// The window the notes are shown on.
    pub shown_for: isize,
    /// A note shown on a window it does not match, just made there (a
    /// document's note made in Files).
    extra: Option<(isize, u64)>,
    /// Browser addresses read, by window, with the title they were read at.
    urls: HashMap<isize, (String, Option<String>)>,
    asked: HashMap<isize, String>,
    reader: Option<Sender<(isize, String)>>,
    /// The target chooser: its window, text and choices.
    choice: Option<(isize, String, Vec<Target>)>,
    hook: Option<HWINEVENTHOOK>,
    /// The self-test's address for a window (no browser on the test machine).
    pub test_url: Option<(isize, String)>,
}

static MOVE_TARGET: AtomicIsize = AtomicIsize::new(0);
static MOVE_CONTROLLER: AtomicIsize = AtomicIsize::new(0);
static MOVE_PENDING: AtomicBool = AtomicBool::new(false);

unsafe extern "system" fn on_move(_: HWINEVENTHOOK, _event: u32, hwnd: HWND, id_object: i32, _: i32, _: u32, _: u32) {
    if id_object != OBJID_WINDOW.0 || hwnd.0 as isize != MOVE_TARGET.load(Ordering::Relaxed) {
        return;
    }
    if !MOVE_PENDING.swap(true, Ordering::Relaxed) {
        let c = HWND(MOVE_CONTROLLER.load(Ordering::Relaxed) as *mut _);
        unsafe {
            let _ = PostMessageW(Some(c), WM_WEX_NOTEMOVE, WPARAM(0), LPARAM(0));
        }
    }
}

fn now() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0)
}

fn paper(t: Tint) -> Color {
    let (r, g, b) = t.rgb();
    Color::rgba(r as f32 / 255.0, g as f32 / 255.0, b as f32 / 255.0, 1.0)
}

// ---- Browsers' addresses ----

fn is_browser(hwnd: HWND) -> bool {
    let exe = wex_win::icons::window_exe(hwnd).unwrap_or_default().to_lowercase();
    let name = exe.rsplit('\\').next().unwrap_or("");
    ["chrome.exe", "msedge.exe", "firefox.exe", "brave.exe", "opera.exe", "vivaldi.exe", "arc.exe"].contains(&name)
}

/// The address bar's text: the first edit box in the window, which in
/// Chromium browsers and Firefox is the address bar.
fn read_url(uia: &windows::Win32::UI::Accessibility::IUIAutomation, hwnd: HWND) -> Option<String> {
    use windows::Win32::System::Variant::VARIANT;
    use windows::Win32::UI::Accessibility::*;
    unsafe {
        let root = uia.ElementFromHandle(hwnd).ok()?;
        let cond = uia.CreatePropertyCondition(UIA_ControlTypePropertyId, &VARIANT::from(UIA_EditControlTypeId.0)).ok()?;
        let edit = root.FindFirst(TreeScope_Descendants, &cond).ok()?;
        let value = edit.GetCurrentPatternAs::<IUIAutomationValuePattern>(UIA_ValuePatternId).ok()?;
        let v = String::from_utf16_lossy(&value.CurrentValue().ok()?);
        let v = v.trim();
        (!v.is_empty()).then(|| v.to_owned())
    }
}

fn start_reader(controller: HWND) -> Sender<(isize, String)> {
    let (tx, rx) = channel::<(isize, String)>();
    let c = controller.0 as isize;
    log::spawn("notewin", move || {
        use windows::Win32::System::Com::{CoCreateInstance, CoInitializeEx, CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED};
        use windows::Win32::UI::Accessibility::{CUIAutomation, IUIAutomation};
        unsafe {
            let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
        }
        let Ok(uia) = (unsafe { CoCreateInstance::<_, IUIAutomation>(&CUIAutomation, None, CLSCTX_INPROC_SERVER) }) else { return };
        for (h, title) in rx {
            let url = read_url(&uia, HWND(h as *mut _));
            let msg = Box::new(UrlRead { hwnd: h, title, url });
            unsafe {
                let p = Box::into_raw(msg);
                if PostMessageW(Some(HWND(c as *mut _)), WM_WEX_NOTEURL, WPARAM(0), LPARAM(p as isize)).is_err() {
                    drop(Box::from_raw(p));
                }
            }
        }
    });
    tx
}

/// A document in the Recent folder with this name ("report.docx", or
/// "report" when the editor hides extensions): its full path.
fn recent_document(name: &str) -> Option<String> {
    let dir = std::path::PathBuf::from(std::env::var_os("APPDATA")?).join(r"Microsoft\Windows\Recent");
    let want = name.to_lowercase();
    let mut best: Option<(std::time::SystemTime, std::path::PathBuf)> = None;
    for e in std::fs::read_dir(&dir).ok()?.flatten() {
        let file = e.file_name().to_string_lossy().to_lowercase();
        let Some(shown) = file.strip_suffix(".lnk") else { continue };
        let stem = shown.rsplit_once('.').map(|(s, _)| s).unwrap_or(shown);
        if shown == want || (!sticky::has_extension(&want) && stem == want) {
            let t = e.metadata().and_then(|m| m.modified()).unwrap_or(std::time::UNIX_EPOCH);
            if best.as_ref().is_none_or(|(bt, _)| t > *bt) {
                best = Some((t, e.path()));
            }
        }
    }
    let target = link_target(&best?.1)?;
    std::path::Path::new(&target).is_file().then_some(target)
}

fn link_target(lnk: &std::path::Path) -> Option<String> {
    use windows::core::{Interface, PCWSTR};
    use windows::Win32::System::Com::{CoCreateInstance, IPersistFile, CLSCTX_INPROC_SERVER, STGM_READ};
    use windows::Win32::UI::Shell::{IShellLinkW, ShellLink};
    let wide = wex_win::util::wide(&lnk.to_string_lossy());
    unsafe {
        let link: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER).ok()?;
        link.cast::<IPersistFile>().ok()?.Load(PCWSTR(wide.as_ptr()), STGM_READ).ok()?;
        let mut buf = [0u16; 1024];
        link.GetPath(&mut buf, std::ptr::null_mut(), 0).ok()?;
        let n = buf.iter().position(|&c| c == 0).unwrap_or(0);
        (n > 0).then(|| String::from_utf16_lossy(&buf[..n]))
    }
}

impl NoteWin {
    fn hit(&self, p: Point) -> Option<Part> {
        if !self.open {
            return Some(Part::Tab);
        }
        let l = sticky::card_layout();
        if l.fold.contains(p) {
            return Some(Part::Fold);
        }
        if l.delete.contains(p) {
            return Some(Part::Delete);
        }
        if let Some(i) = l.tints.iter().position(|r| r.inset(-3.0, -3.0).contains(p)) {
            return Some(Part::Tint(i));
        }
        if l.text.contains(p) || l.head.contains(p) {
            return Some(Part::Text);
        }
        None
    }
}

impl Shell {
    fn notes_file(&self) -> std::path::PathBuf {
        match &self.opts.selftest {
            Some(dir) => dir.join("notes.toml"),
            None => super::paths::state_dir().join("notes.toml"),
        }
    }

    /// The notes (read from disk the first time).
    pub fn notes(&mut self) -> &mut Notes {
        if self.sticky.model.is_none() {
            self.sticky.model = Some(Notes::parse(&std::fs::read_to_string(self.notes_file()).unwrap_or_default()));
        }
        self.sticky.model.get_or_insert_with(Notes::default)
    }

    fn notes_save(&mut self) {
        let text = self.notes().to_toml();
        let file = self.notes_file();
        if let Some(d) = file.parent() {
            let _ = std::fs::create_dir_all(d);
        }
        if let Err(e) = std::fs::write(&file, text) {
            log::warn(&format!("notes: cannot save {}: {e}", file.display()));
        }
    }

    /// An app's name from its taskbar key ("exe:c:\...\notepad.exe").
    pub fn note_app_name(&self, key: &str) -> String {
        if let Some(exe) = key.strip_prefix("exe:") {
            let stem = std::path::Path::new(exe).file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
            let mut c = stem.chars();
            return c.next().map(|f| f.to_uppercase().collect::<String>() + c.as_str()).unwrap_or(stem);
        }
        super::notify::app_display_name(key.strip_prefix("aumid:").unwrap_or(key), &self.catalog.apps)
    }

    pub fn note_on(&self, n: &Note) -> String {
        n.target.label(|a| self.note_app_name(a))
    }

    /// Notes for the palette to search.
    pub fn note_refs(&mut self) -> Vec<wex_core::palette::NoteRef> {
        let notes = self.notes().notes.clone();
        notes.iter().map(|n| wex_core::palette::NoteRef { id: n.id, text: n.text.clone(), on: self.note_on(n) }).collect()
    }

    /// What a window has open, for notes; None for windows notes don't go on.
    pub fn note_facts(&mut self, hwnd: HWND) -> Option<WindowFacts> {
        if hwnd.is_invalid() || !unsafe { IsWindow(Some(hwnd)).as_bool() } {
            return None;
        }
        let folder = self.fm(hwnd).map(|fw| fw.tab().loc.clone());
        if folder.is_none() && !tracker::eligible(hwnd, self.own_pid) {
            return None;
        }
        let title = tracker::title(hwnd);
        let app = self.model.get(tracker::id_of(hwnd)).map(|t| t.app.clone()).unwrap_or_default();
        let h = hwnd.0 as isize;
        let url = match &self.sticky.test_url {
            Some((th, u)) if *th == h => Some(u.clone()),
            _ if folder.is_none() && is_browser(hwnd) => match self.sticky.urls.get(&h) {
                Some((t, u)) if *t == title => u.clone(),
                got => {
                    let stale = got.and_then(|(_, u)| u.clone());
                    if self.sticky.asked.get(&h) != Some(&title) {
                        self.sticky.asked.insert(h, title.clone());
                        let controller = self.controller;
                        let tx = self.sticky.reader.get_or_insert_with(|| start_reader(controller));
                        let _ = tx.send((h, title.clone()));
                    }
                    stale
                }
            },
            _ => None,
        };
        let folder = folder.filter(|f| !f.starts_with("::") && !f.starts_with("shell:"));
        Some(WindowFacts { app, title, folder, url })
    }

    /// A browser's address arrived.
    pub fn note_url_read(&mut self, r: UrlRead) {
        self.sticky.urls.insert(r.hwnd, (r.title, r.url));
        if self.sticky.shown_for == r.hwnd || unsafe { GetForegroundWindow() }.0 as isize == r.hwnd {
            self.notes_sync();
        }
    }

    /// The window notes would go on: the one in front (not our own notes).
    fn note_target_window(&self) -> HWND {
        let fg = unsafe { GetForegroundWindow() };
        if self.sticky.wins.iter().any(|w| w.hwnd == fg) {
            return HWND(self.sticky.shown_for as *mut _);
        }
        let owner = tracker::button_owner(fg);
        if owner.is_invalid() {
            fg
        } else {
            owner
        }
    }

    /// Show the notes of the window in front, and only those.
    pub fn notes_sync(&mut self) {
        let any = !self.notes().notes.is_empty() || self.sticky.extra.is_some();
        let target = self.note_target_window();
        let mut want: Vec<u64> = Vec::new();
        if any && !target.is_invalid() && unsafe { IsWindowVisible(target).as_bool() && !IsIconic(target).as_bool() } {
            if let Some(f) = self.note_facts(target) {
                want = self.notes().for_window(&f).iter().map(|n| n.id).collect();
            }
            if let Some((h, id)) = self.sticky.extra {
                if h == target.0 as isize && !want.contains(&id) && self.notes().get(id).is_some() {
                    want.push(id);
                }
            }
        }
        if self.sticky.extra.is_some_and(|(h, _)| h != target.0 as isize) {
            self.sticky.extra = None;
        }
        // Close the windows of notes no longer wanted.
        let mut i = 0;
        while i < self.sticky.wins.len() {
            if want.contains(&self.sticky.wins[i].id) {
                i += 1;
            } else {
                let w = self.sticky.wins.remove(i);
                self.note_close_win(w);
            }
        }
        let shown_for = if want.is_empty() { 0 } else { target.0 as isize };
        if shown_for != self.sticky.shown_for {
            self.sticky.shown_for = shown_for;
            self.note_watch(target, shown_for != 0);
        }
        for id in want {
            if !self.sticky.wins.iter().any(|w| w.id == id) {
                self.note_create_win(id);
            }
        }
        // The order notes were made in.
        self.sticky.wins.sort_by_key(|w| w.id);
        self.notes_place();
    }

    /// Follow `target`'s moves (or stop).
    fn note_watch(&mut self, target: HWND, on: bool) {
        if let Some(h) = self.sticky.hook.take() {
            unsafe {
                let _ = UnhookWinEvent(h);
            }
        }
        MOVE_TARGET.store(if on { target.0 as isize } else { 0 }, Ordering::Relaxed);
        if !on {
            return;
        }
        MOVE_CONTROLLER.store(self.controller.0 as isize, Ordering::Relaxed);
        let mut pid = 0;
        let tid = unsafe { GetWindowThreadProcessId(target, Some(&mut pid)) };
        let h = unsafe {
            SetWinEventHook(EVENT_OBJECT_LOCATIONCHANGE, EVENT_OBJECT_LOCATIONCHANGE, None, Some(on_move), pid, tid, WINEVENT_OUTOFCONTEXT)
        };
        if !h.is_invalid() {
            self.sticky.hook = Some(h);
        }
    }

    /// The window moved: the notes go with it.
    pub fn notes_moved(&mut self) {
        MOVE_PENDING.store(false, Ordering::Relaxed);
        let t = HWND(self.sticky.shown_for as *mut _);
        if unsafe { IsIconic(t).as_bool() || !IsWindowVisible(t).as_bool() } {
            self.notes_sync();
        } else {
            self.notes_place();
        }
    }

    fn note_create_win(&mut self, id: u64) {
        let Some(note) = self.notes().get(id).cloned() else { return };
        let mon = window::monitor_of_window(HWND(self.sticky.shown_for as *mut _)).or_else(window::primary_monitor);
        let dpi = mon.map(|m| m.dpi).unwrap_or(96);
        let scale = dpi as f32 / 96.0;
        let rect = PxRect::new(0, 0, (sticky::TAB_W * scale) as i32, (sticky::TAB_H * scale) as i32);
        let hwnd = match window::create_window(&CreateSpec {
            class: CLASS_NOTE,
            title: tr("Note"),
            style: WS_POPUP,
            ex_style: WS_EX_TOOLWINDOW | WS_EX_NOREDIRECTIONBITMAP,
            rect,
            owner: None,
        }) {
            Ok(h) => h,
            Err(e) => return log::error(&format!("note window: {e}")),
        };
        let surface = match Surface::new(&self.gfx, hwnd, rect.width() as u32, rect.height() as u32, dpi) {
            Ok(mut s) => {
                s.set_label("note");
                s
            }
            Err(e) => {
                log::error(&format!("note surface: {e}"));
                unsafe {
                    let _ = DestroyWindow(hwnd);
                }
                return;
            }
        };
        wex_win::backdrop::round_corners(hwnd, false);
        let mut editor = NoteBox::new(mat::text(&self.cfg.theme.font_family, wex_core::design::ty::BODY, Weight::Normal));
        editor.placeholder = tr("Write a note\u{2026}").into();
        editor.edit.set_text(&note.text);
        self.sticky.wins.push(NoteWin {
            hwnd,
            surface,
            id,
            open: note.open,
            hover: None,
            press: None,
            editor,
            focused: false,
            caret_on: true,
            scale,
        });
        log::info(&format!("note {id} shown ({}, {})", note.target.kind_word(), if note.open { "card" } else { "tab" }));
    }

    fn note_close_win(&mut self, w: NoteWin) {
        let text = w.editor.edit.text().to_owned();
        if self.notes().set_text(w.id, &text, now()) {
            self.notes_save();
        }
        unsafe {
            let _ = KillTimer(Some(w.hwnd), TIMER_CARET);
            let _ = DestroyWindow(w.hwnd);
        }
    }

    pub fn notes_hide_all(&mut self) {
        for w in std::mem::take(&mut self.sticky.wins) {
            self.note_close_win(w);
        }
        self.sticky.shown_for = 0;
        self.note_watch(HWND::default(), false);
    }

    /// Put each note's tab (or card) on its window.
    fn notes_place(&mut self) {
        let target = HWND(self.sticky.shown_for as *mut _);
        if target.is_invalid() {
            return;
        }
        let Some(win) = wex_win::backdrop::visible_bounds(target).or_else(|| Some(window::window_rect(target))) else { return };
        let Some(mon) = window::monitor_of_window(target) else { return };
        let scale = mon.dpi as f32 / 96.0;
        let n = self.sticky.wins.len();
        for (i, w) in self.sticky.wins.iter_mut().enumerate() {
            let (tab, card) = sticky::place(win, mon.work, i, scale);
            let r = if w.open { card } else { tab };
            w.scale = scale;
            if let Err(e) = w.surface.resize(r.width().max(1) as u32, r.height().max(1) as u32, mon.dpi) {
                log::warn(&format!("note resize: {e}"));
            }
            unsafe {
                let _ = SetWindowPos(w.hwnd, Some(HWND_TOP), r.left, r.top, r.width(), r.height(), SWP_NOACTIVATE | SWP_SHOWWINDOW);
            }
        }
        for i in 0..n {
            self.paint_note(i);
        }
    }

    /// Win+Shift+N, the palette, a window's menu: a note on what the
    /// window has open. With more than one thing to choose, a menu asks.
    pub fn add_note_here(&mut self, on: Option<(HWND, String)>) {
        let (hwnd, text) = match on {
            Some((h, t)) if !h.is_invalid() => (h, t),
            Some((_, t)) => (self.note_target_window(), t),
            None => (self.note_target_window(), String::new()),
        };
        let hwnd = {
            let o = tracker::button_owner(hwnd);
            if o.is_invalid() {
                hwnd
            } else {
                o
            }
        };
        let Some(f) = self.note_facts(hwnd) else {
            log::info("notes: nothing to put a note on here");
            return;
        };
        let mut choices: Vec<Target> = Vec::new();
        if let Some(host) = f.url.as_deref().and_then(sticky_host) {
            choices.push(Target::Site(host));
        }
        if f.folder.is_none() {
            if let Some(name) = sticky::document_in_title(&f.title) {
                if let Some(path) = recent_document(&name) {
                    choices.push(Target::Document(path));
                } else if sticky::has_extension(&name) {
                    choices.push(Target::Document(name));
                }
            }
        }
        if let Some(folder) = &f.folder {
            choices.push(Target::Folder(folder.clone()));
        }
        if !f.app.is_empty() {
            choices.push(Target::App(f.app.clone()));
        }
        match choices.len() {
            0 => log::info("notes: nothing to put a note on here"),
            1 => {
                let t = choices.remove(0);
                self.new_note(t, &text, Some(hwnd));
            }
            _ => {
                use wex_core::menu::MenuItem;
                let items: Vec<MenuItem> = choices
                    .iter()
                    .enumerate()
                    .map(|(i, t)| {
                        let what = match t {
                            Target::Document(_) => "this &document",
                            Target::Folder(_) => "this &folder",
                            Target::App(_) => "this &app",
                            Target::Site(_) => "this &website",
                        };
                        let on = t.label(|a| self.note_app_name(a));
                        MenuItem::action(MENU_TARGET + i as u32, tr_fmt("Note on {what}", &[("what", &what)])).hint(&on)
                    })
                    .collect();
                let r = wex_win::backdrop::visible_bounds(hwnd).unwrap_or_else(|| window::window_rect(hwnd));
                let scale = window::monitor_of_window(hwnd).map(|m| m.dpi as f32 / 96.0).unwrap_or(1.0);
                let at = (r.right - (sticky::CAPTION_RIGHT * scale) as i32 - (240.0 * scale) as i32, r.top + (8.0 * scale) as i32);
                self.sticky.choice = Some((hwnd.0 as isize, text, choices));
                self.show_menu(super::popup::Purpose::NoteTarget, items, at, super::popup::AnchorKind::AtPoint);
            }
        }
    }

    pub fn note_menu_command(&mut self, id: u32) {
        let Some((hwnd, text, choices)) = self.sticky.choice.take() else { return };
        if let Some(t) = id.checked_sub(MENU_TARGET).and_then(|i| choices.get(i as usize)).cloned() {
            self.new_note(t, &text, Some(HWND(hwnd as *mut _)));
        }
    }

    /// Make a note and open it to type in, on `on` (else the window in front).
    pub fn new_note(&mut self, target: Target, text: &str, on: Option<HWND>) -> u64 {
        let id = self.notes().add(target.clone(), text, now());
        self.notes_save();
        log::info(&format!("note {id} added on a {}", target.kind_word()));
        let on = on.unwrap_or_else(|| self.note_target_window());
        self.sticky.extra = Some((on.0 as isize, id));
        // Bring the window forward so the note shows on it.
        if unsafe { GetForegroundWindow() } != on && self.fm(on).is_none() {
            super::sysactions::bring_to_front(on);
        }
        self.notes_sync_for(on);
        if let Some(w) = self.sticky.wins.iter().find(|w| w.id == id).map(|w| w.hwnd) {
            super::startmenu::force_foreground(w);
            unsafe {
                let _ = SetFocus(Some(w));
            }
        }
        id
    }

    /// As [`notes_sync`], for `on` whether or not it is in front yet (a
    /// window brought forward a moment ago, or Files once its menu closes).
    fn notes_sync_for(&mut self, on: HWND) {
        self.sticky.shown_for = 0;
        for w in std::mem::take(&mut self.sticky.wins) {
            self.note_close_win(w);
        }
        self.notes_sync_on(on);
    }

    /// Show `target`'s notes (the work of [`notes_sync`], on a given window).
    fn notes_sync_on(&mut self, target: HWND) {
        let mut want: Vec<u64> = Vec::new();
        if let Some(f) = self.note_facts(target) {
            want = self.notes().for_window(&f).iter().map(|n| n.id).collect();
        }
        if let Some((h, id)) = self.sticky.extra {
            if h == target.0 as isize && !want.contains(&id) {
                want.push(id);
            }
        }
        if want.is_empty() {
            return;
        }
        self.sticky.shown_for = target.0 as isize;
        self.note_watch(target, true);
        for id in want {
            self.note_create_win(id);
        }
        self.sticky.wins.sort_by_key(|w| w.id);
        self.notes_place();
    }

    /// From the palette: show a note, opening what it is on when needed.
    pub fn open_note(&mut self, id: u64) {
        let Some(note) = self.notes().get(id).cloned() else { return };
        if let Some(n) = self.notes().get_mut(id) {
            n.open = true;
        }
        self.notes_save();
        if let Some(w) = self.sticky.wins.iter_mut().find(|w| w.id == id) {
            w.open = true;
            let h = w.hwnd;
            self.notes_place();
            super::startmenu::force_foreground(h);
            return;
        }
        // A window that has it open already.
        let windows: Vec<HWND> = self.model.items().iter().map(|t| tracker::hwnd_of(t.id)).collect();
        let open_on = windows.into_iter().find(|h| self.note_facts(*h).is_some_and(|f| note.target.matches(&f)));
        match (open_on, &note.target) {
            (Some(h), _) => {
                super::sysactions::bring_to_front(h);
                self.notes_sync_for(h);
            }
            (None, Target::Document(p)) if std::path::Path::new(p).is_file() => {
                self.launch_simple(p, "", super::launch::Origin::Menu);
            }
            (None, Target::Folder(p)) => {
                if let Some(h) = self.open_folder_window(p) {
                    self.notes_sync_for(h);
                }
            }
            (None, Target::Site(host)) => self.launch_simple(&format!("https://{host}"), "", super::launch::Origin::Menu),
            (None, _) => log::info(&format!("note {id}: what it is on isn't open")),
        }
    }

    /// The self-test: show `on`'s notes whether or not it is in front.
    pub(super) fn notes_sync_for_test(&mut self, on: HWND) {
        self.notes_sync_for(on);
    }

    /// The self-test's restart: the notes are read from disk again.
    pub(super) fn reset_notes_for_test(&mut self) {
        self.sticky.model = None;
    }

    /// "All notes": the palette, listing them.
    pub fn open_notes_list(&mut self) {
        self.open_palette("notes");
    }

    /// Files renamed or moved something: its notes follow.
    pub fn notes_renamed(&mut self, from: &str, to: &str) {
        if self.notes().renamed(from, to) {
            self.notes_save();
        }
    }

    /// The window the notes are on changed (title, minimized, gone).
    pub fn notes_window_event(&mut self, hwnd: HWND) {
        if self.sticky.shown_for == hwnd.0 as isize || (self.sticky.shown_for == 0 && unsafe { GetForegroundWindow() } == hwnd) {
            self.notes_sync();
        }
    }

    pub(super) fn note_set_open(&mut self, i: usize, open: bool) {
        let Some(w) = self.sticky.wins.get_mut(i) else { return };
        w.open = open;
        let (id, hwnd) = (w.id, w.hwnd);
        if !open {
            w.focused = false;
            unsafe {
                let _ = KillTimer(Some(hwnd), TIMER_CARET);
            }
        }
        let text = w.editor.edit.text().to_owned();
        let changed = self.notes().set_text(id, &text, now());
        if let Some(n) = self.notes().get_mut(id) {
            n.open = open;
        }
        let _ = changed;
        self.notes_save();
        self.notes_place();
        if open {
            super::startmenu::force_foreground(hwnd);
            unsafe {
                let _ = SetFocus(Some(hwnd));
            }
        } else {
            // Back to the window the note is on.
            let t = HWND(self.sticky.shown_for as *mut _);
            if !t.is_invalid() {
                super::sysactions::bring_to_front(t);
            }
        }
    }

    fn note_delete(&mut self, i: usize) {
        if i >= self.sticky.wins.len() {
            return;
        }
        let w = self.sticky.wins.remove(i);
        let id = w.id;
        unsafe {
            let _ = KillTimer(Some(w.hwnd), TIMER_CARET);
            let _ = DestroyWindow(w.hwnd);
        }
        self.notes().remove(id);
        self.notes_save();
        log::info(&format!("note {id} deleted"));
        if self.sticky.wins.is_empty() {
            let t = HWND(self.sticky.shown_for as *mut _);
            self.sticky.shown_for = 0;
            self.note_watch(t, false);
            if !t.is_invalid() {
                super::sysactions::bring_to_front(t);
            }
        } else {
            self.notes_place();
        }
    }

    fn note_set_tint(&mut self, i: usize, k: usize) {
        let Some(id) = self.sticky.wins.get(i).map(|w| w.id) else { return };
        if let Some(n) = self.notes().get_mut(id) {
            n.tint = Tint::ALL[k.min(Tint::ALL.len() - 1)];
        }
        self.notes_save();
        self.paint_note(i);
    }

    pub fn paint_note(&mut self, i: usize) {
        let Some(id) = self.sticky.wins.get(i).map(|w| w.id) else { return };
        let Some(note) = self.notes().get(id).cloned() else { return };
        let on = self.note_on(&note);
        let theme = self.cfg.theme.clone();
        let family = theme.font_family.clone();
        let mut ink_theme = theme.clone();
        ink_theme.foreground = INK;
        ink_theme.foreground_dim = INK.with_alpha(0.5);
        ink_theme.selection = INK.with_alpha(0.18);
        let t = theme.tokens;
        let Some(w) = self.sticky.wins.get_mut(i) else { return };
        let (cw, ch) = w.surface.size_dip();
        let (open, hover, press, focused, caret_on) = (w.open, w.hover, w.press, w.focused, w.caret_on);
        let st = |p: Part| State::new(hover == Some(p), press == Some(p));
        let bg = paper(note.tint);
        let editor = &mut w.editor;
        let result = w.surface.draw(|p| {
            p.clear(Color::TRANSPARENT);
            let all = Rect::new(0.0, 0.0, cw, ch);
            if !open {
                p.fill_round(all, 8.0, bg);
                if hover == Some(Part::Tab) {
                    p.fill_round(all, 8.0, INK.with_alpha(0.06));
                }
                p.stroke_round(all.inset(0.5, 0.5), 8.0, INK.with_alpha(0.14), 1.0);
                p.text(
                    &symbols::STICKY_NOTE_2.to_string(),
                    Rect::new(6.0, 0.0, 20.0, ch),
                    &calm::sym(14.0).align(Align::Center),
                    INK.with_alpha(0.7),
                );
                let line = if note.text.trim().is_empty() { tr_fmt("Note on {what}", &[("what", &on)]) } else { note.headline() };
                p.text(&line, Rect::new(28.0, 0.0, cw - 34.0, ch), &mat::text(&family, wex_core::design::ty::CAPTION, Weight::Medium), INK);
                return;
            }
            let l = sticky::card_layout();
            p.fill_round(all, 12.0, bg);
            p.stroke_round(all.inset(0.5, 0.5), 12.0, INK.with_alpha(0.14), 1.0);
            p.text(
                &tr_fmt("On {what}", &[("what", &on)]),
                l.head,
                &mat::text(&family, wex_core::design::ty::CAPTION, Weight::SemiBold),
                INK.with_alpha(0.65),
            );
            calm::icon_button(p, l.fold, symbols::EXPAND_LESS, 18.0, st(Part::Fold), &t, Some(INK));
            calm::icon_button(p, l.delete, symbols::DELETE, 16.0, st(Part::Delete), &t, Some(INK));
            editor.paint(p, l.text, &ink_theme, focused, caret_on);
            for (k, r) in l.tints.iter().enumerate() {
                let tint = Tint::ALL[k];
                p.fill_round(*r, r.w / 2.0, paper(tint));
                let ring = if tint == note.tint {
                    INK.with_alpha(0.75)
                } else {
                    INK.with_alpha(if hover == Some(Part::Tint(k)) { 0.4 } else { 0.18 })
                };
                p.stroke_round(r.inset(-0.5, -0.5), r.w / 2.0 + 0.5, ring, if tint == note.tint { 2.0 } else { 1.0 });
            }
        });
        if let Err(e) = result {
            self.render_failed("note", &e);
        }
    }

    pub fn note_message(&mut self, hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> Option<LRESULT> {
        let i = self.sticky.wins.iter().position(|w| w.hwnd == hwnd)?;
        let scale = self.sticky.wins[i].scale;
        let p = Point::new(x_of(lp) as f32 / scale, y_of(lp) as f32 / scale);
        let gfx = self.gfx.clone();
        match msg {
            WM_PAINT => {
                shell::validate_paint(hwnd);
                self.paint_note(i);
                Some(LRESULT(0))
            }
            WM_ERASEBKGND => Some(LRESULT(1)),
            WM_MOUSEACTIVATE => {
                let open = self.sticky.wins[i].open;
                Some(LRESULT(if open { MA_ACTIVATE } else { MA_NOACTIVATE } as isize))
            }
            WM_SETFOCUS => {
                let w = &mut self.sticky.wins[i];
                w.focused = true;
                w.caret_on = true;
                unsafe {
                    SetTimer(Some(hwnd), TIMER_CARET, GetCaretBlinkTime().max(200), None);
                }
                shell::invalidate(hwnd);
                Some(LRESULT(0))
            }
            WM_KILLFOCUS => {
                let w = &mut self.sticky.wins[i];
                w.focused = false;
                let (id, text) = (w.id, w.editor.edit.text().to_owned());
                unsafe {
                    let _ = KillTimer(Some(hwnd), TIMER_CARET);
                }
                if self.notes().set_text(id, &text, now()) {
                    self.notes_save();
                }
                shell::invalidate(hwnd);
                Some(LRESULT(0))
            }
            WM_TIMER if wp.0 == TIMER_CARET => {
                let w = &mut self.sticky.wins[i];
                w.caret_on = !w.caret_on;
                shell::invalidate(hwnd);
                Some(LRESULT(0))
            }
            WM_MOUSEMOVE => {
                let w = &mut self.sticky.wins[i];
                let hover = w.hit(p);
                if w.editor.is_dragging() {
                    w.editor.mouse_move(&gfx, p);
                    shell::invalidate(hwnd);
                }
                if w.hover != hover {
                    w.hover = hover;
                    shell::invalidate(hwnd);
                }
                let mut tme = windows::Win32::UI::Input::KeyboardAndMouse::TRACKMOUSEEVENT {
                    cbSize: std::mem::size_of::<windows::Win32::UI::Input::KeyboardAndMouse::TRACKMOUSEEVENT>() as u32,
                    dwFlags: windows::Win32::UI::Input::KeyboardAndMouse::TME_LEAVE,
                    hwndTrack: hwnd,
                    dwHoverTime: 0,
                };
                unsafe {
                    let _ = windows::Win32::UI::Input::KeyboardAndMouse::TrackMouseEvent(&mut tme);
                }
                Some(LRESULT(0))
            }
            wex_win::util::WM_MOUSELEAVE => {
                self.sticky.wins[i].hover = None;
                shell::invalidate(hwnd);
                Some(LRESULT(0))
            }
            WM_LBUTTONDOWN | WM_LBUTTONDBLCLK => {
                let w = &mut self.sticky.wins[i];
                let part = w.hit(p);
                w.press = part;
                if part == Some(Part::Text) {
                    let shift = unsafe { GetKeyState(VK_SHIFT.0 as i32) } < 0;
                    w.editor.mouse_down(&gfx, p, shift, msg == WM_LBUTTONDBLCLK);
                    unsafe {
                        let _ = SetFocus(Some(hwnd));
                    }
                }
                unsafe { SetCapture(hwnd) };
                shell::invalidate(hwnd);
                Some(LRESULT(0))
            }
            WM_LBUTTONUP => {
                unsafe {
                    let _ = ReleaseCapture();
                }
                let w = &mut self.sticky.wins[i];
                w.editor.mouse_up();
                let pressed = w.press.take();
                let part = w.hit(p);
                shell::invalidate(hwnd);
                match (pressed, part) {
                    (Some(Part::Tab), Some(Part::Tab)) => self.note_set_open(i, true),
                    (Some(Part::Fold), Some(Part::Fold)) => self.note_set_open(i, false),
                    (Some(Part::Delete), Some(Part::Delete)) => self.note_delete(i),
                    (Some(Part::Tint(a)), Some(Part::Tint(b))) if a == b => self.note_set_tint(i, a),
                    _ => {}
                }
                Some(LRESULT(0))
            }
            WM_MOUSEWHEEL => {
                let delta = ((wp.0 >> 16) & 0xFFFF) as u16 as i16 as i32;
                if self.sticky.wins[i].editor.wheel(delta) {
                    shell::invalidate(hwnd);
                }
                Some(LRESULT(0))
            }
            WM_KEYDOWN | WM_SYSKEYDOWN => {
                let vk = VIRTUAL_KEY(wp.0 as u16);
                if vk == VK_ESCAPE {
                    self.note_set_open(i, false);
                    return Some(LRESULT(0));
                }
                let w = &mut self.sticky.wins[i];
                w.caret_on = true;
                let r = w.editor.key(&gfx, hwnd, vk);
                if r == TextInput::Cancel {
                    self.note_set_open(i, false);
                    return Some(LRESULT(0));
                }
                shell::invalidate(hwnd);
                if msg == WM_SYSKEYDOWN {
                    return None;
                }
                Some(LRESULT(0))
            }
            WM_CHAR => {
                let w = &mut self.sticky.wins[i];
                w.caret_on = true;
                w.editor.char(wp.0 as u16);
                shell::invalidate(hwnd);
                Some(LRESULT(0))
            }
            _ => None,
        }
    }

    pub fn note_a11y(&mut self, hwnd: HWND) -> Option<wex_core::a11y::Tree> {
        use wex_core::a11y::{id, Node, Role, Tree};
        let i = self.sticky.wins.iter().position(|w| w.hwnd == hwnd)?;
        let note_id = self.sticky.wins[i].id;
        let note = self.notes().get(note_id).cloned()?;
        let on = self.note_on(&note);
        let w = &self.sticky.wins[i];
        let origin = window::window_rect(w.hwnd);
        let px = |x: Rect| super::a11y::to_px(origin, w.scale, x);
        let mut tree = Tree::new(Role::Window, tr_fmt("Note on {what}", &[("what", &on)]), origin);
        if !w.open {
            let (cw, ch) = w.surface.size_dip();
            tree.add(
                0,
                Node::button(
                    id(1, 0),
                    tr_fmt("Note on {what}: {text}", &[("what", &on), ("text", &note.headline())]),
                    px(Rect::new(0.0, 0.0, cw, ch)),
                )
                .with_expanded(false),
            );
            return Some(tree);
        }
        let l = sticky::card_layout();
        tree.add(0, Node::button(id(2, 0), tr("Fold the note"), px(l.fold)));
        tree.add(0, Node::button(id(3, 0), tr("Delete the note"), px(l.delete)));
        let n = Node::new(id(4, 0), Role::Edit, tr("Note"), px(l.text));
        tree.add(0, Node { focusable: true, ..n.with_value(w.editor.edit.text(), true) });
        for (k, r) in l.tints.iter().enumerate() {
            tree.add(0, Node::button(id(5, k), Tint::ALL[k].name(), px(*r)).with_toggle(Tint::ALL[k] == note.tint));
        }
        Some(tree)
    }

    pub fn note_a11y_act(&mut self, hwnd: HWND, node: u32, action: wex_core::a11y::Action) {
        use wex_core::a11y::{split_id, Action};
        let Some(i) = self.sticky.wins.iter().position(|w| w.hwnd == hwnd) else { return };
        match (split_id(node), action) {
            ((1, _), Action::Invoke | Action::Expand) => self.note_set_open(i, true),
            ((2, _), Action::Invoke) => self.note_set_open(i, false),
            ((3, _), Action::Invoke) => self.note_delete(i),
            ((5, k), Action::Invoke | Action::Toggle) => self.note_set_tint(i, k),
            ((4, _), Action::SetValue(v)) => {
                let w = &mut self.sticky.wins[i];
                w.editor.edit.set_text(&v);
                let id = w.id;
                if self.notes().set_text(id, &v, now()) {
                    self.notes_save();
                }
                self.paint_note(i);
            }
            _ => {}
        }
    }
}

/// A website's host from an address bar ("github.com/x" or a full URL).
fn sticky_host(url: &str) -> Option<String> {
    wex_core::shelf::host_of(url).or_else(|| wex_core::shelf::host_of(&format!("https://{url}"))).filter(|h| h.contains('.'))
}
