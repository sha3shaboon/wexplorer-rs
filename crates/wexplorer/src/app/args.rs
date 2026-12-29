//! Command-line options.

use std::path::PathBuf;

pub const USAGE: &str = "wexplorer: a native replacement for the Windows shell

  wexplorer                 run as the shell, supervised (restarts on crashes)
  wexplorer --shell         run the shell in this process, unsupervised
  wexplorer --dev           run next to explorer.exe without claiming the shell
  wexplorer --selftest DIR  automated end-to-end test; writes DIR\\report.json
  wexplorer --selftest DIR --soak MINUTES
                            soak test: the same actions over and over, with
                            Task Manager and Media, watching for leaks;
                            writes DIR\\soak.csv, soak.txt and report.json
  wexplorer --selftest DIR --tour
                            design tour: every surface in dark and light,
                            saved as DIR\\tour-*.png
  wexplorer --selftest DIR --clips
                            short recordings of the features for the
                            README, saved as DIR\\clip-*.mp4 (needs FFmpeg)
  wexplorer --config FILE   use FILE instead of %APPDATA%\\wexplorer\\config.toml
  wexplorer --test-client tray|appbar|uia DIR
                            stand-in app the self-test uses
  wexplorer --exthost       context-menu host the shell starts (other apps'
                            menu entries run there, not in the shell)
  wexplorer --open PATH     open PATH in a folder window of the running shell
  wexplorer --theme FILE    install and apply a .wextheme in the running shell
  wexplorer --settings [PAGE]
                            open the running shell's Settings app, on PAGE
                            (home, personalization, taskbar, start, files,
                            multitasking, notifications, weather,
                            accessibility, shell or windows)
  wexplorer --register-folders
                            make opening folders (from any app) use wexplorer,
                            for the current user; --unregister-folders undoes it
  wexplorer --crash-test panic|exception
                            crash on purpose, to check crash reports
                            (only with WEX_CRASH_TEST=1 set)
  wexplorer --version";

#[derive(Debug, Clone, Default)]
pub struct Options {
    /// Run the shell in this process (the supervisor passes this to its child).
    pub shell: bool,
    /// Never claim the shell, even if explorer is not running.
    pub dev: bool,
    pub selftest: Option<PathBuf>,
    /// With `selftest`: a soak test of this many minutes instead.
    pub soak: Option<f64>,
    /// With `selftest`: the design tour instead (screenshots only).
    pub tour: bool,
    /// With `selftest`: record the README clips instead.
    pub clips: bool,
    pub config: Option<PathBuf>,
    /// Run a self-test stand-in app: (kind, output directory).
    pub test_client: Option<(String, PathBuf)>,
    /// Run as the shell's context-menu extension host (talks over stdin/stdout).
    pub exthost: bool,
    /// Hand a location to the running shell's file manager.
    pub open: Option<String>,
    /// Open the running shell's Settings app, on this page ("" for home).
    pub settings: Option<String>,
    /// Install and apply this theme file in the running shell.
    pub theme: Option<String>,
    /// Take over (true) or give back (false) "open" on folders.
    pub register_folders: Option<bool>,
    /// Crash on purpose (`panic` or `exception`), to test crash reports.
    pub crash_test: Option<String>,
    pub help: bool,
    pub version: bool,
}

impl Options {
    /// The default invocation runs the supervisor, which runs `--shell`.
    pub fn supervise(&self) -> bool {
        !self.shell
            && !self.dev
            && !self.exthost
            && self.selftest.is_none()
            && self.test_client.is_none()
            && self.open.is_none()
            && self.settings.is_none()
            && self.register_folders.is_none()
            && self.crash_test.is_none()
    }

    pub fn role(&self) -> &'static str {
        if self.selftest.is_some() {
            "selftest"
        } else if self.supervise() {
            "supervisor"
        } else {
            "shell"
        }
    }

    /// Arguments that the supervisor passes on to the shell process.
    pub fn child_args(&self) -> Vec<String> {
        let mut v = vec!["--shell".to_owned()];
        if let Some(c) = &self.config {
            v.push("--config".into());
            v.push(c.display().to_string());
        }
        v
    }
}

pub fn parse(args: impl Iterator<Item = String>) -> Result<Options, String> {
    let mut o = Options::default();
    let mut it = args.peekable();
    while let Some(a) = it.next() {
        match a.as_str() {
            "--shell" => o.shell = true,
            "--dev" => o.dev = true,
            "--selftest" => o.selftest = Some(PathBuf::from(it.next().ok_or("--selftest needs a directory")?)),
            "--soak" => {
                let m = it.next().ok_or("--soak needs a number of minutes")?;
                o.soak = Some(m.parse::<f64>().ok().filter(|m| *m > 0.0).ok_or("--soak needs a number of minutes")?);
            }
            "--tour" => o.tour = true,
            "--clips" => o.clips = true,
            "--config" => o.config = Some(PathBuf::from(it.next().ok_or("--config needs a file")?)),
            "--test-client" => {
                let kind = it.next().ok_or("--test-client needs a kind")?;
                let dir = it.next().ok_or("--test-client needs a directory")?;
                o.test_client = Some((kind, PathBuf::from(dir)));
            }
            "--exthost" => o.exthost = true,
            "--open" => o.open = Some(it.next().ok_or("--open needs a location")?),
            "--settings" => {
                let page = it.next_if(|a| !a.starts_with('-')).unwrap_or_default();
                if !page.is_empty() && wex_core::settings::PageId::from_slug(&page).is_none() {
                    return Err(format!("--settings: no page called {page:?}\n\n{USAGE}"));
                }
                o.settings = Some(page);
            }
            "--theme" => o.theme = Some(it.next().ok_or("--theme needs a theme file")?),
            "--register-folders" => o.register_folders = Some(true),
            "--unregister-folders" => o.register_folders = Some(false),
            "--crash-test" => o.crash_test = Some(it.next().ok_or("--crash-test needs panic or exception")?),
            "--help" | "-h" | "/?" => o.help = true,
            "--version" | "-V" => o.version = true,
            other => return Err(format!("unknown argument {other:?}\n\n{USAGE}")),
        }
    }
    if o.soak.is_some() && o.selftest.is_none() {
        return Err(format!("--soak goes with --selftest DIR\n\n{USAGE}"));
    }
    Ok(o)
}
