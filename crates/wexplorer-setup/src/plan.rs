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
/// The browser extension, put in `extension\` beside the download
/// manager for loading unpacked.
pub const EXTENSION: [(&str, &str); 2] = [
    ("manifest.json", include_str!("../../../extension/manifest.json")),
    ("background.js", include_str!("../../../extension/background.js")),
];

/// The extension's id in Edge and Chrome (from the manifest's key) and in
/// Firefox.
pub const EXTENSION_ID: &str = "kmcpheiflcbcfailhbbkkpeklfifjgaa";
pub const GECKO_ID: &str = "downloads@wexplorer";

/// Where each browser looks for the download manager's native messaging
/// host (under HKLM or HKCU): (key, which manifest).
pub const NATIVE_HOST_KEYS: [(&str, Browser); 3] = [
    (r"Software\Microsoft\Edge\NativeMessagingHosts\com.wexplorer.downloads", Browser::Chromium),
    (r"Software\Google\Chrome\NativeMessagingHosts\com.wexplorer.downloads", Browser::Chromium),
    (r"Software\Mozilla\NativeMessagingHosts\com.wexplorer.downloads", Browser::Firefox),
];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Browser {
    Chromium,
    Firefox,
}

impl Browser {
    pub fn manifest_name(self) -> &'static str {
        match self {
            Browser::Chromium => "native-host-chromium.json",
            Browser::Firefox => "native-host-firefox.json",
        }
    }
}

fn json_str(s: &str) -> String {
    let mut o = String::from('"');
    for c in s.chars() {
        match c {
            '"' => o.push_str("\\\""),
            '\\' => o.push_str("\\\\"),
            c if (c as u32) < 0x20 => o.push_str(&format!("\\u{:04x}", c as u32)),
            c => o.push(c),
        }
    }
    o.push('"');
    o
}

/// The native messaging host manifest for `browser`, starting `exe`.
pub fn host_manifest(exe: &str, browser: Browser) -> String {
    let allowed = match browser {
        Browser::Chromium => format!("\"allowed_origins\": [\"chrome-extension://{EXTENSION_ID}/\"]"),
        Browser::Firefox => format!("\"allowed_extensions\": [\"{GECKO_ID}\"]"),
    };
    format!(
        "{{\n  \"name\": \"{}\",\n  \"description\": \"wexplorer Downloads\",\n  \"path\": {},\n  \"type\": \"stdio\",\n  {allowed}\n}}\n",
        wex_core::downloads::NATIVE_HOST,
        json_str(exe)
    )
}

/// The Start menu shortcut's name.
pub const DOWNLOADS_SHORTCUT: &str = "Downloads (wexplorer).lnk";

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

/// wex-media's app registration (under HKLM or HKCU `Software\`): what
/// Settings > Default apps lists, and the file types it offers to open.
pub const MEDIA_CAPABILITIES_KEY: &str = r"Software\wexplorer\Media\Capabilities";
pub const MEDIA_APP_NAME: &str = "wexplorer Media";
pub const REGISTERED_APPS_KEY: &str = r"Software\RegisteredApplications";
/// The FFmpeg DLLs wex-media loads (in `ffmpeg\` beside it), and the notes that go with them.
pub const FFMPEG_FILES: [&str; 11] = [
    "avutil-59.dll",
    "avcodec-61.dll",
    "avformat-61.dll",
    "swscale-8.dll",
    "swresample-5.dll",
    // For yt-dlp: merging streams and writing covers and tags into downloads.
    "avfilter-10.dll",
    "avdevice-61.dll",
    "ffmpeg.exe",
    "ffprobe.exe",
    "LICENSE.txt",
    "README.txt",
];

/// A media file type's ProgID: photos, videos and songs each have one.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MediaKind {
    Photo,
    Video,
    Audio,
}

impl MediaKind {
    pub const ALL: [MediaKind; 3] = [MediaKind::Photo, MediaKind::Video, MediaKind::Audio];

    pub fn progid(self) -> &'static str {
        match self {
            MediaKind::Photo => "wexplorer.Media.Photo",
            MediaKind::Video => "wexplorer.Media.Video",
            MediaKind::Audio => "wexplorer.Media.Audio",
        }
    }

    pub fn type_name(self) -> &'static str {
        match self {
            MediaKind::Photo => "Photo",
            MediaKind::Video => "Video",
            MediaKind::Audio => "Audio",
        }
    }

    fn exts(self) -> &'static [&'static str] {
        use wex_core::media::{AUDIO_EXTS, IMAGE_EXTS, VIDEO_EXTS};
        match self {
            MediaKind::Photo => IMAGE_EXTS,
            MediaKind::Video => VIDEO_EXTS,
            MediaKind::Audio => AUDIO_EXTS,
        }
    }
}

