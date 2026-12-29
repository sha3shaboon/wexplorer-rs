//! Installing, updating and removing wexplorer on the running Windows.

use std::borrow::Cow;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command as Process;
use wex_core::i18n::{tr, tr_fmt};

use windows::Win32::System::Registry::{HKEY, HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE};
use windows::Win32::UI::Shell::{SHChangeNotify, SHCNE_ASSOCCHANGED, SHCNF_IDLIST};

use super::{files, reg, Out};
use crate::plan::{self, Scope};

mod embedded {
    include!(concat!(env!("OUT_DIR"), "/embedded.rs"));
}

const DEFAULT_HIVE_MOUNT: &str = "WEX_SETUP_DEFAULTUSER";

fn env_dir(var: &str, fallback: &str) -> PathBuf {
    PathBuf::from(std::env::var(var).unwrap_or_else(|_| fallback.to_owned()))
}

pub fn machine_dir() -> PathBuf {
    let pf = std::env::var("ProgramW6432").or_else(|_| std::env::var("ProgramFiles")).unwrap_or_else(|_| r"C:\Program Files".into());
    PathBuf::from(pf).join("wexplorer")
}

pub fn user_dir() -> PathBuf {
    env_dir("LOCALAPPDATA", r"C:\Users\Default\AppData\Local").join("Programs").join("wexplorer")
}

fn machine_data_dir() -> PathBuf {
    env_dir("ProgramData", r"C:\ProgramData").join("wexplorer")
}

fn s(p: &Path) -> String {
    p.display().to_string()
}

/// The wexplorer.exe to install: built into this setup, or next to it.
fn wexplorer_exe() -> Result<Cow<'static, [u8]>, String> {
    if let Some(bytes) = embedded::EXE {
        return Ok(Cow::Borrowed(bytes));
    }
    let me = std::env::current_exe().map_err(|e| e.to_string())?;
    let next = me.with_file_name("wexplorer.exe");
    fs::read(&next)
        .map(Cow::Owned)
        .map_err(|_| format!("wexplorer.exe is not built into this setup and not next to it ({})", next.display()))
}

/// wex-taskmgr.exe: built into this setup, or next to it (None: neither).
fn taskmgr_exe() -> Option<Cow<'static, [u8]>> {
    if let Some(bytes) = embedded::TASKMGR {
        return Some(Cow::Borrowed(bytes));
    }
    let me = std::env::current_exe().ok()?;
    fs::read(me.with_file_name("wex-taskmgr.exe")).ok().map(Cow::Owned)
}

/// wex-media.exe: built into this setup, or next to it (None: neither).
fn media_exe() -> Option<Cow<'static, [u8]>> {
    if let Some(bytes) = embedded::MEDIA {
        return Some(Cow::Borrowed(bytes));
    }
    let me = std::env::current_exe().ok()?;
    fs::read(me.with_file_name("wex-media.exe")).ok().map(Cow::Owned)
}

/// wex-downloads.exe: built into this setup, or next to it (None: neither).
fn downloads_exe() -> Option<Cow<'static, [u8]>> {
    if let Some(bytes) = embedded::DOWNLOADS {
        return Some(Cow::Borrowed(bytes));
    }
    let me = std::env::current_exe().ok()?;
    fs::read(me.with_file_name("wex-downloads.exe")).ok().map(Cow::Owned)
}

/// wex-search.exe: built into this setup, or next to it (None: neither).
fn search_exe() -> Option<Cow<'static, [u8]>> {
    if let Some(bytes) = embedded::SEARCH {
        return Some(Cow::Borrowed(bytes));
    }
    let me = std::env::current_exe().ok()?;
    fs::read(me.with_file_name("wex-search.exe")).ok().map(Cow::Owned)
}

/// A file's bytes, built in or read.
type Bytes = Cow<'static, [u8]>;

/// wex-lock.exe and wex_credprov.dll: built into this setup, or next to it.
fn lock_files() -> Option<(Bytes, Bytes)> {
    if let (Some(exe), Some(dll)) = (embedded::LOCK, embedded::CREDPROV) {
        return Some((Cow::Borrowed(exe), Cow::Borrowed(dll)));
    }
    let me = std::env::current_exe().ok()?;
    Some((Cow::Owned(fs::read(me.with_file_name("wex-lock.exe")).ok()?), Cow::Owned(fs::read(me.with_file_name("wex_credprov.dll")).ok()?)))
}

/// The lock screen's service and credential provider, for everyone. It
/// stays off until `[lock] enabled = true` in the machine's config.
fn install_lock_service(dir: &Path, out: &mut Out) {
    let exe = dir.join("wex-lock.exe");
    if !exe.exists() {
        return;
    }
    match run_search(&exe, "--install") {
        Ok(()) => out.note("Lock screen: installed, off until [lock] enabled = true in the machine's config.toml"),
        Err(e) => out.warn(format!("Lock screen: not installed ({e}); Windows' own lock screen stays")),
    }
}

