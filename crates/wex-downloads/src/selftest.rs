//! `--selftest DIR`: start a web server on 127.0.0.1, then download from
//! it through the window's own code (WinHTTP, the engine, the add bar, the
//! buttons, the native messaging host), check every file byte for byte,
//! take screenshots, and write `report.json`. The exit code is 0 only if
//! every check passed.

use std::io::{Read, Write};
use std::path::Path;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use windows::Win32::Foundation::HWND;
use windows::Win32::UI::WindowsAndMessaging::*;

use wex_core::a11y::{Action, Role};
use wex_core::downloads::{self as dl, Download, Origin, State};

use crate::app::{with, App, Hit, View};
use crate::server::{self, content};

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

fn pump(ms: u64) {
    let end = Instant::now() + Duration::from_millis(ms);
    while Instant::now() < end {
        unsafe {
            let mut msg = MSG::default();
            while PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE).as_bool() {
                let _ = TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
        }
        std::thread::sleep(Duration::from_millis(5));
    }
}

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

fn get(id: u64) -> Option<Download> {
    a(|a| a.engine.get(id))
}

fn json_str(s: &str) -> String {
    serde_json::to_string(s).unwrap_or_else(|_| "\"\"".into())
}

fn shot(run: &mut Run, hwnd: HWND, dir: &Path, name: &str) {
    a(|a| a.invalidate());
    pump(400);
    let file = format!("{name}.png");
    let r = wex_win::window::window_rect(hwnd);
    let gfx = a(|a| a.gfx.clone());
    match wex_win::capture::capture_png(&gfx, r, &dir.join(&file).to_string_lossy()) {
        Ok(()) => run.shots.push(file),
        Err(e) => crate::log(&format!("screenshot {name} failed: {e}")),
    }
}

/// Add a link as if pasted into the add bar and Download pressed.
fn paste(url: &str) -> Option<u64> {
    a(|a| {
        a.go(View::List);
        a.field.edit.set_text(url);
        a.activate(Hit::Add);
        a.engine.snapshot().iter().rev().find(|d| d.url == url).map(|d| d.id)
    })
}

/// Until a download stops running or waiting.
fn settle(id: u64, ms: u64) -> Option<Download> {
    wait(ms, |a| a.engine.get(id).is_some_and(|d| !d.state.pending()) && a.engine.idle());
    get(id)
}

fn same_file(d: &Option<Download>, want: &[u8]) -> (bool, String) {
    let Some(d) = d else { return (false, "no download".into()) };
    if d.state != State::Done {
        return (false, format!("{:?}: {}", d.state, d.error));
    }
    let path = crate::engine::final_path(d);
    match std::fs::read(&path) {
        Ok(b) if b == want => (true, format!("{} ({} bytes)", d.name, b.len())),
        Ok(b) => (false, format!("{}: {} bytes, differs from the server's {}", d.name, b.len(), want.len())),
        Err(e) => (false, format!("{}: {e}", path.display())),
    }
}

/// Talk to `wex-downloads --native-messaging` as a browser would.
fn host_round_trip(messages: &[&str]) -> Result<Vec<dl::Reply>, String> {
    let me = std::env::current_exe().map_err(|e| e.to_string())?;
    let mut cmd = Command::new(me);
    // The host reads the settings this window writes.
    if let Some(p) = a(|a| a.cfg_path.clone()) {
        cmd.env(crate::CONFIG_ENV, p);
    }
    let mut child = cmd
        .arg("chrome-extension://selftest/")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|e| e.to_string())?;
    let mut stdin = child.stdin.take().ok_or("no stdin")?;
    for m in messages {
        stdin.write_all(&dl::frame(m)).map_err(|e| e.to_string())?;
    }
    drop(stdin);
    let mut out = Vec::new();
    let mut stdout = child.stdout.take().ok_or("no stdout")?;
    // The host hands downloads to this window: keep its messages flowing
    // while it answers.
    let reader = std::thread::spawn(move || {
        let _ = stdout.read_to_end(&mut out);
        out
    });
    let t = Instant::now();
    while !reader.is_finished() && t.elapsed() < Duration::from_secs(20) {
        pump(20);
    }
    let _ = child.kill();
    let out = reader.join().map_err(|_| "reader failed")?;
    let mut replies = Vec::new();
    let mut rest = &out[..];
    while let Ok(Some((json, used))) = dl::unframe(rest) {
        replies.push(serde_json::from_str(&json).map_err(|e| e.to_string())?);
        rest = &rest[used..];
    }
    Ok(replies)
}

