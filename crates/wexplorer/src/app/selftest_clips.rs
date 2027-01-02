//! The README's clips: `--selftest DIR --clips`.
//!
//! Each clip sets the shell up, records part of the screen with the
//! screen recorder (FFmpeg beside wexplorer.exe), and plays a short scene
//! with animations on: the island, the palette, Start, quick settings,
//! notifications, the widgets panel, the taskbar's styles and light and
//! dark. Every clip is `DIR\clip-NAME.mp4`; `DIR\clips.txt` lists them
//! with their sizes.
//! The design tour workflow runs it; the README shows the clips as
//! animated WebP.

use std::cell::RefCell;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use wex_core::config::{Follow, TaskbarStyle};
use wex_core::geom::PxRect;
use wex_core::island::Idle;
use wex_core::quick::TileKind;
use wex_core::settings::{Control, PageId};
use wex_core::Rect;
use windows::Win32::Foundation::{HWND, LPARAM, POINT, RECT, WPARAM};
use windows::Win32::Graphics::Gdi::ClientToScreen;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    INPUT, INPUT_0, INPUT_MOUSE, MOUSEEVENTF_LEFTDOWN, MOUSEEVENTF_LEFTUP, MOUSEINPUT, VIRTUAL_KEY, VK_LMENU, VK_LWIN, VK_RETURN, VK_SPACE,
    VK_W,
};
use windows::Win32::UI::WindowsAndMessaging::{
    GetCursorPos, GetWindowRect, PostMessageW, SetCursorPos, SetWindowPos, SWP_NOACTIVATE, SWP_NOSIZE, SWP_NOZORDER, WM_CHAR, WM_KEYDOWN,
};

use super::flyout::Page;
use super::island::Fly;
use super::island_paint::Part;
use super::log;
use super::osd::OsdKind;
use super::selftest::{key_event, send, type_text, SelfTest};
use super::selftest_tour::{close_all, make_samples, pointer_away, put_taskbar_style, set_look, set_taskbar_style};
use super::settings::SettingsWindow;
use super::shell::Shell;
use super::snip::{record_clip, Recorded};

/// Frames a second: smooth enough for springs, light enough for a CI
/// machine drawing without a GPU.
const FPS: u32 = 30;

type Beat = Box<dyn Fn(&mut Shell)>;

struct Clip {
    name: &'static str,
    /// The part of the screen recorded, from the main monitor's bounds.
    area: fn(PxRect) -> PxRect,
    /// The look and what shows before the recording starts.
    setup: fn(&mut Shell),
    /// What happens, in ms after the recording starts.
    beats: Vec<(u64, Beat)>,
    /// How long it records, in ms.
    length: u64,
    /// A take for the launch film: the setup puts the pointer where the
    /// take starts it, and where it is goes in a log beside the clip.
    film: bool,
}

enum Phase {
    /// Set up; record once settled.
    Setup,
    Settle(Instant),
    Recording {
        t0: Instant,
        next: usize,
        stop: Arc<AtomicBool>,
        done: JoinHandle<Recorded>,
    },
    Finishing(JoinHandle<Recorded>),
}

struct Ctx {
    clips: Vec<Clip>,
    i: usize,
    phase: Phase,
    /// One line per clip for clips.txt.
    lines: Vec<String>,
}

thread_local! {
    static CTX: RefCell<Option<Ctx>> = const { RefCell::new(None) };
}

fn beat(at: u64, f: impl Fn(&mut Shell) + 'static) -> (u64, Beat) {
    (at, Box::new(f))
}

/// `text` typed into the window `to` gives, a character every `every` ms.
fn typing(at: u64, every: u64, text: &str, to: fn(&Shell) -> Option<HWND>) -> Vec<(u64, Beat)> {
    text.encode_utf16()
        .enumerate()
        .map(|(i, unit)| {
            beat(at + i as u64 * every, move |sh: &mut Shell| {
                if let Some(h) = to(sh) {
                    unsafe {
                        let _ = PostMessageW(Some(h), WM_CHAR, WPARAM(unit as usize), LPARAM(1));
                    }
                }
            })
        })
        .collect()
}

fn key(at: u64, vk: u16, to: fn(&Shell) -> Option<HWND>) -> (u64, Beat) {
    beat(at, move |sh: &mut Shell| {
        if let Some(h) = to(sh) {
            unsafe {
                let _ = PostMessageW(Some(h), WM_KEYDOWN, WPARAM(vk as usize), LPARAM(1));
            }
        }
    })
}