fn uninstall_lock_service(dir: &Path, out: &mut Out) {
    let exe = dir.join("wex-lock.exe");
    if !exe.exists() {
        return;
    }
    match run_search(&exe, "--uninstall") {
        Ok(()) => out.note("Lock screen: its service and credential provider are removed; Windows' own lock screen is back"),
        Err(e) => out.warn(format!("Lock screen: could not be fully removed: {e}")),
    }
}

/// Run `wex-search.exe` (or another of wexplorer's programs) with `arg`
/// (hidden), and say how it went.
fn run_search(exe: &Path, arg: &str) -> Result<(), String> {
    use std::os::windows::process::CommandExt;
    let out = Process::new(exe).arg(arg).creation_flags(0x0800_0000).output().map_err(|e| format!("cannot run {}: {e}", exe.display()))?;
    if out.status.success() {
        Ok(())
    } else {
        Err(String::from_utf8_lossy(&out.stderr).trim().to_owned())
    }
}

/// The search service, for everyone: it indexes every fixed drive and
/// answers each user only with what they can open.
fn install_search_service(dir: &Path, out: &mut Out) {
    let exe = dir.join("wex-search.exe");
    if !exe.exists() {
        return;
    }
    match run_search(&exe, "--install") {
        Ok(()) => out.note("Search: the wexplorer Search service indexes every drive (each user sees only what they can open)"),
        Err(e) => out.warn(format!("Search: the service is not installed ({e}); each account indexes its own folders")),
    }
}

fn uninstall_search_service(dir: &Path, out: &mut Out) {
    let exe = dir.join("wex-search.exe");
    if !exe.exists() {
        return;
    }
    match run_search(&exe, "--uninstall") {
        Ok(()) => out.note("Search: the service and its index are removed"),
        Err(e) => out.warn(format!("Search: the service could not be removed: {e}")),
    }
}

/// FFmpeg's DLLs and notes: built into this setup, or in `ffmpeg\` next to it.
fn ffmpeg_files() -> Vec<(String, Cow<'static, [u8]>)> {
    if !embedded::FFMPEG.is_empty() {
        return embedded::FFMPEG.iter().map(|(n, b)| (n.to_string(), Cow::Borrowed(*b))).collect();
    }
    let Some(dir) = std::env::current_exe().ok().and_then(|me| me.parent().map(|p| p.join("ffmpeg"))) else { return Vec::new() };
    plan::FFMPEG_FILES.iter().filter_map(|n| fs::read(dir.join(n)).ok().map(|b| (n.to_string(), Cow::Owned(b)))).collect()
}

/// What is installed where (for the dialog and --status).
pub struct Installed {
    pub machine: Option<String>,
    pub user: Option<String>,
    /// The Winlogon shell each scope names, when it is a wexplorer.
    pub machine_shell: bool,
    pub user_shell: bool,
}

pub fn installed() -> Installed {
    let version = |root: HKEY| {
        reg::open(root, plan::UNINSTALL_KEY).map(|k| {
            let v = k.string("DisplayVersion").unwrap_or_default();
            let at = k.string("InstallLocation").unwrap_or_default();
            format!("{v} in {at}")
        })
    };
    let shell =
        |root: HKEY| reg::open(root, plan::WINLOGON_KEY).and_then(|k| k.string("Shell")).map(|v| plan::is_ours(&v)).unwrap_or(false);
    Installed {
        machine: version(HKEY_LOCAL_MACHINE),
        user: version(HKEY_CURRENT_USER),
        machine_shell: shell(HKEY_LOCAL_MACHINE),
        user_shell: shell(HKEY_CURRENT_USER),
    }
}

impl Installed {
    pub fn any(&self) -> bool {
        self.machine.is_some() || self.user.is_some() || self.machine_shell || self.user_shell
    }

    pub fn machine_any(&self) -> bool {
        self.machine.is_some() || self.machine_shell
    }

    pub fn describe(&self) -> String {
        let mut v = Vec::new();
        match (&self.machine, self.machine_shell) {
            (Some(m), true) => v.push(tr_fmt("For everyone: {version}", &[("version", m)])),
            (Some(m), false) => v.push(tr_fmt("For everyone: {version} (not the shell: Winlogon names another)", &[("version", m)])),
            (None, true) => v.push(tr("For everyone: the shell is a wexplorer that setup did not install").to_owned()),
            (None, false) => {}
        }
        match (&self.user, self.user_shell) {
            (Some(u), _) => v.push(tr_fmt("For this account: {version}", &[("version", u)])),
            (None, true) => v.push(tr("For this account: the shell is a wexplorer that setup did not install").to_owned()),
            (None, false) => {}
        }
        if v.is_empty() {
            tr("wexplorer is not installed.").to_owned()
        } else {
            v.join("\n")
        }
    }
}

