//! The design tour (`--selftest DIR --tour`): every surface, opened one
//! after another in dark and then light mode over a wallpaper made for it,
//! each saved as a screenshot (`tour-dark-start.png` and so on). It checks
//! nothing; it is for looking at the design.

use std::cell::RefCell;
use std::path::PathBuf;

use windows::core::w;
use windows::Win32::Foundation::{LPARAM, WPARAM};
use windows::Win32::UI::WindowsAndMessaging::{FindWindowW, PostMessageW, SetCursorPos, WM_CLOSE, WM_RBUTTONUP};

use wex_core::config::{StartStyle, TaskbarStyle, ThemeMode};
use wex_core::island::{Idle, Look};
use wex_core::keys::Command;
use wex_core::settings::PageId;

use super::flyout::Page;
use super::log;
use super::selftest::SelfTest;
use super::shell::Shell;

/// The surfaces, in the order they are shown.
const SCENES: &[&str] = &[
    "desktop",
    "taskbar-lens",
    "taskbar-shelf",
    "taskbar-rail",
    "start",
    "start-spotlight",
    "start-deck",
    "search",
    "quick-settings",
    "calendar",
    "notifications",
    "toast",
    "palette",
    "palette-command",
    "clipboard",
    "menu",
    "widgets",
    "widgets-panel",
    "island",
    "island-open",
    "island-notification",
    "island-quick",
    "island-glance",
    "island-card",
    "island-strip",
    "island-hub",
    "island-hub-deck",
    "island-hub-rail",
    "island-drop",
    "island-drop-fan",
    "taskbar-tools",
    "group-pop-up",
    "stack",
    "ruler",
    "colors",
    "keep-awake",
    "rename",
    "shelf",
    "notes",
    "downloads",
    "files-cards",
    "files-details",
    "settings",
    "task-view",
    "tiling",
    "tiling-tabs",
    "tiling-columns",
    "tiling-main",
    "tiling-spiral",
];

#[derive(Default)]
struct Ctx {
    /// Task View waits for the windows it shows: opened on the second look.
    task_view_open: bool,
    /// The later tiling scenes change the layout once the windows are tiled.
    arranged: bool,
}

thread_local! {
    static CTX: RefCell<Ctx> = RefCell::new(Ctx::default());
}

/// The folder the Files scenes show.
pub(super) fn sample_dir(st: &SelfTest) -> PathBuf {
    st.dir.join("Tour").join("Projects")
}

pub(super) fn make_samples(st: &SelfTest) {
    let dir = sample_dir(st);
    let _ = std::fs::remove_dir_all(&dir);
    for d in ["Design", "Photos", "Invoices", "Music"] {
        let _ = std::fs::create_dir_all(dir.join(d));
    }
    let _ = std::fs::write(dir.join("Hero shot.bmp"), super::selftest_m10::gradient_bmp(320, 200));
    let _ = std::fs::write(dir.join("Roadmap.txt"), "Ship the new look.\r\n");
    let _ = std::fs::write(dir.join("Budget.csv"), "item,cost\r\nfonts,0\r\n");
    let _ = std::fs::write(dir.join("Notes.md"), "# Notes\r\n");
    let _ = std::fs::write(dir.join("Launch film.mp4"), [0u8; 4096]);
}

/// A wallpaper for the tour from `WEX_TOUR_WALLPAPERS` (a folder with
/// `wallpaper-dark.jpg` and `wallpaper-light.jpg`); else our own, Liquid.
fn wallpaper(dark: bool) -> Option<String> {
    let dir = std::env::var("WEX_TOUR_WALLPAPERS").ok()?;
    let p = PathBuf::from(dir).join(if dark { "wallpaper-dark.jpg" } else { "wallpaper-light.jpg" });
    p.exists().then(|| p.display().to_string())
}

pub(super) fn set_look(sh: &mut Shell, dark: bool, view: &str) {
    let mut raw = sh.cfg_raw.clone();
    raw.theme.mode = if dark { ThemeMode::Dark } else { ThemeMode::Light };
    raw.desktop.wallpaper = wallpaper(dark).unwrap_or_else(|| super::desktop::OWN_WALLPAPER.to_owned());
    raw.desktop.widgets = true;
    raw.island.enabled = true;
    raw.island.idle = wex_core::island::Idle::Sliver;
    raw.files.view = view.to_owned();
    sh.set_config(raw);
}