fn palette_hwnd(sh: &Shell) -> Option<HWND> {
    sh.palette.as_ref().map(|p| p.hwnd)
}

fn start_hwnd(sh: &Shell) -> Option<HWND> {
    sh.start.as_ref().map(|s| s.hwnd)
}

/// The base look: dark, our wallpaper, animations on, the island hidden
/// unless something happens.
fn base(sh: &mut Shell, dark: bool, idle: Idle) {
    set_look(sh, dark, "cards");
    let mut raw = sh.cfg_raw.clone();
    raw.accessibility.animations = Follow::On;
    raw.island.idle = idle;
    sh.set_config(raw);
}

fn island_quiet(sh: &mut Shell) {
    sh.island.clocks.timers.clear();
    sh.island.clocks.stopwatch.reset();
    sh.island.note = None;
    sh.island.model = Default::default();
    sh.island_sync();
}

/// A strip `w` wide and `h` tall, centred at the top of `m`.
fn top(m: PxRect, w: i32, h: i32) -> PxRect {
    let x = m.left + (m.width() - w) / 2;
    PxRect::new(x, m.top, x + w, m.top + h)
}

fn clips() -> Vec<Clip> {
    let mut v = Vec::new();

    // The island: a timer, the stopwatch beside it, opened and closed, a
    // notification, the volume, then quick settings out of the pill. (A
    // notification that comes during the volume's banner waits for it.)
    let mut beats = vec![
        beat(600, |sh| sh.island_start_timer(25 * 60, "Deep work")),
        beat(2200, |sh| {
            sh.island.clocks.stopwatch.toggle(super::island::now_ms());
            sh.island_sync();
        }),
        beat(3800, |sh| sh.island_click(Part::Body, None)),
        beat(6800, |sh| sh.island_click(Part::Body, None)),
        beat(8000, |sh| sh.island_note(super::selftest_m19::sample_note())),
        beat(10800, |sh| sh.island_click(Part::NoteClose, None)),
        beat(14600, island_quiet),
        beat(15600, |sh| sh.island_flyout(Fly::Quick(Page::Main))),
        beat(18200, |sh| sh.island_flyout(Fly::Quick(Page::Main))),
    ];
    for (i, level) in [0.30f32, 0.38, 0.46, 0.54, 0.62].into_iter().enumerate() {
        beats.push(beat(11800 + i as u64 * 220, move |sh| sh.show_osd(OsdKind::Volume { level, muted: false })));
    }
    v.push(Clip {
        name: "island",
        area: |m| top(m, 720, 620),
        setup: |sh| {
            base(sh, true, Idle::Sliver);
            island_quiet(sh);
        },
        beats,
        length: 19800,
        film: false,
    });

    // The palette starts a timer, which lands in the island.
    let mut beats = vec![beat(600, |sh| sh.open_palette(""))];
    beats.extend(typing(1300, 110, "timer 5m tea", palette_hwnd));
    beats.push(key(3300, VK_RETURN.0, palette_hwnd));
    beats.push(beat(5200, |sh| sh.island_click(Part::Body, None)));
    beats.push(beat(7800, |sh| sh.island_click(Part::Body, None)));
    v.push(Clip {
        name: "palette",
        area: |m| top(m, 1000, 640),
        setup: |sh| {
            base(sh, true, Idle::Sliver);
            island_quiet(sh);
        },
        beats,
        length: 9200,
        film: false,
    });

    // Start, then search as you type.
    let mut beats = vec![beat(600, |sh| sh.show_start(false))];
    beats.extend(typing(2600, 120, "settings", start_hwnd));
    beats.push(beat(6000, |sh| {
        sh.hide_start();
    }));
    v.push(Clip {
        name: "start",
        area: |m| {
            // Start opens by its button: with the islands taskbar it
            // spans about x 530 to 1310 on a 1920 px screen (further right
            // under the lens), so the area starts well left of the middle.
            let (w, h) = (1100.min(m.width()), 940.min(m.height()));
            let x = (m.left + m.width() / 2 - 520).clamp(m.left, m.right - w);
            PxRect::new(x, m.bottom - h, x + w, m.bottom)
        },
        setup: |sh| base(sh, true, Idle::Hide),
        beats,
        length: 7200,
        film: false,
    });

    // Quick settings: focus and night light on, the Project page, and
    // back. (The sound page is empty on a machine with no speakers.)
    v.push(Clip {
        name: "quick-settings",
        area: |m| PxRect::new(m.right - 760, m.bottom - 880.min(m.height()), m.right, m.bottom),
        setup: |sh| base(sh, true, Idle::Hide),
        beats: vec![
            beat(600, |sh| sh.open_quick_settings(None, Page::Main)),
            beat(1900, |sh| sh.quick_tile(TileKind::Focus)),
            beat(2900, |sh| sh.quick_tile(TileKind::NightLight)),
            beat(4200, |sh| sh.quick_page(Page::Project)),
            beat(6000, |sh| sh.quick_page(Page::Main)),
            beat(6900, |sh| sh.quick_tile(TileKind::Focus)),
            beat(7400, |sh| sh.quick_tile(TileKind::NightLight)),
            beat(8400, |sh| {
                sh.close_flyout();
            }),
        ],
        length: 9600,
        film: false,
    });

    // A notification pops up, then the notification center over the calendar.
    v.push(Clip {
        name: "notifications",
        area: |m| PxRect::new(m.right - 760, m.top, m.right, m.bottom),
        setup: |sh| base(sh, true, Idle::Hide),
        beats: vec![
            beat(600, |sh| {
                sh.show_local_toast(
                    "Screenshot saved",
                    "Copied to the clipboard and saved in Pictures\\Screenshots.",
                    None,
                    "clips",
                    &[("Open", "clips:open".to_owned()), ("Share", "clips:share".to_owned())],
                )
            }),
            beat(3600, |sh| sh.open_center()),
            beat(6800, |sh| {
                sh.close_center();
            }),
        ],
        length: 8000,
        film: false,
    });

    // The desktop's widgets, then the Win+W panel.
    v.push(Clip {
        name: "widgets",
        area: |m| m,
        setup: |sh| {
            base(sh, true, Idle::Hide);
            sh.showcase_widgets();
        },
        beats: vec![beat(1200, |sh| sh.toggle_widget_panel()), beat(4800, |sh| sh.close_widget_panel())],
        length: 6200,
        film: false,
    });

    // The taskbar's styles, one after another, then the rail growing under
    // the pointer and resting again.
    let styles = [(1400, TaskbarStyle::Lens), (3400, TaskbarStyle::Shelf), (5400, TaskbarStyle::Dock), (7400, TaskbarStyle::Bar)];
    let mut beats: Vec<(u64, Beat)> = styles.into_iter().map(|(at, style)| beat(at, move |sh| put_taskbar_style(sh, style))).collect();
    // The rail at rest, then the pointer onto it, then away again.
    beats.push(beat(9400, |sh| {
        set_taskbar_style(sh, TaskbarStyle::Rail);
        pointer_away(sh);
    }));
    beats.push(beat(11000, |sh| put_taskbar_style(sh, TaskbarStyle::Rail)));
    beats.push(beat(13200, |sh| pointer_away(sh)));
    beats.push(beat(15000, |sh| put_taskbar_style(sh, TaskbarStyle::Islands)));
    v.push(Clip {
        name: "taskbar-styles",
        area: |m| {
            let h = 220.min(m.height());
            PxRect::new(m.left, m.bottom - h, m.right, m.bottom)
        },
        setup: |sh| {
            base(sh, true, Idle::Hide);
            put_taskbar_style(sh, TaskbarStyle::Islands);
        },
        beats,
        length: 16400,
        film: false,
    });

    // Dark to light and back, following Windows.
    v.push(Clip {
        name: "light-and-dark",
        area: |m| m,
        setup: |sh| {
            base(sh, true, Idle::Hide);
            sh.showcase_widgets();
        },
        beats: vec![beat(1500, |sh| base(sh, false, Idle::Hide)), beat(4500, |sh| base(sh, true, Idle::Hide))],
        length: 6500,
        film: false,
    });
    film(&mut v);
    // Beats run in time order.
    for c in &mut v {
        c.beats.sort_by_key(|b| b.0);
    }
    v
}