/// wexplorer.exe, this setup, the scripts and VERSION.txt into `dir`.
fn write_files(dir: &Path, out: &mut Out) -> Result<PathBuf, String> {
    files::sweep(dir);
    let exe = dir.join("wexplorer.exe");
    files::put(&exe, &wexplorer_exe()?)?;
    let me = std::env::current_exe().map_err(|e| e.to_string())?;
    let setup = dir.join("wexplorer-setup.exe");
    let same = fs::canonicalize(&me).ok().zip(fs::canonicalize(&setup).ok()).map(|(a, b)| a == b).unwrap_or(false);
    if !same {
        let bytes = fs::read(&me).map_err(|e| format!("cannot read {}: {e}", me.display()))?;
        files::put(&setup, &bytes)?;
    }
    match taskmgr_exe() {
        Some(bytes) => files::put(&dir.join("wex-taskmgr.exe"), &bytes)?,
        None => out.warn("wex-taskmgr.exe is not built into this setup or next to it: Windows' Task Manager stays"),
    }
    match media_exe() {
        Some(bytes) => {
            files::put(&dir.join("wex-media.exe"), &bytes)?;
            let ff = dir.join("ffmpeg");
            files::sweep(&ff);
            let found = ffmpeg_files();
            for (name, bytes) in &found {
                files::put(&ff.join(name), bytes)?;
            }
            if !found.iter().any(|(n, _)| n.ends_with(".dll")) {
                out.warn("FFmpeg's DLLs are not built into this setup or next to it: Media opens photos only");
            }
        }
        None => out.warn("wex-media.exe is not built into this setup or next to it: no Media app"),
    }
    match lock_files() {
        Some((exe, dll)) => {
            files::put(&dir.join("wex-lock.exe"), &exe)?;
            files::put(&dir.join("wex_credprov.dll"), &dll)?;
        }
        None => out.warn("wex-lock.exe and wex_credprov.dll are not built into this setup or next to it: Windows' own lock screen stays"),
    }
    match search_exe() {
        Some(bytes) => files::put(&dir.join("wex-search.exe"), &bytes)?,
        None => out.warn("wex-search.exe is not built into this setup or next to it: Start and Files search names in the open folder only"),
    }
    match downloads_exe() {
        Some(bytes) => {
            let exe = dir.join("wex-downloads.exe");
            files::put(&exe, &bytes)?;
            // The extension, for loading unpacked, and the browsers' host manifests.
            let ext = dir.join("extension");
            files::sweep(&ext);
            for (name, text) in plan::EXTENSION {
                files::put(&ext.join(name), text.as_bytes())?;
            }
            for b in [plan::Browser::Chromium, plan::Browser::Firefox] {
                files::put(&dir.join(b.manifest_name()), plan::host_manifest(&s(&exe), b).as_bytes())?;
            }
        }
        None => out.warn("wex-downloads.exe is not built into this setup or next to it: no download manager"),
    }
    for (name, text) in plan::SCRIPTS {
        files::put(&dir.join("scripts").join(name), text.as_bytes())?;
    }
    files::put(&dir.join("VERSION.txt"), format!("wexplorer {}\r\nInstalled by wexplorer-setup\r\n", plan::VERSION).as_bytes())?;
    out.note(format!("Files: {}", dir.display()));
    Ok(exe)
}

fn write_entry(root: HKEY, dir: &Path) -> Result<(), String> {
    let k = reg::create(root, plan::UNINSTALL_KEY)?;
    for (name, value) in plan::uninstall_entry(&s(dir), files::size_kb(dir)) {
        match value {
            plan::EntryValue::Str(v) => k.set_string(name, &v)?,
            plan::EntryValue::Dword(v) => k.set_dword(name, v)?,
        }
    }
    Ok(())
}

/// Folders, drives and directories opened from any app open in `exe`,
/// under `root\prefix` (HKCU, or a loaded Default user hive).
fn register_folders(root: HKEY, prefix: &str, exe: &Path) -> Result<(), String> {
    let command = format!("{} --open \"%1\"", plan::quote(&s(exe)));
    for class in plan::FOLDER_CLASSES {
        let verb = format!(r"{prefix}Software\Classes\{class}\shell\open");
        reg::create(root, &verb)?.set_string(plan::FOLDER_MARKER, "1")?;
        let cmd = reg::create(root, &format!(r"{verb}\command"))?;
        cmd.set_string("", &command)?;
        // An empty DelegateExecute hides the system's COM handler for the verb.
        cmd.set_string("DelegateExecute", "")?;
    }
    Ok(())
}

fn unregister_folders(root: HKEY, prefix: &str) -> bool {
    let mut ok = true;
    for class in plan::FOLDER_CLASSES {
        let verb = format!(r"{prefix}Software\Classes\{class}\shell\open");
        let ours = reg::open(root, &verb).and_then(|k| k.get(plan::FOLDER_MARKER)).is_some();
        if ours {
            ok &= reg::delete_tree(root, &verb);
        }
    }
    ok
}

