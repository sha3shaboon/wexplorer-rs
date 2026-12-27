//! Self-test stage: guarded internals (M26).
//!
//! Every run: the Windows compatibility page lists every guarded feature,
//! the checks that run at start have answered, and each feature hidden by
//! its check is hidden where it shows.
//!
//! With `WEX_BREAK=all` (a CI step of its own) the self-test comes straight
//! here: every check is forced to fail, and each feature must fall back
//! (tiles gone, Task View without desktops, an empty notification center
//! that says why, glass without blur, Windows' toast banner left alone)
//! while the shell keeps drawing, and no notice is shown for a forced
//! failure. That run ends after this stage.

use std::cell::RefCell;

use wex_core::guard::{Guard, Status};
use wex_core::quick::TileKind;
use wex_core::settings::PageId;
use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::UI::WindowsAndMessaging::{PostMessageW, WM_CLOSE};

use super::flyout::Page;
use super::selftest::{SelfTest, AFTER, COMPAT};
use super::shell::{Mode, Shell};

#[derive(Default)]
struct Ctx {
    settings: Option<HWND>,
    frames: u64,
}

thread_local! {
    static CTX: RefCell<Ctx> = RefCell::new(Ctx::default());
}

fn statuses(sh: &Shell) -> String {
    sh.guards.all().map(|(g, s)| format!("{} {}", g.key(), s.label())).collect::<Vec<_>>().join(", ")
}

/// Frames quick settings has drawn so far.
fn quick_frames() -> u64 {
    super::selftest::frame_counts().into_iter().filter(|(k, _)| k == "quick_settings").map(|(_, n)| n).sum()
}

pub fn forced_run(sh: &Shell) -> bool {
    Guard::ALL.iter().any(|g| sh.guards.is_forced(*g))
}

pub fn step(sh: &mut Shell, st: &mut SelfTest) {
    let n = st.step - COMPAT;
    let forced = forced_run(sh);
    match n {
        0 => {
            sh.close_flyout();
            sh.hide_start();
            let h = sh.open_settings(Some(PageId::Compatibility));
            CTX.with(|c| c.borrow_mut().settings = h);
            st.next();
        }
        1 if st.waited(1500) => {
            let h = CTX.with(|c| c.borrow().settings);
            let listed = h.and_then(|h| sh.sw(h)).map(|sw| (sw.compat.len(), sw.compat_card.h)).unwrap_or((0, 0.0));
            st.check(
                "compat_page_lists_every_feature",
                listed.0 == Guard::ALL.len() && listed.1 > 0.0,
                format!("{} features, card {:.0} DIP tall", listed.0, listed.1),
            );
            st.shot(sh, if forced { "m26-compat-forced" } else { "m26-compat-page" });
            // The checks that run at start have answered.
            let mut at_start = vec![Guard::GlassBlur, Guard::AudioOutput, Guard::TouchKeyboard, Guard::NightLight];
            if sh.mode == Mode::Shell {
                at_start.extend([Guard::StoreApps, Guard::ToastBanner]);
            }
            let unchecked: Vec<&str> = at_start.iter().filter(|g| sh.guards.status(**g) == &Status::Untested).map(|g| g.key()).collect();
            st.check("compat_checked_at_start", unchecked.is_empty(), format!("not checked: {unchecked:?}; {}", statuses(sh)));
            if let Some(h) = h {
                unsafe {
                    let _ = PostMessageW(Some(h), WM_CLOSE, WPARAM(0), LPARAM(0));
                }
            }
            if forced {
                let all_forced: Vec<&str> =
                    sh.guards.all().filter(|(_, s)| !matches!(s, Status::Hidden { forced: true, .. })).map(|(g, _)| g.key()).collect();
                st.check("compat_forced_all_hidden", all_forced.is_empty(), format!("not hidden: {all_forced:?}; {}", statuses(sh)));
                st.check("compat_no_notice_for_forced", sh.stats.compat_notices == 0, format!("{} notices", sh.stats.compat_notices));
            }
            st.next();
        }
        // Quick settings: tiles whose piece failed are gone; it still draws.
        2 => {
            CTX.with(|c| c.borrow_mut().frames = quick_frames());
            sh.open_quick_settings(None, Page::Main);
            st.next();
        }
        3 if st.waited(900) => {
            let kinds: Vec<TileKind> = sh.quick_view().tiles.iter().map(|t| t.kind).collect();
            let shown = |k: TileKind| kinds.contains(&k);
            let air_ok = !sh.guards.hidden(Guard::Airplane) || !shown(TileKind::Airplane);
            let night_ok = !sh.guards.hidden(Guard::NightLight) || !shown(TileKind::NightLight);
            let drew = quick_frames().saturating_sub(CTX.with(|c| c.borrow().frames));
            st.check(
                "compat_hidden_tiles_gone",
                air_ok && night_ok && drew > 0,
                format!("tiles {kinds:?}; {drew} frames; {}", statuses(sh)),
            );
            st.check(
                "compat_glass_follows_its_check",
                wex_win::backdrop::blur_allowed() == !sh.guards.hidden(Guard::GlassBlur),
                format!("blur allowed {}, glass {}", wex_win::backdrop::blur_allowed(), sh.guards.status(Guard::GlassBlur).label()),
            );
            st.check(
                "compat_banner_follows_its_check",
                super::leftover::banners_on() == !sh.guards.hidden(Guard::ToastBanner),
                format!("banners hidden {}, check {}", super::leftover::banners_on(), sh.guards.status(Guard::ToastBanner).label()),
            );
            sh.close_flyout();
            st.next();
        }
        // The notification center: empty, saying why, when the store is off.
        4 => {
            sh.open_center();
            st.next();
        }
        5 if st.waited(800) => {
            let n = sh.center_count();
            let ok = !sh.guards.hidden(Guard::NotificationStore) || n == Some(0);
            st.check(
                "compat_center_follows_its_check",
                ok && n.is_some(),
                format!("{n:?} shown; store {}", sh.guards.status(Guard::NotificationStore).label()),
            );
            if forced {
                st.shot(sh, "m26-center-store-off");
            }
            sh.close_center();
            st.next();
        }
        // Task View opens either way; without desktops when they are off.
        6 => {
            if sh.cfg.switcher.task_view {
                sh.open_task_view();
            }
            st.next();
        }
        7 if st.waited(800) => {
            if sh.cfg.switcher.task_view {
                let open = sh.task_view_open();
                let desks = sh.vdesk.is_some();
                let ok = open && (!sh.guards.hidden(Guard::VirtualDesktops) || !desks);
                st.check(
                    "compat_task_view_follows_its_check",
                    ok,
                    format!("open {open}, desktops {desks}; {}", sh.guards.status(Guard::VirtualDesktops).label()),
                );
                if forced {
                    st.shot(sh, "m26-task-view-no-desktops");
                }
                sh.close_task_view();
            }
            st.next();
        }
        8 if st.waited(400) => {
            if forced {
                // The forced run checks only this stage.
                super::selftest::finish_now(sh, st);
            } else {
                st.goto(AFTER);
            }
        }
        _ => {}
    }
}
