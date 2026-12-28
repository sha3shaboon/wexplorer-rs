//! Self-update from GitHub Releases: once a day (and from the palette's
//! "Check for updates"), ask the repository in `[update]` for its latest
//! release. A newer one is offered in a toast; Install downloads its zip,
//! checks it against the SHA-256 published with it, unpacks it and runs
//! its wexplorer-setup, which replaces the files in use; Restart starts
//! the new shell.
//!
//! Only GitHub is contacted, with the plain user agent "wexplorer".

use std::io::Write as _;
use std::path::{Path, PathBuf};

use sha2::{Digest, Sha256};
use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::UI::WindowsAndMessaging::{PostMessageW, WM_APP};

use wex_core::i18n::{tr, tr_fmt};
use wex_core::symbols;
use wex_core::tools::{self, Release};

use super::osd::OsdKind;
use super::shell::Shell;
use super::{http, log, paths};

/// News from the update worker (lParam: a `Box<News>`).
pub const WM_WEX_UPDATE: u32 = WM_APP + 0x66;

pub const VERSION: &str = env!("CARGO_PKG_VERSION");

pub enum News {
    /// The latest release, if newer than this one.
    Checked { asked: bool, result: Result<Option<Release>, String> },
    /// Installed (the tag), or why not.
    Installed(Result<String, String>),
}

#[derive(Default)]
pub struct UpdateState {
    /// A newer release, offered.
    pub offer: Option<Release>,
    /// A check or an install is under way.
    pub busy: bool,
    /// The last check's outcome, for the self-test and the log.
    pub last: Option<Result<Option<String>, String>>,
    /// Installed and waiting for a restart.
    pub installed: Option<String>,
    /// When the daily check next looks whether a day has passed.
    next_look: Option<std::time::Instant>,
}

fn dir() -> PathBuf {
    paths::state_dir().join("update")
}

fn stamp_file() -> PathBuf {
    paths::state_dir().join("update-checked.txt")
}

fn now_secs() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0)
}

fn post(notify: isize, news: News) {
    let raw = Box::into_raw(Box::new(news));
    unsafe {
        if PostMessageW(Some(HWND(notify as *mut _)), WM_WEX_UPDATE, WPARAM(0), LPARAM(raw as isize)).is_err() {
            drop(Box::from_raw(raw));
        }
    }
}

const ACCEPT: &str = "Accept: application/vnd.github+json\r\nX-GitHub-Api-Version: 2022-11-28\r\n";

/// The repository's latest release, if newer than this build.
fn latest(repo: &str) -> Result<Option<Release>, String> {
    let path = format!("/repos/{}/releases/latest", repo.trim().trim_matches('/'));
    let mut body = Vec::new();
    let status = http::get_with("api.github.com", &path, ACCEPT, 1 << 20, 10_000, &mut |b| {
        body.extend_from_slice(b);
        Ok(())
    })?;
    match status {
        200 => {}
        // No release yet, or the repository is private.
        404 => return Ok(None),
        s => return Err(format!("GitHub answered {s}")),
    }
    let r = tools::parse_release(&String::from_utf8_lossy(&body))?;
    Ok(tools::newer(VERSION, &r.tag).then_some(r))
}

fn fetch(url: &str, max: u64, sink: &mut dyn FnMut(&[u8]) -> Result<(), String>) -> Result<(), String> {
    let (host, path) = tools::split_url(url).ok_or_else(|| format!("not an https address: {url}"))?;
    match http::get_with(&host, &path, "", max, 30_000, sink)? {
        200 => Ok(()),
        s => Err(format!("{host} answered {s}")),
    }
}

/// Download, check and unpack `r`; run its setup. Returns the tag.
fn install(r: &Release, user_scope: bool) -> Result<String, String> {
    let zip = r.zip.as_ref().ok_or("the release has no Windows package")?;
    let sum = r.sha256.as_ref().ok_or("the release has no SHA-256 to check the package against")?;
    let mut text = Vec::new();
    fetch(&sum.url, 4096, &mut |b| {
        text.extend_from_slice(b);
        Ok(())
    })?;
    let want = tools::parse_sha256(&String::from_utf8_lossy(&text)).ok_or("the release's SHA-256 file is not a hash")?;
    let base = dir();
    let _ = std::fs::remove_dir_all(&base);
    std::fs::create_dir_all(&base).map_err(|e| format!("{}: {e}", base.display()))?;
    let file = base.join(&zip.name);
    let mut out = std::fs::File::create(&file).map_err(|e| format!("{}: {e}", file.display()))?;
    let mut hash = Sha256::new();
    let t0 = std::time::Instant::now();
    fetch(&zip.url, 2 << 30, &mut |b| {
        hash.update(b);
        out.write_all(b).map_err(|e| format!("write: {e}"))
    })?;
    drop(out);
    let got: String = hash.finalize().iter().map(|b| format!("{b:02x}")).collect();
    if got != want {
        let _ = std::fs::remove_file(&file);
        return Err(format!("the download does not match its SHA-256 ({got}, expected {want})"));
    }
    log::info(&format!("update: {} downloaded and checked in {:.1} s", zip.name, t0.elapsed().as_secs_f64()));
    let unpacked = base.join("files");
    wex_archive::extract(&file, &[], &unpacked, 0, &mut |_, _| true).map_err(|e| format!("unpack: {e}"))?;
    let setup = find_setup(&unpacked).ok_or("the package has no wexplorer-setup.exe")?;
    let mut cmd = std::process::Command::new(&setup);
    cmd.args(["--install", "--quiet"]);
    if user_scope {
        cmd.arg("--user");
    }
    let status = cmd.status().map_err(|e| format!("cannot start {}: {e}", setup.display()))?;
    match status.code() {
        Some(0) => Ok(r.tag.clone()),
        Some(1223) => Err("administrator rights were declined".into()),
        c => Err(format!("setup failed ({c:?}); see its log")),
    }
}

