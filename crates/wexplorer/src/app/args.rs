//! Command-line options.

use std::path::PathBuf;

pub const USAGE: &str = "wexplorer: a native replacement for the Windows shell

  wexplorer                 run as the shell, supervised (restarts on crashes)
  wexplorer --shell         run the shell in this process, unsupervised
  wexplorer --dev           run next to explorer.exe without claiming the shell
  wexplorer --selftest DIR  automated end-to-end test; writes DIR\\report.json
  wexplorer --config FILE   use FILE instead of %APPDATA%\\wexplorer\\config.toml
  wexplorer --test-client tray|appbar DIR
                            stand-in app the self-test uses
  wexplorer --exthost       context-menu host the shell starts (other apps'
                            menu entries run there, not in the shell)
  wexplorer --version";

#[derive(Debug, Clone, Default)]
pub struct Options {
    /// Run the shell in this process (the supervisor passes this to its child).
    pub shell: bool,
    /// Never claim the shell, even if explorer is not running.
    pub dev: bool,
    pub selftest: Option<PathBuf>,
    pub config: Option<PathBuf>,
    /// Run a self-test stand-in app: (kind, output directory).
    pub test_client: Option<(String, PathBuf)>,
    /// Run as the shell's context-menu extension host (talks over stdin/stdout).
    pub exthost: bool,
    pub help: bool,
}

impl Options {
    /// The default invocation runs the supervisor, which runs `--shell`.
    pub fn supervise(&self) -> bool {
        !self.shell && !self.dev && !self.exthost && self.selftest.is_none() && self.test_client.is_none()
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
            "--config" => o.config = Some(PathBuf::from(it.next().ok_or("--config needs a file")?)),
            "--test-client" => {
                let kind = it.next().ok_or("--test-client needs a kind")?;
                let dir = it.next().ok_or("--test-client needs a directory")?;
                o.test_client = Some((kind, PathBuf::from(dir)));
            }
            "--exthost" => o.exthost = true,
            "--help" | "-h" | "/?" => o.help = true,
            "--version" | "-V" => return Err(format!("wexplorer {}", env!("CARGO_PKG_VERSION"))),
            other => return Err(format!("unknown argument {other:?}\n\n{USAGE}")),
        }
    }
    Ok(o)
}
