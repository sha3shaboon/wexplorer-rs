//! Self-test of Store apps: Settings, a built-in Store app, opened the way
//! Start opens it. In shell mode that only works with the Store-app host
//! (`apphost`) owning the shell window; without it the app never gets past
//! its splash screen, so the check is that the app's own window
//! (`Windows.UI.Core.CoreWindow`) sits in the frame, not just the frame.

use std::cell::Cell;
use std::time::Instant;

use windows::core::{w, PCWSTR};
use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::UI::WindowsAndMessaging::{EnumWindows, FindWindowExW, IsWindowVisible, PostMessageW, WM_CLOSE};

use super::apphost::{self, State};
use super::launch::{self, Origin};
use super::log;
use super::selftest::{SelfTest, APPS};
use super::selftest_desk::uncover_desktop;
use super::shell::{Mode, Shell};
use super::tracker;

const AFTER: u32 = super::selftest::SWITCH;
const SETTINGS: &str = r"shell:AppsFolder\windows.immersivecontrolpanel_cw5n1h2txyewy!microsoft.windows.immersivecontrolpanel";

thread_local! {
    static T0: Cell<Option<Instant>> = const { Cell::new(None) };
}

/// Visible app frames: (frame, whether the app's window is inside, title).
fn frames() -> Vec<(HWND, bool, String)> {
    unsafe extern "system" fn cb(hwnd: HWND, lp: LPARAM) -> windows::core::BOOL {
        let v = unsafe { &mut *(lp.0 as *mut Vec<HWND>) };
        v.push(hwnd);
        true.into()
    }
    let mut all: Vec<HWND> = Vec::new();
    unsafe {
        let _ = EnumWindows(Some(cb), LPARAM(&mut all as *mut _ as isize));
    }
    all.into_iter()
        .filter(|&h| unsafe { IsWindowVisible(h).as_bool() } && tracker::class_name(h) == "ApplicationFrameWindow")
        .map(|h| {
            let core = unsafe { FindWindowExW(Some(h), None, w!("Windows.UI.Core.CoreWindow"), PCWSTR::null()) }.unwrap_or_default();
            (h, !core.is_invalid(), tracker::title(h))
        })
        .collect()
}

fn settings_frame() -> Option<(HWND, bool)> {
    frames().into_iter().find(|(_, _, t)| t.contains("Settings")).map(|(h, core, _)| (h, core))
}

pub fn step(sh: &mut Shell, st: &mut SelfTest) {
    let s = st.step - APPS;
    match s {
        0 => {
            uncover_desktop();
            if sh.mode == Mode::Shell {
                if matches!(sh.apphost.state, State::Starting(_)) {
                    return; // it has 10 s before we give up on it
                }
                if apphost::exe_path().is_none() {
                    st.check("store_app_host", true, format!("skipped: {}", sh.apphost.note));
                    st.goto(AFTER);
                    return;
                }
                let ready = sh.apphost.state == State::Ready;
                let detail = match sh.apphost.ready_ms {
                    Some(ms) if ready => format!("ShellAppRuntime.exe (pid {}) owns the shell window; ready in {ms:.0} ms", sh.apphost.pid),
                    _ => sh.apphost.note.clone(),
                };
                st.check("store_app_host", ready, detail);
                if !ready {
                    st.goto(AFTER);
                    return;
                }
            }
            if let Some((h, _)) = settings_frame() {
                unsafe {
                    let _ = PostMessageW(Some(h), WM_CLOSE, WPARAM(0), LPARAM(0));
                }
            }
            T0.with(|t| t.set(Some(Instant::now())));
            sh.launch(launch::request(SETTINGS, "", Origin::Menu));
            st.next();
        }
        1 => {
            let ms = T0.with(|t| t.get()).map(|t| t.elapsed().as_secs_f64() * 1000.0).unwrap_or(0.0);
            match settings_frame() {
                Some((h, true)) => {
                    st.check("store_app_opens", true, format!("Settings drawn in its frame after {ms:.0} ms"));
                    let button = sh.model.get(tracker::id_of(h)).is_some();
                    st.check("store_app_gets_button", button, "");
                    st.shot(sh, "settings");
                    unsafe {
                        let _ = PostMessageW(Some(h), WM_CLOSE, WPARAM(0), LPARAM(0));
                    }
                    st.next();
                }
                found if st.waited(30_000) => {
                    let detail = match found {
                        Some(_) => "its frame opened but the app never drew in it (stuck on the splash screen)".to_owned(),
                        None => format!("no Settings window after 30 s; frames: {:?}", frames().iter().map(|f| &f.2).collect::<Vec<_>>()),
                    };
                    log::warn(&format!("self-test: Settings: {detail}"));
                    st.check("store_app_opens", false, detail);
                    if let Some((h, _)) = found {
                        unsafe {
                            let _ = PostMessageW(Some(h), WM_CLOSE, WPARAM(0), LPARAM(0));
                        }
                    }
                    st.next();
                }
                _ => {}
            }
        }
        2 if settings_frame().is_none() || st.waited(5000) => st.goto(AFTER),
        _ => {}
    }
}