/// Close what Windows itself pops up on a CI machine (the "System
/// Properties" warning about a temporary paging file, with "Performance
/// Options" behind it), which no show-desktop hides and which would sit
/// in every picture.
pub(super) fn close_system_popups() {
    for title in [w!("System Properties"), w!("Performance Options")] {
        for _ in 0..4 {
            let Ok(h) = (unsafe { FindWindowW(None, title) }) else { break };
            if h.is_invalid() {
                break;
            }
            log::info(&format!("self-test: closing Windows' {} pop-up", unsafe { title.to_string() }.unwrap_or_default()));
            unsafe {
                let _ = PostMessageW(Some(h), WM_CLOSE, WPARAM(0), LPARAM(0));
            }
            std::thread::sleep(std::time::Duration::from_millis(150));
        }
    }
    hide_stray_notifications(0);
}

/// Hide a notification Windows itself keeps on screen (another program's
/// "New notification" window, seen holding the foreground on a CI machine
/// for minutes), which would take every activation the tests check.
pub(super) fn hide_stray_notifications(step: u32) {
    use windows::Win32::Foundation::HWND;
    use windows::Win32::UI::WindowsAndMessaging::{EnumWindows, GetWindowThreadProcessId, IsWindowVisible, ShowWindow, SW_HIDE};
    use windows_core::BOOL;
    unsafe extern "system" fn each(hwnd: HWND, lp: LPARAM) -> BOOL {
        let out = unsafe { &mut *(lp.0 as *mut Vec<(isize, u32)>) };
        let mut pid = 0u32;
        unsafe { GetWindowThreadProcessId(hwnd, Some(&mut pid)) };
        if pid != std::process::id() && unsafe { IsWindowVisible(hwnd) }.as_bool() && super::tracker::title(hwnd) == "New notification" {
            out.push((hwnd.0 as isize, pid));
        }
        BOOL(1)
    }
    let mut found: Vec<(isize, u32)> = Vec::new();
    unsafe {
        let _ = EnumWindows(Some(each), LPARAM(&mut found as *mut Vec<(isize, u32)> as isize));
    }
    for (h, pid) in found {
        let hwnd = HWND(h as *mut _);
        let front = unsafe { windows::Win32::UI::WindowsAndMessaging::GetForegroundWindow() } == hwnd;
        log::info(&format!(
            "self-test: hiding Windows' notification window at step {step} ({}, pid {pid}, {}, in front {front})",
            super::tracker::class_name(hwnd),
            wex_win::icons::window_exe(hwnd).unwrap_or_default()
        ));
        unsafe {
            let _ = ShowWindow(hwnd, SW_HIDE);
        }
    }
}

/// The taskbar's tools, for their scenes only: live meters, a group of
/// four apps and a stack of the sample folder, after the usual pins.
/// Returns the group's and the stack's places among the pins.
fn tools(sh: &mut Shell, st: &SelfTest, on: bool) -> (usize, usize) {
    use wex_core::config::PinnedApp;
    let mut raw = sh.cfg_raw.clone();
    let base: Vec<PinnedApp> = raw.taskbar.pinned.iter().filter(|p| p.kind() == wex_core::config::PinKind::App).cloned().collect();
    let at = base.len();
    raw.taskbar.pinned = base;
    raw.taskbar.meters.show = on;
    if on {
        let group = PinnedApp {
            name: "Tools".into(),
            group: vec![
                PinnedApp::app("Notepad", "notepad.exe"),
                PinnedApp::app("Terminal", "cmd.exe"),
                PinnedApp::app("PowerShell", "powershell.exe"),
                PinnedApp::app("Registry Editor", "regedit.exe"),
            ],
            ..Default::default()
        };
        raw.taskbar.pinned.push(group);
        raw.taskbar.pinned.push(PinnedApp::stack_of(&sample_dir(st).display().to_string()));
    }
    if raw != sh.cfg_raw {
        sh.set_config(raw);
    }
    (at, at + 1)
}