fn monitor() -> PxRect {
    wex_win::window::primary_monitor().map(|m| m.bounds).unwrap_or(PxRect::new(0, 0, 1920, 1080))
}

pub fn step(sh: &mut Shell, st: &mut SelfTest) {
    if st.step == 0 {
        if !st.waited(2500) {
            return;
        }
        close_all(sh);
        // Other programs' windows (the runner's console) out of the way.
        sh.toggle_show_desktop();
        make_samples(st);
        CTX.with(|c| *c.borrow_mut() = Some(Ctx { clips: clips(), i: 0, phase: Phase::Setup, lines: Vec::new() }));
        st.next();
        return;
    }
    let Some(mut cx) = CTX.with(|c| c.borrow_mut().take()) else { return };
    let finished = run(sh, st, &mut cx);
    if finished {
        let list = cx.lines.join("\n") + "\n";
        let _ = std::fs::write(st.dir.join("clips.txt"), list);
        close_all(sh);
        log::info(&format!("clips finished: {} of {}", cx.lines.iter().filter(|l| l.contains(" ok ")).count(), cx.clips.len()));
        sh.quit(0);
        return;
    }
    CTX.with(|c| *c.borrow_mut() = Some(cx));
}

/// Advance the clip under way; true once every clip is done.
fn run(sh: &mut Shell, st: &SelfTest, cx: &mut Ctx) -> bool {
    let Some(clip) = cx.clips.get(cx.i) else { return true };
    let area = (clip.area)(monitor());
    match std::mem::replace(&mut cx.phase, Phase::Setup) {
        Phase::Setup => {
            // A film take's setup says itself whether the island starts
            // quiet (`film_desktop`): a timer started in one take can run
            // on into the next.
            let island = clip.film.then(|| (sh.island.clocks.clone(), sh.island.model.clone()));
            close_all(sh);
            if let Some((clocks, model)) = island {
                sh.island.clocks = clocks;
                sh.island.model = model;
                sh.island_sync();
            }
            (clip.setup)(sh);
            if !clip.film {
                // The pointer out of the way (recordings leave it out, but
                // not what it hovers).
                let m = monitor();
                unsafe {
                    let _ = SetCursorPos(m.left + 1, m.top + 1);
                }
            }
            cx.phase = Phase::Settle(Instant::now());
        }
        Phase::Settle(t) if t.elapsed().as_millis() < 1800 => cx.phase = Phase::Settle(t),
        Phase::Settle(_) => {
            let out: PathBuf = st.dir.join(format!("clip-{}.mp4", clip.name));
            match record_clip(area, FPS, out, clip.film) {
                Ok((stop, done)) => {
                    log::info(&format!("clip {}: recording {}x{} at {},{}", clip.name, area.width(), area.height(), area.left, area.top));
                    cx.phase = Phase::Recording { t0: Instant::now(), next: 0, stop, done };
                }
                Err(e) => {
                    log::warn(&format!("clip {}: {e}", clip.name));
                    cx.lines.push(format!("{} failed {e}", clip.name));
                    cx.i += 1;
                }
            }
        }
        Phase::Recording { t0, mut next, stop, done } => {
            let ms = t0.elapsed().as_millis() as u64;
            while let Some((at, f)) = clip.beats.get(next) {
                if *at > ms {
                    break;
                }
                f(sh);
                next += 1;
            }
            if ms >= clip.length {
                stop.store(true, Ordering::Relaxed);
                cx.phase = Phase::Finishing(done);
            } else {
                cx.phase = Phase::Recording { t0, next, stop, done };
            }
        }
        Phase::Finishing(done) if !done.is_finished() => cx.phase = Phase::Finishing(done),
        Phase::Finishing(done) => {
            let line = match done.join() {
                Ok(r) => match &r.result {
                    Ok(enc) => format!(
                        "{} ok {}x{} {} frames in {:.1} s ({:.1} fps, {enc})",
                        clip.name,
                        area.width() & !1,
                        area.height() & !1,
                        r.frames,
                        r.secs,
                        r.frames as f64 / r.secs.max(0.1)
                    ),
                    Err(e) => format!("{} failed {e}", clip.name),
                },
                Err(_) => format!("{} failed: the recording thread panicked", clip.name),
            };
            log::info(&format!("clip {line}"));
            cx.lines.push(line);
            cx.i += 1;
        }
    }
    false
}