/// Every type wex-media offers to open (".jpg" -> photo...). Not ".ts",
/// which is far more often TypeScript than a video stream.
pub fn media_associations() -> Vec<(String, MediaKind)> {
    MediaKind::ALL.iter().flat_map(|&k| k.exts().iter().filter(|e| **e != "ts").map(move |e| (format!(".{e}"), k))).collect()
}

/// The common types new accounts open in wex-media by default (DISM's
/// default associations, for images and machine-wide installs).
pub const MEDIA_DEFAULTS: [&str; 27] = [
    ".jpg", ".jpeg", ".png", ".gif", ".bmp", ".tif", ".tiff", ".webp", ".heic", ".avif", ".mp4", ".m4v", ".mkv", ".webm", ".avi", ".mov",
    ".wmv", ".mpg", ".mp3", ".m4a", ".aac", ".flac", ".wav", ".ogg", ".opus", ".wma", ".mpeg",
];

/// DISM's default associations file (`dism /Import-DefaultAppAssociations`).
pub fn default_associations_xml() -> String {
    let all = media_associations();
    let mut x = String::from("<?xml version=\"1.0\" encoding=\"UTF-8\"?>\r\n<DefaultAssociations>\r\n");
    for ext in MEDIA_DEFAULTS {
        if let Some((_, k)) = all.iter().find(|(e, _)| e == ext) {
            x.push_str(&format!(
                "  <Association Identifier=\"{ext}\" ProgId=\"{}\" ApplicationName=\"{MEDIA_APP_NAME}\" />\r\n",
                k.progid()
            ));
        }
    }
    x.push_str("</DefaultAssociations>\r\n");
    x
}

/// The command a media ProgID opens files with.
pub fn media_command(exe: &str) -> String {
    format!("{} \"%1\"", quote(exe))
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

    #[test]
    fn media_types() {
        let all = media_associations();
        assert!(all.contains(&(".jpg".into(), MediaKind::Photo)));
        assert!(all.contains(&(".mkv".into(), MediaKind::Video)));
        assert!(all.contains(&(".flac".into(), MediaKind::Audio)));
        assert!(!all.iter().any(|(e, _)| e == ".ts"));
        let xml = default_associations_xml();
        assert_eq!(xml.matches("<Association ").count(), MEDIA_DEFAULTS.len());
        assert!(xml.contains(r#"Identifier=".mp3" ProgId="wexplorer.Media.Audio""#));
        // The ISO tool reads the same associations from deploy\media-associations.xml.
        assert!(same_text(include_str!("../../../deploy/media-associations.xml"), &xml), "deploy/media-associations.xml is out of date");
        assert_eq!(media_command(r"C:\P F\wex-media.exe"), r#""C:\P F\wex-media.exe" "%1""#);
    }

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

    #[test]
    fn browser_hand_off() {
        let c = host_manifest(r"C:\Program Files\wexplorer\wex-downloads.exe", Browser::Chromium);
        assert!(c.contains(r#""path": "C:\\Program Files\\wexplorer\\wex-downloads.exe""#), "{c}");
        assert!(c.contains("chrome-extension://kmcpheiflcbcfailhbbkkpeklfifjgaa/"));
        assert!(c.contains(r#""name": "com.wexplorer.downloads""#));
        let f = host_manifest("x.exe", Browser::Firefox);
        assert!(f.contains(r#""allowed_extensions": ["downloads@wexplorer"]"#), "{f}");
        let manifest = EXTENSION[0].1;
        assert!(manifest.contains(r#""key": ""#) && manifest.contains(GECKO_ID) && manifest.contains("nativeMessaging"));
        assert!(manifest.contains(&format!(r#""version": "{VERSION}""#)), "the extension's version follows the app's");
        assert!(EXTENSION[1].1.contains(wex_core::downloads::NATIVE_HOST));
        assert_eq!(EXTENSION_ID.len(), 32);
        assert!(EXTENSION_ID.chars().all(|c| ('a'..='p').contains(&c)));
    }
}
