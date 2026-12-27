//! Self-test stage: the download manager in the shell (M23).
//!
//! What wex-downloads.exe sends the controller, sent here as it would:
//! progress puts a download activity on the island (it opens with Pause
//! and Open) and fills the taskbar button of the window it names; paused
//! it says so; a finished download raises a toast with Open and Show in
//! folder; "select:PATH" opens its folder with the file selected; and the
//! island goes when nothing moves. The download manager's own self-test
//! does the downloading.

use std::cell::RefCell;
use std::path::PathBuf;

use windows::Win32::Foundation::HWND;
use windows::Win32::System::DataExchange::COPYDATASTRUCT;

use wex_core::downloads::{self as dl, Finished, Progress};
use wex_core::island::Kind;

use super::selftest::{SelfTest, AFTER, M23};
use super::shell::Shell;
use super::sysactions;

#[derive(Default)]
struct Ctx {
    root: PathBuf,
    folder: Option<HWND>,
    shown: Option<HWND>,
}

thread_local! {
    static CTX: RefCell<Ctx> = RefCell::new(Ctx::default());
}

fn ctx<R>(f: impl FnOnce(&mut Ctx) -> R) -> R {
    CTX.with(|c| f(&mut c.borrow_mut()))
}

fn send(sh: &mut Shell, kind: usize, data: &[u8]) -> bool {
    let cds = COPYDATASTRUCT { dwData: kind, cbData: data.len() as u32, lpData: data.as_ptr() as *mut _ };
    match sh.downloads_copydata(&cds) {
        Some(ok) => ok,
        None => sh.open_copydata(&cds),
    }
}

fn progress(hwnd: HWND, active: u32, done: u64, paused: bool) -> Progress {
    Progress {
        hwnd: hwnd.0 as u64,
        active,
        done,
        total: 4_000_000,
        speed: if active > 0 { 750_000 } else { 0 },
        name: "ubuntu-24.04-desktop.iso".into(),
        paused,
    }
}