/// wexplorer-setup.exe at the top of `dir` or one folder down.
fn find_setup(dir: &Path) -> Option<PathBuf> {
    let direct = dir.join("wexplorer-setup.exe");
    if direct.is_file() {
        return Some(direct);
    }
    std::fs::read_dir(dir).ok()?.flatten().map(|e| e.path().join("wexplorer-setup.exe")).find(|p| p.is_file())
}

/// Installed for this account only (under %LOCALAPPDATA%).
fn user_scope() -> bool {
    let me = std::env::current_exe().unwrap_or_default().to_string_lossy().to_ascii_lowercase();
    let local = std::env::var("LOCALAPPDATA").unwrap_or_default().to_ascii_lowercase();
    !local.is_empty() && me.starts_with(&local)
}

impl Shell {
    /// Look for a newer release: when asked, or once a day.
    pub fn check_for_updates(&mut self, asked: bool) {
        let repo = self.cfg.update.repo.trim().to_owned();
        if repo.is_empty() || (!asked && !self.cfg.update.check) || self.update.busy {
            return;
        }
        if !asked {
            let now = std::time::Instant::now();
            if self.selftest.is_some() || self.update.next_look.is_some_and(|t| now < t) {
                return;
            }
            self.update.next_look = Some(now + std::time::Duration::from_secs(3600));
            let last = std::fs::read_to_string(stamp_file()).ok().and_then(|s| s.trim().parse().ok());
            if !tools::check_due(last, now_secs()) {
                return;
            }
        }
        let _ = std::fs::create_dir_all(paths::state_dir());
        let _ = std::fs::write(stamp_file(), now_secs().to_string());
        self.update.busy = true;
        if asked {
            self.show_osd(OsdKind::Note(symbols::SYNC, tr("Checking for updates").into()));
        }
        let notify = self.controller.0 as isize;
        log::spawn("update", move || post(notify, News::Checked { asked, result: latest(&repo) }));
    }

    pub fn update_news(&mut self, news: News) {
        self.update.busy = false;
        match news {
            News::Checked { asked, result } => {
                self.update.last = Some(result.as_ref().map(|r| r.as_ref().map(|r| r.tag.clone())).map_err(|e| e.clone()));
                match result {
                    Ok(Some(r)) => {
                        log::info(&format!("update: {} is available (this is {VERSION})", r.tag));
                        let ready = r.zip.is_some() && r.sha256.is_some();
                        let mut actions = vec![];
                        if ready {
                            actions.push((tr("Install"), "update:install".to_owned()));
                        }
                        if !r.page.is_empty() {
                            actions.push((tr("What's new"), "update:notes".to_owned()));
                        }
                        let body = if ready {
                            tr_fmt(
                                "You have {version}. Install downloads it and restarts nothing until you say so.",
                                &[("version", &VERSION)],
                            )
                        } else {
                            tr_fmt("You have {version}. This release has no package to install from here.", &[("version", &VERSION)])
                        };
                        self.show_local_toast(
                            &tr_fmt("wexplorer {version} is available", &[("version", &r.tag)]),
                            &body,
                            None,
                            "update:notes",
                            &actions,
                        );
                        self.update.offer = Some(r);
                    }
                    Ok(None) => {
                        log::info(&format!("update: {VERSION} is the latest"));
                        if asked {
                            self.show_osd(OsdKind::Note(symbols::CHECK_CIRCLE, "wexplorer is up to date".into()));
                        }
                    }
                    Err(e) => {
                        log::warn(&format!("update check: {e}"));
                        if asked {
                            self.show_osd(OsdKind::Note(symbols::ERROR, tr("Couldn't check for updates").into()));
                        }
                    }
                }
            }
            News::Installed(Ok(tag)) => {
                log::info(&format!("update: {tag} installed"));
                self.update.installed = Some(tag.clone());
                self.show_local_toast(
                    &tr_fmt("wexplorer {version} is installed", &[("version", &tag)]),
                    tr("Restart the shell to start using it. Your open windows stay open."),
                    None,
                    "",
                    &[(tr("Restart now"), "update:restart".to_owned())],
                );
            }
            News::Installed(Err(e)) => {
                log::warn(&format!("update: {e}"));
                self.show_local_toast("wexplorer couldn't update", &e, None, "", &[]);
            }
        }
    }

    /// A toast's update button: `verb` is after "update:".
    pub fn update_action(&mut self, verb: &str) {
        match verb {
            "install" => {
                let Some(r) = self.update.offer.clone() else { return };
                if self.update.busy {
                    return;
                }
                self.update.busy = true;
                self.show_osd(OsdKind::Note(symbols::DOWNLOAD, tr_fmt("Downloading {version}", &[("version", &r.tag)])));
                let notify = self.controller.0 as isize;
                let scope = user_scope();
                log::spawn("update", move || post(notify, News::Installed(install(&r, scope))));
            }
            "notes" => {
                if let Some(r) = &self.update.offer {
                    super::launch::shell_open(&r.page);
                }
            }
            "restart" => self.quit(wex_core::watchdog::EXIT_RESTART),
            _ => {}
        }
    }
}