/// The download manager: the browsers find its native messaging host
/// (for the extension), and Start lists it. False when it isn't there.
fn register_downloads(root: HKEY, dir: &Path, programs: &Path) -> Result<bool, String> {
    let exe = dir.join("wex-downloads.exe");
    if !exe.exists() {
        return Ok(false);
    }
    for (key, b) in plan::NATIVE_HOST_KEYS {
        reg::create(root, key)?.set_string("", &s(&dir.join(b.manifest_name())))?;
    }
    let lnk = programs.join(plan::DOWNLOADS_SHORTCUT);
    if let Err(e) = super::shortcut::create(&lnk, &exe, "Downloads with several connections, pause and resume") {
        return Err(format!("Start shortcut {}: {e}", lnk.display()));
    }
    Ok(true)
}

fn unregister_downloads(root: HKEY, programs: &Path) {
    for (key, _) in plan::NATIVE_HOST_KEYS {
        reg::delete_tree(root, key);
    }
    let _ = fs::remove_file(programs.join(plan::DOWNLOADS_SHORTCUT));
}

/// The Start menu's programs folder for every account or this one.
fn programs_dir(machine: bool) -> PathBuf {
    let base = if machine { env_dir("ProgramData", r"C:\ProgramData") } else { env_dir("APPDATA", r"C:\Users\Default\AppData\Roaming") };
    base.join(r"Microsoft\Windows\Start Menu\Programs")
}

/// wex-media as an app for photos, videos and music: its ProgIDs, the types'
/// "Open with" lists, and the registration Settings > Default apps reads.
/// Windows still asks each account to choose it (the choice is the user's).
fn register_media(root: HKEY, dir: &Path) -> Result<bool, String> {
    let exe = dir.join("wex-media.exe");
    if !exe.exists() {
        return Ok(false);
    }
    let command = plan::media_command(&s(&exe));
    for k in plan::MediaKind::ALL {
        let base = format!(r"Software\Classes\{}", k.progid());
        reg::create(root, &base)?.set_string("", &format!("{} ({})", k.type_name(), plan::MEDIA_APP_NAME))?;
        reg::create(root, &format!(r"{base}\DefaultIcon"))?.set_string("", &format!("{},0", s(&exe)))?;
        reg::create(root, &format!(r"{base}\shell\open"))?.set_string("FriendlyAppName", plan::MEDIA_APP_NAME)?;
        reg::create(root, &format!(r"{base}\shell\open\command"))?.set_string("", &command)?;
    }
    let caps = reg::create(root, plan::MEDIA_CAPABILITIES_KEY)?;
    caps.set_string("ApplicationName", plan::MEDIA_APP_NAME)?;
    caps.set_string("ApplicationDescription", "Photos, videos and music, with a music library")?;
    caps.set_string("ApplicationIcon", &format!("{},0", s(&exe)))?;
    let assoc = reg::create(root, &format!(r"{}\FileAssociations", plan::MEDIA_CAPABILITIES_KEY))?;
    for (ext, k) in plan::media_associations() {
        assoc.set_string(&ext, k.progid())?;
        reg::create(root, &format!(r"Software\Classes\{ext}\OpenWithProgids"))?.set_string(k.progid(), "")?;
    }
    reg::create(root, plan::REGISTERED_APPS_KEY)?.set_string(plan::MEDIA_APP_NAME, plan::MEDIA_CAPABILITIES_KEY)?;
    let app = r"Software\Classes\Applications\wex-media.exe";
    reg::create(root, app)?.set_string("FriendlyAppName", plan::MEDIA_APP_NAME)?;
    reg::create(root, &format!(r"{app}\shell\open\command"))?.set_string("", &command)?;
    Ok(true)
}

/// `.wextheme` files open in wexplorer's Settings, which installs and
/// applies the theme.
fn register_themes(root: HKEY, exe: &Path) -> Result<(), String> {
    let base = format!(r"Software\Classes\{THEME_PROGID}");
    reg::create(root, &base)?.set_string("", "wexplorer theme")?;
    reg::create(root, &format!(r"{base}\DefaultIcon"))?.set_string("", &format!("{},0", s(exe)))?;
    reg::create(root, &format!(r"{base}\shell\open\command"))?.set_string("", &format!("\"{}\" --theme \"%1\"", s(exe)))?;
    let ext = reg::create(root, r"Software\Classes\.wextheme")?;
    ext.set_string("", THEME_PROGID)?;
    ext.set_string("Content Type", "application/x-wextheme")?;
    Ok(())
}

const THEME_PROGID: &str = "wexplorer.Theme";

fn unregister_themes(root: HKEY) {
    reg::delete_tree(root, &format!(r"Software\Classes\{THEME_PROGID}"));
    if reg::open(root, r"Software\Classes\.wextheme").and_then(|k| k.string("")).as_deref() == Some(THEME_PROGID) {
        reg::delete_tree(root, r"Software\Classes\.wextheme");
    }
}

