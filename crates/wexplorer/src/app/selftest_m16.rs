//! Self-test stage: per-monitor taskbars, richer notifications, snap
//! groups and assist, and the Bluetooth and Cast pages (M16). A stand-in
//! second monitor (a region of the real one) gets its own edge, style,
//! clock and search button from `[taskbar.monitors.SIMULATED]`; Settings'
//! monitors card writes those settings. A PowerShell toast with a header,
//! green and red buttons and a bound progress bar is grouped under its
//! header in the notification center, and follows the app's updates.

use std::cell::RefCell;
use std::collections::HashSet;
use std::path::{Path, PathBuf};

use wex_core::config::{Config, Edge, TaskbarStyle};
use wex_core::geom::PxRect;
use wex_core::settings::PageId;
use wex_win::window;

use super::launch::{self, Origin};
use super::log;
use super::selftest::{SelfTest, AFTER, M16};
use super::settings::{STYLE_CHIP, TOGGLE_CHIP};
use super::shell::Shell;
use super::taskbar::look_of;

const BARS: u32 = 0;
const NOTE: u32 = 20;
const AUMID: &str = r"{1AC14E77-02E7-4E5D-B744-2EB1AE5198B7}\WindowsPowerShell\v1.0\powershell.exe";
const HEADER: &str = "wexplorer header test";
const DONE: u32 = 90;

#[derive(Default)]
struct Ctx {
    /// The config before the steps changed it.
    raw: Option<Config>,
    settings: Option<windows::Win32::Foundation::HWND>,
    before: HashSet<i64>,
    note: Option<i64>,
    /// Whether Windows' toast history gave the bound values.
    history: Option<bool>,
}

/// A toast with a header, styled buttons and a progress bar bound to
/// values, shown at 20 % and updated to 80 % a few seconds later.
fn bound_script(dir: &Path) -> PathBuf {
    let path = dir.join("toast-bound.ps1");
    let xml = format!(
        r#"<toast launch="wex-m16" duration="long"><header id="wex-m16" title="{HEADER}" arguments="header"/><visual><binding template="ToastGeneric"><text>Uploading report.pdf</text><text>A bound progress bar.</text><progress title="{{file}}" status="Uploading" value="{{progressValue}}" valueStringOverride="{{count}}"/></binding></visual><actions><action content="Keep" arguments="keep" activationType="background" hint-buttonStyle="Success"/><action content="Stop" arguments="stop" activationType="background" hint-buttonStyle="Critical"/></actions></toast>"#
    );
    let script = format!(
        r#"[Windows.UI.Notifications.ToastNotificationManager, Windows.UI.Notifications, ContentType = WindowsRuntime] | Out-Null
[Windows.Data.Xml.Dom.XmlDocument, Windows.Data.Xml.Dom.XmlDocument, ContentType = WindowsRuntime] | Out-Null
$xml = New-Object Windows.Data.Xml.Dom.XmlDocument
$xml.LoadXml('{xml}')
$t = [Windows.UI.Notifications.ToastNotification]::new($xml)
$t.Tag = 'bound'
$t.Group = 'selftest'
$d = [Windows.UI.Notifications.NotificationData]::new()
$d.Values['progressValue'] = '0.2'
$d.Values['count'] = '1 of 5'
$d.Values['file'] = 'report.pdf'
$d.SequenceNumber = 1
$t.Data = $d
$n = [Windows.UI.Notifications.ToastNotificationManager]::CreateToastNotifier('{AUMID}')
$n.Show($t)
Start-Sleep -Seconds 8
$u = [Windows.UI.Notifications.NotificationData]::new()
$u.Values['progressValue'] = '0.8'
$u.Values['count'] = '4 of 5'
$u.Values['file'] = 'report.pdf'
$u.SequenceNumber = 2
$r = $n.Update($u, 'bound', 'selftest')
"update: $r" | Out-File -FilePath '{out}' -Encoding utf8
"#,
        out = dir.join("toast-bound.txt").display()
    );
    let _ = std::fs::write(&path, script);
    path
}

fn visible(sh: &Shell) -> Vec<wex_core::toast::Notification> {
    sh.quick.notifications.as_ref().map(|n| n.visible()).unwrap_or_default()
}

thread_local! {
    static CTX: RefCell<Ctx> = RefCell::new(Ctx::default());
}

fn ctx<R>(f: impl FnOnce(&mut Ctx) -> R) -> R {
    CTX.with(|c| f(&mut c.borrow_mut()))
}

