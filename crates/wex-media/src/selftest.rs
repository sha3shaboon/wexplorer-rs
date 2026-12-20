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
        // The file marks no subtitle track as the default: pick it as the menu would.
        a(|a| {
            if let Some(p) = &a.pv.player {
                let first = p.info.of(crate::ff::StreamKind::Subtitle).first().map(|s| s.index);
                if p.sub_stream().is_none() {
                    p.select_sub(first);
                }
                // From the start, so the first cue (1 s to 4 s) is read again.
                p.seek(0.5, true);
            }
        });
        let cue = wait(7000, |a| a.pv.player.as_ref().is_some_and(|p| !p.subs_at(p.clock()).is_empty()));
        let shown = a(|a| a.pv.player.as_ref().map(|p| (p.sub_stream(), p.clock(), p.subs_kept())));
        run.check("embedded subtitles", cue, format!("{shown:?}"));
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
            let _ = std::fs::copy(std::env::temp_dir().join("wex-media-peek.log"), dir.join("wex-media-peek.log"));
            if exited.is_none() {
                let _ = child.kill();
            }
        }
        None => run.check("Quick Look opens", false, "couldn't start it"),
    }

    // ---- Online ----
    online(&mut run, hwnd, dir, &samples);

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
    // (Opening counts frames from zero again.)
    let pictures = wait(8000, |a| clock(a) > 1.6 && a.pv.frames > 10 && a.pv.bmp.is_some());
    run.check("dark video shows pictures", pictures, format!("{} frames, clock {:.2}", a(|a| a.pv.frames), a(|a| clock(a))));
    a(|a| a.pv.controls_until = crate::app::now() + 5.0);
    shot(&mut run, hwnd, dir, "video-dark");
    a(|a| a.stop());
    if a(|a| !a.online.yt.is_empty()) {
        a(|a| a.nav(LibView::YouTube));
        shot(&mut run, hwnd, dir, "youtube-search-dark");
        a(|a| a.nav(LibView::Accounts));
        shot(&mut run, hwnd, dir, "accounts-dark");
    }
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