// The launch film's takes (`dist/product-film`): whole-screen recordings
// driven with real input (`SendInput`, as a person's mouse and keys), with
// the pointer's position logged for each frame. One desktop all through:
// dark, our wallpaper, the widgets, the island resting as a pill.

/// The film's desktop, with the taskbar in `style`. The island starts
/// quiet, unless `keep_island` (a timer started in the take before runs on).
fn film_desktop(sh: &mut Shell, style: TaskbarStyle, keep_island: bool) {
    base(sh, true, Idle::Sliver);
    if !keep_island {
        island_quiet(sh);
    }
    sh.film_widgets();
    let widgets = sh.cfg.widgets.clone();
    sh.wdata.film_agenda(&widgets);
    set_taskbar_style(sh, style);
    // Settings saves a choice into the config file and applies the file:
    // the file holds this look too, or a press there would bring back the
    // look it had.
    let _ = std::fs::write(&sh.cfg_path, sh.cfg_raw.to_toml());
}

/// The pointer glides from where it is to `to` over `ms` (eased in and
/// out, as a hand moves), then rests and, with `press`, clicks there.
fn glide(at: u64, ms: u64, press: bool, to: fn(&mut Shell) -> Option<(i32, i32)>) -> (u64, Beat) {
    beat(at, move |sh: &mut Shell| {
        let Some((x, y)) = to(sh) else {
            log::warn("film: no target for the pointer");
            return;
        };
        log::spawn("film pointer", move || {
            let mut p = POINT::default();
            unsafe {
                let _ = GetCursorPos(&mut p);
            }
            let (x0, y0) = (p.x as f64, p.y as f64);
            let t0 = Instant::now();
            loop {
                let t = (t0.elapsed().as_secs_f64() * 1000.0 / ms.max(1) as f64).min(1.0);
                let e = if t < 0.5 { 4.0 * t * t * t } else { 1.0 - (-2.0 * t + 2.0).powi(3) / 2.0 };
                let (px, py) = (x0 + (x as f64 - x0) * e, y0 + (y as f64 - y0) * e);
                unsafe {
                    let _ = SetCursorPos(px.round() as i32, py.round() as i32);
                }
                if t >= 1.0 {
                    break;
                }
                std::thread::sleep(Duration::from_millis(6));
            }
            if press {
                // A landing, then a press of a person's length.
                std::thread::sleep(Duration::from_millis(320));
                let mouse = |flags| INPUT {
                    r#type: INPUT_MOUSE,
                    Anonymous: INPUT_0 { mi: MOUSEINPUT { dx: 0, dy: 0, mouseData: 0, dwFlags: flags, time: 0, dwExtraInfo: 0 } },
                };
                send(&[mouse(MOUSEEVENTF_LEFTDOWN)]);
                std::thread::sleep(Duration::from_millis(130));
                send(&[mouse(MOUSEEVENTF_LEFTUP)]);
            }
        });
    })
}

