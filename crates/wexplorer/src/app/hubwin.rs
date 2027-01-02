//! The island's hub (M35): a click on the glance opens the island into
//! pages, laid out as the person chose ([`wex_core::hub::Layout`]). This
//! is what the pages show and what their buttons do; `hub_paint` draws
//! them.
//!
//! The pages reuse what the shell already has: the drop shelf, media, the
//! focus timer and clocks, the meters sampler, Bluetooth and the battery.
//! Two are the hub's own: a short list of what was copied lately (read as
//! the clipboard changes, since Windows lets only the app in front read
//! its history) and a scratch note kept in `notes/island.md`.

use std::cell::RefCell;
use std::rc::Rc;
use std::time::Instant;

use windows::core::{GUID, PCWSTR};
use windows::Win32::Devices::DeviceAndDriverInstallation::{
    SetupDiDestroyDeviceInfoList, SetupDiEnumDeviceInfo, SetupDiGetClassDevsW, SetupDiGetDevicePropertyW, DIGCF_ALLCLASSES, DIGCF_PRESENT,
    SP_DEVINFO_DATA,
};
use windows::Win32::Devices::Properties::{DEVPKEY_NAME, DEVPROPTYPE};
use windows::Win32::Foundation::{DEVPROPKEY, HWND, LPARAM, WPARAM};
use windows::Win32::System::DataExchange::IsClipboardFormatAvailable;
use windows::Win32::UI::Input::KeyboardAndMouse::{VIRTUAL_KEY, VK_ESCAPE};
use windows::Win32::UI::WindowsAndMessaging::{PostMessageW, WM_APP};

use wex_core::hub::{self, Layout, Page};
use wex_core::i18n::{tr, tr_fmt};
use wex_core::shelf::ItemKind;
use wex_core::{symbols, Point};
use wex_win::gfx::Weight;
use wex_win::notebox::NoteBox;
use wex_win::textbox::TextInput;

use super::hub_paint::{ClipTile, DayView, DeviceRow, HubView, SystemView, Tile};
use super::shell::{self, Shell};
use super::{log, mat};

/// A worker's news for the hub (boxed `HubMsg` in the lParam).
pub const WM_WEX_HUB: u32 = WM_APP + 0x78;

pub enum HubMsg {
    /// Batteries that Windows reports for paired devices: (name, percent).
    Batteries(Vec<(String, u8)>),
}

/// Something copied lately.
#[derive(Debug, Clone, PartialEq)]
pub enum Copied {
    Text(String),
    Files(Vec<String>),
    Picture,
}

/// The most copies the Clipboard page keeps.
const CLIPS: usize = 8;

#[derive(Default)]
pub struct HubState {
    /// The open page, an index into the pages that are on.
    pub page: usize,
    pub clips: Vec<(Copied, Instant)>,
    /// Shelf icons by item id.
    icons: std::collections::HashMap<u64, Option<windows::Win32::Graphics::Direct2D::ID2D1Bitmap1>>,
    /// The scratch note (loaded the first time it shows).
    note: Option<Rc<RefCell<NoteBox>>>,
    /// Typing in the note (the island took the keyboard).
    pub typing: bool,
    /// Batteries by device name, and when they were read.
    batteries: Vec<(String, u8)>,
    batteries_at: Option<Instant>,
    batteries_busy: bool,
}

/// The battery level Windows keeps for Bluetooth devices that report it.
const BATTERY_KEY: DEVPROPKEY = DEVPROPKEY { fmtid: GUID::from_u128(0x104ea319_6ee2_4701_bd47_8ddbf425bbe5), pid: 2 };

/// Every present device that reports a battery level: (name, percent).
fn read_batteries() -> Vec<(String, u8)> {
    let mut out = Vec::new();
    let Ok(set) = (unsafe { SetupDiGetClassDevsW(None, PCWSTR::null(), None, DIGCF_PRESENT | DIGCF_ALLCLASSES) }) else { return out };
    for i in 0.. {
        let mut info = SP_DEVINFO_DATA { cbSize: std::mem::size_of::<SP_DEVINFO_DATA>() as u32, ..Default::default() };
        if unsafe { SetupDiEnumDeviceInfo(set, i, &mut info) }.is_err() {
            break;
        }
        let mut ty = DEVPROPTYPE::default();
        let mut level = [0u8; 4];
        if unsafe { SetupDiGetDevicePropertyW(set, &info, &BATTERY_KEY, &mut ty, Some(&mut level), None, 0) }.is_err() {
            continue;
        }
        let mut name = [0u8; 512];
        let mut need = 0u32;
        if unsafe { SetupDiGetDevicePropertyW(set, &info, &DEVPKEY_NAME, &mut ty, Some(&mut name), Some(&mut need), 0) }.is_err() {
            continue;
        }
        let units: Vec<u16> = name[..(need as usize).min(name.len())]
            .chunks_exact(2)
            .map(|c| u16::from_le_bytes([c[0], c[1]]))
            .take_while(|u| *u != 0)
            .collect();
        let name = String::from_utf16_lossy(&units);
        if !name.is_empty() {
            out.push((name, level[0].min(100)));
        }
    }
    unsafe {
        let _ = SetupDiDestroyDeviceInfoList(set);
    }
    out
}

