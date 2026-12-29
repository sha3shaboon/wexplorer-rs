//! `--selftest DIR`: the lock screen in its preview, with sample
//! notifications and media, driven through keys, clicks, a swipe and UI
//! Automation: the curtain, the password box, a wrong and a right answer,
//! the hand-off to Windows' PIN box, going back, Arabic, and the same in
//! dark once the desktop's look turns dark. Screenshots
//! and `report.json` go in DIR; the exit code is 0 only if every check
//! passed.

use std::path::Path;
use std::time::{Duration, Instant};

use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::WindowsAndMessaging::*;

use wex_core::a11y::Action;
use wex_core::lock::{Event, Failure, Handoff, Look, Stage};

use crate::app::{with, App, Hit};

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

fn shot(run: &mut Run, hwnd: HWND, dir: &Path, name: &str) {
    a(|a| a.invalidate());
    pump(300);
    let file = format!("{name}.png");
    let r = wex_win::window::window_rect(hwnd);
    let gfx = a(|a| a.gfx.clone());
    match wex_win::capture::capture_png(&gfx, r, &dir.join(&file).to_string_lossy()) {
        Ok(()) => run.shots.push(file),
        Err(e) => crate::log(&format!("screenshot {name} failed: {e}")),
    }
}

fn key(hwnd: HWND, vk: VIRTUAL_KEY) {
    unsafe {
        SendMessageW(hwnd, WM_KEYDOWN, Some(WPARAM(vk.0 as usize)), Some(LPARAM(0)));
    }
    pump(30);
}

fn type_text(hwnd: HWND, s: &str) {
    for u in s.encode_utf16() {
        unsafe {
            SendMessageW(hwnd, WM_CHAR, Some(WPARAM(u as usize)), Some(LPARAM(0)));
        }
    }
    pump(30);
}

fn mouse(hwnd: HWND, msg: u32, x: f32, y: f32) {
    let s = a(|a| a.scale());
    let (px, py) = ((x * s) as i32 & 0xFFFF, (y * s) as i32 & 0xFFFF);
    unsafe {
        SendMessageW(hwnd, msg, Some(WPARAM(0)), Some(LPARAM(((py << 16) | px) as isize)));
    }
    pump(30);
}

fn stage() -> Stage {
    a(|a| a.stage)
}

/// Every name and value in the screen readers' tree, joined.
fn tree_text() -> String {
    a(|a| {
        let t = crate::access::build(a);
        t.walk()
            .into_iter()
            .filter_map(|id| t.find(id))
            .map(|n| format!("{} {}", n.name, n.value.as_ref().map(|v| v.0.as_str()).unwrap_or("")))
            .collect::<Vec<_>>()
            .join("\n")
    })
}

