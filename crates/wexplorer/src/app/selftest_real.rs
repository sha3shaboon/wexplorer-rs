//! Self-test stage: real apps with Explorer gone (M24).
//!
//! The stand-in clients test each protocol on its own; this stage runs
//! software that ships on Windows, or with it on the test machine, and
//! checks it works with wexplorer as the only shell:
//!
//! * a Windows Forms tray icon (PowerShell's `NotifyIcon`): it shows with
//!   its picture and tip, its balloon shows, and a click reaches it;
//! * a file opened by its type (one the test registers for this user, as
//!   an installer would; the apps installed on CI all claim `.txt`, and
//!   Windows then asks which to use): Notepad opens it and its window gets
//!   a taskbar button;
//! * a Windows Forms Open dialog (the common item dialog): it opens with
//!   its folder view, and closes with Cancel;
//! * a Windows Forms Save dialog: pressing Save saves;
//! * the context menu entries of 7-Zip, Notepad++ and VS Code, those that
//!   are installed, appear in the context menu of a file;
//! * Microsoft Edge, when installed: its window gets a button with its
//!   own app id, and its jump list (its tasks) heads the button's menu;
//! * VLC, when installed, playing a tone: its thumbnail toolbar buttons
//!   reach its button and its hover preview.
//!
//! Shell mode only: with Explorer running these prove nothing.

use std::cell::RefCell;
use std::path::{Path, PathBuf};
use std::process::{Child, Command};

use windows::core::{BOOL, HSTRING, PCWSTR};
use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::UI::Shell::ShellExecuteW;
use windows::Win32::UI::WindowsAndMessaging::{
    EnumChildWindows, EnumWindows, GetClassNameW, GetDlgItem, GetWindowTextW, IsWindowVisible, PostMessageW, IDOK, SW_SHOWNORMAL, WM_CLOSE,
    WM_COMMAND,
};

use wex_core::exthost::Target;
use wex_core::menu::MenuItem;

use super::popup::Purpose;
use super::selftest::{click_at, SelfTest, DAILY as AFTER, REAL};
use super::shell::{Mode, Shell};
use super::{log, tracker};

const TRAY_TIP: &str = "Wex real tray";
const DIALOG_TITLE: &str = "Wex real open";
const TEXT_FILE: &str = "readme-wex.txt";
/// A file of a type the test registers (per user) to open in Notepad: the
/// apps CI installs all claim `.txt`, and Windows then asks which to use.
const TYPED_FILE: &str = "readme-wex.wexreal";
const TYPE_EXT: &str = ".wexreal";
const TYPE_PROGID: &str = "Wexplorer.RealAppTest";
const SAVE_TITLE: &str = "Wex real save";
const SAVED_FILE: &str = "saved-by-dialog.txt";

#[derive(Default)]
struct Ctx {
    children: Vec<Child>,
    windows: Vec<HWND>,
    edge: Option<HWND>,
}

thread_local! {
    static CTX: RefCell<Ctx> = RefCell::new(Ctx::default());
}

fn work(st: &SelfTest) -> PathBuf {
    st.dir.join("realapps")
}

const TRAY_PS1: &str = r#"
Add-Type -AssemblyName System.Windows.Forms
$dir = $args[0]
$n = New-Object System.Windows.Forms.NotifyIcon
$n.Icon = [System.Drawing.SystemIcons]::Information
$n.Text = 'Wex real tray'
$n.add_MouseClick({ param($s, $e) Set-Content -Path (Join-Path $dir 'tray-clicked.txt') -Value $e.Button })
$n.Visible = $true
$n.ShowBalloonTip(8000, 'Real app', 'Hello from Windows Forms', [System.Windows.Forms.ToolTipIcon]::Info)
$t = New-Object System.Windows.Forms.Timer
$t.Interval = 90000
$t.add_Tick({ [System.Windows.Forms.Application]::Exit() })
$t.Start()
[System.Windows.Forms.Application]::Run()
$n.Dispose()
"#;

const DIALOG_PS1: &str = r#"
Add-Type -AssemblyName System.Windows.Forms
$dir = $args[0]
$d = New-Object System.Windows.Forms.OpenFileDialog
$d.Title = 'Wex real open'
$d.InitialDirectory = $dir
$r = $d.ShowDialog()
Set-Content -Path (Join-Path $dir 'dialog-result.txt') -Value $r
"#;