/// Keys pressed together, as real input (the first held while the rest go
/// down), then let go in reverse.
fn chord(at: u64, vks: &'static [VIRTUAL_KEY]) -> (u64, Beat) {
    beat(at, move |_sh: &mut Shell| {
        let mut inputs: Vec<INPUT> = vks.iter().map(|&vk| key_event(vk, false)).collect();
        inputs.extend(vks.iter().rev().map(|&vk| key_event(vk, true)));
        send(&inputs);
    })
}

/// `text` typed as real keys, a character every `every` ms.
fn typed(at: u64, every: u64, text: &str) -> Vec<(u64, Beat)> {
    text.chars()
        .enumerate()
        .map(|(i, c)| {
            let s = c.to_string();
            beat(at + i as u64 * every, move |_sh: &mut Shell| type_text(&s))
        })
        .collect()
}

/// A point `dx` in from the left of `r` (DIPs on the Settings window),
/// half way down, on the screen. A hand presses a button by its edge, so
/// the pointer leaves the label readable.
fn settings_point(sw: &SettingsWindow, r: Rect, dx: f32) -> (i32, i32) {
    let s = sw.scale();
    let mut pt = POINT { x: ((r.x + dx.min(r.w / 2.0)) * s) as i32, y: ((r.y + r.h / 2.0) * s) as i32 };
    unsafe {
        let _ = ClientToScreen(sw.hwnd, &mut pt);
    }
    (pt.x, pt.y)
}

/// The Taskbar page's style row: its index and the Lens chip's index.
fn style_row(sw: &SettingsWindow) -> Option<(usize, usize)> {
    let i = sw.layout.rows.iter().position(|r| r.setting.section == "taskbar" && r.setting.key == "style")?;
    let k = match sw.layout.rows[i].setting.control {
        Control::Choice(opts) => opts.iter().position(|o| o.0 == "lens")?,
        _ => return None,
    };
    Some((i, k))
}