pub fn step(sh: &mut Shell, st: &mut SelfTest) {
    let n = st.step - M16;
    match n {
        // Per-monitor taskbars: a stand-in monitor with its own settings.
        BARS => {
            ctx(|c| c.raw = Some(sh.cfg_raw.clone()));
            let mut raw = sh.cfg_raw.clone();
            raw.taskbar.position = Edge::Bottom;
            raw.taskbar.style = TaskbarStyle::Islands;
            raw.taskbar.search_button = true;
            raw.taskbar.clock_on_all = true;
            raw.taskbar.monitors.insert(
                "SIMULATED".into(),
                wex_core::config::MonitorBar {
                    position: Some("top".into()),
                    style: Some("bar".into()),
                    clock: Some(false),
                    search_button: Some(false),
                    ..Default::default()
                },
            );
            sh.set_config(raw);
            sh.position_taskbar();
            let Some(mon) = window::primary_monitor() else {
                st.check("per_monitor_bar", false, "no monitor");
                return st.goto(M16 + BARS + 10);
            };
            let b = mon.bounds;
            sh.add_simulated_bar(PxRect::new(b.left, b.top, b.right, b.top + b.height() / 2));
            st.next();
        }
        1 if st.waited(1200) => {
            let sim = sh.bars.iter().find(|b| b.monitor.is_some_and(|m| m.simulated)).map(|b| {
                (b.edge, b.look.style, b.look.clock, b.clock.0.is_empty(), b.last_layout.as_ref().map(|l| l.search.is_some()), b.rect)
            });
            let main = (
                sh.taskbar.edge,
                sh.taskbar.look.style,
                sh.taskbar.clock.0.is_empty(),
                sh.taskbar.last_layout.as_ref().map(|l| l.search.is_some()),
            );
            st.check(
                "monitor_bar_own_edge_and_style",
                sim.is_some_and(|(e, s, ..)| e == Edge::Top && s == TaskbarStyle::Bar),
                format!("stand-in {sim:?}"),
            );
            st.check(
                "monitor_bar_no_clock_no_search",
                sim.is_some_and(|(_, _, clock, empty, search, _)| !clock && empty && search != Some(true)),
                format!("stand-in {sim:?}"),
            );
            st.check(
                "main_bar_keeps_its_settings",
                main.0 == Edge::Bottom && main.1 == TaskbarStyle::Islands && !main.2 && main.3 == Some(true),
                format!("main {main:?}"),
            );
            st.shot(sh, "m16-01-per-monitor-taskbar");
            // Hidden: real monitors set to `show = false` get no bar at all.
            let mut raw = sh.cfg_raw.clone();
            if let Some(m) = raw.taskbar.monitors.get_mut("SIMULATED") {
                m.show = Some(false);
            }
            sh.set_config(raw);
            let sim_mon = sh.bars.iter().find_map(|b| b.monitor.filter(|m| m.simulated));
            st.check(
                "monitor_bar_can_be_hidden",
                sim_mon.is_some_and(|m| !look_of(&sh.cfg, Some(m)).show) && look_of(&sh.cfg, None).show,
                format!("{:?}", sh.cfg.taskbar.monitors.get("SIMULATED")),
            );
            sh.remove_simulated_bars();
            if let Some(raw) = ctx(|c| c.raw.clone()) {
                sh.set_config(raw);
                sh.position_taskbar();
            }
            st.goto(M16 + BARS + 10);
        }
        // Settings: the monitors card writes a monitor's own settings.
        10 => {
            let h = sh.open_settings(Some(PageId::Taskbar));
            ctx(|c| c.settings = h);
            st.next();
        }
        11 if st.waited(1200) => {
            let h = ctx(|c| c.settings);
            if let Some(h) = h {
                if let Some(sw) = sh.sw(h) {
                    let to = sw.edges_card.y - 40.0;
                    sw.scroll = to.max(0.0);
                    sw.clamp_scroll();
                }
                super::shell::invalidate(h);
            }
            let dock = sh.set_monitor_chip("DISPLAY9", STYLE_CHIP + 3);
            let clock = sh.set_monitor_chip("DISPLAY9", TOGGLE_CHIP + 1);
            let left = sh.set_monitor_chip("DISPLAY9", 3);
            let look = sh.cfg.taskbar.look_for(Some("DISPLAY9"));
            st.check(
                "settings_writes_monitor_settings",
                dock && clock && left && look.style == TaskbarStyle::Dock && !look.clock && look.edge == Edge::Left,
                format!("{look:?} {:?}", sh.cfg.taskbar.monitors.get("DISPLAY9")),
            );
            st.next();
        }
        12 if st.waited(800) => {
            st.shot(sh, "m16-02-settings-monitors");
            // Back to the main settings.
            sh.set_monitor_chip("DISPLAY9", STYLE_CHIP);
            sh.set_monitor_chip("DISPLAY9", TOGGLE_CHIP + 1);
            sh.set_monitor_chip("DISPLAY9", 0);
            let main = sh.cfg.taskbar.look_for(None);
            let look = sh.cfg.taskbar.look_for(Some("DISPLAY9"));
            st.check(
                "settings_monitor_back_to_same",
                look.style == main.style && look.edge == main.edge && look.clock == sh.cfg.taskbar.clock_on_all,
                format!("{look:?}"),
            );
            if let Some(h) = ctx(|c| c.settings.take()) {
                unsafe {
                    use windows::Win32::Foundation::{LPARAM, WPARAM};
                    use windows::Win32::UI::WindowsAndMessaging::{PostMessageW, WM_CLOSE};
                    let _ = PostMessageW(Some(h), WM_CLOSE, WPARAM(0), LPARAM(0));
                }
            }
            st.goto(M16 + NOTE);
        }
        // Richer notifications: a header, styled buttons, bound progress.
        NOTE if st.waited(800) => {
            sh.close_flyout();
            sh.close_center();
            sh.close_all_toasts();
            if !sh.quick.notifications.as_ref().is_some_and(|n| n.snapshot().ready) {
                if st.waited(15_000) {
                    st.check("toast_header_and_styles", false, "the notification store was not read");
                    st.goto(M16 + DONE);
                }
                return;
            }
            let before = visible(sh).iter().map(|n| n.id).collect();
            ctx(|c| c.before = before);
            let script = bound_script(&st.dir);
            let args = format!("-NoProfile -ExecutionPolicy Bypass -WindowStyle Hidden -File \"{}\"", script.display());
            launch::spawn(launch::request("powershell.exe", &args, Origin::SelfTest), sh.controller);
            st.next();
        }
        21 => {
            let before = ctx(|c| c.before.clone());
            let fresh = visible(sh).into_iter().find(|n| !before.contains(&n.id) && n.app == AUMID && n.tag == "bound");
            if let Some(n) = fresh {
                use wex_core::toast::ButtonStyle;
                let t = &n.toast;
                let styles: Vec<ButtonStyle> = t.actions.iter().map(|a| a.style).collect();
                st.check(
                    "toast_header_and_styles",
                    t.header.as_ref().is_some_and(|h| h.id == "wex-m16" && h.title == HEADER)
                        && styles == [ButtonStyle::Success, ButtonStyle::Critical]
                        && t.bound
                        && t.progress.is_some(),
                    format!("header {:?}, styles {styles:?}, bound {}, progress {:?}", t.header, t.bound, t.progress),
                );
                let history = super::notify::bound_data(&n.app, &n.tag, &n.group);
                log::info(&format!("toast history for bound values: {history:?}"));
                ctx(|c| {
                    c.note = Some(n.id);
                    c.history = Some(history.is_some());
                });
                st.next();
            } else if st.waited(40_000) {
                st.check("toast_header_and_styles", false, "the toast was not in the store after 40 s");
                st.goto(M16 + DONE);
            }
        }
        22 if st.waited(1500) => {
            st.shot(sh, "m16-03-toast-bound");
            st.next();
        }
        // The app updates the values after 8 s: the pop-up and the list follow.
        23 => {
            let id = ctx(|c| c.note).unwrap_or(-1);
            let n = visible(sh).into_iter().find(|n| n.id == id);
            let value = n.as_ref().and_then(|n| n.toast.progress.as_ref()).and_then(|p| p.value);
            let history = ctx(|c| c.history).unwrap_or(false);
            if value.is_some_and(|v| (v - 0.8).abs() < 0.01) {
                let text = n.as_ref().and_then(|n| n.toast.progress.as_ref()).map(|p| p.value_text.clone()).unwrap_or_default();
                st.check("toast_bound_progress_updates", text == "4 of 5", format!("value {value:?}, text {text:?}"));
                st.next();
            } else if st.waited(30_000) {
                // Windows can keep its toast history from other apps: then a
                // bound bar is drawn as still running, never as empty.
                let done = std::fs::read_to_string(st.dir.join("toast-bound.txt")).unwrap_or_default();
                st.check(
                    "toast_bound_progress_updates",
                    !history && value.is_none(),
                    format!("value {value:?}, history answered {history}, script: {}", done.trim()),
                );
                st.next();
            }
        }
        24 if st.waited(800) => {
            sh.close_all_toasts();
            sh.open_center();
            st.next();
        }
        25 if st.waited(1200) => {
            let groups = sh.center_groups();
            st.check("center_groups_by_header", groups.iter().any(|g| g.starts_with(HEADER)), format!("{groups:?}"));
            st.shot(sh, "m16-04-center-header");
            sh.close_center();
            st.goto(M16 + DONE);
        }
        DONE if st.waited(600) => {
            if let Some(raw) = ctx(|c| c.raw.take()) {
                sh.set_config(raw);
                sh.position_taskbar();
            }
            st.next();
        }
        91 if st.waited(600) => st.goto(AFTER),
        _ => {}
    }
}
