//! What setup does, independent of Windows: the command line, where things go
//! and what the registry entries say. The Windows side (`app`) carries it out.

#![cfg_attr(not(windows), allow(dead_code))]

pub const VERSION: &str = env!("CARGO_PKG_VERSION");

/// The registry key (under HKLM or HKCU) of the Settings > Apps entry. The
/// ISO tool (Add-Wexplorer.ps1) writes the same one.
pub const UNINSTALL_KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Uninstall\wexplorer";
pub const WINLOGON_KEY: &str = r"Software\Microsoft\Windows NT\CurrentVersion\Winlogon";
/// setup's own notes (HKLM): the shell before wexplorer, to restore.
pub const STATE_KEY: &str = r"Software\wexplorer";
/// Windows' edge swipes (EdgeUI policy): off, so touches at the screen's
/// edges reach wexplorer's edge strips (with no Explorer, Windows would
/// otherwise hold them for an edge UI that is not there).
pub const EDGE_UI_KEY: &str = r"Software\Policies\Microsoft\Windows\EdgeUI";
/// taskmgr.exe's Image File Execution Options: its `Debugger` names the
/// program Windows starts in its place (Ctrl+Shift+Esc, Ctrl+Alt+Del, Run).
pub const IFEO_TASKMGR_KEY: &str = r"Software\Microsoft\Windows NT\CurrentVersion\Image File Execution Options\taskmgr.exe";
pub const RUN_ONCE_KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\RunOnce";
/// Folders, drives and directories open in wexplorer (as `wexplorer --register-folders`).
pub const FOLDER_CLASSES: [&str; 3] = ["Folder", "Directory", "Drive"];
pub const FOLDER_MARKER: &str = "wexplorer";

