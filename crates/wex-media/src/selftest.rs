//! `--selftest DIR [--samples DIR]`: open the window and drive photos, the
//! editor, video, subtitles, speed, the mini player, the music library and
//! Quick Look through the same code the mouse and keyboard use; take
//! screenshots in light and dark, and write `report.json`. The exit code is
//! 0 only if every check passed.
//!
//! The samples (made by CI with FFmpeg): `photo.jpg`, `photo.png`,
//! `video.mp4` with `video.srt` beside it, `tracks.mkv` (two audio tracks
//! and a subtitle track), `notes.txt`, and `music\` with tagged songs.

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use windows::core::PCWSTR;
use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::UI::Input::KeyboardAndMouse::{VK_ESCAPE, VK_RIGHT};
use windows::Win32::UI::WindowsAndMessaging::*;

use wex_core::media::edit::Aspect;

use crate::app::{with, App, Hit, LibView, Mode, Tool};

struct Check {
    name: String,
    ok: bool,
    detail: String,
}

struct Run {
    checks: Vec<Check>,
    shots: Vec<String>,
}

impl Run {
    fn check(&mut self, name: &str, ok: bool, detail: impl Into<String>) {
        let detail = detail.into();
        crate::log(&format!("check {name}: {} {detail}", if ok { "OK" } else { "FAILED" }));
        self.checks.push(Check { name: name.into(), ok, detail });
    }
}

/// Run the message loop (and the app's ticks) for `ms`.
fn pump(ms: u64) {
    let end = Instant::now() + Duration::from_millis(ms);
    loop {
        unsafe {
            let mut msg = MSG::default();
            while PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE).as_bool() {
                let _ = TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
        }
        let wait = with(|a| a.tick()).unwrap_or(10);
        let left = end.saturating_duration_since(Instant::now());
        if left.is_zero() {
            break;
        }
        std::thread::sleep(Duration::from_millis(wait.min(5) as u64).min(left));
    }
}

/// Pump until `f` holds (or `ms` pass).
fn wait(ms: u64, f: impl Fn(&mut App) -> bool) -> bool {
    let end = Instant::now() + Duration::from_millis(ms);
    loop {
        if with(|a| f(a)).unwrap_or(false) {
            return true;
        }
        if Instant::now() >= end {
            return false;
        }
        pump(20);
    }
}

fn a<R>(f: impl FnOnce(&mut App) -> R) -> R {
    with(f).expect("the app is there")
}

fn json_str(s: &str) -> String {
    let mut o = String::from("\"");
    for c in s.chars() {
        match c {
            '"' => o.push_str("\\\""),
            '\\' => o.push_str("\\\\"),
            '\n' => o.push_str("\\n"),
            c if (c as u32) < 0x20 => o.push_str(&format!("\\u{:04x}", c as u32)),
            c => o.push(c),
        }
    }
    o.push('"');
    o
}

fn shot_of(run: &mut Run, hwnd: HWND, dir: &Path, name: &str) {
    let file = format!("{name}.png");
    let path = dir.join(&file);
    let r = wex_win::window::window_rect(hwnd);
    let gfx = a(|a| a.gfx.clone());
    match wex_win::capture::capture_png(&gfx, r, &path.to_string_lossy()) {
        Ok(()) => run.shots.push(file),
        Err(e) => crate::log(&format!("screenshot {name} failed: {e}")),
    }
}

fn shot(run: &mut Run, hwnd: HWND, dir: &Path, name: &str) {
    a(|a| a.invalidate());
    pump(350);
    shot_of(run, hwnd, dir, name);
}

fn clock(a: &App) -> f64 {
    a.pv.player.as_ref().map(|p| p.clock()).unwrap_or(-1.0)
}

fn a11y(run: &mut Run, name: &str) {
    let t = a(|a| crate::access::build(a));
    let problems = t.problems();
    run.check(&format!("accessible: {name}"), problems.is_empty() && t.nodes.len() > 3, format!("{} nodes {problems:?}", t.nodes.len()));
}