pub(super) fn close_all(sh: &mut Shell) {
    close_system_popups();
    if sh.tiling_on() {
        sh.set_tiling_enabled(false);
    }
    sh.close_tbpop();
    sh.hide_start();
    sh.close_flyout();
    sh.close_center();
    sh.close_palette();
    sh.close_clip();
    sh.close_widget_panel();
    sh.close_all_toasts();
    sh.close_menu();
    sh.close_task_view();
    sh.selftest_holds_snip = false;
    sh.close_snip();
    sh.close_file_tool();
    sh.close_shelf();
    sh.notes_hide_all();
    let notes: Vec<u64> = sh.notes().notes.iter().map(|n| n.id).collect();
    for id in notes {
        sh.notes().remove(id);
    }
    if sh.awake_on() {
        sh.keep_awake_for_off();
    }
    // The island back to its resting pill.
    sh.island.clocks.timers.clear();
    sh.island.clocks.stopwatch.reset();
    sh.island.note = None;
    sh.hub_drop_close();
    sh.island.model = Default::default();
    sh.downloads = Default::default();
    sh.island_sync();
    let windows: Vec<_> = sh.folders.iter().map(|f| f.hwnd).chain(sh.settings.iter().map(|s| s.hwnd)).collect();
    for h in windows {
        unsafe {
            let _ = PostMessageW(Some(h), WM_CLOSE, WPARAM(0), LPARAM(0));
        }
    }
}

/// The taskbar style a scene shows: its own for the taskbar scenes,
/// islands (the default) for the rest.
fn scene_style(scene: &str) -> TaskbarStyle {
    match scene {
        "taskbar-lens" => TaskbarStyle::Lens,
        "taskbar-shelf" => TaskbarStyle::Shelf,
        "taskbar-rail" => TaskbarStyle::Rail,
        _ => TaskbarStyle::Islands,
    }
}

/// The taskbar in `style`, with the pointer resting on it for the rail
/// (so it grows) and well away from it otherwise.
pub(super) fn put_taskbar_style(sh: &mut Shell, style: TaskbarStyle) {
    set_taskbar_style(sh, style);
    if style == TaskbarStyle::Rail {
        let b = sh.taskbar.band;
        unsafe {
            let _ = SetCursorPos((b.left + b.right) / 2, b.bottom - 2);
        }
        sh.rail_touched();
    } else {
        pointer_away(sh);
    }
}

/// The taskbar in `style`, the pointer left where it is.
pub(super) fn set_taskbar_style(sh: &mut Shell, style: TaskbarStyle) {
    if sh.cfg_raw.taskbar.style != style {
        let mut raw = sh.cfg_raw.clone();
        raw.taskbar.style = style;
        sh.set_config(raw);
        sh.position_taskbar();
    }
}

/// The pointer well away from the taskbar.
pub(super) fn pointer_away(sh: &Shell) {
    let b = sh.taskbar.band;
    unsafe {
        let _ = SetCursorPos((b.left + b.right) / 2, b.top - 300);
    }
}

/// Start's style and the island's idle mode and look for a scene: their
/// own for the scenes of them, the defaults for the rest.
fn scene_looks(scene: &str) -> (StartStyle, Idle, Look) {
    let start = match scene {
        "start-spotlight" => StartStyle::Spotlight,
        "start-deck" => StartStyle::Deck,
        _ => StartStyle::default(),
    };
    let (idle, look) = match scene {
        "island-glance" => (Idle::Glance, Look::Liquid),
        "island-card" => (Idle::Glance, Look::Frost),
        "island-strip" => (Idle::Live, Look::Capsules),
        "island-hub" | "island-drop" => (Idle::Glance, Look::Liquid),
        "island-hub-deck" => (Idle::Glance, Look::Frost),
        "island-hub-rail" | "island-drop-fan" => (Idle::Glance, Look::Capsules),
        _ => (Idle::default(), Look::default()),
    };
    (start, idle, look)
}