const SAVE_PS1: &str = r#"
Add-Type -AssemblyName System.Windows.Forms
$dir = $args[0]
$d = New-Object System.Windows.Forms.SaveFileDialog
$d.Title = 'Wex real save'
$d.InitialDirectory = $dir
$d.FileName = 'saved-by-dialog.txt'
$d.OverwritePrompt = $false
$r = $d.ShowDialog()
if ($r -eq 'OK') { Set-Content -Path $d.FileName -Value 'saved' }
Set-Content -Path (Join-Path $dir 'save-result.txt') -Value "$r $($d.FileName)"
"#;

fn powershell(script: &Path, dir: &Path) -> std::io::Result<Child> {
    Command::new("powershell.exe")
        .args(["-NoProfile", "-NonInteractive", "-ExecutionPolicy", "Bypass", "-STA", "-File"])
        .arg(script)
        .arg(dir)
        .spawn()
}

fn text_of(hwnd: HWND) -> String {
    let mut buf = [0u16; 256];
    let n = unsafe { GetWindowTextW(hwnd, &mut buf) } as usize;
    String::from_utf16_lossy(&buf[..n.min(buf.len())])
}

fn class_of(hwnd: HWND) -> String {
    let mut buf = [0u16; 128];
    let n = unsafe { GetClassNameW(hwnd, &mut buf) } as usize;
    String::from_utf16_lossy(&buf[..n.min(buf.len())])
}

/// The visible top-level windows whose title has `part`.
fn windows_titled(part: &str) -> Vec<HWND> {
    unsafe extern "system" fn cb(hwnd: HWND, lp: LPARAM) -> BOOL {
        let v = unsafe { &mut *(lp.0 as *mut Vec<HWND>) };
        if unsafe { IsWindowVisible(hwnd) }.as_bool() {
            v.push(hwnd);
        }
        true.into()
    }
    let mut all: Vec<HWND> = Vec::new();
    unsafe {
        let _ = EnumWindows(Some(cb), LPARAM(&mut all as *mut _ as isize));
    }
    let part = part.to_lowercase();
    all.into_iter().filter(|&h| text_of(h).to_lowercase().contains(&part)).collect()
}

/// Whether `hwnd` has a descendant of window class `class`.
fn has_child_class(hwnd: HWND, class: &str) -> bool {
    struct Find<'a> {
        class: &'a str,
        found: bool,
    }
    unsafe extern "system" fn cb(h: HWND, lp: LPARAM) -> BOOL {
        let f = unsafe { &mut *(lp.0 as *mut Find) };
        if class_of(h) == f.class {
            f.found = true;
            return false.into();
        }
        true.into()
    }
    let mut f = Find { class, found: false };
    unsafe {
        let _ = EnumChildWindows(Some(hwnd), Some(cb), LPARAM(&mut f as *mut _ as isize));
    }
    f.found
}

fn edge_exe() -> Option<PathBuf> {
    [r"C:\Program Files (x86)\Microsoft\Edge\Application\msedge.exe", r"C:\Program Files\Microsoft\Edge\Application\msedge.exe"]
        .iter()
        .map(PathBuf::from)
        .find(|p| p.exists())
}

fn vlc_exe() -> Option<PathBuf> {
    [r"C:\Program Files\VideoLAN\VLC\vlc.exe", r"C:\Program Files (x86)\VideoLAN\VLC\vlc.exe"]
        .iter()
        .map(PathBuf::from)
        .find(|p| p.exists())
}

/// The installed apps whose entries a file's context menu should show:
/// (check, a word of the entry).
fn installed_menu_apps() -> Vec<(&'static str, &'static str)> {
    [
        ("realapp_7zip_menu", r"C:\Program Files\7-Zip\7-zip.dll", "7-Zip"),
        ("realapp_notepadpp_menu", r"C:\Program Files\Notepad++\notepad++.exe", "Notepad++"),
        ("realapp_vscode_menu", r"C:\Program Files\Microsoft VS Code\Code.exe", "Code"),
    ]
    .into_iter()
    .filter(|(_, path, _)| Path::new(path).exists())
    .map(|(check, _, label)| (check, label))
    .collect()
}

