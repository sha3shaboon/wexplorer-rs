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
use std::time::Instant;

use wex_core::config::{Follow, TaskbarStyle};
use wex_core::geom::PxRect;
use wex_core::island::Idle;
use wex_core::quick::TileKind;
use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::UI::Input::KeyboardAndMouse::VK_RETURN;
use windows::Win32::UI::WindowsAndMessaging::{PostMessageW, SetCursorPos, WM_CHAR, WM_KEYDOWN};

use super::flyout::Page;
use super::island::Fly;
use super::island_paint::Part;
use super::log;
use super::osd::OsdKind;
use super::selftest::SelfTest;
use super::selftest_tour::{close_all, make_samples, put_taskbar_style, set_look};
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
            base(sh, true, Idle::Pill);
            island_quiet(sh);
        },
        beats,
        length: 19800,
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
            base(sh, true, Idle::Pill);
            island_quiet(sh);
        },
        beats,
        length: 9200,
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
            // Start opens on the left with the islands taskbar.
            let (w, h) = (1100.min(m.width()), 940.min(m.height()));
            PxRect::new(m.left, m.bottom - h, m.left + w, m.bottom)
        },
        setup: |sh| base(sh, true, Idle::Hide),
        beats,
        length: 7200,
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
    });

    // The taskbar's styles, one after another, then the rail growing under
    // the pointer and resting again.
    let styles = [
        (1400, TaskbarStyle::Lens),
        (3400, TaskbarStyle::Shelf),
        (5400, TaskbarStyle::Dock),
        (7400, TaskbarStyle::Bar),
        (9400, TaskbarStyle::Rail),
    ];
    let mut beats: Vec<(u64, Beat)> = styles.into_iter().map(|(at, style)| beat(at, move |sh| put_taskbar_style(sh, style))).collect();
    // Onto the resting rail, then away (put_taskbar_style moves the pointer).
    beats.push(beat(10800, |sh| put_taskbar_style(sh, TaskbarStyle::Rail)));
    beats.push(beat(13000, |sh| {
        let b = sh.taskbar.band;
        unsafe {
            let _ = SetCursorPos((b.left + b.right) / 2, b.top - 300);
        }
    }));
    beats.push(beat(14600, |sh| put_taskbar_style(sh, TaskbarStyle::Islands)));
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
        length: 16200,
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
    });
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
            close_all(sh);
            (clip.setup)(sh);
            // The pointer out of the way (recordings leave it out, but not
            // what it hovers).
            let m = monitor();
            unsafe {
                let _ = SetCursorPos(m.left + 1, m.top + 1);
            }
            cx.phase = Phase::Settle(Instant::now());
        }
        Phase::Settle(t) if t.elapsed().as_millis() < 1800 => cx.phase = Phase::Settle(t),
        Phase::Settle(_) => {
            let out: PathBuf = st.dir.join(format!("clip-{}.mp4", clip.name));
            match record_clip(area, FPS, out) {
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