fn lens_chip(sh: &mut Shell) -> Option<(i32, i32)> {
    let sw = sh.settings.first()?;
    let (i, k) = style_row(sw)?;
    Some(settings_point(sw, sw.place(*sw.layout.rows[i].chips.get(k)?), 13.0))
}

/// Where a hand presses the theme called `name`: low on its card, left of
/// centre, clear of the little preview's switch. With `None`, the empty
/// slot after the last card.
fn theme_tile_point(sh: &mut Shell, name: Option<&str>) -> Option<(i32, i32)> {
    let sw = sh.settings.first()?;
    if sw.themes_card.h <= 0.0 {
        return None;
    }
    let tiles = super::settings::theme_tiles(sw.themes_card, sw.themes.len());
    let r = match name {
        // Tile 0 is the look now; the themes follow.
        Some(n) => *tiles.get(1 + sw.themes.iter().position(|t| t.entry.file.name == n)?)?,
        None => {
            let last = *tiles.last()?;
            let gap = tiles.get(1).map(|t| t.x - tiles[0].right()).unwrap_or(16.0);
            Rect::new(last.right() + gap, last.y, last.w, last.h)
        }
    };
    let r = sw.place(r);
    let s = sw.scale();
    let mut pt = POINT { x: ((r.x + r.w * 0.3) * s) as i32, y: ((r.y + r.h * 0.82) * s) as i32 };
    unsafe {
        let _ = ClientToScreen(sw.hwnd, &mut pt);
    }
    Some((pt.x, pt.y))
}

/// The Settings window low on the screen, its bottom just above the
/// taskbar.
fn settings_low(sh: &Shell) {
    use windows::Win32::Graphics::Gdi::{GetMonitorInfoW, MonitorFromWindow, MONITORINFO, MONITOR_DEFAULTTONEAREST};
    let Some(sw) = sh.settings.first() else { return };
    let mut r = RECT::default();
    let mut mi = MONITORINFO { cbSize: std::mem::size_of::<MONITORINFO>() as u32, ..Default::default() };
    unsafe {
        if GetWindowRect(sw.hwnd, &mut r).is_err()
            || !GetMonitorInfoW(MonitorFromWindow(sw.hwnd, MONITOR_DEFAULTTONEAREST), &mut mi).as_bool()
        {
            return;
        }
        let top = (mi.rcWork.bottom - 12 - (r.bottom - r.top)).max(mi.rcWork.top);
        let _ = SetWindowPos(sw.hwnd, None, r.left, top, 0, 0, SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE);
    }
}

/// The pointer where a hand would rest it on the Settings window: `dx`,
/// `dy` from its middle.
fn pointer_on_settings(sh: &Shell, dx: i32, dy: i32) {
    let Some(sw) = sh.settings.first() else { return };
    let mut r = RECT::default();
    unsafe {
        let _ = GetWindowRect(sw.hwnd, &mut r);
        let _ = SetCursorPos((r.left + r.right) / 2 + dx, (r.top + r.bottom) / 2 + dy);
    }
}