pub(super) fn note_path() -> std::path::PathBuf {
    super::paths::config_dir().join("notes").join("island.md")
}

/// "just now", "4 min", "2 h".
fn age(t: Instant) -> String {
    let s = t.elapsed().as_secs();
    if s < 60 {
        tr("just now").into()
    } else if s < 3600 {
        tr_fmt("{m} min", &[("m", &(s / 60))])
    } else {
        tr_fmt("{h} h", &[("h", &(s / 3600))])
    }
}

impl Shell {
    /// The hub's pages that are on.
    pub fn hub_pages(&self) -> Vec<Page> {
        self.cfg.island.pages()
    }

    /// The pages' layout, Auto resolved by the look.
    pub fn hub_layout(&self) -> Layout {
        self.cfg.island.hub_layout.resolve(self.cfg.island.look)
    }

    /// Whether a click on the glance opens the hub.
    pub fn hub_on(&self) -> bool {
        self.cfg.island.hub && !self.hub_pages().is_empty()
    }

    /// The largest the hub and the drop targets get (the window makes room).
    pub fn hub_biggest(&self) -> Option<(f32, f32)> {
        let c = &self.cfg.island;
        let mut big: Option<(f32, f32)> = None;
        let mut grow = |(w, h): (f32, f32)| {
            let b = big.get_or_insert((0.0, 0.0));
            *b = (b.0.max(w), b.1.max(h));
        };
        if self.hub_on() {
            let (layout, pages) = (self.hub_layout(), self.hub_pages());
            for p in &pages {
                grow(hub::size(layout, *p, pages.len()));
            }
        }
        if c.drops {
            grow(hub::drop_size(c.drop_layout.resolve(self.hub_layout())));
        }
        big
    }

    /// The size for the open page.
    fn hub_size(&self) -> Option<(f32, f32)> {
        let pages = self.hub_pages();
        let page = *pages.get(self.island.hub.page.min(pages.len().saturating_sub(1)))?;
        Some(hub::size(self.hub_layout(), page, pages.len()))
    }

    /// Open the hub (on the page it was last on).
    pub fn hub_open(&mut self) {
        let Some(size) = self.hub_size() else { return };
        log::info(&format!("island: hub opens on page {}", self.island.hub.page));
        self.island.model.open_hub(Some(size));
        self.hub_page_shown();
        self.island_morph(mat::now());
    }

    pub fn hub_close(&mut self) {
        if !self.island.model.hub_open() {
            return;
        }
        self.hub_stop_typing();
        self.island.model.open_hub(None);
        self.island.pointed = false;
        self.widgets_sync();
        self.island_morph(mat::now());
    }

    /// Go to page `i` (held to the pages there are).
    pub fn hub_go(&mut self, i: usize) {
        let n = self.hub_pages().len();
        let i = i.min(n.saturating_sub(1));
        if i == self.island.hub.page && self.island.model.hub_open() {
            return;
        }
        self.hub_stop_typing();
        self.island.hub.page = i;
        if self.island.model.hub_open() {
            if let Some(size) = self.hub_size() {
                self.island.model.open_hub(Some(size));
            }
            self.hub_page_shown();
            self.island_morph(mat::now());
        }
        if let Some(w) = &self.island.win {
            shell::invalidate(w.hwnd);
        }
    }

    /// The wheel, or the arrows: the next or previous page.
    pub fn hub_step(&mut self, delta: i32) {
        let n = self.hub_pages().len();
        self.hub_go(hub::step(n, self.island.hub.page, delta));
    }

    pub fn hub_page(&self) -> Option<Page> {
        let pages = self.hub_pages();
        pages.get(self.island.hub.page.min(pages.len().saturating_sub(1))).copied()
    }