fn unregister_media(root: HKEY) {
    for k in plan::MediaKind::ALL {
        reg::delete_tree(root, &format!(r"Software\Classes\{}", k.progid()));
    }
    for (ext, k) in plan::media_associations() {
        if let Some(key) = reg::open(root, &format!(r"Software\Classes\{ext}\OpenWithProgids")) {
            key.delete(k.progid());
        }
    }
    reg::delete_tree(root, r"Software\wexplorer\Media");
    reg::delete_tree(root, r"Software\Classes\Applications\wex-media.exe");
    if let Some(k) = reg::open(root, plan::REGISTERED_APPS_KEY) {
        k.delete(plan::MEDIA_APP_NAME);
    }
}

/// New accounts open photos, videos and music in wex-media (DISM's default
/// associations; existing accounts choose in Settings > Default apps).
fn media_defaults_for_new_accounts(dir: &Path, out: &mut Out) {
    use std::os::windows::process::CommandExt;
    let xml = dir.join("media-associations.xml");
    if let Err(e) = files::put(&xml, plan::default_associations_xml().as_bytes()) {
        return out.warn(format!("Media defaults for new accounts: {e}"));
    }
    let arg = format!("/Import-DefaultAppAssociations:{}", s(&xml));
    let r = Process::new("dism.exe").args(["/Online", "/Quiet", "/NoRestart", &arg]).creation_flags(0x0800_0000).status();
    match r {
        Ok(st) if st.success() => {
            if let Ok(k) = reg::create(HKEY_LOCAL_MACHINE, plan::STATE_KEY) {
                let _ = k.set_dword("MediaDefaults", 1);
            }
            out.note("New accounts: photos, videos and music open in Media")
        }
        Ok(st) => out.warn(format!("Media defaults for new accounts: dism exited with {st}")),
        Err(e) => out.warn(format!("Media defaults for new accounts: dism: {e}")),
    }
}

fn notify_associations() {
    unsafe { SHChangeNotify(SHCNE_ASSOCCHANGED, SHCNF_IDLIST, None, None) };
}

/// `%SystemDrive%\Users\Default` -> `C:\Users\Default`
fn expand(text: &str) -> String {
    let mut out = String::new();
    let mut rest = text;
    while let Some(i) = rest.find('%') {
        out.push_str(&rest[..i]);
        let after = &rest[i + 1..];
        match after.find('%') {
            Some(j) => {
                let name = &after[..j];
                out.push_str(&std::env::var(name).unwrap_or_else(|_| format!("%{name}%")));
                rest = &after[j + 1..];
            }
            None => {
                out.push_str(&rest[i..]);
                rest = "";
            }
        }
    }
    out.push_str(rest);
    out
}

fn reg_exe(args: &[&str]) -> Result<(), String> {
    use std::os::windows::process::CommandExt;
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    let o = Process::new("reg.exe").args(args).creation_flags(CREATE_NO_WINDOW).output().map_err(|e| format!("reg.exe: {e}"))?;
    if o.status.success() {
        Ok(())
    } else {
        Err(format!("reg {}: {}", args.join(" "), String::from_utf8_lossy(&o.stderr).trim()))
    }
}

