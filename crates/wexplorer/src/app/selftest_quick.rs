//! Self-test of quick settings, notifications and the calendar (M7).
//!
//! Quick settings opens with Win+A (through the keyboard hook in shell
//! mode), toggles dark mode and night light (and puts them back), shows the
//! sound output, Wi-Fi and project pages; a PowerShell toast must reach the
//! shell through Windows' notification store, pop up (shell mode) and be
//! listed in the notification center, which Win+N opens, then be
//! dismissed; in shell mode the volume key changes the volume and shows the
//! OSD.

use std::cell::RefCell;
use std::collections::HashSet;

use wex_core::keys::Command;
use wex_core::quick::TileKind;
use windows::Win32::UI::Input::KeyboardAndMouse::{VIRTUAL_KEY, VK_A, VK_ESCAPE, VK_LWIN, VK_N, VK_NEXT, VK_VOLUME_DOWN, VK_VOLUME_UP};

use super::center::today as calendar_today;
use super::flyout::Page;
use super::launch::{self, Origin};
use super::log;
use super::selftest::{key, key_event, send, SelfTest, QUICK};
use super::selftest_desk::uncover_desktop;
use super::shell::{Mode, Shell};
use super::sysset;

const AFTER: u32 = super::selftest::M8;
const TOAST: u32 = 7;
const KEYS: u32 = 13;
const DONE: u32 = 16;

const AUMID: &str = r"{1AC14E77-02E7-4E5D-B744-2EB1AE5198B7}\WindowsPowerShell\v1.0\powershell.exe";

#[derive(Default)]
struct Ctx {
    dark: Option<bool>,
    night: Option<bool>,
    before: HashSet<i64>,
    toast_id: Option<i64>,
    nudged: bool,
    /// When the forced re-read was asked for.
    nudged_at: Option<std::time::Instant>,
    month: Option<(i32, u32)>,
    volume: Option<(f32, bool)>,
}

thread_local! {
    static CTX: RefCell<Ctx> = RefCell::new(Ctx::default());
}

fn ctx<R>(f: impl FnOnce(&mut Ctx) -> R) -> R {
    CTX.with(|c| f(&mut c.borrow_mut()))
}

fn hooked(sh: &Shell) -> bool {
    sh.mode == Mode::Shell && sh.hook_installed()
}

/// Win+`k` through the hook, or the command it stands for.
fn win_key(sh: &mut Shell, k: VIRTUAL_KEY, cmd: Command) {
    if hooked(sh) {
        send(&[key_event(VK_LWIN, false), key_event(k, false), key_event(k, true), key_event(VK_LWIN, true)]);
    } else {
        sh.key_command(cmd);
    }
}

fn toast_script(dir: &std::path::Path) -> std::path::PathBuf {
    let path = dir.join("toast.ps1");
    let script = format!(
        r#"[Windows.UI.Notifications.ToastNotificationManager, Windows.UI.Notifications, ContentType = WindowsRuntime] | Out-Null
[Windows.Data.Xml.Dom.XmlDocument, Windows.Data.Xml.Dom.XmlDocument, ContentType = WindowsRuntime] | Out-Null
$xml = New-Object Windows.Data.Xml.Dom.XmlDocument
$xml.LoadXml('<toast launch="wexplorer-selftest"><visual><binding template="ToastGeneric"><text>wexplorer self-test</text><text>A notification from PowerShell, read from the notification store.</text></binding></visual><actions><action content="Open" arguments="https://example.com/" activationType="protocol"/><action content="Dismiss" arguments="dismiss" activationType="background"/></actions></toast>')
$t = [Windows.UI.Notifications.ToastNotification]::new($xml)
$t.Tag = 'wex'
$t.Group = 'selftest'
[Windows.UI.Notifications.ToastNotificationManager]::CreateToastNotifier('{AUMID}').Show($t)
"#
    );
    let _ = std::fs::write(&path, script);
    path
}

fn visible_ids(sh: &Shell) -> Vec<i64> {
    sh.quick.notifications.as_ref().map(|n| n.visible().iter().map(|n| n.id).collect()).unwrap_or_default()
}