/// The online pages, without the internet: the accounts file, the sign-in
/// answer on the loopback port, and YouTube through a stand-in yt-dlp that
/// serves the samples (search, separate picture and sound, subtitles,
/// quality, downloads).
fn online(run: &mut Run, hwnd: HWND, dir: &Path, samples: &Path) {
    use std::io::{Read, Write};
    use wex_core::media::oauth::Accounts;
    use wex_core::media::yt::JobState;

    // The accounts file is encrypted for this Windows user.
    let file = dir.join("accounts-test.dat");
    let acc = Accounts { spotify_client_id: "wexplorer-test-client".into(), ..Default::default() };
    crate::net::save_accounts(&file, &acc);
    let raw = std::fs::read(&file).unwrap_or_default();
    let plain = String::from_utf8_lossy(&raw).contains("wexplorer-test-client");
    let back = crate::net::load_accounts(&file);
    run.check("accounts kept encrypted", !raw.is_empty() && !plain && back == acc, format!("{} bytes", raw.len()));
    let _ = std::fs::remove_file(&file);

    // Signing in: the browser's answer is caught on a loopback port (a
    // favicon request first, as browsers do, is not taken for it).
    match std::net::TcpListener::bind(("127.0.0.1", 0)) {
        Ok(listener) => {
            let port = listener.local_addr().map(|a| a.port()).unwrap_or(0);
            let browser = std::thread::spawn(move || {
                let mut answers = Vec::new();
                for req in
                    ["GET /favicon.ico HTTP/1.1\r\nHost: x\r\n\r\n", "GET /callback?code=abc123&state=S1 HTTP/1.1\r\nHost: x\r\n\r\n"]
                {
                    std::thread::sleep(Duration::from_millis(150));
                    if let Ok(mut s) = std::net::TcpStream::connect(("127.0.0.1", port)) {
                        let _ = s.write_all(req.as_bytes());
                        let mut page = String::new();
                        let _ = s.read_to_string(&mut page);
                        answers.push(page);
                    }
                }
                answers
            });
            let code = crate::net::wait_for_code(&listener, "S1", Instant::now() + Duration::from_secs(10));
            let pages = browser.join().unwrap_or_default();
            let shown = pages.last().is_some_and(|p| p.contains("Signed in"));
            run.check("sign-in answer caught", code.as_deref() == Ok("abc123") && shown, format!("{code:?}, {} pages", pages.len()));
        }
        Err(e) => run.check("sign-in answer caught", false, e.to_string()),
    }

    // A stand-in yt-dlp: this program, copied as yt-dlp.exe.
    let tools = dir.join("fake-tools");
    let _ = std::fs::create_dir_all(&tools);
    let fake = tools.join("yt-dlp.exe");
    let copied = std::env::current_exe().and_then(|me| std::fs::copy(me, &fake)).is_ok();
    std::env::set_var("WEX_FAKE_SAMPLES", samples);
    std::env::set_var("WEX_YTDLP", &fake);
    a(|a| {
        a.online.ytdlp = crate::ytdlp::find();
        a.online.ytdlp_version.clear();
        a.nav(LibView::YouTube);
    });
    let found = a(|a| a.online.ytdlp.clone());
    run.check("yt-dlp found", copied && found.as_deref() == Some(fake.as_path()), format!("{found:?}"));
    if found.is_none() {
        return;
    }
    shot(run, hwnd, dir, "youtube-light");

    // Search.
    a(|a| {
        a.search.edit.set_text("test pattern");
        a.online_submit();
    });
    let searched = wait(20000, |a| a.online.yt.first().is_some_and(|p| !p.loading && p.rows.len() >= 3));
    let (rows, err) = a(|a| a.online.yt.first().map(|p| (p.rows.len(), p.error.clone())).unwrap_or_default());
    run.check("YouTube search", searched, format!("{rows} results {err:?}"));
    shot(run, hwnd, dir, "youtube-search-light");
    a11y(run, "youtube");

    // Playing: the picture and the sound come as separate streams.
    a(|a| a.activate(Hit::On(crate::online::On::Item(0))));
    let playing = wait(25000, |a| a.mode == Mode::Player && a.online.current.is_some() && clock(a) > 1.5 && a.pv.frames > 15);
    let (apart, video, frames, t) = a(|a| {
        let p = a.pv.player.as_ref();
        let apart = p.is_some_and(|p| p.audio_stream().is_some_and(|i| i >= crate::ff::EXTRA));
        (apart, p.is_some_and(|p| p.has_video()), a.pv.frames, clock(a))
    });
    run.check(
        "YouTube plays (picture and sound apart)",
        playing && apart && video,
        format!("{frames} frames, clock {t:.1} s, separate sound {apart}"),
    );
    let subs = a(|a| a.pv.ext_subs.len());
    run.check("YouTube subtitles", subs >= 1, format!("{subs} tracks"));
    a(|a| a.pv.controls_until = crate::app::now() + 5.0);
    shot(run, hwnd, dir, "youtube-player-light");
    a11y(run, "youtube player");

    // Sound only, from where it was.
    let before = a(|a| clock(a));
    a(|a| a.set_quality(0));
    let audio_only = wait(20000, |a| {
        a.online.current.as_ref().is_some_and(|c| c.1 == 0) && a.pv.player.as_ref().is_some_and(|p| !p.has_video()) && clock(a) > 0.0
    });
    let after = a(|a| clock(a));
    run.check("YouTube sound only", audio_only && after + 0.5 >= before, format!("{before:.1} s -> {after:.1} s"));
    a(|a| {
        a.stop();
        a.online.current = None;
        a.online.playing = None;
        a.nav(LibView::Downloads);
    });

    // Downloads: a video, then the sound only.
    for (audio, name) in [(false, "download a video"), (true, "download the sound")] {
        a(|a| a.add_download("https://www.youtube.com/watch?v=aaaaaaaaaaa", "Test pattern", audio));
        let done = wait(30000, |a| a.online.jobs.last().is_some_and(|j| !j.active()) && a.online.running_count() == 0);
        let state = a(|a| a.online.jobs.last().map(|j| j.state.clone()));
        let ok = match &state {
            Some(JobState::Done(p)) => !p.is_empty() && Path::new(p).exists(),
            _ => false,
        };
        run.check(name, done && ok, format!("{state:?}"));
    }
    shot(run, hwnd, dir, "downloads-light");
    a11y(run, "downloads");

    // The accounts page shows yt-dlp's version.
    a(|a| a.nav(LibView::Accounts));
    let version = wait(10000, |a| !a.online.ytdlp_version.is_empty());
    run.check("yt-dlp version shown", version, a(|a| a.online.ytdlp_version.clone()));
    shot(run, hwnd, dir, "accounts-light");
    a11y(run, "accounts");
    a(|a| a.nav(LibView::Spotify));
    shot(run, hwnd, dir, "spotify-light");
}

/// `--soak MINUTES`: goes round the library's pages, and with samples plays
/// a song, shows a photo and plays the video, until the time is up, for
/// the shell's soak test to watch for leaks.
pub fn soak(minutes: f64, samples: Option<&Path>) {
    let end = Instant::now() + Duration::from_secs_f64(minutes * 60.0);
    crate::log(&format!("soak: {minutes} minutes, samples {samples:?}"));
    let file = |n: &str| samples.map(|s| s.join(n)).filter(|p| p.exists());
    let (photo, video) = (file("photo.jpg"), file("video.mp4"));
    let mut rounds = 0u32;
    while Instant::now() < end {
        a(|a| a.show_library());
        for v in [LibView::Songs, LibView::Albums, LibView::Artists, LibView::Recent, LibView::Downloads, LibView::Accounts] {
            a(|a| a.nav(v));
            pump(700);
        }
        a(|a| {
            a.nav(LibView::Songs);
            let list = a.list();
            if !list.is_empty() {
                a.play_tracks(&list, 0, false);
            }
        });
        pump(2500);
        a(|a| a.stop());
        if let Some(p) = &photo {
            a(|a| a.open(std::slice::from_ref(p)));
            pump(1500);
        }
        if let Some(v) = &video {
            a(|a| a.open(std::slice::from_ref(v)));
            pump(3000);
            a(|a| a.stop());
        }
        rounds += 1;
    }
    a(|a| a.show_library());
    pump(300);
    crate::log(&format!("soak: done after {rounds} rounds"));
}