    /// A page came into view: start what it needs.
    fn hub_page_shown(&mut self) {
        match self.hub_page() {
            Some(Page::Devices) => {
                let stale = self.island.hub.batteries_at.is_none_or(|t| t.elapsed().as_secs() > 60);
                if stale && !self.island.hub.batteries_busy {
                    self.island.hub.batteries_busy = true;
                    let to = self.controller.0 as isize;
                    std::thread::spawn(move || {
                        let got = read_batteries();
                        let msg = Box::new(HubMsg::Batteries(got));
                        unsafe {
                            if PostMessageW(Some(HWND(to as *mut _)), WM_WEX_HUB, WPARAM(0), LPARAM(Box::into_raw(msg) as isize)).is_err() {
                                log::warn("hub: batteries not delivered");
                            }
                        }
                    });
                }
            }
            Some(Page::Day | Page::Prayer) => {
                let _ = self.prayer_times();
            }
            _ => {}
        }
        // The System page samples the meters while it shows.
        self.widgets_sync();
    }

    /// Whether the open hub shows the System page (the meters sample for it).
    pub fn hub_wants_meters(&self) -> bool {
        self.island.model.hub_open() && self.hub_page() == Some(Page::System)
    }

    /// `WM_WEX_HUB`.
    pub fn hub_message(&mut self, m: HubMsg) {
        match m {
            HubMsg::Batteries(b) => {
                log::info(&format!("hub: {} batteries", b.len()));
                let h = &mut self.island.hub;
                h.batteries = b;
                h.batteries_at = Some(Instant::now());
                h.batteries_busy = false;
            }
        }
        if let Some(w) = &self.island.win {
            shell::invalidate(w.hwnd);
        }
    }

    /// The clipboard changed: remember what was copied.
    pub fn hub_clipboard_changed(&mut self, hwnd: HWND) {
        if !self.cfg.island.enabled || !self.cfg.island.page_clipboard {
            return;
        }
        let (keys, _) = super::fileops::clipboard_keys();
        let copied = if !keys.is_empty() {
            Copied::Files(keys)
        } else if let Some(t) = wex_win::clipboard::get_text(hwnd).filter(|t| !t.trim().is_empty()) {
            Copied::Text(t.chars().take(2000).collect())
        } else if unsafe { IsClipboardFormatAvailable(8) }.is_ok() {
            // CF_DIB
            Copied::Picture
        } else {
            return;
        };
        let clips = &mut self.island.hub.clips;
        clips.retain(|(c, _)| *c != copied);
        clips.insert(0, (copied, Instant::now()));
        clips.truncate(CLIPS);
        if self.island.model.hub_open() && self.hub_page() == Some(Page::Clipboard) {
            if let Some(w) = &self.island.win {
                shell::invalidate(w.hwnd);
            }
        }
    }

    /// Copy a remembered clip again.
    fn hub_copy_again(&mut self, i: usize) {
        let Some((c, _)) = self.island.hub.clips.get(i).cloned() else { return };
        let ok = match &c {
            Copied::Text(t) => wex_win::clipboard::set_text(self.controller, t),
            Copied::Files(k) => super::fileops::set_clipboard(k, false).is_ok(),
            Copied::Picture => {
                self.toggle_clip(wex_core::clip::Tab::Clipboard);
                return;
            }
        };
        if ok {
            self.island_osd(super::osd::OsdKind::Note(symbols::CONTENT_COPY, tr("Copied again").into()));
        }
    }

    // ---- the note --------------------------------------------------

    fn hub_note(&mut self) -> Rc<RefCell<NoteBox>> {
        let family = self.cfg.theme.font_family.clone();
        self.island
            .hub
            .note
            .get_or_insert_with(|| {
                let mut b = NoteBox::new(mat::text(&family, 14.0, Weight::Normal));
                b.placeholder = tr("Type a note\u{2026}").into();
                b.edit.set_text(&std::fs::read_to_string(note_path()).unwrap_or_default());
                Rc::new(RefCell::new(b))
            })
            .clone()
    }

    /// The scratch note's text (the self-test).
    pub fn hub_note_text(&mut self) -> String {
        self.hub_note().borrow().edit.text().to_string()
    }

    /// Put the note back to `text` and save it (the self-test).
    pub fn hub_set_note(&mut self, text: &str) {
        self.hub_note().borrow_mut().edit.set_text(text);
        self.hub_save_note();
    }