fn open(sh: &mut Shell, st: &SelfTest, scene: &str, dark: bool) {
    let style = scene_style(scene);
    if style != TaskbarStyle::Islands || sh.cfg_raw.taskbar.style != TaskbarStyle::Islands {
        put_taskbar_style(sh, style);
    }
    let (start, idle, look) = scene_looks(scene);
    let c = &sh.cfg_raw;
    // The card shows when the hub is off; every other scene has it on.
    let hub = scene != "island-card";
    if (c.start.style, c.island.idle, c.island.look, c.island.hub) != (start, idle, look, hub) {
        let mut raw = sh.cfg_raw.clone();
        raw.start.style = start;
        raw.island.idle = idle;
        raw.island.look = look;
        raw.island.hub = hub;
        // Auto: the look picks the layout.
        raw.island.hub_layout = wex_core::hub::Layout::Auto;
        raw.island.drop_layout = wex_core::hub::DropLayout::Auto;
        if raw.island.prayer_place.is_empty() {
            raw.island.prayer_place = "21.42, 39.83".into();
        }
        sh.set_config(raw);
    }
    let samples = sample_dir(st).display().to_string();
    let (group, stack) = tools(sh, st, matches!(scene, "taskbar-tools" | "group-pop-up" | "stack"));
    match scene {
        // The pop-ups rise from buttons placed by the last paint.
        "group-pop-up" | "stack" => {
            sh.paint_taskbar();
            sh.toggle_pin_pop(if scene == "stack" { stack } else { group }, false);
        }
        "desktop" => {}
        "start" | "start-spotlight" | "start-deck" => sh.show_start(false),
        "island-glance" => sh.island_morph(super::mat::now()),
        "island-card" => {
            sh.island_morph(super::mat::now());
            sh.island_click(super::island_paint::Part::Body, None);
        }
        "island-hub" | "island-hub-deck" | "island-hub-rail" => {
            sh.island_morph(super::mat::now());
            let page = match scene {
                "island-hub" => wex_core::hub::Page::Day,
                "island-hub-deck" => wex_core::hub::Page::Prayer,
                _ => wex_core::hub::Page::System,
            };
            sh.island.hub.page = sh.hub_pages().iter().position(|p| *p == page).unwrap_or(0);
            sh.hub_open();
        }
        "island-drop" | "island-drop-fan" => {
            sh.island_morph(super::mat::now());
            sh.hub_drag_enter(wex_core::hub::Dragged { files: true, pictures: true }, 3);
        }
        "island-strip" => {
            sh.island_start_timer(25 * 60, "Deep work");
            sh.island.clocks.stopwatch.toggle(super::island::now_ms() - 83_400);
            sh.island_sync();
        }
        // Start searching, with a query typed: results, not the empty box.
        "search" => {
            sh.show_start(true);
            if let Some(st) = sh.start.as_mut() {
                st.textbox.edit.set_text("settings");
            }
            sh.start_search();
        }
        "quick-settings" => sh.open_quick_settings(None, Page::Main),
        "calendar" => sh.key_command(Command::Calendar),
        "notifications" => sh.open_center(),
        "toast" => sh.show_local_toast(
            "Screenshot saved",
            "Copied to the clipboard and saved in Pictures\\Screenshots.",
            None,
            "tour",
            &[("Open", "tour:open".to_owned()), ("Share", "tour:share".to_owned())],
        ),
        "palette" => sh.open_palette("not"),
        // A typed command, so the pseudo tour sees the palette's own words.
        "palette-command" => sh.open_palette("timer 10m"),
        "clipboard" => {
            for text in ["https://example.com/roadmap", "Meet at the north entrance, 13:00", "#7C6CF2"] {
                wex_win::clipboard::set_text(sh.controller, text);
            }
            sh.key_command(Command::Clipboard);
        }
        "menu" => {
            if let Some(d) = &sh.desktop {
                let (x, y) = (520i32, 360i32);
                unsafe {
                    let _ = PostMessageW(Some(d.hwnd), WM_RBUTTONUP, WPARAM(0), LPARAM(((y << 16) | (x & 0xFFFF)) as isize));
                }
            }
        }
        "widgets" => sh.showcase_widgets(),
        "widgets-panel" => {
            sh.showcase_widgets();
            sh.key_command(Command::Widgets);
        }
        "island" | "island-open" => {
            sh.island_start_timer(25 * 60, "Deep work");
            sh.island.clocks.stopwatch.toggle(super::island::now_ms() - 83_400);
            sh.island_sync();
            if scene == "island-open" {
                sh.island_click(super::island_paint::Part::Body, None);
            }
        }
        "island-notification" => sh.island_note(super::selftest_m19::sample_note()),
        "ruler" => {
            sh.selftest_holds_snip = true;
            sh.start_ruler();
            if let Some(m) = wex_win::window::primary_monitor() {
                sh.ruler_point((m.bounds.left + m.bounds.width() / 2, m.bounds.top + m.bounds.height() / 2));
            }
        }
        "colors" => {
            for rgb in [(0x7c, 0x6c, 0xf2), (0xff, 0x8a, 0x3d), (0x2e, 0xc4, 0xb6), (0xf2, 0x5f, 0x8c), (0x1a, 0x73, 0xe8)] {
                sh.remember_color(rgb);
            }
            sh.selftest_holds_snip = true;
            sh.start_color_picker();
        }
        "keep-awake" => {
            sh.keep_awake_for(120);
            sh.island_click(super::island_paint::Part::Body, None);
        }
        "rename" => {
            if let Some(owner) = sh.open_folder_window(&samples) {
                let mut files: Vec<String> = std::fs::read_dir(sample_dir(st))
                    .into_iter()
                    .flatten()
                    .flatten()
                    .filter(|e| e.path().is_file())
                    .map(|e| e.path().to_string_lossy().into_owned())
                    .collect();
                files.sort();
                files.truncate(8);
                sh.open_file_tool(owner, super::filetool::Tool::Rename, samples.clone(), files);
                sh.file_tool_set_fields("", "Trip {n:2}");
            }
        }
        "shelf" => {
            sh.shelf_clear();
            let mut files: Vec<(String, bool)> = std::fs::read_dir(sample_dir(st))
                .into_iter()
                .flatten()
                .flatten()
                .filter(|e| e.path().is_file())
                .map(|e| (e.path().to_string_lossy().into_owned(), false))
                .collect();
            files.sort();
            files.truncate(3);
            sh.shelf_take(super::shelfwin::Dropped { paths: files, ..Default::default() });
            sh.shelf_take(super::shelfwin::Dropped { text: Some("Pick up the prints on Friday".into()), ..Default::default() });
            sh.shelf_take(super::shelfwin::Dropped {
                url: Some(("https://www.example.com/trip".into(), "Trip itinerary".into())),
                ..Default::default()
            });
        }
        "notes" => {
            if let Some(owner) = sh.open_folder_window(&samples) {
                sh.new_note(wex_core::sticky::Target::Folder(samples.clone()), "Choose the best five\nfor the album cover", Some(owner));
                let id = sh.new_note(wex_core::sticky::Target::Folder(samples.clone()), "Back up to the NAS", Some(owner));
                if let Some(i) = sh.sticky.wins.iter().position(|w| w.id == id) {
                    sh.note_set_open(i, false);
                }
            }
        }
        // What the download manager tells the shell, for a window of its
        // own on the taskbar: the island opens on it, the button fills.
        "downloads" => {
            if let Some(owner) = sh.open_folder_window(&samples) {
                let p = wex_core::downloads::Progress {
                    hwnd: owner.0 as u64,
                    active: 2,
                    done: 2_870_000_000,
                    total: 4_700_000_000,
                    speed: 38_400_000,
                    name: "ubuntu-24.04-desktop-amd64.iso".into(),
                    paused: false,
                };
                let bytes = p.encode();
                let cds = windows::Win32::System::DataExchange::COPYDATASTRUCT {
                    dwData: wex_core::downloads::COPYDATA_PROGRESS,
                    cbData: bytes.len() as u32,
                    lpData: bytes.as_ptr() as *mut _,
                };
                sh.downloads_copydata(&cds);
                sh.island.model.open(Some(wex_core::island::Kind::Download));
                sh.island_morph(super::mat::now());
            }
        }
        "island-quick" => sh.island_flyout(super::island::Fly::Quick(Page::Main)),
        "files-cards" => {
            set_look(sh, dark, "cards");
            sh.open_folder_window(&samples);
        }
        "files-details" => {
            set_look(sh, dark, "details");
            sh.open_folder_window(&samples);
        }
        "settings" => {
            sh.open_settings(Some(PageId::Personalization));
        }
        "task-view" => {
            set_look(sh, dark, "cards");
            sh.open_folder_window(&samples);
            sh.open_settings(None);
            CTX.with(|c| c.borrow_mut().task_view_open = false);
        }
        // Files twice and Settings, tiled, with the outline.
        "tiling" | "tiling-tabs" | "tiling-columns" | "tiling-main" | "tiling-spiral" => {
            set_look(sh, dark, "cards");
            sh.open_folder_window(&samples);
            sh.open_settings(Some(PageId::Multitasking));
            sh.open_folder_window(&samples);
            sh.set_tiling_enabled(true);
            CTX.with(|c| c.borrow_mut().arranged = false);
        }
        _ => {}
    }
}