fn film(v: &mut Vec<Clip>) {
    // 0. The desktop at rest, as the film opens on it: the islands
    // taskbar, the widgets the other takes show, nothing open.
    v.push(Clip {
        name: "film-desktop",
        area: |m| m,
        setup: |sh| {
            film_desktop(sh, TaskbarStyle::Islands, false);
            pointer_corner();
        },
        beats: Vec::new(),
        length: 3000,
        film: true,
    });

    // They are recorded in the tall film's story order, so the clock and the
    // taskbar's style run on from one take to the next.
    // 1. The pointer presses Start on the islands taskbar, and "settings"
    // is typed into its search.
    let mut beats = vec![glide(700, 900, true, |sh| taskbar_point(sh, |l| Some(l.launcher)))];
    beats.extend(typed(2700, 70, "settings"));
    beats.push(beat(6000, |sh| {
        sh.hide_start();
    }));
    v.push(Clip {
        name: "film-start",
        area: |m| m,
        setup: |sh| {
            film_desktop(sh, TaskbarStyle::Islands, false);
            pointer_resting();
        },
        beats,
        length: 6600,
        film: true,
    });

    // 2. The pointer opens quick settings from the taskbar and turns Focus
    // on; it is put back off once the take is over.
    v.push(Clip {
        name: "film-quick",
        area: |m| m,
        setup: |sh| {
            film_desktop(sh, TaskbarStyle::Islands, false);
            pointer_resting();
        },
        beats: vec![
            glide(700, 900, true, |sh| taskbar_point(sh, |l| l.status)),
            glide(2700, 800, true, |sh| sh.quick_tile_point(TileKind::Focus)),
            beat(6000, |sh| {
                sh.close_flyout();
                sh.quick_tile(TileKind::Focus);
            }),
        ],
        length: 6600,
        film: true,
    });

    // 3. Win+W, as real keys: the widgets panel.
    v.push(Clip {
        name: "film-widgets",
        area: |m| m,
        setup: |sh| {
            film_desktop(sh, TaskbarStyle::Islands, false);
            pointer_corner();
        },
        beats: vec![chord(800, &[VK_LWIN, VK_W]), beat(4600, |sh| sh.close_widget_panel())],
        length: 5200,
        film: true,
    });

    // 4. The pointer picks the Lens style in Settings, and the taskbar
    // below changes from islands to the lens.
    v.push(Clip {
        name: "film-lens",
        area: |m| m,
        setup: |sh| {
            film_desktop(sh, TaskbarStyle::Islands, false);
            sh.open_settings(Some(PageId::Taskbar));
            settings_low(sh);
            if let Some(sw) = sh.settings.first_mut() {
                if let Some((i, _)) = style_row(sw) {
                    // The style row near the bottom of the page, so the
                    // film can frame it and the taskbar under it together.
                    let r = sw.place(sw.layout.rows[i].rect);
                    let view = sw.frame.content;
                    sw.scroll += r.y - view.y - view.h * 0.78;
                    sw.clamp_scroll();
                    super::shell::invalidate(sw.hwnd);
                }
            }
            pointer_on_settings(sh, 330, 120);
        },
        beats: vec![glide(900, 950, true, lens_chip)],
        length: 6500,
        film: true,
    });

    // 5. Alt+Space, a timer typed in the palette, Enter: it lands in the
    // island. (Typing starts at once: the empty palette lists the open
    // windows, and on the recording machine that is its agent's console.)
    let mut beats = vec![chord(800, &[VK_LMENU, VK_SPACE])];
    beats.extend(typed(1050, 120, "timer 10m tea"));
    beats.push(chord(2950, &[VK_RETURN]));
    v.push(Clip {
        name: "film-timer",
        area: |m| m,
        setup: |sh| {
            film_desktop(sh, TaskbarStyle::Lens, false);
            pointer_corner();
        },
        beats,
        length: 7600,
        film: true,
    });

    // 6. Settings › Personalization: the pointer presses the Paper theme,
    // and everything restyles at once (the tea timer still counting in
    // the island). It starts in the empty slot beside the last theme, so
    // no other card looks chosen on the way.
    v.push(Clip {
        name: "film-theme",
        area: |m| m,
        setup: |sh| {
            film_desktop(sh, TaskbarStyle::Lens, true);
            sh.open_settings(Some(PageId::Personalization));
            if let Some((x, y)) = theme_tile_point(sh, None) {
                unsafe {
                    let _ = SetCursorPos(x, y);
                }
            }
        },
        beats: vec![glide(900, 900, true, |sh| theme_tile_point(sh, Some("Paper")))],
        length: 5000,
        film: true,
    });
}

/// The middle of a part of the taskbar, on the screen.
fn taskbar_point(sh: &Shell, part: fn(&wex_core::taskbar::Layout) -> Option<Rect>) -> Option<(i32, i32)> {
    let r = part(sh.taskbar.last_layout.as_ref()?)?;
    Some(super::a11y::center_of(sh.taskbar.to_screen(r)))
}

/// The pointer at rest a little right of and above the screen's middle,
/// where a hand leaves it.
fn pointer_resting() {
    let m = monitor();
    unsafe {
        let _ = SetCursorPos(m.left + m.width() * 3 / 5, m.top + m.height() * 3 / 5);
    }
}

/// The pointer in the screen's corner, clear of everything.
fn pointer_corner() {
    let m = monitor();
    unsafe {
        let _ = SetCursorPos(m.left + 1, m.top + 1);
    }
}