    fn hub_save_note(&mut self) {
        let text = self.hub_note().borrow().edit.text().to_string();
        let f = note_path();
        if let Some(d) = f.parent() {
            let _ = std::fs::create_dir_all(d);
        }
        if let Err(e) = std::fs::write(&f, text) {
            log::warn(&format!("hub: saving the note: {e}"));
        }
    }

    /// Start typing in the note: the island takes the keyboard.
    fn hub_start_typing(&mut self, at: Option<Point>) {
        let Some(hwnd) = self.island.win.as_ref().map(|w| w.hwnd) else { return };
        self.island.hub.typing = true;
        let gfx = self.gfx.clone();
        if let Some(pt) = at {
            let note = self.hub_note();
            let mut n = note.borrow_mut();
            n.mouse_down(&gfx, pt, false, false);
            n.mouse_up();
        }
        super::startmenu::force_foreground(hwnd);
        unsafe {
            let _ = windows::Win32::UI::Input::KeyboardAndMouse::SetFocus(Some(hwnd));
        }
        shell::invalidate(hwnd);
    }

    pub fn hub_stop_typing(&mut self) {
        if std::mem::take(&mut self.island.hub.typing) {
            self.hub_save_note();
            if let Some(w) = &self.island.win {
                shell::invalidate(w.hwnd);
            }
        }
    }

    /// Keys while typing in the note. Some when taken.
    pub fn hub_key(&mut self, hwnd: HWND, vk: VIRTUAL_KEY) -> bool {
        if !self.island.hub.typing {
            return false;
        }
        if vk == VK_ESCAPE {
            self.hub_stop_typing();
            return true;
        }
        let gfx = self.gfx.clone();
        let r = self.hub_note().borrow_mut().key(&gfx, hwnd, vk);
        match r {
            TextInput::Changed => self.hub_save_note(),
            TextInput::Cancel => self.hub_stop_typing(),
            _ => {}
        }
        shell::invalidate(hwnd);
        true
    }

    pub fn hub_char(&mut self, hwnd: HWND, unit: u16) -> bool {
        if !self.island.hub.typing {
            return false;
        }
        let changed = self.hub_note().borrow_mut().char(unit) == TextInput::Changed;
        if changed {
            self.hub_save_note();
        }
        shell::invalidate(hwnd);
        true
    }

    // ---- what it shows ---------------------------------------------

