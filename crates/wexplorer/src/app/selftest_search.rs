//! Self-test stage: instant file search (M13c). New files in Documents
//! turn up in the index within moments; typing their tag into Start lists
//! them under "Files" and opens a found folder; searching in a folder
//! window lists matches from every folder below it, and Back returns.

use std::cell::RefCell;
use std::path::PathBuf;
use std::time::Duration;

use wex_core::files::nav;
use wex_core::findex::proto::Request;
use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::UI::WindowsAndMessaging::{PostMessageW, WM_CLOSE};

use super::selftest::{SelfTest, M13D, SEARCH};
use super::shell::Shell;
use super::startmenu::{Found, Row, Target, View};

#[derive(Default)]
struct Ctx {
    tag: String,
    root: Option<PathBuf>,
    tries: u32,
    folder: Option<HWND>,
    opened: Option<HWND>,
}

thread_local! {
    static CTX: RefCell<Ctx> = RefCell::new(Ctx::default());
}

fn ctx<R>(f: impl FnOnce(&mut Ctx) -> R) -> R {
    CTX.with(|c| f(&mut c.borrow_mut()))
}

fn close(h: Option<HWND>) {
    if let Some(h) = h {
        unsafe {
            let _ = PostMessageW(Some(h), WM_CLOSE, WPARAM(0), LPARAM(0));
        }
    }
}

fn same(a: &str, b: &str) -> bool {
    a.trim_end_matches('\\').eq_ignore_ascii_case(b.trim_end_matches('\\'))
}

/// The folder window showing `loc`, other than `except`.
fn window_at(sh: &Shell, loc: &str, except: Option<HWND>) -> Option<HWND> {
    sh.folders.iter().find(|f| Some(f.hwnd) != except && same(&f.tab().loc, loc)).map(|f| f.hwnd)
}