fn spawn_peek(path: &Path, owner: HWND) -> Option<std::process::Child> {
    let me = std::env::current_exe().ok()?;
    std::process::Command::new(me).arg("--peek").arg(path).arg("--owner").arg((owner.0 as isize).to_string()).spawn().ok()
}

fn peek_window() -> Option<HWND> {
    let c = wex_win::util::wide(crate::app::PEEK_CLASS);
    unsafe { FindWindowW(PCWSTR(c.as_ptr()), PCWSTR::null()).ok().filter(|h| !h.is_invalid()) }
}

pub fn run(hwnd: HWND, dir: &Path, samples: Option<&Path>) -> bool {
    let mut run = Run { checks: Vec::new(), shots: Vec::new() };
    let started = Instant::now();
    unsafe {
        let _ = SetForegroundWindow(hwnd);
    }
    pump(300);
    let (w, h) = a(|a| a.size());
    run.check("window", w > 0.0 && h > 0.0, format!("{w}x{h}"));
    let ffmpeg = crate::ff::version_string();
    run.check("FFmpeg loads", ffmpeg.is_some(), ffmpeg.clone().unwrap_or_else(|| crate::ff::load_error().unwrap_or_default()));

    let samples: PathBuf = samples.map(Path::to_path_buf).unwrap_or_else(|| dir.join("samples"));
    let have = |n: &str| samples.join(n).exists();
    run.check("samples", have("photo.jpg") && have("video.mp4") && have("music"), samples.display().to_string());

    // ---- The library ----
    let music = samples.join("music");
    let expected = std::fs::read_dir(&music)
        .map(|rd| rd.flatten().filter(|e| wex_core::media::kind(&e.path()) == wex_core::media::Kind::Audio).count())
        .unwrap_or(0);
    a(|a| {
        a.lib_dir = music.clone();
        a.show_library();
        a.rescan();
    });
    let scanned = wait(30000, |a| a.scanning.is_none() && a.lib.tracks.len() >= expected && expected > 0);
    let (songs, albums, artists) = a(|a| (a.lib.tracks.len(), a.albums.len(), a.artists.len()));
    run.check("library scan", scanned && songs == expected, format!("{songs} songs of {expected}, {albums} albums, {artists} artists"));
    let tagged = a(|a| a.lib.tracks.iter().filter(|t| !t.artist.is_empty() && !t.album.is_empty() && t.duration > 0.5).count());
    run.check("tags read", tagged == songs && songs > 0, format!("{tagged} of {songs} with artist, album and length"));
    a(|a| a.activate(Hit::Nav(0)));
    wait(3000, |a| a.art.values().any(|v| v.is_some()));
    shot(&mut run, hwnd, dir, "library-songs-light");
    a11y(&mut run, "songs");
    a(|a| a.activate(Hit::Nav(1)));
    wait(3000, |a| a.art.values().filter(|v| v.is_some()).count() >= 1);
    shot(&mut run, hwnd, dir, "library-albums-light");
    let art = a(|a| a.art.values().filter(|v| v.is_some()).count());
    run.check("album art", art >= 1, format!("{art} covers"));
    if albums > 0 {
        a(|a| a.activate(Hit::Card(0)));
        pump(200);
        let detail = a(|a| a.detail.is_some() && !a.list().is_empty());
        run.check("album opens", detail, format!("{} songs", a(|a| a.list().len())));
        shot(&mut run, hwnd, dir, "library-album-light");
        a(|a| a.activate(Hit::Back));
    }
    // Search.
    let query = a(|a| a.lib.tracks.first().map(|t| t.artist.clone()).unwrap_or_default());
    a(|a| {
        a.search.edit.set_text(&query);
        a.refilter();
    });
    let found = a(|a| a.found.as_ref().map(|f| f.len()).unwrap_or(0));
    run.check("search", found > 0, format!("\"{query}\": {found}"));
    shot(&mut run, hwnd, dir, "library-search-light");
    a(|a| {
        a.search.edit.set_text("");
        a.refilter();
    });
    // Play an album: the queue, the media card's title, the next song.
    a(|a| a.activate(Hit::Nav(0)));
    a(|a| {
        let list = a.list();
        a.play_tracks(&list, 0, false);
    });
    let playing = wait(8000, |a| clock(a) > 0.5);
    let (title, smtc) = a(|a| (a.pv.title.clone(), a.smtc.as_ref().map(|s| s.title())));
    run.check("song plays", playing, format!("{title} at {:.2}s", a(|a| clock(a))));
    run.check("media card", smtc.as_deref().is_none_or(|s| s == title), format!("{smtc:?}"));
    a(|a| a.activate(Hit::Tool(Tool::NowPlaying)));
    pump(300);
    run.check("now playing opens", a(|a| a.mode == Mode::Player), format!("{:?}", a(|a| a.mode)));
    shot(&mut run, hwnd, dir, "now-playing-light");
    a11y(&mut run, "now playing");
    a(|a| a.activate(Hit::Tool(Tool::NextTrack)));
    pump(500);
    let pos = a(|a| a.queue.position());
    run.check("next song", songs < 2 || pos == 1, format!("position {pos}"));
    a(|a| a.activate(Hit::Tool(Tool::Shuffle)));
    run.check("shuffle", a(|a| a.queue.shuffled()), "");
    a(|a| a.activate(Hit::Tool(Tool::Shuffle)));
    a(|a| a.activate(Hit::Tool(Tool::Mini)));
    pump(400);
    run.check("mini player", a(|a| a.mini.is_some()), "");
    shot(&mut run, hwnd, dir, "mini-music-light");
    a(|a| a.activate(Hit::Tool(Tool::Mini)));
    pump(300);
    run.check("back from mini", a(|a| a.mini.is_none()), "");
    a(|a| a.activate(Hit::Tool(Tool::Library)));
    a(|a| a.activate(Hit::Nav(6)));
    shot(&mut run, hwnd, dir, "library-queue-light");
    a(|a| a.stop());

    // ---- Photos ----
    let photo = samples.join("photo.jpg");
    a(|a| a.open(std::slice::from_ref(&photo)));
    let loaded = wait(8000, |a| a.photo.as_ref().is_some_and(|p| p.bmp.is_some()));
    let dims = a(|a| a.photo.as_ref().and_then(|p| p.photo.as_ref().map(|ph| (ph.w, ph.h))));
    run.check("photo opens", loaded && a(|a| a.mode == Mode::Photo), format!("{dims:?}"));
    let n = a(|a| a.photo.as_ref().map(|p| p.siblings.len()).unwrap_or(0));
    run.check("photo siblings", n >= 2, format!("{n} photos in the folder"));
    shot(&mut run, hwnd, dir, "photo-light");
    a11y(&mut run, "photo");
    let fit = a(|a| a.photo.as_ref().map(|p| p.view.fit).unwrap_or(false));
    a(|a| a.activate(Hit::Tool(Tool::ZoomIn)));
    a(|a| a.activate(Hit::Tool(Tool::ZoomIn)));
    let zoomed = a(|a| a.photo.as_ref().map(|p| !p.view.fit).unwrap_or(false));
    run.check("zoom", fit && zoomed, format!("{:?}", a(|a| a.photo.as_ref().map(|p| p.view.zoom))));
    shot(&mut run, hwnd, dir, "photo-zoomed-light");
    a(|a| a.activate(Hit::Tool(Tool::Fit)));
    run.check("fit", a(|a| a.photo.as_ref().map(|p| p.view.fit).unwrap_or(false)), "");
    a(|a| a.activate(Hit::Tool(Tool::Info)));
    shot(&mut run, hwnd, dir, "photo-info-light");
    a(|a| a.activate(Hit::Tool(Tool::Info)));
    a(|a| a.activate(Hit::Next));
    let next = wait(5000, |a| a.photo.as_ref().is_some_and(|p| p.at == 1 && p.bmp.is_some()));
    run.check("next photo", n < 2 || next, "");
    a(|a| a.activate(Hit::Prev));
    wait(5000, |a| a.photo.as_ref().is_some_and(|p| p.at == 0 && p.bmp.is_some()));
    // Edit: a square crop, brighter, saved as a copy.
    a(|a| a.activate(Hit::Tool(Tool::Edit)));
    pump(200);
    let editing = a(|a| a.photo.as_ref().is_some_and(|p| p.edit.is_some()));
    run.check("editor opens", editing, "");
    let square = Aspect::ALL.iter().position(|x| *x == Aspect::Square).unwrap_or(2) as u8;
    a(|a| a.activate(Hit::Aspect(square)));
    a(|a| a.activate(Hit::Tool(Tool::RotateRight)));
    shot(&mut run, hwnd, dir, "photo-crop-light");
    a(|a| a.activate(Hit::EditTab(1)));
    a(|a| a.edit_change(|e| e.edits.adjust.brightness = 0.3));
    shot(&mut run, hwnd, dir, "photo-adjust-light");
    a11y(&mut run, "editor");
    let saved = a(|a| a.save_edit(true));
    match &saved {
        Ok(p) => {
            let back = crate::image::load(p, 8192);
            let ok = back.as_ref().is_ok_and(|ph| ph.w == ph.h && ph.w > 0);
            run.check("save a copy", ok, format!("{} {:?}", p.display(), back.map(|ph| (ph.w, ph.h))));
            let _ = std::fs::remove_file(p);
        }
        Err(e) => run.check("save a copy", false, e.clone()),
    }
    a(|a| {
        if let Some(pv) = a.photo.as_mut() {
            pv.edit = None;
        }
    });
    // A PNG through the same path.
    let png = samples.join("photo.png");
    if png.exists() {
        a(|a| a.open(std::slice::from_ref(&png)));
        run.check("png opens", wait(5000, |a| a.photo.as_ref().is_some_and(|p| p.bmp.is_some())), "");
    }

    // ---- Video ----
    let video = samples.join("video.mp4");
    a(|a| a.open(std::slice::from_ref(&video)));
    let plays = wait(10000, |a| clock(a) > 1.0 && a.pv.frames > 15);
    let (frames, has_video, subs) = a(|a| (a.pv.frames, a.pv.player.as_ref().is_some_and(|p| p.has_video()), a.pv.ext_subs.len()));
    run.check("video plays", plays && has_video, format!("{frames} frames, clock {:.2}", a(|a| clock(a))));
    run.check("subtitle file found", subs >= 1, format!("{subs}"));
    let audio = a(|a| a.pv.player.as_ref().map(|p| p.info.of(crate::ff::StreamKind::Audio).len()).unwrap_or(0));
    run.check("video has sound", audio >= 1, format!("{audio} audio tracks"));
    // Wait for a cue (the test's file has one from 1s to 4s).
    wait(3000, |a| clock(a) > 1.5);
    a(|a| a.pv.controls_until = crate::app::now() + 5.0);
    shot(&mut run, hwnd, dir, "video-light");
    a11y(&mut run, "video");
    a(|a| a.activate(Hit::Tool(Tool::Play)));
    pump(300);
    let c0 = a(|a| clock(a));
    pump(600);
    let c1 = a(|a| clock(a));
    run.check("pause", a(|a| a.pv.player.as_ref().is_some_and(|p| p.paused())) && (c1 - c0).abs() < 0.05, format!("{c0:.3} → {c1:.3}"));
    let f0 = a(|a| a.pv.frames);
    a(|a| a.frame_step(true));
    let stepped = wait(2000, |a| a.pv.frames > f0);
    run.check("frame step", stepped, format!("{f0} → {}", a(|a| a.pv.frames)));
    a(|a| {
        if let Some(p) = &a.pv.player {
            p.seek(5.0, true);
        }
    });
    let sought = wait(4000, |a| (clock(a) - 5.0).abs() < 0.25 && a.pv.scrub.is_none());
    run.check("accurate seek", sought, format!("clock {:.3}", a(|a| clock(a))));
    a(|a| a.activate(Hit::Tool(Tool::Play)));
    a(|a| a.set_speed(2.0));
    pump(300);
    let s0 = a(|a| clock(a));
    let t0 = Instant::now();
    pump(1500);
    let rate = (a(|a| clock(a)) - s0) / t0.elapsed().as_secs_f64();
    run.check("2× speed", rate > 1.5 && rate < 2.6, format!("{rate:.2}× measured"));
    a(|a| a.set_speed(1.0));
    a(|a| a.activate(Hit::Tool(Tool::Mini)));
    pump(500);
    run.check("video mini player", a(|a| a.mini.is_some()), "");
    shot(&mut run, hwnd, dir, "mini-video-light");
    a(|a| a.activate(Hit::Tool(Tool::Mini)));
    pump(300);
    // Tracks: two audio tracks and a subtitle track in an MKV.
    let mkv = samples.join("tracks.mkv");
    if mkv.exists() {
        a(|a| a.open(std::slice::from_ref(&mkv)));
        wait(8000, |a| clock(a) > 0.3);
        let (au, su) = a(|a| {
            a.pv.player
                .as_ref()
                .map(|p| (p.info.of(crate::ff::StreamKind::Audio).len(), p.info.of(crate::ff::StreamKind::Subtitle).len()))
                .unwrap_or((0, 0))
        });
        run.check("tracks listed", au >= 2 && su >= 1, format!("{au} audio, {su} subtitles"));
        a(|a| {
            if let Some(p) = &a.pv.player {
                let second = p.info.of(crate::ff::StreamKind::Audio).get(1).map(|s| s.index);
                if let Some(i) = second {
                    p.select_audio(i);
                }
            }
        });
        pump(500);
        let chosen = a(|a| a.pv.player.as_ref().and_then(|p| p.audio_stream()));
        run.check("audio track choice", chosen.is_some(), format!("{chosen:?}"));
        let cue = wait(5000, |a| a.pv.player.as_ref().is_some_and(|p| !p.subs_at(p.clock()).is_empty()));
        run.check("embedded subtitles", cue, "");
        a(|a| a.activate(Hit::Tool(Tool::Subtitles)));
        pump(100);
        run.check("subtitle menu", a(|a| a.menu.as_ref().is_some_and(|m| m.items.len() >= 2)), "");
        shot(&mut run, hwnd, dir, "video-subtitles-menu-light");
        a(|a| a.menu = None);
    }
    a(|a| a.stop());

    // ---- Quick Look ----
    let navs0 = a(|a| a.stats.peek_navs);
    match spawn_peek(&photo, hwnd) {
        Some(mut child) => {
            let mut win = None;
            let end = Instant::now() + Duration::from_secs(10);
            while Instant::now() < end && win.is_none() {
                pump(100);
                win = peek_window();
            }
            run.check("Quick Look opens", win.is_some(), "");
            if let Some(pw) = win {
                pump(1200);
                shot_of(&mut run, pw, dir, "peek-photo-light");
                unsafe {
                    let _ = PostMessageW(Some(pw), WM_KEYDOWN, WPARAM(VK_RIGHT.0 as usize), LPARAM(0));
                }
                let nav = wait(3000, |a| a.stats.peek_navs > navs0);
                run.check("Quick Look arrow keys", nav, "");
                let txt = samples.join("notes.txt");
                if txt.exists() {
                    crate::app::send_paths(pw, crate::app::COPY_PEEK, &[txt]);
                    pump(800);
                    shot_of(&mut run, pw, dir, "peek-text-light");
                }
                crate::app::send_paths(pw, crate::app::COPY_PEEK, std::slice::from_ref(&video));
                pump(1500);
                shot_of(&mut run, pw, dir, "peek-video-light");
                unsafe {
                    let _ = PostMessageW(Some(pw), WM_KEYDOWN, WPARAM(VK_ESCAPE.0 as usize), LPARAM(0));
                }
            }
            let end = Instant::now() + Duration::from_secs(5);
            let mut exited = None;
            while Instant::now() < end {
                if let Ok(Some(st)) = child.try_wait() {
                    exited = Some(st);
                    break;
                }
                pump(50);
            }
            run.check("Quick Look closes", exited.is_some_and(|s| s.success()), format!("{exited:?}"));
            if exited.is_none() {
                let _ = child.kill();
            }
        }
        None => run.check("Quick Look opens", false, "couldn't start it"),
    }

    // ---- Dark ----
    let _ = std::fs::write(dir.join("config.toml"), "[theme]\nmode = \"dark\"\n");
    a(|a| a.theme_changed());
    run.check("dark theme", a(|a| a.theme.tokens.dark), "");
    a(|a| {
        a.show_library();
        a.activate(Hit::Nav(1));
    });
    shot(&mut run, hwnd, dir, "library-albums-dark");
    a(|a| a.activate(Hit::Nav(0)));
    shot(&mut run, hwnd, dir, "library-songs-dark");
    a(|a| {
        let list = a.list();
        a.play_tracks(&list, 0, false);
        a.activate(Hit::Tool(Tool::NowPlaying));
    });
    wait(5000, |a| clock(a) > 0.3);
    shot(&mut run, hwnd, dir, "now-playing-dark");
    a(|a| a.stop());
    a(|a| a.open(std::slice::from_ref(&photo)));
    wait(5000, |a| a.photo.as_ref().is_some_and(|p| p.bmp.is_some()));
    shot(&mut run, hwnd, dir, "photo-dark");
    a(|a| a.activate(Hit::Tool(Tool::Edit)));
    shot(&mut run, hwnd, dir, "photo-crop-dark");
    a(|a| {
        if let Some(pv) = a.photo.as_mut() {
            pv.edit = None;
        }
    });
    a(|a| a.open(std::slice::from_ref(&video)));
    wait(8000, |a| clock(a) > 1.6);
    a(|a| a.pv.controls_until = crate::app::now() + 5.0);
    shot(&mut run, hwnd, dir, "video-dark");
    a(|a| a.stop());
    a(|a| a.nav(LibView::Songs));

    // Speed.
    let paint_ms = a(|a| a.stats.last_paint_ms);
    run.check("paints quickly", paint_ms < 60.0, format!("last paint {paint_ms:.1} ms, {} paints", a(|a| a.stats.paints)));

    let passed = run.checks.iter().all(|c| c.ok);
    let checks: Vec<String> = run
        .checks
        .iter()
        .map(|c| format!("    {{\"name\": {}, \"ok\": {}, \"detail\": {}}}", json_str(&c.name), c.ok, json_str(&c.detail)))
        .collect();
    let report = format!(
        "{{\n  \"passed\": {passed},\n  \"ffmpeg\": {},\n  \"seconds\": {:.1},\n  \"checks\": [\n{}\n  ],\n  \"screenshots\": [{}]\n}}\n",
        json_str(&ffmpeg.unwrap_or_default()),
        started.elapsed().as_secs_f64(),
        checks.join(",\n"),
        run.shots.iter().map(|s| json_str(s)).collect::<Vec<_>>().join(", ")
    );
    let _ = std::fs::write(dir.join("report.json"), report);
    passed
}