/// Run `f` on the Default user hive (what every new account starts from),
/// loaded under HKLM; it is unloaded afterwards whatever `f` returns.
fn with_default_hive<T>(f: impl FnOnce(&str) -> Result<T, String>) -> Result<T, String> {
    let dir = reg::open(HKEY_LOCAL_MACHINE, r"Software\Microsoft\Windows NT\CurrentVersion\ProfileList")
        .and_then(|k| k.string("Default"))
        .map(|d| expand(&d))
        .unwrap_or_else(|| expand(r"%SystemDrive%\Users\Default"));
    let hive = Path::new(&dir).join("NTUSER.DAT");
    if !hive.exists() {
        return Err(format!("no Default user hive at {}", hive.display()));
    }
    let mount = format!(r"HKLM\{DEFAULT_HIVE_MOUNT}");
    // A mount left by a run that stopped half-way.
    let _ = reg_exe(&["unload", &mount]);
    reg_exe(&["load", &mount, &s(&hive)])?;
    let r = f(&format!(r"{DEFAULT_HIVE_MOUNT}\"));
    let mut unloaded = Err(String::new());
    for _ in 0..10 {
        unloaded = reg_exe(&["unload", &mount]);
        if unloaded.is_ok() {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(300));
    }
    let r = r?;
    unloaded.map_err(|e| format!("could not unload the Default user hive: {e}"))?;
    Ok(r)
}

// ---------------------------------------------------------------------------
// Install

/// The machine-wide half (elevated): files, ProgramData config, Winlogon shell
/// for every account, folder handler for new accounts, Settings > Apps.
pub fn install_machine(folders: bool, out: &mut Out) -> Result<(), String> {
    let dir = machine_dir();
    let exe = write_files(&dir, out)?;

    let config = machine_data_dir().join("config.toml");
    if !config.exists() {
        files::put(&config, wex_core::config::DEFAULT_CONFIG_TOML.as_bytes())?;
        out.note(format!("Starting settings for new accounts: {}", config.display()));
    }

    let winlogon = reg::create(HKEY_LOCAL_MACHINE, plan::WINLOGON_KEY)?;
    let previous = winlogon.string("Shell").unwrap_or_default();
    if !plan::is_ours(&previous) {
        reg::create(HKEY_LOCAL_MACHINE, plan::STATE_KEY)?.set_string("PreviousShell", &previous)?;
    }
    winlogon.set_string("Shell", &plan::quote(&s(&exe)))?;
    out.note(format!("Shell for every account: {}", exe.display()));

    if folders {
        match with_default_hive(|prefix| register_folders(HKEY_LOCAL_MACHINE, prefix, &exe)) {
            Ok(()) => out.note("New accounts: folders open in wexplorer"),
            Err(e) => out.warn(format!("New accounts keep the system folder handler: {e}")),
        }
    }
    release_edges(out);
    replace_taskmgr(&dir.join("wex-taskmgr.exe"), out);
    install_search_service(&dir, out);
    install_lock_service(&dir, out);
    match register_media(HKEY_LOCAL_MACHINE, &dir) {
        Ok(true) => {
            out.note("Media: offered for photos, videos and music (Settings > Default apps)");
            media_defaults_for_new_accounts(&dir, out);
            notify_associations();
        }
        Ok(false) => {}
        Err(e) => out.warn(format!("Media is not registered: {e}")),
    }
    match register_themes(HKEY_LOCAL_MACHINE, &dir.join("wexplorer.exe")) {
        Ok(()) => out.note("Theme files (.wextheme) open in wexplorer"),
        Err(e) => out.warn(format!("Theme files are not registered: {e}")),
    }
    match register_downloads(HKEY_LOCAL_MACHINE, &dir, &programs_dir(true)) {
        Ok(true) => out.note(format!("Downloads: in Start; the browser extension is in {}", dir.join("extension").display())),
        Ok(false) => {}
        Err(e) => out.warn(format!("Downloads is not fully registered: {e}")),
    }
    write_entry(HKEY_LOCAL_MACHINE, &dir)?;
    out.note(format!("Settings > Apps: wexplorer {}", plan::VERSION));
    Ok(())
}

/// Turn Windows' own edge swipes off (remembering how it was), so surface
/// mode's edge swipes work.
fn release_edges(out: &mut Out) {
    let state = match reg::create(HKEY_LOCAL_MACHINE, plan::STATE_KEY) {
        Ok(k) => k,
        Err(e) => return out.warn(format!("Edge swipes: {e}")),
    };
    let edge = match reg::create(HKEY_LOCAL_MACHINE, plan::EDGE_UI_KEY) {
        Ok(k) => k,
        Err(e) => return out.warn(format!("Edge swipes stay with Windows: {e}")),
    };
    let before = edge.get("AllowEdgeSwipe").filter(|b| b.len() >= 4).map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]));
    if state.get("EdgeSwipeSaved").is_none() {
        let _ = state.set_dword("EdgeSwipeSaved", 1);
        match before {
            Some(v) => {
                let _ = state.set_dword("PreviousAllowEdgeSwipe", v);
            }
            None => {
                state.delete("PreviousAllowEdgeSwipe");
            }
        }
    }
    match edge.set_dword("AllowEdgeSwipe", 0) {
        Ok(()) => out.note("Screen-edge swipes go to wexplorer (surface mode)"),
        Err(e) => out.warn(format!("Edge swipes stay with Windows: {e}")),
    }
}

/// Windows starts wex-taskmgr.exe for taskmgr.exe (Ctrl+Shift+Esc,
/// Ctrl+Alt+Del, Run), remembering a debugger someone else had set.
fn replace_taskmgr(exe: &Path, out: &mut Out) {
    if !exe.exists() {
        return;
    }
    let (state, ifeo) = match (reg::create(HKEY_LOCAL_MACHINE, plan::STATE_KEY), reg::create(HKEY_LOCAL_MACHINE, plan::IFEO_TASKMGR_KEY)) {
        (Ok(s), Ok(i)) => (s, i),
        (Err(e), _) | (_, Err(e)) => return out.warn(format!("Task Manager stays Windows' own: {e}")),
    };
    let before = ifeo.string("Debugger").unwrap_or_default();
    if state.get("TaskmgrSaved").is_none() {
        let _ = state.set_dword("TaskmgrSaved", 1);
        if !before.is_empty() && !plan::is_our_taskmgr(&before) {
            let _ = state.set_string("PreviousTaskmgrDebugger", &before);
        }
    }
    match ifeo.set_string("Debugger", &plan::quote(&s(exe))) {
        Ok(()) => out.note("Task Manager: wexplorer's (Ctrl+Shift+Esc, Ctrl+Alt+Del, taskmgr)"),
        Err(e) => out.warn(format!("Task Manager stays Windows' own: {e}")),
    }
}