pub fn step(sh: &mut Shell, st: &mut SelfTest) {
    let n = st.step - M23;
    match n {
        0 if st.waited(500) => {
            sh.close_flyout();
            sh.close_center();
            sh.hide_start();
            sh.close_menu();
            let root = st.dir.join("m23");
            let _ = std::fs::remove_dir_all(&root);
            let _ = std::fs::create_dir_all(&root);
            let _ = std::fs::write(root.join("ubuntu-24.04-desktop.iso"), vec![0u8; 4096]);
            // Stands in for the download manager's window: one on the taskbar.
            let folder = sh.open_folder_window(&root.to_string_lossy());
            ctx(|c| {
                c.root = root;
                c.folder = folder;
            });
            st.next();
        }
        1 if st.waited(1200) => {
            let Some(folder) = ctx(|c| c.folder) else {
                st.check("downloads_island", false, "no window to stand in");
                st.goto(M23 + 90);
                return;
            };
            let ok = send(sh, dl::COPYDATA_PROGRESS, &progress(folder, 2, 1_000_000, false).encode());
            st.check("downloads_progress_taken", ok, "");
            st.next();
        }
        2 if st.waited(600) => {
            let folder = ctx(|c| c.folder).unwrap_or_default();
            let on = sh.island.model.has(Kind::Download);
            let said = sh.island_view().describe(Kind::Download);
            st.check(
                "downloads_island",
                !sh.cfg.island.enabled || (on && said.contains("ubuntu-24.04-desktop.iso") && said.contains("25%")),
                format!("live {on}: {said:?}"),
            );
            let bar = sh.downloads.bar_for(folder.0 as u64, super::mat::now());
            st.check("downloads_taskbar_button_fills", bar == Some((Some(0.25), false)), format!("{bar:?}"));
            st.shot(sh, "m23-taskbar-button");
            if on {
                sh.island.model.open(Some(Kind::Download));
                sh.island_morph(super::mat::now());
            }
            st.next();
        }
        3 if st.waited(900) => {
            st.shot(sh, "m23-island-open");
            // Everything paused from the island: it says so.
            let folder = ctx(|c| c.folder).unwrap_or_default();
            send(sh, dl::COPYDATA_PROGRESS, &progress(folder, 0, 1_500_000, true).encode());
            st.next();
        }
        4 if st.waited(500) => {
            let folder = ctx(|c| c.folder).unwrap_or_default();
            let on = sh.island.model.has(Kind::Download);
            let (what, _) = sh.island_view().compact_text(Kind::Download);
            let bar = sh.downloads.bar_for(folder.0 as u64, super::mat::now());
            st.check(
                "downloads_paused",
                (!sh.cfg.island.enabled || (on && what == "Downloads paused")) && bar.is_some_and(|b| b.1),
                format!("live {on}: {what:?}, bar {bar:?}"),
            );
            st.shot(sh, "m23-island-paused");
            sh.island.model.open(None);
            // A download finishes.
            let path = ctx(|c| c.root.join("ubuntu-24.04-desktop.iso")).to_string_lossy().into_owned();
            send(sh, dl::COPYDATA_FINISHED, &Finished { path, size: 4_000_000 }.encode());
            st.next();
        }
        5 if st.waited(800) => {
            let toast = sh.quick.toasts.iter().find(|t| t.n.app == super::downloads::LOCAL_APP).map(|t| t.n.clone());
            let actions: Vec<String> =
                toast.as_ref().map(|n| n.toast.actions.iter().map(|a| a.content.clone()).collect()).unwrap_or_default();
            st.check(
                "downloads_finished_toast",
                !sh.toasts_enabled()
                    || (actions == ["Open", "Show in folder"] && toast.as_ref().is_some_and(|n| n.toast.title == "Download finished")),
                format!("{:?} {actions:?}", toast.as_ref().map(|n| (&n.toast.title, &n.toast.body))),
            );
            st.shot(sh, "m23-finished-toast");
            // Nothing moves any more: the island lets it go.
            let folder = ctx(|c| c.folder).unwrap_or_default();
            let mut p = progress(folder, 0, 4_000_000, false);
            p.done = 4_000_000;
            send(sh, dl::COPYDATA_PROGRESS, &p.encode());
            st.next();
        }
        6 if st.waited(600) => {
            let on = sh.island.model.has(Kind::Download);
            st.check("downloads_island_ends", !on, format!("live {on}"));
            // Show in folder, as the download manager asks for it.
            let before: Vec<HWND> = sh.folders.iter().map(|f| f.hwnd).collect();
            let path = ctx(|c| c.root.join("ubuntu-24.04-desktop.iso")).to_string_lossy().into_owned();
            let units: Vec<u8> = format!("select:{path}").encode_utf16().flat_map(|u| u.to_le_bytes()).collect();
            let ok = send(sh, super::openfolder::COPYDATA_OPEN, &units);
            let shown = sh.folders.iter().map(|f| f.hwnd).find(|h| !before.contains(h));
            ctx(|c| c.shown = shown);
            st.check("downloads_show_in_folder_opens", ok && shown.is_some(), format!("{ok} {shown:?}"));
            st.next();
        }
        7 if st.waited(1500) => {
            let shown = ctx(|c| c.shown);
            let (loc, sel) = shown.and_then(|h| sh.fm(h)).map(|f| (f.tab().loc.clone(), f.tab().selected_keys())).unwrap_or_default();
            let root = ctx(|c| c.root.to_string_lossy().into_owned());
            st.check(
                "downloads_show_in_folder_selects",
                loc.eq_ignore_ascii_case(&root) && sel.iter().any(|k| k.to_lowercase().ends_with("ubuntu-24.04-desktop.iso")),
                format!("{loc} {sel:?}"),
            );
            st.goto(M23 + 90);
        }
        90 => {
            for h in ctx(|c| [c.folder.take(), c.shown.take()]).into_iter().flatten() {
                sysactions::close(h);
            }
            sh.downloads = Default::default();
            st.goto(AFTER);
        }
        _ => {}
    }
}