pub fn run(hwnd: HWND, dir: &Path) -> bool {
    let started = Instant::now();
    let mut run = Run { checks: Vec::new(), shots: Vec::new() };
    pump(500);

    // The curtain.
    let painted = wait(3000, |a| a.paints > 0);
    let (w, h) = a(|a| a.size());
    run.check("lock_curtain_drawn", painted && stage() == Stage::Curtain && w > 300.0 && h > 300.0, format!("{w}x{h}"));
    let clock = a(|a| (a.time.clone(), a.date.clone()));
    run.check("lock_clock_and_date", !clock.0.is_empty() && !clock.1.is_empty(), format!("{clock:?}"));
    // The desktop's picture behind it, as the desktop shows it.
    let done = wait(10_000, |a| a.picture_done);
    let (picture, hc) = a(|a| (a.wallpaper.is_some(), a.theme.tokens.high_contrast));
    run.check("lock_shows_the_wallpaper", done && (picture || hc), format!("done {done}, picture {picture}, high contrast {hc}"));
    shot(&mut run, hwnd, dir, "lock-curtain");

    // Notifications: the app and the count, nothing else.
    let text = tree_text();
    let listed = text.contains("Mail \u{00B7} 3") && text.contains("Teams") && text.contains("Calendar");
    run.check("lock_notifications_app_and_count", listed, text.lines().filter(|l| l.contains("Mail")).collect::<Vec<_>>().join(" | "));

    // Media controls answer.
    let play = a(|a| a.hits.iter().position(|(_, h, _)| *h == Hit::Play));
    if let Some(i) = play {
        a(|a| crate::access::act(a, 60 + i as u32, Action::Invoke));
    }
    let paused = a(|a| a.media.as_ref().map(|m| !m.playing).unwrap_or(false));
    a(|a| a.activate(Hit::Play));
    run.check("lock_media_play_pause", play.is_some() && paused, format!("button {play:?}, paused {paused}"));

    // A key opens the password box.
    key(hwnd, VK_SPACE);
    let opened = stage() == Stage::Password { failure: None, busy: false };
    run.check("lock_key_opens_password", opened, format!("{:?}", stage()));
    shot(&mut run, hwnd, dir, "lock-password");

    // What is typed is never shown or read out: dots only.
    type_text(hwnd, "Secret-42");
    let typed = a(|a| a.password.edit.text().chars().count());
    let text = tree_text();
    let field = a(|a| crate::access::build(a)).walk().len();
    run.check(
        "lock_password_stays_hidden",
        typed == 9 && !text.contains("Secret-42") && text.contains(&"\u{2022}".repeat(9)),
        format!("{typed} typed, {field} nodes"),
    );
    shot(&mut run, hwnd, dir, "lock-typing");

    // A wrong answer: the message, and the box is empty again.
    key(hwnd, VK_RETURN);
    let busy = matches!(stage(), Stage::Password { busy: true, .. });
    let answered = wait(3000, |a| matches!(a.stage, Stage::Password { busy: false, .. }));
    let st = stage();
    let empty = a(|a| a.password.edit.text().is_empty());
    run.check(
        "lock_wrong_password_says_so",
        busy && answered && st == Stage::Password { failure: Some(Failure::Wrong), busy: false } && empty,
        format!("busy {busy}, then {st:?}"),
    );
    shot(&mut run, hwnd, dir, "lock-wrong");

    // A right answer: signed in, back to the curtain (ready for next time).
    a(|a| a.preview_answer = None);
    type_text(hwnd, "right");
    key(hwnd, VK_RETURN);
    let done = wait(3000, |a| a.stage == Stage::Curtain);
    let log = std::fs::read_to_string(dir.join("wex-lock.log")).unwrap_or_default();
    run.check("lock_right_password_signs_in", done && log.contains("signed in"), format!("{:?}", stage()));
    let never = !log.contains("Secret-42");
    run.check("lock_password_never_logged", never, "the log has no password");

    // A digit goes to Windows' own PIN box (the account has a PIN).
    key(hwnd, VK_1);
    let pin = stage() == Stage::Windows(Handoff::Pin) && a(|a| a.note.is_some());
    run.check("lock_digit_hands_off_to_windows_pin", pin, format!("{:?}", stage()));
    shot(&mut run, hwnd, dir, "lock-pin");
    let back = wait(4000, |a| a.stage == Stage::Curtain && a.note.is_none());
    run.check("lock_preview_returns_from_windows", back, format!("{:?}", stage()));

    // The sign-in options, one tap away, through UI Automation.
    key(hwnd, VK_SPACE);
    let options = tree_text().contains(wex_core::i18n::tr("Sign-in options"));
    a(|a| a.activate(Hit::Options));
    run.check("lock_sign_in_options_one_tap", options && stage() == Stage::Windows(Handoff::Options), format!("{:?}", stage()));
    a(|a| a.event(Event::Back));

    // A swipe up the curtain opens it; a short one does not.
    mouse(hwnd, WM_LBUTTONDOWN, w / 2.0, h * 0.8);
    mouse(hwnd, WM_MOUSEMOVE, w / 2.0, h * 0.75);
    mouse(hwnd, WM_LBUTTONUP, w / 2.0, h * 0.75);
    let short = stage();
    mouse(hwnd, WM_LBUTTONDOWN, w / 2.0, h * 0.8);
    mouse(hwnd, WM_MOUSEMOVE, w / 2.0, h * 0.4);
    mouse(hwnd, WM_LBUTTONUP, w / 2.0, h * 0.4);
    let long = stage();
    run.check(
        "lock_swipe_up_opens",
        short == Stage::Curtain && matches!(long, Stage::Password { .. }),
        format!("short {short:?}, long {long:?}"),
    );

    // Esc, and waiting, go back to the curtain.
    key(hwnd, VK_ESCAPE);
    let esc = stage() == Stage::Curtain;
    key(hwnd, VK_SPACE);
    a(|a| a.last_input = Instant::now() - Duration::from_secs(40));
    unsafe {
        SendMessageW(hwnd, WM_TIMER, Some(WPARAM(1)), Some(LPARAM(0)));
    }
    pump(30);
    run.check("lock_back_to_curtain", esc && stage() == Stage::Curtain, format!("esc {esc}, idle {:?}", stage()));

    // The tree is sound for screen readers.
    let problems = a(|a| crate::access::build(a).problems());
    let roles = a(|a| crate::access::build(a)).walk().len();
    run.check("lock_tree_sound", problems.is_empty() && roles > 3, format!("{roles} nodes {problems:?}"));

    // Arabic: the corner moves, the words change, the clock stays upright.
    wex_core::i18n::set_lang(wex_core::i18n::Lang::Ar);
    a(|a| {
        a.surface.set_mirror(true);
        a.invalidate();
    });
    shot(&mut run, hwnd, dir, "lock-curtain-ar");
    // Media controls stay left to right: previous on the left of the
    // screen, next on the right.
    let (prev, next) = a(|a| {
        let at = |want: Hit| a.hits.iter().find(|(_, h, _)| *h == want).map(|(r, _, _)| a.surface.mirror_rect(*r).x);
        (at(Hit::Prev), at(Hit::Next))
    });
    run.check(
        "lock_arabic_media_left_to_right",
        matches!((prev, next), (Some(p), Some(n)) if p < n),
        format!("previous at {prev:?}, next at {next:?} (screen x)"),
    );
    key(hwnd, VK_SPACE);
    shot(&mut run, hwnd, dir, "lock-password-ar");
    let arabic = tree_text().contains(wex_core::i18n::tr("Sign-in options")) && wex_core::i18n::tr("Sign-in options") != "Sign-in options";
    run.check("lock_arabic_mirrored", arabic && a(|a| a.surface.mirrored()), "Arabic words, mirrored window");
    wex_core::i18n::set_lang(wex_core::i18n::Lang::En);

    // Dark: the desktop turns dark, and the lock screen follows it, with
    // the desktop's dark picture (beside the light one, as the shell's are).
    key(hwnd, VK_ESCAPE);
    let file = dir.join(Look::FILE);
    let mut look = std::fs::read_to_string(&file).map(|t| Look::parse(&t)).unwrap_or_default();
    look.dark = true;
    let dark_picture = look.wallpaper.replace("-light.", "-dark.");
    if dark_picture != look.wallpaper && Path::new(&dark_picture).is_file() {
        look.wallpaper = dark_picture;
    }
    let _ = std::fs::write(&file, look.to_text());
    a(|a| a.relook());
    let done = wait(10_000, |a| a.picture_done);
    let (dark, picture, hc, mirrored) =
        a(|a| (a.theme.tokens.dark, a.wallpaper.is_some(), a.theme.tokens.high_contrast, a.surface.mirrored()));
    run.check(
        "lock_dark_follows_the_desktop",
        (dark || hc) && done && (picture || hc) && !mirrored && stage() == Stage::Curtain,
        format!("dark {dark}, picture {picture} ({}), high contrast {hc}, {:?}", look.wallpaper, stage()),
    );
    shot(&mut run, hwnd, dir, "lock-curtain-dark");
    key(hwnd, VK_SPACE);
    let opened = matches!(stage(), Stage::Password { .. });
    shot(&mut run, hwnd, dir, "lock-password-dark");
    a(|a| a.preview_answer = Some(Failure::Wrong));
    type_text(hwnd, "Secret-42");
    key(hwnd, VK_RETURN);
    let answered = wait(3000, |a| a.stage == Stage::Password { failure: Some(Failure::Wrong), busy: false });
    shot(&mut run, hwnd, dir, "lock-wrong-dark");
    run.check("lock_dark_sign_in", opened && answered, format!("{:?}", stage()));
    key(hwnd, VK_ESCAPE);
    wex_core::i18n::set_lang(wex_core::i18n::Lang::Ar);
    a(|a| {
        a.surface.set_mirror(true);
        a.invalidate();
    });
    shot(&mut run, hwnd, dir, "lock-curtain-dark-ar");
    key(hwnd, VK_SPACE);
    shot(&mut run, hwnd, dir, "lock-password-dark-ar");
    run.check("lock_dark_arabic", a(|a| a.surface.mirrored() && (a.theme.tokens.dark || a.theme.tokens.high_contrast)), "dark, mirrored");
    wex_core::i18n::set_lang(wex_core::i18n::Lang::En);
    let log = std::fs::read_to_string(dir.join("wex-lock.log")).unwrap_or_default();
    run.check("lock_password_never_logged_dark", !log.contains("Secret-42"), "the log has no password");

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