/// Windows' Task Manager again (or the debugger set before the install).
fn restore_taskmgr(out: &mut Out) {
    let Some(ifeo) = reg::open(HKEY_LOCAL_MACHINE, plan::IFEO_TASKMGR_KEY) else { return };
    if !ifeo.string("Debugger").is_some_and(|d| plan::is_our_taskmgr(&d)) {
        return;
    }
    let previous =
        reg::open(HKEY_LOCAL_MACHINE, plan::STATE_KEY).and_then(|k| k.string("PreviousTaskmgrDebugger")).filter(|v| !v.is_empty());
    match previous {
        Some(v) => {
            let _ = ifeo.set_string("Debugger", &v);
        }
        None => {
            ifeo.delete("Debugger");
        }
    }
    out.note("Task Manager: Windows' own again");
}

/// Put Windows' edge swipes back as they were before the install.
fn restore_edges(out: &mut Out) {
    let Some(state) = reg::open(HKEY_LOCAL_MACHINE, plan::STATE_KEY) else { return };
    if state.get("EdgeSwipeSaved").is_none() {
        return;
    }
    let previous = state.get("PreviousAllowEdgeSwipe").filter(|b| b.len() >= 4).map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]));
    if let Ok(edge) = reg::create(HKEY_LOCAL_MACHINE, plan::EDGE_UI_KEY) {
        match previous {
            Some(v) => {
                let _ = edge.set_dword("AllowEdgeSwipe", v);
            }
            None => {
                edge.delete("AllowEdgeSwipe");
            }
        }
        out.note("Screen-edge swipes back to Windows");
    }
}

/// The current account's half of a machine-wide install.
pub fn install_machine_user_part(folders: bool, out: &mut Out) -> Result<(), String> {
    let exe = machine_dir().join("wexplorer.exe");
    if let Some(k) = reg::open(HKEY_CURRENT_USER, plan::WINLOGON_KEY) {
        match k.string("Shell") {
            // An older per-account wexplorer would win over the machine one.
            Some(v) if plan::is_ours(&v) => {
                k.delete("Shell");
                out.note("Removed this account's own shell setting, so it uses the one for everyone");
            }
            Some(v) if !v.trim().is_empty() => {
                out.warn(format!("This account has its own shell ({v}), which Windows starts in place of wexplorer"))
            }
            _ => {}
        }
    }
    if folders {
        register_folders(HKEY_CURRENT_USER, "", &exe)?;
        notify_associations();
        out.note("This account: folders open in wexplorer");
    }
    Ok(())
}

/// Install for the current account only (no elevation).
pub fn install_user(folders: bool, out: &mut Out) -> Result<(), String> {
    let dir = user_dir();
    let exe = write_files(&dir, out)?;
    reg::create(HKEY_CURRENT_USER, plan::WINLOGON_KEY)?.set_string("Shell", &plan::quote(&s(&exe)))?;
    out.note(format!("Shell for this account: {}", exe.display()));
    if folders {
        register_folders(HKEY_CURRENT_USER, "", &exe)?;
        notify_associations();
        out.note("Folders open in wexplorer");
    }
    match register_media(HKEY_CURRENT_USER, &dir) {
        Ok(true) => {
            notify_associations();
            out.note("Media: offered for photos, videos and music (Settings > Default apps)");
        }
        Ok(false) => {}
        Err(e) => out.warn(format!("Media is not registered: {e}")),
    }
    match register_themes(HKEY_CURRENT_USER, &dir.join("wexplorer.exe")) {
        Ok(()) => out.note("Theme files (.wextheme) open in wexplorer"),
        Err(e) => out.warn(format!("Theme files are not registered: {e}")),
    }
    match register_downloads(HKEY_CURRENT_USER, &dir, &programs_dir(false)) {
        Ok(true) => out.note(format!("Downloads: in Start; the browser extension is in {}", dir.join("extension").display())),
        Ok(false) => {}
        Err(e) => out.warn(format!("Downloads is not fully registered: {e}")),
    }
    write_entry(HKEY_CURRENT_USER, &dir)?;
    out.note(format!("Settings > Apps: wexplorer {}", plan::VERSION));
    Ok(())
}

pub fn install(scope: Scope, folders: bool, out: &mut Out) -> Result<(), String> {
    match scope {
        Scope::User => install_user(folders, out),
        Scope::Machine => {
            super::elevated(
                &if folders { "--elevated-install".to_owned() } else { "--elevated-install --no-folders".to_owned() },
                out,
                |out| install_machine(folders, out),
            )?;
            install_machine_user_part(folders, out)
        }
    }
}

// ---------------------------------------------------------------------------
// Uninstall