/// Three seconds of a soft 440 Hz tone, as a WAV file.
fn tone_wav() -> Vec<u8> {
    let rate = 22_050u32;
    let samples: Vec<i16> =
        (0..rate * 3).map(|i| ((i as f32 / rate as f32 * 440.0 * std::f32::consts::TAU).sin() * 3000.0) as i16).collect();
    let data = samples.len() as u32 * 2;
    let mut v = Vec::with_capacity(44 + data as usize);
    v.extend(b"RIFF");
    v.extend((36 + data).to_le_bytes());
    v.extend(b"WAVEfmt ");
    v.extend(16u32.to_le_bytes());
    v.extend(1u16.to_le_bytes()); // PCM
    v.extend(1u16.to_le_bytes()); // mono
    v.extend(rate.to_le_bytes());
    v.extend((rate * 2).to_le_bytes());
    v.extend(2u16.to_le_bytes());
    v.extend(16u16.to_le_bytes());
    v.extend(b"data");
    v.extend(data.to_le_bytes());
    v.extend(samples.iter().flat_map(|s| s.to_le_bytes()));
    v
}

fn has_label(items: &[MenuItem], part: &str) -> bool {
    items.iter().any(|m| m.display_label().contains(part) || m.children().is_some_and(|c| has_label(c, part)))
}