/// The scenes this tour shows: all of them, or those named in
/// `WEX_TOUR_SCENES` (comma separated; a film's pass needs only a few).
fn scenes() -> Vec<&'static str> {
    let only = std::env::var("WEX_TOUR_SCENES").unwrap_or_default();
    let named: Vec<&str> = only.split(',').map(str::trim).filter(|s| !s.is_empty()).collect();
    SCENES.iter().copied().filter(|s| named.is_empty() || named.contains(s)).collect()
}

/// The looks, in order: dark then light, or only light when
/// `WEX_TOUR_LOOK` is `light` (to match a light desktop beside it).
fn looks() -> Vec<bool> {
    if std::env::var("WEX_TOUR_LOOK").is_ok_and(|v| v == "light") {
        return vec![false];
    }
    // In another language one look is enough: it is about the words and
    // the mirroring, not light and dark.
    if wex_core::i18n::lang() == wex_core::i18n::Lang::En {
        vec![true, false]
    } else {
        vec![true]
    }
}

pub fn step(sh: &mut Shell, st: &mut SelfTest) {
    let scenes = scenes();
    let looks = looks();
    let per = scenes.len() as u32 + 1;
    let (look, i) = (st.step / per, st.step % per);
    if look as usize >= looks.len() {
        close_all(sh);
        super::selftest::write_drawn_text(st);
        log::info(&format!("tour finished: {} screenshots", st.screenshots.len()));
        sh.quit(0);
        return;
    }
    let dark = looks[look as usize];
    if i == 0 {
        if !st.waited(1500) {
            return;
        }
        close_all(sh);
        if look == 0 {
            // Other programs' windows (the runner's console) out of the way.
            sh.toggle_show_desktop();
        }
        make_samples(st);
        set_look(sh, dark, "cards");
        st.next();
        return;
    }
    let scene = scenes[i as usize - 1];
    // The first scene waits for the wallpaper; windows take longer to settle.
    let settle = match scene {
        "desktop" => 4000,
        "taskbar-lens" | "taskbar-shelf" | "taskbar-rail" => 2000,
        "widgets" | "widgets-panel" | "taskbar-tools" | "stack" => 2500,
        "files-cards" | "files-details" | "settings" | "rename" | "notes" | "downloads" | "tiling" | "tiling-tabs" | "tiling-columns"
        | "tiling-main" | "tiling-spiral" => 2500,
        _ => 1400,
    };
    if st.step_just_started() {
        open(sh, st, scene, dark);
    }
    if !st.waited(settle) {
        return;
    }
    if scene == "task-view" && !CTX.with(|c| c.borrow().task_view_open) {
        CTX.with(|c| c.borrow_mut().task_view_open = true);
        sh.open_task_view();
        st.restart();
        return;
    }
    if scene.starts_with("tiling-") && !CTX.with(|c| c.borrow().arranged) {
        CTX.with(|c| c.borrow_mut().arranged = true);
        use wex_core::tiling::TileCmd;
        // Layouts come round in order: manual splits, columns, main and
        // stack, spiral.
        let cmds: &[TileCmd] = match scene {
            "tiling-tabs" => &[TileCmd::Tabbed],
            "tiling-columns" => &[TileCmd::NextLayout],
            "tiling-main" => &[TileCmd::NextLayout, TileCmd::NextLayout],
            _ => &[TileCmd::NextLayout, TileCmd::NextLayout, TileCmd::NextLayout],
        };
        for c in cmds {
            sh.tile_command(*c);
        }
        st.restart();
        return;
    }
    st.shot(sh, &format!("tour-{}-{scene}", if dark { "dark" } else { "light" }));
    close_all(sh);
    st.next();
}