pub fn step(sh: &mut Shell, st: &mut SelfTest) {
    let s = st.step - SEARCH;
    match s {
        0 if st.waited(500) => {
            sh.close_flyout();
            sh.close_center();
            sh.hide_start();
            let tag = format!("wexq{}", std::process::id() ^ (std::time::UNIX_EPOCH.elapsed().map(|d| d.as_millis() as u32).unwrap_or(7)));
            let root = super::paths::user_profile().join("Documents").join(format!("wex-selftest-search-{tag}"));
            let made = std::fs::create_dir_all(root.join("sub").join("deeper"))
                .and_then(|_| std::fs::write(root.join("sub").join("deeper").join(format!("{tag}-needle.txt")), b"needle"))
                .and_then(|_| std::fs::write(root.join(format!("{tag}-plan.docx")), b""))
                .and_then(|_| std::fs::create_dir_all(root.join(format!("{tag}-folder"))));
            if let Err(e) = made {
                st.check("file_index_finds_new_files", false, format!("cannot make the test files: {e}"));
                return st.goto(SEARCH + 90);
            }
            ctx(|c| *c = Ctx { tag, root: Some(root), ..Default::default() });
            st.next();
        }
        // Ask the index every half second until all three show up.
        1 if st.waited(500) => {
            let tag = ctx(|c| c.tag.clone());
            let req = Request { q: tag.clone(), scope: None, limit: 20 };
            let got = wex_win::search::query(&req, Duration::from_secs(2));
            let n = got.as_ref().map(|r| r.hits.len()).unwrap_or(0);
            let tries = ctx(|c| {
                c.tries += 1;
                c.tries
            });
            if n >= 3 || tries >= 60 {
                let detail = match &got {
                    Ok(r) => format!(
                        "{n} hits after {tries} tries ({:.1} ms; ready {}, {} names, {}): {:?}",
                        r.ms,
                        r.ready,
                        r.entries,
                        r.mode,
                        r.hits.iter().map(|h| h.path.as_str()).collect::<Vec<_>>()
                    ),
                    Err(e) => format!("no index after {tries} tries: {e}"),
                };
                st.check("file_index_finds_new_files", n >= 3, detail);
                if n < 3 {
                    return st.goto(SEARCH + 90);
                }
                sh.show_start(false);
                st.next();
            } else {
                st.restart();
            }
        }
        2 if st.waited(900) => {
            // Typing is tested elsewhere; here the query goes straight in,
            // whatever has the keyboard.
            let tag = ctx(|c| c.tag.clone());
            if let Some(start) = sh.start.as_mut() {
                start.textbox.edit.set_text(&tag);
            }
            sh.start_search();
            st.next();
        }
        3 if st.waited(1500) => {
            let tag = ctx(|c| c.tag.clone());
            let Some(start) = sh.start.as_ref() else {
                st.check("start_search_shows_files", false, "no Start");
                return st.goto(SEARCH + 10);
            };
            let files: Vec<(usize, usize)> = start
                .rows
                .iter()
                .enumerate()
                .filter_map(|(i, r)| match r {
                    Row::Item(Found::File(k)) => Some((i, *k)),
                    _ => None,
                })
                .collect();
            let names: Vec<String> = files.iter().filter_map(|&(_, k)| start.file_hits.get(k)).map(|h| h.path.clone()).collect();
            st.check(
                "start_search_shows_files",
                start.view == View::Search && files.len() >= 3 && start.file_query == tag,
                format!("view {:?}, query {:?}, files {names:?}", start.view, start.file_query),
            );
            st.check("start_files_fast", start.file_ms > 0.0 && start.file_ms < 150.0, format!("{:.1} ms", start.file_ms));
            st.shot(sh, "90-start-files");
            let folder =
                files.iter().find(|&&(_, k)| start.file_hits.get(k).is_some_and(|h| h.dir && h.path.ends_with("-folder"))).map(|&(i, _)| i);
            match folder {
                Some(i) => {
                    sh.start_activate(Target::Row(i), false);
                    st.next();
                }
                None => {
                    st.check("start_opens_found_folder", false, "no folder among the files");
                    st.goto(SEARCH + 10);
                }
            }
        }
        4 if st.waited(1500) => {
            let (tag, root) = ctx(|c| (c.tag.clone(), c.root.clone().unwrap_or_default()));
            let want = root.join(format!("{tag}-folder")).display().to_string();
            let h = window_at(sh, &want, None);
            st.check("start_opens_found_folder", h.is_some(), format!("wanted a window at {want}"));
            close(h);
            st.goto(SEARCH + 10);
        }
        10 if st.waited(800) => {
            sh.hide_start();
            let root = ctx(|c| c.root.clone().unwrap_or_default()).display().to_string();
            let h = sh.open_folder_window(&root);
            ctx(|c| c.folder = h);
            if h.is_none() {
                st.check("files_search_finds_below", false, "no folder window");
                return st.goto(SEARCH + 90);
            }
            st.next();
        }
        11 if st.waited(1500) => {
            let Some(h) = ctx(|c| c.folder) else { return st.goto(SEARCH + 90) };
            let tag = ctx(|c| c.tag.clone());
            if let Some(fw) = sh.fm(h) {
                fw.search.edit.set_text(&tag);
            }
            sh.fm_search_everywhere(h);
            st.next();
        }
        12 if st.waited(1500) => {
            let Some(h) = ctx(|c| c.folder) else { return st.goto(SEARCH + 90) };
            let (tag, root) = ctx(|c| (c.tag.clone(), c.root.clone().unwrap_or_default()));
            let needle = root.join("sub").join("deeper").join(format!("{tag}-needle.txt")).display().to_string();
            let (loc, keys, error) = match sh.fm(h) {
                Some(fw) => {
                    let t = fw.tab();
                    (t.loc.clone(), t.all.iter().map(|e| e.key.clone()).collect::<Vec<_>>(), t.error.clone())
                }
                None => (String::new(), Vec::new(), None),
            };
            let in_results = nav::parse_search(&loc).is_some_and(|(scope, q)| same(scope, &root.display().to_string()) && q == tag);
            st.check(
                "files_search_finds_below",
                in_results && keys.iter().any(|k| same(k, &needle)) && keys.len() >= 3,
                format!("location {loc:?}, error {error:?}, entries {keys:?}"),
            );
            st.shot(sh, "91-files-search");
            sh.fm_back(h);
            st.next();
        }
        13 if st.waited(1200) => {
            let Some(h) = ctx(|c| c.folder) else { return st.goto(SEARCH + 90) };
            let root = ctx(|c| c.root.clone().unwrap_or_default()).display().to_string();
            let loc = sh.fm(h).map(|fw| fw.tab().loc.clone()).unwrap_or_default();
            st.check("files_search_back_returns", same(&loc, &root), format!("back at {loc:?}"));
            st.goto(SEARCH + 90);
        }
        90 => {
            sh.hide_start();
            let (folder, opened, root) = ctx(|c| (c.folder.take(), c.opened.take(), c.root.clone()));
            close(folder);
            close(opened);
            if let Some(root) = root {
                let _ = std::fs::remove_dir_all(root);
            }
            st.next();
        }
        91 if st.waited(800) => st.goto(M13D),
        _ => {}
    }
}