/// The scripts that go into the install folder's `scripts\`.
pub const SCRIPTS: [(&str, &str); 3] = [
    ("install-shell.ps1", include_str!("../../../scripts/install-shell.ps1")),
    ("uninstall-shell.ps1", include_str!("../../../scripts/uninstall-shell.ps1")),
    ("try-now.ps1", include_str!("../../../scripts/try-now.ps1")),
];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Scope {
    /// Every account on the PC: Program Files, HKLM. Needs elevation.
    Machine,
    /// The current account only: %LOCALAPPDATA%\Programs, HKCU.
    User,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Command {
    /// No arguments: the task dialog.
    Ui,
    Install(Scope),
    Uninstall,
    Status,
    Help,
    /// Run elevated by setup itself: the machine-wide half of an install.
    ElevatedInstall {
        folders: bool,
    },
    /// Run elevated by setup itself: the machine-wide half of an uninstall.
    ElevatedUninstall,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Options {
    pub command: Command,
    pub quiet: bool,
    /// Leave the folder handler alone (folders keep opening in File Explorer's place as before).
    pub folders: bool,
    pub sign_out: bool,
    /// Where an elevated run writes what it did, for the run that started it.
    pub report: Option<String>,
}

pub const USAGE: &str = "wexplorer-setup: install wexplorer on this PC

  wexplorer-setup                          choose in a dialog
  wexplorer-setup --install [--all-users]  install for every account (asks for administrator)
  wexplorer-setup --install --user         install for this account only
  wexplorer-setup --uninstall              remove wexplorer and give the shell back to explorer.exe
  wexplorer-setup --status                 what is installed where

  --quiet       no dialogs; the result is the exit code (0: done, 1: failed, 2: usage, 1223: elevation declined)
  --no-folders  do not make folders open in wexplorer
  --sign-out    sign out when done, so the new shell starts";

pub fn parse<I: IntoIterator<Item = String>>(args: I) -> Result<Options, String> {
    let mut o = Options { command: Command::Ui, quiet: false, folders: true, sign_out: false, report: None };
    let mut action: Option<&'static str> = None;
    let mut scope = None;
    let set = |a: &'static str, action: &mut Option<&'static str>| -> Result<(), String> {
        match action {
            Some(b) if *b != a => Err(format!("--{a} and --{b} cannot be used together")),
            _ => {
                *action = Some(a);
                Ok(())
            }
        }
    };
    for a in args {
        if let Some(path) = a.strip_prefix("--report=") {
            o.report = Some(path.to_owned());
            continue;
        }
        match a.to_ascii_lowercase().trim_start_matches('/').trim_start_matches('-') {
            "install" | "i" => set("install", &mut action)?,
            "uninstall" | "remove" | "u" | "x" => set("uninstall", &mut action)?,
            "status" => set("status", &mut action)?,
            "help" | "h" | "?" => set("help", &mut action)?,
            "elevated-install" => set("elevated-install", &mut action)?,
            "elevated-uninstall" => set("elevated-uninstall", &mut action)?,
            "all-users" | "allusers" | "machine" => scope = Some(Scope::Machine),
            "user" | "current-user" | "me" => scope = Some(Scope::User),
            "quiet" | "q" | "silent" | "s" => o.quiet = true,
            "no-folders" => o.folders = false,
            "sign-out" | "signout" | "logoff" => o.sign_out = true,
            _ => return Err(format!("unknown argument: {a}\n\n{USAGE}")),
        }
    }
    o.command = match action {
        None if scope.is_some() => Command::Install(scope.unwrap_or(Scope::Machine)),
        None => Command::Ui,
        Some("install") => Command::Install(scope.unwrap_or(Scope::Machine)),
        Some("uninstall") => Command::Uninstall,
        Some("status") => Command::Status,
        Some("elevated-install") => Command::ElevatedInstall { folders: o.folders },
        Some("elevated-uninstall") => Command::ElevatedUninstall,
        _ => Command::Help,
    };
    Ok(o)
}

/// `"C:\path with spaces\x.exe"`
pub fn quote(path: &str) -> String {
    format!("\"{path}\"")
}

/// Whether a Winlogon `Shell` value starts wexplorer (any copy of it).
pub fn is_ours(shell: &str) -> bool {
    shell.to_ascii_lowercase().contains("wexplorer.exe")
}

/// Whether taskmgr.exe's `Debugger` value starts wexplorer's Task Manager.
pub fn is_our_taskmgr(debugger: &str) -> bool {
    debugger.to_ascii_lowercase().contains("wex-taskmgr.exe")
}

/// The shell to give back on uninstall: the one before wexplorer, unless that
/// was missing or a wexplorer too.
pub fn restore_shell(previous: Option<&str>) -> String {
    match previous.map(str::trim) {
        Some(p) if !p.is_empty() && !is_ours(p) => p.to_owned(),
        _ => "explorer.exe".to_owned(),
    }
}

/// The Settings > Apps values for an install in `dir` (a string or a DWORD each).
pub enum EntryValue {
    Str(String),
    Dword(u32),
}

pub fn uninstall_entry(dir: &str, size_kb: u32) -> Vec<(&'static str, EntryValue)> {
    use EntryValue::*;
    let setup = quote(&format!(r"{dir}\wexplorer-setup.exe"));
    vec![
        ("DisplayName", Str("wexplorer".into())),
        ("DisplayVersion", Str(VERSION.into())),
        ("Publisher", Str("wexplorer".into())),
        ("DisplayIcon", Str(format!(r"{dir}\wexplorer.exe,0"))),
        ("InstallLocation", Str(dir.into())),
        ("UninstallString", Str(format!("{setup} --uninstall"))),
        ("QuietUninstallString", Str(format!("{setup} --uninstall --quiet"))),
        ("NoModify", Dword(1)),
        ("NoRepair", Dword(1)),
        ("EstimatedSize", Dword(size_kb)),
    ]
}

/// A free name for moving a file that is in use out of the way
/// (`wexplorer.exe.old`, `wexplorer.exe.old1`, ...).
pub fn aside_name(file: &str, taken: impl Fn(&str) -> bool) -> String {
    let base = format!("{file}.old");
    if !taken(&base) {
        return base;
    }
    (1..).map(|i| format!("{base}{i}")).find(|n| !taken(n)).unwrap_or(base)
}

/// Whether a file name is one `aside_name` made (to clean up later).
pub fn is_aside(name: &str) -> bool {
    let l = name.to_ascii_lowercase();
    match l.rfind(".old") {
        Some(i) => l[i + 4..].chars().all(|c| c.is_ascii_digit()),
        None => false,
    }
}

/// The same text, ignoring line endings (a config the user never changed).
pub fn same_text(a: &str, b: &str) -> bool {
    a.replace("\r\n", "\n").trim_end() == b.replace("\r\n", "\n").trim_end()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn p(args: &[&str]) -> Result<Options, String> {
        parse(args.iter().map(|s| s.to_string()))
    }

    #[test]
    fn parses_commands() {
        assert_eq!(p(&[]).unwrap().command, Command::Ui);
        assert_eq!(p(&["--install"]).unwrap().command, Command::Install(Scope::Machine));
        assert_eq!(p(&["--install", "--user"]).unwrap().command, Command::Install(Scope::User));
        assert_eq!(p(&["/install", "/allusers", "/quiet"]).unwrap().command, Command::Install(Scope::Machine));
        assert_eq!(p(&["--user"]).unwrap().command, Command::Install(Scope::User));
        assert_eq!(p(&["--uninstall", "--quiet"]).unwrap().command, Command::Uninstall);
        assert!(p(&["--uninstall", "--quiet"]).unwrap().quiet);
        assert_eq!(p(&["--status"]).unwrap().command, Command::Status);
        assert_eq!(p(&["--elevated-install", "--no-folders"]).unwrap().command, Command::ElevatedInstall { folders: false });
        assert!(p(&["--install", "--uninstall"]).is_err());
        assert!(p(&["--frobnicate"]).is_err());
        assert!(p(&["--install", "--sign-out"]).unwrap().sign_out);
        assert_eq!(p(&["--elevated-uninstall", r"--report=C:\t\r.log"]).unwrap().report.as_deref(), Some(r"C:\t\r.log"));
    }

    #[test]
    fn shells() {
        assert!(is_ours(r#""C:\Program Files\wexplorer\wexplorer.exe""#));
        assert!(is_our_taskmgr(r#""C:\Program Files\wexplorer\wex-taskmgr.exe""#));
        assert!(!is_our_taskmgr(r#"C:\Tools\procexp64.exe"#));
        assert!(!is_ours("explorer.exe"));
        assert_eq!(restore_shell(None), "explorer.exe");
        assert_eq!(restore_shell(Some(r#""C:\x\WEXPLORER.EXE""#)), "explorer.exe");
        assert_eq!(restore_shell(Some("cmd.exe")), "cmd.exe");
        assert_eq!(restore_shell(Some("  ")), "explorer.exe");
    }

    #[test]
    fn aside_names() {
        assert_eq!(aside_name("a.exe", |_| false), "a.exe.old");
        assert_eq!(aside_name("a.exe", |n| n == "a.exe.old" || n == "a.exe.old1"), "a.exe.old2");
        assert!(is_aside("wexplorer.exe.old"));
        assert!(is_aside("wexplorer.exe.OLD12"));
        assert!(!is_aside("wexplorer.exe"));
        assert!(!is_aside("notes.older"));
    }

    #[test]
    fn entry_points_at_setup() {
        let e = uninstall_entry(r"C:\Program Files\wexplorer", 100);
        let s = e.iter().find(|(n, _)| *n == "UninstallString").map(|(_, v)| match v {
            EntryValue::Str(s) => s.clone(),
            _ => String::new(),
        });
        assert_eq!(s.as_deref(), Some(r#""C:\Program Files\wexplorer\wexplorer-setup.exe" --uninstall"#));
        assert!(same_text("a\r\nb\r\n", "a\nb"));
    }
}