pub fn run(hwnd: HWND, dir: &Path) -> bool {
    let mut run = Run { checks: Vec::new(), shots: Vec::new() };
    let started = Instant::now();
    unsafe {
        let _ = SetForegroundWindow(hwnd);
    }
    pump(300);
    let files = dir.join("files");
    let _ = std::fs::create_dir_all(&files);
    run.check(
        "window",
        a(|a| a.frame.w > 0.0 && a.engine.settings().dir == files.to_string_lossy()),
        format!("{:?}, saving to {}", a(|a| (a.frame.w, a.frame.h)), a(|a| a.engine.settings().dir)),
    );
    shot(&mut run, hwnd, dir, "empty");
    let srv = match server::start() {
        Ok(s) => s,
        Err(e) => {
            run.check("test server", false, e.to_string());
            return finish(run, hwnd, dir, started);
        }
    };

    // Several connections on one file.
    let big = paste(&srv.url("/file.bin"));
    run.check("downloads_added_by_paste", big.is_some_and(|id| get(id).is_some_and(|d| d.origin == Origin::Pasted)), format!("{big:?}"));
    // Screenshots while it runs.
    wait(10_000, |a| big.and_then(|id| a.engine.get(id)).is_some_and(|d| d.done_bytes() > 0));
    let second = paste(&srv.url("/slow.bin"));
    pump(600);
    shot(&mut run, hwnd, dir, "downloading");
    let d = big.and_then(|id| settle(id, 60_000));
    let (ok, detail) = same_file(&d, &content(server::BIG, 1));
    run.check(
        "downloads_several_connections",
        ok && srv.stats.peak("/file.bin") >= 2,
        format!("{detail}; {} at once", srv.stats.peak("/file.bin")),
    );

    // Pause and resume, going on from where it stopped: a download of its
    // own, started now, so it cannot finish while the one above settles.
    let _ = second;
    let slow = paste(&srv.url("/pausable.bin"));
    let paused = slow.is_some_and(|id| {
        wait(20_000, |a| a.engine.get(id).is_some_and(|d| d.done_bytes() > 300_000));
        let row = a(|a| a.rows().iter().position(|&i| a.items[i].id == id));
        // The row's own Pause button.
        a(|a| {
            if let Some(r) = row {
                a.activate(Hit::RowButton(r, 0));
            }
        });
        wait(5000, |a| a.engine.get(id).is_some_and(|d| d.state == State::Paused) && a.engine.idle())
    });
    let at = slow.and_then(get).map(|d| d.done_bytes()).unwrap_or(0);
    let part_kept = slow.and_then(get).is_some_and(|d| crate::engine::part_path(&d).exists());
    run.check("downloads_pause", paused && part_kept && at > 0, format!("paused at {at} bytes, part file kept: {part_kept}"));
    let before = srv.stats.ranges("/pausable.bin").len();
    if let Some(id) = slow {
        a(|a| a.engine.resume(id));
    }
    let d = slow.and_then(|id| settle(id, 60_000));
    let (ok, detail) = same_file(&d, &content(3 << 20, 4));
    let later: Vec<u64> = srv.stats.ranges("/pausable.bin").into_iter().skip(before).collect();
    run.check("downloads_resume", ok && later.iter().any(|&r| r > 0), format!("{detail}; asked again from {later:?}"));

    // A name from the headers, a redirect (and a name that clashes).
    let named = paste(&srv.url("/named"));
    let d = named.and_then(|id| settle(id, 20_000));
    run.check(
        "downloads_name_from_server",
        d.as_ref().is_some_and(|d| d.name == "résumé.pdf" && d.state == State::Done),
        format!("{:?}", d.map(|d| (d.name, d.state, d.error))),
    );
    let redirected = paste(&srv.url("/redirect"));
    let d = redirected.and_then(|id| settle(id, 60_000));
    let (ok, detail) = same_file(&d, &content(server::BIG, 1));
    run.check("downloads_redirect_and_unique_name", ok && d.as_ref().is_some_and(|d| d.name == "file (2).bin"), detail);

    // One connection for a server without ranges.
    let flat = paste(&srv.url("/noranges.bin"));
    let d = flat.and_then(|id| settle(id, 20_000));
    let (ok, detail) = same_file(&d, &content(server::SMALL, 2));
    run.check(
        "downloads_without_ranges",
        ok && srv.stats.hits("/noranges.bin") == 1,
        format!("{detail}; {} request(s)", srv.stats.hits("/noranges.bin")),
    );

    // Dropped connections are tried again.
    let flaky = paste(&srv.url("/flaky.bin"));
    let d = flaky.and_then(|id| settle(id, 60_000));
    let (ok, detail) = same_file(&d, &content(3 << 20, 6));
    run.check(
        "downloads_retry_dropped_connection",
        ok && srv.stats.hits("/flaky.bin") >= 3,
        format!("{detail}; {} request(s)", srv.stats.hits("/flaky.bin")),
    );

    // A missing file fails, with the reason.
    let missing = paste(&srv.url("/missing.zip"));
    let d = missing.and_then(|id| settle(id, 20_000));
    run.check(
        "downloads_missing_fails",
        d.as_ref().is_some_and(|d| d.state == State::Failed && d.error.contains("404")),
        format!("{:?}", d.map(|d| (d.state, d.error))),
    );
    shot(&mut run, hwnd, dir, "list");

    // The Mark of the Web.
    let motw = big.and_then(get).map(|d| format!("{}:Zone.Identifier", crate::engine::final_path(&d).display()));
    let zone = motw.as_ref().and_then(|p| std::fs::read_to_string(p).ok()).unwrap_or_default();
    run.check(
        "downloads_mark_of_the_web",
        zone.contains("ZoneId=3") && zone.contains("HostUrl=http://127.0.0.1"),
        zone.replace("\r\n", " | "),
    );

    // The speed limit.
    a(|a| a.save_setting("speed_limit", "\"512k\""));
    let t = Instant::now();
    let limited = paste(&srv.url("/limited.bin"));
    let d = limited.and_then(|id| settle(id, 30_000));
    let secs = t.elapsed().as_secs_f64();
    a(|a| a.save_setting("speed_limit", "\"off\""));
    let (ok, detail) = same_file(&d, &content(server::SMALL, 4));
    // 1.5 MB at 512 KB/s with a second's burst: about two seconds.
    run.check("downloads_speed_limit", ok && secs >= 1.4, format!("{detail} in {secs:.1} s"));

    // The schedule holds new downloads until its time.
    let minute = {
        let t = unsafe { windows::Win32::System::SystemInformation::GetLocalTime() };
        t.wHour as u32 * 60 + t.wMinute as u32
    };
    let (from, to) = ((minute + 120) % 1440, (minute + 180) % 1440);
    a(|a| a.save_setting("schedule", &format!("\"{}:{:02}-{}:{:02}\"", from / 60, from % 60, to / 60, to % 60)));
    let held = paste(&srv.url("/second.bin"));
    pump(1500);
    let waiting = held.and_then(get).is_some_and(|d| d.state == State::Queued) && srv.stats.hits("/second.bin") == 0;
    let status = held.and_then(get).map(|d| a(|a| crate::paint::status(a, &d))).unwrap_or_default();
    a(|a| a.save_setting("schedule", "\"\""));
    let d = held.and_then(|id| settle(id, 60_000));
    run.check("downloads_schedule", waiting && d.is_some_and(|d| d.state == State::Done), format!("held: {waiting} ({status})"));

    // The browser extension's way in: the native messaging host.
    let url = srv.url("/file.bin?from=browser");
    let replies = host_round_trip(&[
        r#"{"type":"ping"}"#,
        &format!(
            r#"{{"type":"download","url":"{url}","referrer":"http://127.0.0.1/page","filename":"C:\\Users\\me\\Downloads\\browser.bin","cookies":"a=1"}}"#
        ),
        r#"{"type":"download","url":"blob:http://127.0.0.1/x"}"#,
    ]);
    let ok = replies.as_ref().is_ok_and(|r| r.len() == 3 && r[0].ok && r[0].enabled && r[1].ok && !r[2].ok);
    run.check("downloads_native_host", ok, format!("{replies:?}"));
    let from_browser = a(|a| a.engine.snapshot().into_iter().find(|d| d.url == url).map(|d| d.id));
    let d = from_browser.and_then(|id| settle(id, 60_000));
    run.check(
        "downloads_from_browser",
        d.as_ref().is_some_and(|d| d.state == State::Done && d.name == "browser.bin" && d.origin == Origin::Browser),
        format!("{:?}", d.map(|d| (d.name, d.state, d.origin, d.error))),
    );
    a(|a| a.save_setting("exclude", "\"127.0.0.1\""));
    let replies = host_round_trip(&[&format!(r#"{{"type":"download","url":"{}"}}"#, srv.url("/file.bin?excluded"))]);
    a(|a| a.save_setting("exclude", "\"\""));
    run.check("downloads_excluded_site_stays_in_browser", replies.as_ref().is_ok_and(|r| r.len() == 1 && !r[0].ok), format!("{replies:?}"));

    // A second start hands its link to this window.
    let me = std::env::current_exe().unwrap_or_default();
    let link = srv.url("/named?again");
    let child = Command::new(&me).args(["--background", "--add", &link]).spawn();
    let handed = child.is_ok() && wait(10_000, |a| a.engine.snapshot().iter().any(|d| d.url == link));
    run.check("downloads_second_start_hands_over", handed, format!("{:?}", child.map(|c| c.id())));
    if let Some(id) = a(|a| a.engine.snapshot().into_iter().find(|d| d.url == link).map(|d| d.id)) {
        settle(id, 20_000);
    }

    // Saved for the next start (the cookies never are).
    a(|a| a.engine.save());
    let saved = std::fs::read_to_string(dir.join("downloads.toml")).unwrap_or_default();
    let list = dl::List::parse(&saved);
    run.check(
        "downloads_list_saved",
        list.items.len() >= 8 && !saved.contains("a=1"),
        format!("{} saved, cookies written: {}", list.items.len(), saved.contains("a=1")),
    );

    // The filters, the menu and clearing.
    let counts: Vec<usize> = crate::layout::Filter::ALL
        .iter()
        .enumerate()
        .map(|(i, _)| {
            a(|a| a.activate(Hit::Filter(i)));
            a(|a| a.rows().len())
        })
        .collect();
    a(|a| a.activate(Hit::Filter(0)));
    run.check("downloads_filters", counts[0] == counts[1] + counts[2] && counts[2] > 0, format!("{counts:?}"));
    a(|a| {
        let p = wex_core::Point::new(300.0, a.frame.body.y + 30.0);
        a.open_menu(0, p);
    });
    let menu: Vec<&str> = a(|a| a.menu.as_ref().map(|m| m.items.iter().map(|i| i.0).collect()).unwrap_or_default());
    shot(&mut run, hwnd, dir, "menu");
    a(|a| a.menu = None);
    run.check("downloads_menu", menu.contains(&"Show in folder") && menu.contains(&"Copy link"), menu.join(", "));

    // Accessibility.
    let tree = crate::access::tree(hwnd);
    let rows = tree.as_ref().map(|t| t.nodes.iter().filter(|n| n.role == Role::ListItem).count()).unwrap_or(0);
    let problems = tree.as_ref().map(|t| t.problems()).unwrap_or_default();
    run.check("downloads_accessible", rows > 3 && problems.is_empty(), format!("{rows} rows; {}", problems.join("; ")));
    let field = tree.as_ref().and_then(|t| t.find_by_name("Link to download").map(|n| n.id));
    a(|a| a.focus = crate::app::Focus::None);
    if let Some(id) = field {
        a(|a| crate::access::act(a, id, Action::SetValue(srv.url("/typed"))));
    }
    let typed = a(|a| a.focus == crate::app::Focus::Field && a.field.edit.text().ends_with("/typed"));
    a(|a| a.field.edit.set_text(""));
    run.check("downloads_field_by_automation", typed, format!("{field:?}"));

    // Settings.
    a(|a| a.go(View::Settings));
    shot(&mut run, hwnd, dir, "settings");
    a(|a| a.activate(Hit::Chip(1, 2)));
    let conns = a(|a| (a.raw.downloads.connections, a.engine.settings().connections));
    a(|a| a.activate(Hit::Chip(1, 3)));
    run.check("downloads_settings_saved", conns == (4, 4) && a(|a| a.raw.downloads.connections) == 8, format!("{conns:?}"));
    a(|a| a.go(View::List));

    // Dark.
    let cfg = dir.join("config.toml");
    let text = std::fs::read_to_string(&cfg).unwrap_or_default();
    let _ = std::fs::write(&cfg, wex_core::config::set_value(&text, "theme", "mode", "\"dark\""));
    a(|a| a.theme_changed());
    shot(&mut run, hwnd, dir, "list-dark");
    finish(run, hwnd, dir, started)
}

fn finish(run: Run, hwnd: HWND, dir: &Path, started: Instant) -> bool {
    let passed = run.checks.iter().all(|c| c.ok);
    let checks: Vec<String> = run
        .checks
        .iter()
        .map(|c| format!("    {{\"name\": {}, \"ok\": {}, \"detail\": {}}}", json_str(&c.name), c.ok, json_str(&c.detail)))
        .collect();
    let report = format!(
        "{{\n  \"passed\": {passed},\n  \"seconds\": {:.1},\n  \"checks\": [\n{}\n  ],\n  \"screenshots\": [{}]\n}}\n",
        started.elapsed().as_secs_f64(),
        checks.join(",\n"),
        run.shots.iter().map(|s| json_str(s)).collect::<Vec<_>>().join(", ")
    );
    let _ = std::fs::write(dir.join("report.json"), report);
    let ok = run.checks.iter().filter(|c| c.ok).count();
    crate::log(&format!("self-test: {ok}/{} checks passed", run.checks.len()));
    unsafe {
        let _ = DestroyWindow(hwnd);
    }
    pump(100);
    passed
}
