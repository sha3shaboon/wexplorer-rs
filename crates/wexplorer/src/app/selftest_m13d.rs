//! Self-test stage: notifications and accessibility (M13d). A PowerShell
//! toast with pictures, a progress bar and a reply box pops up with all of
//! them; a click in the reply box, typing and Enter send the reply with the
//! text. A stand-in for one of Windows' own pop-ups is hidden as soon as it
//! shows. A screen reader reads Start's search box through the text
//! pattern, finds a word in it and selects it.

use std::cell::RefCell;
use std::collections::HashSet;
use std::path::{Path, PathBuf};

use windows::Win32::UI::Input::KeyboardAndMouse::VK_RETURN;

use super::launch::{self, Origin};
use super::selftest::{click_at, key, type_text, SelfTest, AFTER, M13D};
use super::selftest_m8::{ask_uia, hex, uia_answer};
use super::shell::Shell;

const AUMID: &str = r"{1AC14E77-02E7-4E5D-B744-2EB1AE5198B7}\WindowsPowerShell\v1.0\powershell.exe";
const TITLE: &str = "wexplorer reply test";
const REPLY: &str = "hello wex";
const POPUP: u32 = 20;
const TEXT: u32 = 30;
const DONE: u32 = 90;
const SEARCH_BOX: &str = "Search apps, settings and documents";

#[derive(Default)]
struct Ctx {
    before: HashSet<i64>,
    id: Option<i64>,
    nudged: bool,
    hidden: u32,
}

thread_local! {
    static CTX: RefCell<Ctx> = RefCell::new(Ctx::default());
}

fn ctx<R>(f: impl FnOnce(&mut Ctx) -> R) -> R {
    CTX.with(|c| f(&mut c.borrow_mut()))
}

/// `C:\a b\c.png` as `file:///C:/a%20b/c.png`.
fn file_url(p: &Path) -> String {
    format!("file:///{}", p.display().to_string().replace('\\', "/").replace(' ', "%20"))
}