/// The machine-wide half (elevated).
pub fn uninstall_machine(out: &mut Out) -> Result<(), String> {
    let previous = reg::open(HKEY_LOCAL_MACHINE, plan::STATE_KEY).and_then(|k| k.string("PreviousShell"));
    let shell = plan::restore_shell(previous.as_deref());
    restore_edges(out);
    restore_taskmgr(out);
    unregister_media(HKEY_LOCAL_MACHINE);
    unregister_themes(HKEY_LOCAL_MACHINE);
    unregister_downloads(HKEY_LOCAL_MACHINE, &programs_dir(true));
    if reg::open(HKEY_LOCAL_MACHINE, plan::STATE_KEY).and_then(|k| k.get("MediaDefaults")).is_some() {
        use std::os::windows::process::CommandExt;
        let _ = Process::new("dism.exe")
            .args(["/Online", "/Quiet", "/NoRestart", "/Remove-DefaultAppAssociations"])
            .creation_flags(0x0800_0000)
            .status();
        out.note("New accounts: Windows' default apps again");
    }
    let winlogon = reg::create(HKEY_LOCAL_MACHINE, plan::WINLOGON_KEY)?;
    if winlogon.string("Shell").map(|v| plan::is_ours(&v)).unwrap_or(true) {
        winlogon.set_string("Shell", &shell)?;
        out.note(format!("Shell for every account: {shell}"));
    }
    reg::delete_tree(HKEY_LOCAL_MACHINE, plan::STATE_KEY);

    match with_default_hive(|prefix| Ok(unregister_folders(HKEY_LOCAL_MACHINE, prefix))) {
        Ok(true) => out.note("New accounts: the system folder handler again"),
        Ok(false) => out.warn("New accounts: the folder handler could not be fully removed"),
        Err(e) => out.warn(e),
    }

    let dir = reg::open(HKEY_LOCAL_MACHINE, plan::UNINSTALL_KEY)
        .and_then(|k| k.string("InstallLocation"))
        .filter(|d| !d.trim().is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(machine_dir);
    uninstall_search_service(&dir, out);
    uninstall_lock_service(&dir, out);
    if files::remove_dir(&dir) {
        out.note(format!("{} is in use; what is left goes at the next restart", dir.display()));
    } else {
        out.note(format!("Removed {}", dir.display()));
    }
    let data = machine_data_dir();
    let config = data.join("config.toml");
    if fs::read_to_string(&config).map(|t| plan::same_text(&t, wex_core::config::DEFAULT_CONFIG_TOML)).unwrap_or(false) {
        let _ = fs::remove_file(&config);
    }
    if fs::remove_dir(&data).is_err() && data.exists() {
        out.note(format!("Kept {} (changed settings)", data.display()));
    }
    reg::delete_tree(HKEY_LOCAL_MACHINE, plan::UNINSTALL_KEY);
    Ok(())
}

/// The current account's half: its shell setting, its folder handler and a
/// per-account install.
pub fn uninstall_user(out: &mut Out) -> Result<(), String> {
    if let Some(k) = reg::open(HKEY_CURRENT_USER, plan::WINLOGON_KEY) {
        if k.string("Shell").map(|v| plan::is_ours(&v)).unwrap_or(false) {
            k.delete("Shell");
            out.note("This account's shell setting removed");
        }
    }
    unregister_media(HKEY_CURRENT_USER);
    unregister_themes(HKEY_CURRENT_USER);
    unregister_downloads(HKEY_CURRENT_USER, &programs_dir(false));
    if unregister_folders(HKEY_CURRENT_USER, "") {
        notify_associations();
    } else {
        out.warn("This account's folder handler could not be fully removed");
    }
    if let Some(dir) = reg::open(HKEY_CURRENT_USER, plan::UNINSTALL_KEY)
        .map(|k| k.string("InstallLocation").filter(|d| !d.trim().is_empty()).map(PathBuf::from).unwrap_or_else(user_dir))
    {
        if files::remove_dir(&dir) {
            // Without administrator rights nothing can be deleted at restart;
            // the next sign-in does it instead.
            let cmd = format!("cmd.exe /c rd /s /q {}", plan::quote(&s(&dir)));
            reg::create(HKEY_CURRENT_USER, plan::RUN_ONCE_KEY)?.set_string("wexplorer-cleanup", &cmd)?;
            out.note(format!("{} is in use; the rest goes at the next sign-in", dir.display()));
        } else {
            out.note(format!("Removed {}", dir.display()));
        }
        reg::delete_tree(HKEY_CURRENT_USER, plan::UNINSTALL_KEY);
    }
    Ok(())
}

pub fn uninstall(out: &mut Out) -> Result<(), String> {
    let before = installed();
    if !before.any() {
        out.note("wexplorer is not installed.");
        return Ok(());
    }
    uninstall_user(out)?;
    if before.machine_any() {
        super::elevated("--elevated-uninstall", out, uninstall_machine)?;
    }
    out.note("Sign out and back in to return to explorer.exe.");
    Ok(())
}