    /// What the open hub shows (None while it is closed).
    pub fn hub_view(&mut self) -> Option<HubView> {
        if !self.island.model.hub_open() && !self.island.win.as_ref().is_some_and(|w| w.before.form == wex_core::island::Form::Hub) {
            return None;
        }
        let pages = self.hub_pages();
        let page = self.island.hub.page.min(pages.len().saturating_sub(1));
        let which = pages.get(page).copied();
        let mut view = HubView { layout: self.hub_layout(), pages: pages.clone(), page, ..HubView::default() };
        match which {
            Some(Page::Shelf) => {
                let gfx = self.gfx.clone();
                let px = (40.0_f32 * self.island.win.as_ref().map(|w| w.scale).unwrap_or(1.0)).round() as u32;
                let items = self.shelf_items().items.clone();
                view.shelf_total = items.len();
                let bytes: u64 = items
                    .iter()
                    .filter(|i| i.kind != ItemKind::Folder)
                    .filter_map(|i| std::fs::metadata(&i.path).ok())
                    .map(|m| m.len())
                    .sum();
                view.shelf_size = if bytes > 0 { wex_core::meters::bytes(bytes) } else { String::new() };
                let icons = &mut self.island.hub.icons;
                icons.retain(|id, _| items.iter().any(|i| i.id == *id));
                view.shelf = items
                    .iter()
                    .rev()
                    .take(4)
                    .map(|it| {
                        let icon = match it.kind {
                            ItemKind::Text | ItemKind::Link => None,
                            _ => icons.entry(it.id).or_insert_with(|| wex_win::icons::file_icon(&gfx, &it.path, px)).clone(),
                        };
                        let glyph = match it.kind {
                            ItemKind::Text => symbols::DESCRIPTION,
                            ItemKind::Link => symbols::LINK,
                            ItemKind::Picture => symbols::IMAGE,
                            ItemKind::Folder => symbols::FOLDER,
                            ItemKind::File => symbols::DESCRIPTION,
                        };
                        Tile { id: it.id, label: it.label.clone(), glyph, icon }
                    })
                    .collect();
            }
            Some(Page::Clipboard) => {
                view.clips = self
                    .island
                    .hub
                    .clips
                    .iter()
                    .take(4)
                    .map(|(c, t)| {
                        let (text, glyph) = match c {
                            Copied::Text(s) => (wex_core::shelf::text_label(s), symbols::NOTES),
                            Copied::Files(k) if k.len() == 1 => (wex_core::shelf::file_name(&k[0]).to_string(), symbols::DESCRIPTION),
                            Copied::Files(k) => (tr_fmt("{n} files", &[("n", &k.len())]), symbols::FOLDER),
                            Copied::Picture => (tr("A picture").into(), symbols::IMAGE),
                        };
                        ClipTile { text, glyph, age: age(*t) }
                    })
                    .collect();
            }
            Some(Page::Day | Page::Prayer) => {
                let times = self.prayer_times();
                let (_, _, _, now) = super::island_hub::local_now();
                view.day = Some(DayView {
                    times,
                    now,
                    h12: super::island_hub::h12(),
                    method: self.cfg.island.prayer_method.name().to_string(),
                    place: self.island.prayer.place.clone(),
                });
            }
            Some(Page::Devices) => {
                let bats = &self.island.hub.batteries;
                if let Some((pct, plugged)) = self.island.power {
                    view.devices.push(DeviceRow { name: tr("This PC").into(), glyph: symbols::LAPTOP, battery: pct, charging: plugged });
                }
                if let Some(snap) = self.quick.backends.as_ref().map(|b| b.bluetooth.snapshot()) {
                    for d in snap.devices.iter().filter(|d| d.connected) {
                        let low = d.name.to_lowercase();
                        let battery = bats
                            .iter()
                            .find(|(n, _)| {
                                let n = n.to_lowercase();
                                n == low || n.contains(&low) || low.contains(&n)
                            })
                            .map(|b| b.1);
                        view.devices.push(DeviceRow { name: d.name.clone(), glyph: d.kind.symbol(), battery, charging: false });
                    }
                }
            }
            Some(Page::Note) => {
                view.note = Some(self.hub_note());
                view.typing = self.island.hub.typing;
                let mut t = self.cfg.theme.clone();
                let light = self.cfg.island.look == wex_core::island::Look::Frost && !self.cfg.theme.tokens.dark;
                let ink = if light { wex_core::Color::rgba(0.07, 0.08, 0.10, 1.0) } else { wex_core::Color::WHITE };
                t.foreground = ink;
                t.foreground_dim = ink.with_alpha(0.45);
                t.selection = self.cfg.theme.accent.with_alpha(0.45);
                view.theme = Some(t);
            }
            Some(Page::System) => {
                let m = &self.wdata.meters;
                view.system = m.last.map(|r| SystemView {
                    cpu: r.cpu,
                    mem: r.mem_percent(),
                    down: r.net_down,
                    up: r.net_up,
                    cpu_line: m.cpu.clone(),
                    mem_line: m.mem.clone(),
                    net_line: m.down.clone(),
                    net_scale: m.net_scale(),
                });
            }
            _ => {}
        }
        Some(view)
    }

    // ---- input -------------------------------------------------------

    /// A hub part was pressed. True if it was one.
    pub fn hub_click(&mut self, part: super::island_paint::Part, at: Option<Point>) -> bool {
        use super::island_paint::Part as P;
        match part {
            P::HubPage(i) => self.hub_go(i),
            P::HubPrev => self.hub_step(-1),
            P::HubNext => self.hub_step(1),
            P::HubBody => self.hub_stop_typing(),
            P::ShelfItem(id) => {
                if let Some(it) = self.shelf_items().find(id).cloned() {
                    self.open_path(&it.path);
                }
            }
            P::ShelfAll => {
                self.hub_close();
                self.open_shelf(super::shelfwin::Opened::Asked, None);
            }
            P::ShelfClear => self.shelf_clear(),
            P::Clip(i) => self.hub_copy_again(i),
            P::ClipsOpen => {
                self.hub_close();
                self.toggle_clip(wex_core::clip::Tab::Clipboard);
            }
            P::NoteEdit => self.hub_start_typing(at),
            P::FocusToggle => {
                self.focus_timer.toggle();
                self.focus_changed();
            }
            P::TimerFor(m) => self.island_start_timer(m * 60, ""),
            P::BtSettings => {
                self.hub_close();
                self.island_flyout(super::island::Fly::Quick(super::flyout::Page::Bluetooth));
            }
            _ => return false,
        }
        if let Some(w) = &self.island.win {
            shell::invalidate(w.hwnd);
        }
        true
    }
}