fn toast_script(dir: &Path, picture: &Path) -> PathBuf {
    let path = dir.join("toast-reply.ps1");
    let pic = file_url(picture);
    let xml = format!(
        r#"<toast launch="wex-m13d" duration="long"><visual><binding template="ToastGeneric"><text>{TITLE}</text><text>Pictures, progress and a reply box.</text><image placement="appLogoOverride" hint-crop="circle" src="{pic}"/><image placement="hero" src="{pic}"/><image src="{pic}"/><progress title="Copying" status="Halfway there" value="0.5" valueStringOverride="5 of 10 files"/></binding></visual><actions><input id="reply" type="text" placeHolderContent="Type a reply"/><action content="Send" arguments="send" activationType="background" hint-inputId="reply"/><action content="Later" arguments="later" activationType="background"/></actions></toast>"#
    );
    let script = format!(
        r#"[Windows.UI.Notifications.ToastNotificationManager, Windows.UI.Notifications, ContentType = WindowsRuntime] | Out-Null
[Windows.Data.Xml.Dom.XmlDocument, Windows.Data.Xml.Dom.XmlDocument, ContentType = WindowsRuntime] | Out-Null
$xml = New-Object Windows.Data.Xml.Dom.XmlDocument
$xml.LoadXml('{xml}')
$t = [Windows.UI.Notifications.ToastNotification]::new($xml)
$t.Tag = 'reply'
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
    let s = st.step - M13D;
    match s {
        0 if st.waited(500) => {
            sh.close_flyout();
            sh.close_center();
            sh.hide_start();
            sh.close_all_toasts();
            ctx(|c| *c = Ctx::default());
            let ready = sh.quick.notifications.as_ref().is_some_and(|n| n.snapshot().ready);
            // An earlier screenshot is the picture.
            let picture = st.screenshots.first().map(|f| st.dir.join(f));
            match picture {
                Some(picture) if ready => {
                    let before: HashSet<i64> = visible_ids(sh).into_iter().collect();
                    ctx(|c| c.before = before);
                    let script = toast_script(&st.dir, &picture);
                    let args = format!("-NoProfile -ExecutionPolicy Bypass -WindowStyle Hidden -File \"{}\"", script.display());
                    launch::spawn(launch::request("powershell.exe", &args, Origin::SelfTest), sh.controller);
                    st.next();
                }
                _ if st.waited(15_000) => {
                    st.check("toast_reply_parsed", false, format!("store ready {ready}, {} screenshots", st.screenshots.len()));
                    st.goto(M13D + POPUP);
                }
                _ => {}
            }
        }
        1 => {
            let before = ctx(|c| c.before.clone());
            let fresh = sh
                .quick
                .notifications
                .as_ref()
                .and_then(|n| n.visible().into_iter().find(|n| !before.contains(&n.id) && n.app == AUMID && n.toast.title == TITLE));
            if let Some(n) = fresh {
                let t = &n.toast;
                st.check(
                    "toast_reply_parsed",
                    t.hero.is_some()
                        && t.app_logo.is_some()
                        && t.logo_circle
                        && t.image.is_some()
                        && t.inputs.len() == 1
                        && t.progress.as_ref().is_some_and(|p| p.value == Some(0.5) && p.value_text == "5 of 10 files")
                        && t.bottom_actions().count() == 1,
                    format!(
                        "hero {:?}, logo {:?} (circle {}), image {:?}, {} inputs, progress {:?}, {} actions",
                        t.hero,
                        t.app_logo,
                        t.logo_circle,
                        t.image,
                        t.inputs.len(),
                        t.progress.as_ref().map(|p| (p.value, p.value_text.clone())),
                        t.actions.len()
                    ),
                );
                ctx(|c| c.id = Some(n.id));
                st.next();
            } else if st.waited(40_000) {
                st.check("toast_reply_parsed", false, "the toast was not in the store after 40 s");
                st.goto(M13D + POPUP);
            } else if st.waited(10_000) && !ctx(|c| c.nudged) {
                ctx(|c| c.nudged = true);
                if let Some(n) = &sh.quick.notifications {
                    n.store_changed();
                }
            }
        }
        2 if st.waited(900) => {
            let id = ctx(|c| c.id).unwrap_or(-1);
            if !sh.toasts_enabled() {
                return st.goto(M13D + POPUP);
            }
            let shape = sh.toast_shape(id);
            st.check(
                "toast_shows_pictures_progress_reply",
                shape.is_some_and(|(pics, progress, boxes, _)| pics == 3 && progress && boxes == 1),
                format!("(pictures, progress, reply boxes, height) {shape:?}"),
            );
            st.shot(sh, "95-toast-reply");
            match sh.toast_input_point(id, 0) {
                Some((_, x, y)) => {
                    click_at(x, y);
                    st.next();
                }
                None => {
                    st.check("toast_reply_sent", false, "no reply box on the pop-up");
                    st.goto(M13D + POPUP);
                }
            }
        }
        3 if st.waited(500) => {
            type_text(REPLY);
            st.next();
        }
        4 if st.waited(600) => {
            st.shot(sh, "96-toast-typed");
            key(VK_RETURN);
            st.next();
        }
        5 if st.waited(900) => {
            let id = ctx(|c| c.id).unwrap_or(-1);
            let got = sh.quick.last_reply.as_ref().map(|r| (r.id, r.args.clone(), r.inputs.clone()));
            st.check(
                "toast_reply_sent",
                got.as_ref().is_some_and(|(rid, args, inputs)| {
                    *rid == id && args == "send" && inputs.iter().any(|(k, v)| k == "reply" && v == REPLY)
                }),
                format!("{got:?}"),
            );
            st.check("toast_closes_after_reply", !sh.toast_ids().contains(&id), format!("pop-ups {:?}", sh.toast_ids()));
            st.goto(M13D + POPUP);
        }
        POPUP => {
            sh.close_all_toasts();
            ctx(|c| c.hidden = super::leftover::hidden());
            let _ = std::fs::remove_file(st.dir.join("popup-client.txt"));
            st.start_client("popup");
            st.next();
        }
        21 if st.waited(3500) => {
            let before = ctx(|c| c.hidden);
            let log = st.client_log("popup");
            let last = log.lines().rfind(|l| *l == "visible" || *l == "hidden").unwrap_or("nothing logged").to_owned();
            st.check(
                "leftover_popup_hidden",
                super::leftover::hidden() > before && last == "hidden",
                format!("{} hidden in all, the stand-in says {last:?}", super::leftover::hidden()),
            );
            st.goto(M13D + TEXT);
        }
        TEXT => {
            sh.show_start(true);
            if let Some(start) = sh.start.as_mut() {
                start.textbox.edit.set_text("hello world");
            }
            sh.start_search();
            st.next();
        }
        31 if st.waited(900) => {
            let Some(h) = sh.start.as_ref().map(|s| s.hwnd) else {
                st.check("uia_text_pattern", false, "no Start");
                return st.goto(M13D + DONE);
            };
            ask_uia(st, &[format!("hwnd {}", hex(h)), format!("text {SEARCH_BOX}")]);
            st.next();
        }
        32 => {
            if let Some(out) = uia_answer(st) {
                let line = out.lines().find(|l| l.starts_with("text ")).unwrap_or("no answer").to_owned();
                let sel = sh.start.as_ref().map(|s| s.textbox.sel_chars());
                st.check(
                    "uia_text_pattern",
                    line.ends_with(r#": "hello world" word "world" selected "world""#) && sel == Some((6, 11)),
                    format!("{line}; the box's selection {sel:?}"),
                );
                st.goto(M13D + DONE);
            } else if st.waited(15_000) {
                st.check("uia_text_pattern", false, format!("no answer from the UIA client: {:?}", st.client_log("uia")));
                st.goto(M13D + DONE);
            }
        }
        DONE => {
            sh.hide_start();
            sh.close_all_toasts();
            st.next();
        }
        91 if st.waited(600) => st.goto(AFTER),
        _ => {}
    }
}