/// Register (or, with `on` false, remove) the test's file type for this user.
fn register_type(on: bool) {
    use windows::Win32::System::Registry::{RegDeleteTreeW, RegSetKeyValueW, HKEY_CURRENT_USER, REG_SZ};
    use windows::Win32::UI::Shell::{SHChangeNotify, SHCNE_ASSOCCHANGED, SHCNF_IDLIST};
    let set = |key: &str, value: &str| {
        let key = wex_win::util::wide(&format!(r"Software\Classes\{key}"));
        let data: Vec<u16> = value.encode_utf16().chain(Some(0)).collect();
        unsafe {
            let _ = RegSetKeyValueW(
                HKEY_CURRENT_USER,
                PCWSTR(key.as_ptr()),
                PCWSTR::null(),
                REG_SZ.0,
                Some(data.as_ptr() as *const _),
                (data.len() * 2) as u32,
            );
        }
    };
    if on {
        set(TYPE_EXT, TYPE_PROGID);
        set(&format!(r"{TYPE_PROGID}\shell\open\command"), r#""C:\Windows\System32\notepad.exe" "%1""#);
    } else {
        for key in [TYPE_EXT, TYPE_PROGID] {
            let key = wex_win::util::wide(&format!(r"Software\Classes\{key}"));
            unsafe {
                let _ = RegDeleteTreeW(HKEY_CURRENT_USER, PCWSTR(key.as_ptr()));
            }
        }
    }
    unsafe { SHChangeNotify(SHCNE_ASSOCCHANGED, SHCNF_IDLIST, None, None) };
}

/// Visible windows' titles, for a failure's detail.
fn visible_titles() -> Vec<String> {
    let mut v: Vec<String> = windows_titled("").into_iter().map(text_of).filter(|t| !t.is_empty()).collect();
    v.truncate(12);
    v
}

fn close_all() {
    register_type(false);
    CTX.with(|c| {
        let mut c = c.borrow_mut();
        let edge = c.edge.take();
        for h in c.windows.drain(..).chain(edge) {
            unsafe {
                let _ = PostMessageW(Some(h), WM_CLOSE, WPARAM(0), LPARAM(0));
            }
        }
        for mut child in c.children.drain(..) {
            let _ = child.kill();
            let _ = child.wait();
        }
    });
}

pub fn step(sh: &mut Shell, st: &mut SelfTest) {
    let n = st.step - REAL;
    match n {
        0 => {
            if sh.mode != Mode::Shell {
                st.goto(AFTER);
                return;
            }
            sh.close_flyout();
            sh.hide_start();
            let dir = work(st);
            let _ = std::fs::create_dir_all(&dir);
            for f in ["tray-clicked.txt", "dialog-result.txt", "save-result.txt", SAVED_FILE] {
                let _ = std::fs::remove_file(dir.join(f));
            }
            let written = std::fs::write(dir.join("tray.ps1"), TRAY_PS1)
                .and_then(|_| std::fs::write(dir.join("dialog.ps1"), DIALOG_PS1))
                .and_then(|_| std::fs::write(dir.join("save.ps1"), SAVE_PS1))
                .and_then(|_| std::fs::write(dir.join(TEXT_FILE), "Opened by its type, with Explorer gone.\r\n"))
                .and_then(|_| std::fs::write(dir.join(TYPED_FILE), "Opened by its type, with Explorer gone.\r\n"));
            register_type(true);
            if let Err(e) = written {
                st.check("realapp_setup", false, e.to_string());
                st.goto(AFTER);
                return;
            }
            match powershell(&dir.join("tray.ps1"), &dir) {
                Ok(c) => CTX.with(|x| x.borrow_mut().children.push(c)),
                Err(e) => st.check("realapp_tray_icon", false, format!("powershell: {e}")),
            }
            st.next();
        }
        // A Windows Forms tray icon.
        1 => {
            let found = sh.tray.model.icons().iter().position(|i| i.tip == TRAY_TIP);
            // The balloon follows the icon by a moment: give it up to 8 s.
            let ready = found.is_some() && (sh.balloon.is_some() || st.waited(8_000));
            if let (Some(i), true) = (found, ready) {
                let ic = sh.tray.model.icons()[i].clone();
                st.check("realapp_tray_icon", true, format!("version {}", ic.version));
                st.check("realapp_tray_icon_picture", sh.tray_bitmap(ic.hwnd, ic.uid).is_some(), "");
                st.check("realapp_tray_balloon", sh.balloon.is_some(), "");
                st.shot(sh, "m24-real-tray");
                match sh.tray_icon_screen_rect(i) {
                    Some(r) => click_at((r.left + r.right) / 2, (r.top + r.bottom) / 2),
                    None => st.check("realapp_tray_click", false, "icon not on screen"),
                }
                st.next();
            } else if found.is_none() && st.waited(30_000) {
                if !st.has("realapp_tray_icon") {
                    let tips: Vec<String> = sh.tray.model.icons().iter().map(|i| i.tip.clone()).collect();
                    st.check("realapp_tray_icon", false, format!("icons: {tips:?}"));
                }
                st.goto(REAL + 3);
            }
        }
        2 => {
            let got = std::fs::read_to_string(work(st).join("tray-clicked.txt")).unwrap_or_default();
            if got.contains("Left") || st.waited(6000) {
                if !st.has("realapp_tray_click") {
                    st.check("realapp_tray_click", got.contains("Left"), got.trim().to_owned());
                }
                st.next();
            }
        }
        // A file opened by its type.
        3 => {
            let file = work(st).join(TYPED_FILE);
            let r = unsafe {
                ShellExecuteW(None, &HSTRING::from("open"), &HSTRING::from(file.as_os_str()), PCWSTR::null(), PCWSTR::null(), SW_SHOWNORMAL)
            };
            if (r.0 as isize) <= 32 {
                st.check("realapp_file_association", false, format!("ShellExecute {}", r.0 as isize));
                st.goto(REAL + 5);
                return;
            }
            st.next();
        }
        4 => {
            let found = windows_titled("readme-wex");
            if let Some(&h) = found.first() {
                st.check("realapp_file_association", true, format!("{:?} ({})", text_of(h), class_of(h)));
                let id = tracker::id_of(h);
                let button = sh.model.get(id).is_some() && sh.taskbar.last_groups.iter().any(|g| g.windows.contains(&id));
                st.check("realapp_window_on_taskbar", button, "");
                st.shot(sh, "m24-real-file");
                CTX.with(|c| c.borrow_mut().windows.extend(found));
                st.next();
            } else if st.waited(25_000) {
                st.check("realapp_file_association", false, format!("no window titled readme-wex; windows: {:?}", visible_titles()));
                st.next();
            }
        }
        // The common Open dialog.
        5 => {
            let dir = work(st);
            match powershell(&dir.join("dialog.ps1"), &dir) {
                Ok(c) => CTX.with(|x| x.borrow_mut().children.push(c)),
                Err(e) => {
                    st.check("realapp_open_dialog", false, format!("powershell: {e}"));
                    st.goto(REAL + 8);
                    return;
                }
            }
            st.next();
        }
        6 => {
            let found = windows_titled(DIALOG_TITLE);
            if let Some(&h) = found.first() {
                if !st.waited(1500) {
                    return; // Let its folder view fill.
                }
                st.check("realapp_open_dialog", true, class_of(h));
                st.check("realapp_open_dialog_folder_view", has_child_class(h, "SHELLDLL_DefView"), "");
                st.shot(sh, "m24-real-open-dialog");
                unsafe {
                    let _ = PostMessageW(Some(h), WM_CLOSE, WPARAM(0), LPARAM(0));
                }
                st.next();
            } else if st.waited(30_000) {
                st.check("realapp_open_dialog", false, "no dialog");
                st.goto(REAL + 8);
            }
        }
        7 => {
            let got = std::fs::read_to_string(work(st).join("dialog-result.txt")).unwrap_or_default();
            if !got.is_empty() || st.waited(8000) {
                st.check("realapp_open_dialog_closes", got.contains("Cancel"), got.trim().to_owned());
                st.next();
            }
        }
        // The common Save dialog: it saves.
        8 => {
            let dir = work(st);
            match powershell(&dir.join("save.ps1"), &dir) {
                Ok(c) => CTX.with(|x| x.borrow_mut().children.push(c)),
                Err(e) => {
                    st.check("realapp_save_dialog", false, format!("powershell: {e}"));
                    st.goto(REAL + 11);
                    return;
                }
            }
            st.next();
        }
        9 => {
            let found = windows_titled(SAVE_TITLE);
            if let Some(&h) = found.first() {
                if !st.waited(1500) {
                    return;
                }
                st.check("realapp_save_dialog", true, class_of(h));
                // Its Save button, pressed.
                unsafe {
                    let button = GetDlgItem(Some(h), IDOK.0).unwrap_or_default();
                    let _ = PostMessageW(Some(h), WM_COMMAND, WPARAM(IDOK.0 as usize), LPARAM(button.0 as isize));
                }
                st.next();
            } else if st.waited(30_000) {
                st.check("realapp_save_dialog", false, "no dialog");
                st.goto(REAL + 11);
            }
        }
        10 => {
            let dir = work(st);
            let got = std::fs::read_to_string(dir.join("save-result.txt")).unwrap_or_default();
            if !got.is_empty() || st.waited(10_000) {
                let saved = std::fs::read_to_string(dir.join(SAVED_FILE)).unwrap_or_default();
                st.check("realapp_save_dialog_saves", got.starts_with("OK") && saved.contains("saved"), got.trim().to_owned());
                // A dialog still open is closed.
                for h in windows_titled(SAVE_TITLE) {
                    unsafe {
                        let _ = PostMessageW(Some(h), WM_CLOSE, WPARAM(0), LPARAM(0));
                    }
                }
                st.next();
            }
        }
        // The context menu entries of the apps installed.
        11 => {
            if installed_menu_apps().is_empty() {
                log::info("selftest: no app with context menu entries is installed");
                st.goto(REAL + 13);
                return;
            }
            let file = work(st).join(TEXT_FILE).to_string_lossy().into_owned();
            sh.open_context_menu(Purpose::DeskItems(vec![file.clone()]), Vec::new(), Some(Target::Items(vec![file])), (400, 300));
            st.next();
        }
        12 => {
            let items = sh.menu.as_ref().map(|m| m.view.items.clone()).unwrap_or_default();
            let apps = installed_menu_apps();
            let all = apps.iter().all(|(_, label)| has_label(&items, label));
            if all || st.waited(8000) {
                let labels = super::selftest_desk::menu_labels(&items);
                for (check, label) in apps {
                    st.check(check, has_label(&items, label), labels.clone());
                }
                st.shot(sh, "m24-real-menu");
                sh.close_menu();
                st.next();
            }
        }
        // Microsoft Edge: its button and its jump list.
        13 => {
            let Some(exe) = edge_exe() else {
                log::info("selftest: Edge is not installed; its jump list is not checked");
                st.goto(REAL + 16);
                return;
            };
            let profile = work(st).join("edge-profile");
            let spawned = Command::new(exe)
                .arg("--no-first-run")
                .arg("--no-default-browser-check")
                .arg("--disable-sync")
                .arg(format!("--user-data-dir={}", profile.display()))
                .arg("about:blank")
                .spawn();
            match spawned {
                Ok(c) => CTX.with(|x| x.borrow_mut().children.push(c)),
                Err(e) => {
                    st.check("realapp_browser_on_taskbar", false, e.to_string());
                    st.goto(REAL + 16);
                    return;
                }
            }
            st.next();
        }
        14 => {
            let found = sh
                .model
                .items()
                .iter()
                .map(|i| tracker::hwnd_of(i.id))
                .find(|&h| class_of(h) == "Chrome_WidgetWin_1" && text_of(h).contains("Edge"));
            if let Some(h) = found {
                CTX.with(|c| c.borrow_mut().edge = Some(h));
                let app = sh.window_apps.get(&tracker::id_of(h)).cloned();
                st.check("realapp_browser_on_taskbar", true, format!("{:?}", app.as_ref().and_then(|a| a.aumid.clone())));
                st.next();
            } else if st.waited(40_000) {
                st.check("realapp_browser_on_taskbar", false, "no Edge window");
                st.goto(REAL + 16);
            }
        }
        15 => {
            // Edge writes its tasks a little after it starts.
            let Some(h) = CTX.with(|c| c.borrow().edge) else {
                st.goto(REAL + 16);
                return;
            };
            if st.counter % 10 == 0 {
                let app = sh.window_apps.get(&tracker::id_of(h)).cloned();
                let jump = app.map(|a| super::jumplist::load(&a)).unwrap_or_default();
                let tasks: Vec<String> =
                    jump.sections.iter().filter(|(n, _)| n == "Tasks").flat_map(|(_, i)| i.iter().map(|i| i.title.clone())).collect();
                if !tasks.is_empty() {
                    st.check("realapp_browser_jump_list", true, tasks.join(", "));
                    let id = tracker::id_of(h);
                    if let Some(i) = sh.taskbar.last_groups.iter().position(|g| g.windows.contains(&id)) {
                        let at = sh.button_rect(i).map(|r| (r.left + r.width() / 2, r.top + r.height() / 2)).unwrap_or_default();
                        sh.open_group_menu(i, at);
                        st.shot(sh, "m24-real-edge-jump-list");
                        sh.close_menu();
                    }
                    st.next();
                    return;
                }
            }
            st.counter += 1;
            if st.waited(45_000) {
                st.check("realapp_browser_jump_list", false, "no tasks in Edge's jump list");
                st.next();
            }
        }
        // VLC: a real media player's thumbnail buttons.
        16 => {
            let Some(exe) = vlc_exe() else {
                log::info("selftest: VLC is not installed; its thumbnail buttons are not checked");
                st.goto(REAL + 18);
                return;
            };
            let song = work(st).join("tone.wav");
            let spawned = std::fs::write(&song, tone_wav())
                .and_then(|_| Command::new(exe).args(["--no-qt-privacy-ask", "--no-qt-updates-notif", "--loop"]).arg(&song).spawn());
            match spawned {
                Ok(c) => CTX.with(|x| x.borrow_mut().children.push(c)),
                Err(e) => {
                    st.check("realapp_media_thumbnail_buttons", false, e.to_string());
                    st.goto(REAL + 18);
                    return;
                }
            }
            st.next();
        }
        17 => {
            let vlc = sh.taskband.list.buttons.iter().find(|(id, list)| {
                !list.is_empty()
                    && sh.window_apps.get(id).and_then(|a| a.exe.as_deref()).is_some_and(|e| e.to_ascii_lowercase().ends_with("vlc.exe"))
            });
            if let Some((id, list)) = vlc {
                let tips: Vec<String> = list.iter().filter(|b| b.shown()).map(|b| b.tip.clone()).collect();
                st.check("realapp_media_thumbnail_buttons", !tips.is_empty(), tips.join(", "));
                let id = *id;
                if let Some(i) = sh.taskbar.last_groups.iter().position(|g| g.windows.contains(&id)) {
                    if sh.open_peek(i) {
                        st.shot(sh, "m24-real-vlc-preview");
                        sh.close_peek();
                    }
                }
                st.next();
            } else if st.waited(30_000) {
                let windows: Vec<String> = sh
                    .window_apps
                    .iter()
                    .filter(|(_, a)| a.exe.as_deref().is_some_and(|e| e.to_ascii_lowercase().ends_with("vlc.exe")))
                    .map(|(id, _)| text_of(tracker::hwnd_of(*id)))
                    .collect();
                st.check("realapp_media_thumbnail_buttons", false, format!("VLC windows {windows:?}, none with buttons"));
                st.next();
            }
        }
        18 => {
            close_all();
            st.next();
        }
        19 if st.waited(1500) => st.goto(AFTER),
        90 => {
            close_all();
            st.goto(AFTER);
        }
        _ => {}
    }
}