pub fn step(sh: &mut Shell, st: &mut SelfTest) {
    let s = st.step - QUICK;
    match s {
        0 => {
            uncover_desktop();
            ctx(|c| *c = Ctx::default());
            sh.close_flyout();
            sh.close_center();
            win_key(sh, VK_A, Command::QuickSettings);
            st.next();
        }
        1 if st.waited(1200) => {
            st.check(
                "win_a_opens_quick_settings",
                sh.quick_settings_page() == Some(Page::Main),
                if hooked(sh) { "Win+A through the hook" } else { "quick settings command (dev mode)" },
            );
            if let Some(b) = &sh.quick.backends {
                log::info(&format!(
                    "quick settings backends: radios {:?}, Wi-Fi adapter {}, brightness {:?}, media {:?}",
                    b.radios.snapshot(),
                    b.wlan.snapshot().adapter,
                    b.brightness.snapshot(),
                    b.media.as_ref().map(|m| m.snapshot())
                ));
            }
            st.shot(sh, "60-quick-settings");
            let dark = sysset::dark_mode();
            ctx(|c| c.dark = dark);
            sh.quick_tile(TileKind::DarkMode);
            st.next();
        }
        2 if st.waited(800) => {
            let before = ctx(|c| c.dark);
            let now = sysset::dark_mode();
            st.check("dark_mode_tile_toggles", before.is_none() || now == before.map(|b| !b), format!("{before:?} -> {now:?}"));
            st.shot(sh, "61-dark-mode-toggled");
            sh.quick_tile(TileKind::DarkMode);
            let night = sysset::night_light();
            ctx(|c| c.night = night);
            sh.quick_tile(TileKind::NightLight);
            st.next();
        }
        3 if st.waited(600) => {
            let before = ctx(|c| c.night);
            let now = sysset::night_light();
            st.check("night_light_tile_toggles", now == Some(!before.unwrap_or(false)), format!("{before:?} -> {now:?}"));
            sh.quick_tile(TileKind::NightLight);
            st.check("dark_mode_restored", sysset::dark_mode() == ctx(|c| c.dark), format!("{:?}", sysset::dark_mode()));
            sh.quick_page(Page::Sound);
            st.next();
        }
        4 if st.waited(600) => {
            let n = wex_win::audio::outputs().len();
            st.check("sound_output_page", sh.quick_settings_page() == Some(Page::Sound), format!("{n} outputs"));
            st.shot(sh, "62-sound-output");
            let restored = sysset::night_light();
            st.check("night_light_restored", restored == ctx(|c| c.night) || ctx(|c| c.night).is_none(), format!("{restored:?}"));
            sh.quick_page(Page::Wifi);
            st.next();
        }
        5 if st.waited(1500) => {
            st.shot(sh, "63-wifi");
            sh.quick_page(Page::Project);
            st.next();
        }
        6 if st.waited(600) => {
            st.shot(sh, "64-project");
            key(VK_ESCAPE);
            st.goto(QUICK + 20);
        }
        20 if st.waited(500) => {
            st.check("escape_goes_back_to_main", sh.quick_settings_page() == Some(Page::Main), format!("{:?}", sh.quick_settings_page()));
            key(VK_ESCAPE);
            st.goto(QUICK + 21);
        }
        21 if st.waited(500) => {
            st.check("escape_closes_quick_settings", !sh.flyout_is_open(), "");
            st.goto(QUICK + TOAST);
        }
        TOAST => {
            let ready = sh.quick.notifications.as_ref().is_some_and(|n| n.snapshot().ready);
            if ready {
                let snap = sh.quick.notifications.as_ref().map(|n| n.snapshot()).unwrap_or_default();
                st.check(
                    "notification_store_readable",
                    snap.error.is_none(),
                    format!("{} entries, {:.1} ms; {:?}", snap.list.len(), snap.read_ms, snap.error),
                );
                let before: HashSet<i64> = visible_ids(sh).into_iter().collect();
                ctx(|c| c.before = before);
                let script = toast_script(&st.dir);
                let args = format!("-NoProfile -ExecutionPolicy Bypass -WindowStyle Hidden -File \"{}\"", script.display());
                launch::spawn(launch::request("powershell.exe", &args, Origin::SelfTest), sh.controller);
                st.next();
            } else if st.waited(15_000) {
                st.check("notification_store_readable", false, "no store read after 15 s");
                st.goto(QUICK + KEYS);
            }
        }
        8 => {
            let before = ctx(|c| c.before.clone());
            let fresh =
                sh.quick.notifications.as_ref().and_then(|n| n.visible().into_iter().find(|n| !before.contains(&n.id) && n.app == AUMID));
            if let Some(n) = fresh {
                // A toast that turns up well after the forced re-read (slow
                // PowerShell) was still found by the change watch.
                let watched = ctx(|c| !c.nudged || c.nudged_at.is_some_and(|t| t.elapsed().as_secs_f64() > 5.0));
                st.check(
                    "toast_reaches_store",
                    n.toast.title == "wexplorer self-test" && n.toast.actions.len() == 2,
                    format!(
                        "id {}, title {:?}, {} actions, found by the {}",
                        n.id,
                        n.toast.title,
                        n.toast.actions.len(),
                        if watched { "change watch" } else { "forced re-read" }
                    ),
                );
                st.check("store_change_noticed_by_itself", watched, format!("after {:.1} s", st.step_ms() as f64 / 1000.0));
                ctx(|c| c.toast_id = Some(n.id));
                st.next();
            } else if st.waited(40_000) {
                st.check("toast_reaches_store", false, "the PowerShell toast was not in the store after 40 s");
                st.goto(QUICK + KEYS);
            } else if st.waited(10_000) && !ctx(|c| c.nudged) {
                // The folder watch missed it: read again, and say so in the report.
                ctx(|c| {
                    c.nudged = true;
                    c.nudged_at = Some(std::time::Instant::now());
                });
                if let Some(n) = &sh.quick.notifications {
                    n.store_changed();
                }
            }
        }
        9 if st.waited(700) => {
            let id = ctx(|c| c.toast_id).unwrap_or(-1);
            if sh.toasts_enabled() {
                st.check("toast_pops_up", sh.toast_ids().contains(&id), format!("pop-ups {:?}", sh.toast_ids()));
            }
            st.check("unread_badge_counts", sh.quick.unread >= 1, format!("{} unread", sh.quick.unread));
            st.shot(sh, "65-toast");
            win_key(sh, VK_N, Command::Calendar);
            st.next();
        }
        10 if st.waited(1200) => {
            let id = ctx(|c| c.toast_id).unwrap_or(-1);
            st.check("win_n_opens_notification_center", sh.center_is_open(), "");
            st.check("center_lists_toast", sh.center_ids().contains(&id), format!("{} listed", sh.center_ids().len()));
            st.check(
                "opening_center_clears_badge",
                sh.quick.unread == 0 && sh.toast_ids().is_empty(),
                format!("{} unread", sh.quick.unread),
            );
            let today = calendar_today();
            let shown = sh.center_month_shown();
            st.check("calendar_shows_this_month", shown == Some((today.year, today.month)), format!("{shown:?}"));
            ctx(|c| c.month = shown);
            st.shot(sh, "66-notification-center");
            key(VK_NEXT);
            st.next();
        }
        11 if st.waited(500) => {
            let expect = ctx(|c| c.month).map(|(y, m)| if m == 12 { (y + 1, 1) } else { (y, m + 1) });
            st.check("page_down_next_month", sh.center_month_shown() == expect, format!("{:?}", sh.center_month_shown()));
            let id = ctx(|c| c.toast_id).unwrap_or(-1);
            sh.dismiss_ids(&[id]);
            st.next();
        }
        12 if st.waited(600) => {
            let id = ctx(|c| c.toast_id).unwrap_or(-1);
            st.check("dismiss_removes_notification", !sh.center_ids().contains(&id) && !visible_ids(sh).contains(&id), "");
            key(VK_ESCAPE);
            st.goto(QUICK + KEYS);
        }
        KEYS if st.waited(500) => {
            sh.close_center();
            let vol = sh.indicators.as_ref().and_then(|i| i.volume).map(|v| (v.level, v.muted));
            ctx(|c| c.volume = vol);
            if sh.mode == Mode::Shell && vol.is_some() {
                send(&[key_event(VK_VOLUME_UP, false), key_event(VK_VOLUME_UP, true)]);
                st.next();
            } else {
                log::info("volume key steps skipped (dev mode: explorer owns those keys, or no audio device)");
                st.goto(QUICK + DONE);
            }
        }
        14 if st.waited(900) => {
            let before = ctx(|c| c.volume);
            let now = sh.indicators.as_ref().and_then(|i| i.volume).map(|v| (v.level, v.muted));
            let raised = match (before, now) {
                (Some((b, bm)), Some((n, nm))) => n > b + 0.005 || (b >= 0.99 && n >= 0.99) || (bm && !nm),
                _ => false,
            };
            st.check("volume_key_raises_volume", raised, format!("{before:?} -> {now:?}"));
            st.check("volume_key_shows_osd", sh.osd_visible(), "");
            st.shot(sh, "67-volume-osd");
            send(&[key_event(VK_VOLUME_DOWN, false), key_event(VK_VOLUME_DOWN, true)]);
            st.next();
        }
        15 if st.waited(600) => {
            if let (Some((level, muted)), Some(ind)) = (ctx(|c| c.volume), sh.indicators.as_mut()) {
                ind.set_volume(level);
                ind.set_muted(muted);
            }
            st.goto(QUICK + DONE);
        }
        DONE => {
            sh.close_flyout();
            sh.close_center();
            sh.close_all_toasts();
            st.goto(AFTER);
        }
        _ => {}
    }
}
