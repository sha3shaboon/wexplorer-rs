//! The command palette (Alt+Space): one box that finds apps, open windows,
//! shell commands, settings and files, works out sums, opens addresses and
//! searches the web.
//!
//! A first character picks one kind: `>` runs a command line, `=` is the
//! calculator, `?` searches the web, `@` lists open windows and `/` files.
//! Without one everything is mixed, best match first, a few of each kind.

use crate::calc;
use crate::i18n::{tr, tr_fmt, tx};
use crate::search::{self, Candidate};
use crate::settings::{self, Found, PageId};
use crate::symbols as s;

/// What the box is narrowed to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    All,
    Run,
    Calc,
    Web,
    Windows,
    Files,
}

impl Mode {
    /// The mode a query's first character picks, and the rest of it.
    pub fn parse(q: &str) -> (Mode, &str) {
        let t = q.trim_start();
        let mut cs = t.chars();
        let mode = match cs.next() {
            Some('>') => Mode::Run,
            Some('=') => Mode::Calc,
            Some('?') => Mode::Web,
            Some('@') => Mode::Windows,
            Some('/') => Mode::Files,
            _ => return (Mode::All, t.trim()),
        };
        (mode, cs.as_str().trim())
    }

    /// The hint under the box.
    pub fn hint(self) -> &'static str {
        match self {
            Mode::All => tr("Apps, windows, commands, settings and files  ·  > run  = calculate  ? web  @ windows  / files"),
            Mode::Run => tr("Run a command, as Win+R does"),
            Mode::Calc => tr("Calculate: + - * / ^ %, sqrt, sin, log, pi…"),
            Mode::Web => tr("Search Google"),
            Mode::Windows => tr("Open windows"),
            Mode::Files => tr("Files and folders"),
        }
    }
}

/// The shell's own commands.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Cmd {
    Lock,
    SignOut,
    Restart,
    ShutDown,
    Sleep,
    TaskManager,
    Files,
    Settings,
    QuickSettings,
    Notifications,
    Screenshot,
    Record,
    TextFromScreen,
    Clipboard,
    Emoji,
    DarkMode,
    NightLight,
    Wifi,
    Bluetooth,
    DoNotDisturb,
    ShowDesktop,
    TaskView,
    SnapLayouts,
    WindowMenu,
    AlwaysOnTop,
    ColorPicker,
    Ruler,
    Shelf,
    Note,
    Notes,
    EmptyRecycleBin,
    CheckForUpdates,
    Tiling,
    TilingLayout,
    Run,
}

impl Cmd {
    pub const ALL: [Cmd; 35] = [
        Cmd::Lock,
        Cmd::SignOut,
        Cmd::Restart,
        Cmd::ShutDown,
        Cmd::Sleep,
        Cmd::TaskManager,
        Cmd::Files,
        Cmd::Settings,
        Cmd::QuickSettings,
        Cmd::Notifications,
        Cmd::Screenshot,
        Cmd::Record,
        Cmd::TextFromScreen,
        Cmd::Clipboard,
        Cmd::Emoji,
        Cmd::DarkMode,
        Cmd::NightLight,
        Cmd::Wifi,
        Cmd::Bluetooth,
        Cmd::DoNotDisturb,
        Cmd::ShowDesktop,
        Cmd::TaskView,
        Cmd::SnapLayouts,
        Cmd::WindowMenu,
        Cmd::AlwaysOnTop,
        Cmd::ColorPicker,
        Cmd::Ruler,
        Cmd::Shelf,
        Cmd::Note,
        Cmd::Notes,
        Cmd::EmptyRecycleBin,
        Cmd::CheckForUpdates,
        Cmd::Tiling,
        Cmd::TilingLayout,
        Cmd::Run,
    ];

    /// Title, words that also find it, its shortcut, its symbol.
    pub fn info(self) -> (&'static str, &'static str, &'static str, char) {
        match self {
            Cmd::Lock => (tx("Lock"), "lock screen, away", "Win+L", s::LOCK),
            Cmd::SignOut => (tx("Sign out"), "log off, logout", "", s::LOGOUT),
            Cmd::Restart => (tx("Restart"), "reboot", "", s::RESTART_ALT),
            Cmd::ShutDown => (tx("Shut down"), "power off, turn off, shutdown", "", s::POWER_SETTINGS_NEW),
            Cmd::Sleep => (tx("Sleep"), "suspend, standby", "", s::BEDTIME),
            Cmd::TaskManager => (tx("Task Manager"), "processes, kill, taskmgr", "Ctrl+Shift+Esc", s::MONITORING),
            Cmd::Files => (tx("Files"), "explorer, file manager, folders", "Win+E", s::FOLDER),
            Cmd::Settings => (tx("Settings"), "preferences, options, config", "Win+I", s::SETTINGS),
            Cmd::QuickSettings => (tx("Quick settings"), "wifi, volume, brightness", "Win+A", s::TUNE),
            Cmd::Notifications => (tx("Notifications and calendar"), "calendar, notification center", "Win+N", s::NOTIFICATIONS),
            Cmd::Screenshot => (tx("Take a screenshot"), "snip, capture, print screen", "Win+Shift+S", s::SCREENSHOT_REGION),
            Cmd::Record => (tx("Record the screen"), "video, capture, recording", "Win+Shift+R", s::VIDEOCAM),
            Cmd::TextFromScreen => (tx("Copy text from the screen"), "ocr, text extractor, read text", "Win+Shift+T", s::DOCUMENT_SCANNER),
            Cmd::Clipboard => (tx("Clipboard history"), "paste, copy, history", "Win+V", s::CONTENT_PASTE),
            Cmd::Emoji => (tx("Emoji and symbols"), "smiley, kaomoji, symbols", "Win+.", s::MOOD),
            Cmd::DarkMode => (tx("Dark mode"), "theme, light mode, night", "", s::DARK_MODE),
            Cmd::NightLight => (tx("Night light"), "blue light, warm", "", s::MODE_NIGHT),
            Cmd::Wifi => (tx("Wi-Fi on or off"), "wireless, network, wlan", "", s::WIFI),
            Cmd::Bluetooth => (tx("Bluetooth on or off"), "devices, headphones", "", s::BLUETOOTH),
            Cmd::DoNotDisturb => (tx("Do not disturb"), "focus, quiet, notifications off", "", s::DO_NOT_DISTURB_ON),
            Cmd::ShowDesktop => (tx("Show the desktop"), "minimize all, desktop", "Win+D", s::DESKTOP_WINDOWS),
            Cmd::TaskView => (tx("Task View"), "desktops, overview, all windows", "Win+Tab", s::VIEW_CAROUSEL),
            Cmd::SnapLayouts => (tx("Snap layouts"), "tile, arrange, split", "Win+Z", s::DASHBOARD),
            Cmd::WindowMenu => (tx("Window menu"), "move, size, minimize, maximize, system menu", "", s::MENU),
            Cmd::AlwaysOnTop => (tx("Keep this window on top"), "pin, always on top, float", "Win+Ctrl+T", s::PUSH_PIN),
            Cmd::ColorPicker => (tx("Pick a colour"), "color picker, eyedropper, hex, colour history", "Win+Shift+C", s::COLORIZE),
            Cmd::Ruler => (tx("Measure the screen"), "ruler, pixels, distance, size, spacing", "Win+Shift+M", s::STRAIGHTEN),
            Cmd::Shelf => (tx("Open the drop shelf"), "shelf, park files, drag, hold, dropover, tray", "Win+Shift+D", s::SHELVES),
            Cmd::Note => (
                tx("Add a note to this window"),
                "sticky note, remind, pin a note, document, folder, app, website",
                "Win+Shift+N",
                s::ADD_NOTES,
            ),
            Cmd::Notes => (tx("All notes"), "sticky notes, list, find a note", "", s::NOTE_STACK),
            Cmd::EmptyRecycleBin => (tx("Empty the Recycle Bin"), "trash, delete, bin", "", s::DELETE),
            Cmd::CheckForUpdates => (tx("Check for wexplorer updates"), "update, upgrade, new version", "", s::SYSTEM_UPDATE),
            Cmd::Tiling => {
                (tx("Tiling on or off"), "tile, tiling, i3, window manager, arrange, columns", "Win+Shift+E", s::SPACE_DASHBOARD)
            }
            Cmd::TilingLayout => {
                (tx("Next tiling layout"), "tiling, columns, spiral, main and stack, manual splits", "Win+Shift+W", s::DASHBOARD)
            }
            Cmd::Run => (tx("Run"), "command, cmd, win+r", "Win+R", s::TERMINAL),
        }
    }
}

/// What choosing a result does.
#[derive(Debug, Clone, PartialEq)]
pub enum Action {
    /// An app, by its index in the caller's list.
    App(usize),
    /// An open window, by its handle.
    Window(isize),
    Cmd(Cmd),
    SettingsPage(PageId),
    /// A Windows settings page or other URI.
    Uri(String),
    /// A file or folder, by its path.
    File(String),
    Run(String),
    Web(String),
    /// Put the text on the clipboard (a sum's result).
    Copy(String),
    /// Start a countdown in the island: seconds, label.
    Timer(u32, String),
    /// Add an alarm, written as the config writes it ("7:30 weekdays Wake").
    Alarm(String),
    /// Start or stop the island's stopwatch.
    Stopwatch,
    /// Put a saved workspace back, by name.
    Workspace(String),
    /// Save the open windows as a workspace of this name.
    SaveWorkspace(String),
    /// Keep the PC awake for this many minutes (0: until turned off).
    Awake(u32),
    /// Keep awake until this time of day (minutes since local midnight).
    AwakeUntil(u32),
    /// A new note with these words on the window that was in front.
    Note(String),
    /// Show a note (by id) on its window, opening the window if need be.
    OpenNote(u64),
    /// Download a link in the download manager (empty: just open it).
    Download(String),
}

/// What kind of result a row is (shown on its right).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Answer,
    App,
    Window,
    Command,
    Setting,
    File,
    Web,
    Run,
}

impl Kind {
    pub fn label(self) -> &'static str {
        match self {
            Kind::Answer => tr("Copy"),
            Kind::App => tr("App"),
            Kind::Window => tr("Window"),
            Kind::Command => tr("Command"),
            Kind::Setting => tr("Setting"),
            Kind::File => tr("File"),
            Kind::Web => tr("Web"),
            Kind::Run => tr("Run"),
        }
    }

    /// The most of this kind shown when kinds are mixed.
    fn cap(self) -> usize {
        match self {
            Kind::App | Kind::File => 6,
            Kind::Window | Kind::Command | Kind::Setting => 4,
            Kind::Answer | Kind::Web | Kind::Run => 1,
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Item {
    pub title: String,
    pub subtitle: String,
    pub symbol: char,
    pub kind: Kind,
    pub action: Action,
    pub score: i32,
}

/// An app the palette can find.
#[derive(Debug, Clone)]
pub struct AppRef {
    pub name: String,
    pub keywords: String,
    /// How often it is launched (frequent apps rank higher).
    pub boost: i32,
}

/// An open window.
#[derive(Debug, Clone)]
pub struct WindowRef {
    pub title: String,
    pub app: String,
    pub hwnd: isize,
}

/// A file the index found.
#[derive(Debug, Clone)]
pub struct FileRef {
    pub name: String,
    pub path: String,
    pub folder: bool,
}

pub struct Sources<'a> {
    pub apps: &'a [AppRef],
    /// Most recently used first.
    pub windows: &'a [WindowRef],
    pub files: &'a [FileRef],
    /// The saved workspaces' names.
    pub workspaces: &'a [String],
    /// The notes that stick to things.
    pub notes: &'a [NoteRef],
}

/// A note, for finding it by its words.
#[derive(Debug, Clone, PartialEq)]
pub struct NoteRef {
    pub id: u64,
    pub text: String,
    /// What it is on: "report.docx", "github.com".
    pub on: String,
}

/// The address `q` names, if it looks like one (`example.com`,
/// `https://…`, `localhost:8080`).
pub fn as_url(q: &str) -> Option<String> {
    let q = q.trim();
    if q.contains(char::is_whitespace) || q.is_empty() {
        return None;
    }
    let lower = q.to_lowercase();
    if lower.starts_with("http://") || lower.starts_with("https://") {
        return Some(q.to_owned());
    }
    if lower.starts_with("localhost") {
        return Some(format!("http://{q}"));
    }
    let host = lower.split(['/', '?', '#']).next().unwrap_or("");
    let host = host.split(':').next().unwrap_or("");
    let labels: Vec<&str> = host.split('.').collect();
    let tld = labels.last().copied().unwrap_or("");
    let ok = labels.len() >= 2
        && labels.iter().all(|l| !l.is_empty() && l.chars().all(|c| c.is_ascii_alphanumeric() || c == '-'))
        && tld.len() >= 2
        && tld.chars().all(|c| c.is_ascii_alphabetic())
        // "notes.txt" is a file name, not an address.
        && !matches!(tld, "txt" | "exe" | "doc" | "docx" | "pdf" | "png" | "jpg" | "zip" | "md" | "rs" | "json" | "ini" | "log" | "bat" | "ps1");
    ok.then(|| format!("https://{q}"))
}

/// A Google search address for `q`.
pub fn web_url(q: &str) -> String {
    let mut out = String::from("https://www.google.com/search?q=");
    for b in q.trim().bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => out.push(b as char),
            b' ' => out.push('+'),
            _ => out.push_str(&format!("%{b:02X}")),
        }
    }
    out
}

fn window_items(q: &str, windows: &[WindowRef]) -> Vec<Item> {
    windows
        .iter()
        .enumerate()
        .filter_map(|(i, w)| {
            let sc = if q.is_empty() {
                // Most recent first.
                500 - i as i32
            } else {
                search::score(q, &w.title).max(search::score(q, &w.app).map(|s| s - 100))?
            };
            Some(Item {
                title: w.title.clone(),
                subtitle: if w.app.is_empty() {
                    tr("Open window").into()
                } else {
                    crate::i18n::tr_fmt("{app} · open window", &[("app", &w.app)])
                },
                symbol: s::SELECT_WINDOW,
                kind: Kind::Window,
                action: Action::Window(w.hwnd),
                // A window of the app beats starting it again.
                score: sc + 20,
            })
        })
        .collect()
}

fn file_items(files: &[FileRef]) -> Vec<Item> {
    files
        .iter()
        .enumerate()
        .map(|(i, f)| {
            let folder = std::path::Path::new(&f.path).parent().map(|p| p.display().to_string()).unwrap_or_default();
            Item {
                title: f.name.clone(),
                subtitle: folder,
                symbol: if f.folder { s::FOLDER } else { s::DESCRIPTION },
                kind: Kind::File,
                action: Action::File(f.path.clone()),
                // The index ranks them; below apps and commands of the same name.
                score: 550 - i as i32,
            }
        })
        .collect()
}

/// "Command", or "Command · Win+L" with its shortcut.
fn command_subtitle(keys: &str) -> String {
    if keys.is_empty() {
        tr("Command").into()
    } else {
        crate::i18n::tr_fmt("Command · {keys}", &[("keys", &keys)])
    }
}

fn command_items(q: &str) -> Vec<Item> {
    let infos: Vec<_> = Cmd::ALL.iter().map(|c| c.info()).collect();
    // Found by its name in your language, and by its English name and words too.
    let words: Vec<String> = infos.iter().map(|i| format!("{}, {}", i.1, i.0)).collect();
    let cands: Vec<Candidate> = infos.iter().zip(&words).map(|(i, w)| Candidate { name: tr(i.0), keywords: w, boost: 0 }).collect();
    search::rank(q, &cands, 8)
        .into_iter()
        .map(|(i, sc)| {
            let c = Cmd::ALL[i];
            let (title, _, keys, symbol) = c.info();
            Item {
                title: tr(title).into(),
                subtitle: command_subtitle(keys),
                symbol,
                kind: Kind::Command,
                action: Action::Cmd(c),
                score: sc,
            }
        })
        .collect()
}

fn setting_items(q: &str) -> Vec<Item> {
    let mut out: Vec<Item> = settings::search(q)
        .into_iter()
        .map(|f| match f {
            Found::Setting(page, set) => {
                let sc = search::score(q, set.title).unwrap_or(500).min(880);
                Item {
                    title: tr(set.title).into(),
                    subtitle: crate::i18n::tr_fmt("Settings · {page}", &[("page", &tr(page.title))]),
                    symbol: page.icon,
                    kind: Kind::Setting,
                    action: Action::SettingsPage(page.id),
                    score: sc - 30,
                }
            }
            Found::Link(l) => Item {
                title: tr(l.title).into(),
                subtitle: tr("Windows settings").into(),
                symbol: l.icon,
                kind: Kind::Setting,
                action: Action::Uri(l.uri.into()),
                score: search::score(q, l.title).unwrap_or(480).min(880) - 40,
            },
        })
        .collect();
    out.sort_by_key(|i| std::cmp::Reverse(i.score));
    out.dedup_by(|a, b| a.title == b.title && a.subtitle == b.subtitle);
    out
}

/// What the palette lists for `query`, in order.
pub fn results(query: &str, src: &Sources) -> Vec<Item> {
    let (mode, q) = Mode::parse(query);
    let answer = |q: &str| {
        calc::eval(q).map(|v| {
            let text = calc::format(v);
            Item {
                title: format!("= {text}"),
                subtitle: crate::i18n::tr_fmt("{sum}  ·  Enter copies the result", &[("sum", &q)]),
                symbol: s::CALCULATE,
                kind: Kind::Answer,
                action: Action::Copy(text),
                score: 2000,
            }
        })
    };
    let web = |q: &str| Item {
        title: tr_fmt("Search Google for \u{201C}{query}\u{201D}", &[("query", &q)]),
        subtitle: tr("Opens in your browser").into(),
        symbol: s::TRAVEL_EXPLORE,
        kind: Kind::Web,
        action: Action::Web(web_url(q)),
        score: 0,
    };
    let run = |q: &str| Item {
        title: tr_fmt("Run \u{201C}{command}\u{201D}", &[("command", &q)]),
        subtitle: tr("Shift+Enter runs it as administrator").into(),
        symbol: s::TERMINAL,
        kind: Kind::Run,
        action: Action::Run(q.to_owned()),
        score: 0,
    };
    match mode {
        Mode::Run => return if q.is_empty() { Vec::new() } else { vec![run(q)] },
        Mode::Calc => return answer(q).into_iter().collect(),
        Mode::Web => return if q.is_empty() { Vec::new() } else { vec![web(q)] },
        Mode::Windows => return window_items(q, src.windows),
        Mode::Files => return file_items(src.files),
        Mode::All => {}
    }
    if q.is_empty() {
        // Open windows, then the commands people use most.
        let mut out = window_items("", src.windows);
        out.truncate(6);
        for c in [Cmd::Files, Cmd::Settings, Cmd::TaskManager, Cmd::Screenshot, Cmd::Lock] {
            let (title, _, keys, symbol) = c.info();
            out.push(Item {
                title: tr(title).into(),
                subtitle: command_subtitle(keys),
                symbol,
                kind: Kind::Command,
                action: Action::Cmd(c),
                score: 0,
            });
        }
        return out;
    }
    let mut all: Vec<Item> = clock_items(q);
    all.extend(utility_items(q, src.workspaces));
    all.extend(note_items(q, src.notes));
    if calc::looks_like_math(q) {
        all.extend(answer(q));
    }
    if let Some(url) = as_url(q) {
        all.push(Item {
            title: crate::i18n::tr_fmt("Open {name}", &[("name", &q)]),
            subtitle: url.clone(),
            symbol: s::OPEN_IN_NEW,
            kind: Kind::Web,
            action: Action::Uri(url),
            score: 1900,
        });
    }
    let cands: Vec<Candidate> = src.apps.iter().map(|a| Candidate { name: &a.name, keywords: &a.keywords, boost: a.boost }).collect();
    all.extend(search::rank(q, &cands, 12).into_iter().map(|(i, sc)| Item {
        title: src.apps[i].name.clone(),
        subtitle: tr("App").into(),
        symbol: s::APPS,
        kind: Kind::App,
        action: Action::App(i),
        score: sc,
    }));
    all.extend(window_items(q, src.windows));
    all.extend(command_items(q));
    all.extend(setting_items(q));
    all.extend(file_items(src.files));
    all.sort_by_key(|i| std::cmp::Reverse(i.score));
    // A few of each kind, so one kind can't push the others out.
    let mut counts: std::collections::HashMap<u8, usize> = std::collections::HashMap::new();
    all.retain(|it| {
        let n = counts.entry(it.kind as u8).or_default();
        *n += 1;
        *n <= it.kind.cap()
    });
    all.push(web(q));
    all
}

/// "workspace writing", "save workspace writing", "awake 2h": workspaces
/// and keep awake.
fn utility_items(q: &str, workspaces: &[String]) -> Vec<Item> {
    let item = |title: String, subtitle: &str, symbol: char, action: Action, score: i32| Item {
        title,
        subtitle: subtitle.into(),
        symbol,
        kind: Kind::Command,
        action,
        score,
    };
    let lower = q.trim().to_lowercase();
    let mut out = Vec::new();
    let save = ["save workspace ", "workspace save ", "save as workspace "]
        .iter()
        .find_map(|p| lower.strip_prefix(p).map(|_| &q.trim()[p.len()..]));
    if let Some(name) = save.map(str::trim) {
        let name = if name.is_empty() {
            (1..)
                .map(|i| tr_fmt("Workspace {n}", &[("n", &i)]))
                .find(|n| !workspaces.iter().any(|w| w.eq_ignore_ascii_case(n)))
                .unwrap_or_default()
        } else {
            name.to_owned()
        };
        let over = workspaces.iter().any(|w| w.eq_ignore_ascii_case(&name));
        out.push(item(
            tr_fmt("Save the open windows as \u{201C}{name}\u{201D}", &[("name", &name)]),
            if over { tr("Workspace \u{b7} replaces the one saved before") } else { tr("Workspace \u{b7} apps, places and folders") },
            s::BOOKMARK_ADD,
            Action::SaveWorkspace(name),
            2100,
        ));
    } else if lower == "save workspace" || lower == "workspace save" {
        let name = (1..)
            .map(|i| tr_fmt("Workspace {n}", &[("n", &i)]))
            .find(|n| !workspaces.iter().any(|w| w.eq_ignore_ascii_case(n)))
            .unwrap_or_default();
        out.push(item(
            tr("Save the open windows as a workspace").into(),
            tr("Workspace \u{b7} or type a name after it"),
            s::BOOKMARK_ADD,
            Action::SaveWorkspace(name),
            2100,
        ));
    }
    // "workspace writing", or just "writing", finds a saved one.
    let asked = lower.starts_with("workspace");
    let named = if asked { lower.trim_start_matches("workspaces").trim_start_matches("workspace").trim() } else { lower.as_str() };
    if save.is_none() {
        for w in workspaces {
            let sc = if asked && named.is_empty() { Some(1500) } else { search::score(named, w).map(|s| s + if asked { 600 } else { 0 }) };
            if let Some(sc) = sc {
                out.push(item(
                    tr_fmt("Open the \u{201C}{name}\u{201D} workspace", &[("name", w)]),
                    tr("Workspace \u{b7} starts its apps and puts them in place"),
                    s::WORKSPACES,
                    Action::Workspace(w.clone()),
                    sc,
                ));
            }
        }
    }
    // "awake", "awake 2h", "keep awake 30m".
    let rest = lower.strip_prefix("keep awake").or_else(|| lower.strip_prefix("awake")).map(str::trim);
    if let Some(rest) = rest {
        let until = rest.strip_prefix("until").map(str::trim).and_then(crate::timers::parse_alarm);
        if let Some((h, m, ..)) = until {
            let at = h as u32 * 60 + m as u32;
            out.push(item(
                tr_fmt("Keep awake until {time}", &[("time", &crate::utilities::clock_label(at))]),
                tr("Keep awake \u{b7} the PC won't sleep until then"),
                s::COFFEE,
                Action::AwakeUntil(at),
                2100,
            ));
        } else if rest.is_empty() {
            out.push(item(
                tr("Keep awake until turned off").into(),
                tr("Keep awake \u{b7} the PC won't sleep"),
                s::COFFEE,
                Action::Awake(0),
                2000,
            ));
        } else if let Some(secs) = crate::timers::parse_duration(rest) {
            let min = secs.div_ceil(60).max(1);
            out.push(item(
                tr_fmt("Keep awake for {time}", &[("time", &crate::utilities::awake_choice_label(min))]),
                tr("Keep awake \u{b7} the PC won't sleep until then"),
                s::COFFEE,
                Action::Awake(min),
                2100,
            ));
        }
    }
    // "download https://…", "dl https://…", a pasted link; "downloads".
    let t = q.trim();
    let asked = ["download ", "dl ", "get "].iter().find(|p| lower.starts_with(**p)).map(|p| t[p.len()..].trim());
    match asked {
        Some(link) if crate::downloads::can_fetch(link) => {
            let name = crate::downloads::name_from_url(link);
            out.push(item(
                tr_fmt("Download {name}", &[("name", &name)]),
                tr("Downloads \u{b7} saves it in your Downloads folder"),
                s::DOWNLOAD,
                Action::Download(link.to_owned()),
                2200,
            ));
        }
        None if crate::downloads::can_fetch(t) && !t.contains(char::is_whitespace) => {
            let name = crate::downloads::name_from_url(t);
            out.push(item(
                tr_fmt("Download {name}", &[("name", &name)]),
                tr("Downloads \u{b7} saves it in your Downloads folder"),
                s::DOWNLOAD,
                Action::Download(t.to_owned()),
                700,
            ));
        }
        _ => {}
    }
    if matches!(lower.as_str(), "downloads" | "download manager" | "download") {
        out.push(item(
            tr("Open Downloads").into(),
            tr("Downloads \u{b7} what you are downloading"),
            s::DOWNLOAD,
            Action::Download(String::new()),
            1400,
        ));
    }
    out
}

/// "note call Sam": a new note on the window in front; and notes found by
/// their words.
fn note_items(q: &str, notes: &[NoteRef]) -> Vec<Item> {
    let t = q.trim();
    let lower = t.to_lowercase();
    let mut out = Vec::new();
    let new = ["note ", "sticky ", "add note ", "add a note "].iter().find_map(|p| lower.strip_prefix(p).map(|_| t[p.len()..].trim()));
    if let Some(words) = new.filter(|w| !w.is_empty()) {
        out.push(Item {
            title: tr_fmt("Add a note: \u{201C}{words}\u{201D}", &[("words", &words)]),
            subtitle: tr("Note \u{b7} on this window's document, folder, app or website").into(),
            symbol: s::ADD_NOTES,
            kind: Kind::Command,
            action: Action::Note(words.to_owned()),
            score: 2100,
        });
    }
    let listing = matches!(lower.as_str(), "notes" | "sticky notes" | "all notes");
    if lower.chars().count() >= 3 || listing {
        for n in notes {
            let hit = listing || n.text.to_lowercase().contains(&lower) || n.on.to_lowercase().contains(&lower);
            if hit {
                let first = n.text.lines().map(str::trim).find(|l| !l.is_empty()).unwrap_or(tr("Empty note"));
                out.push(Item {
                    title: first.chars().take(70).collect(),
                    subtitle: tr_fmt("Note on {what}", &[("what", &n.on)]),
                    symbol: s::STICKY_NOTE_2,
                    kind: Kind::Command,
                    action: Action::OpenNote(n.id),
                    score: if listing { 1900 } else { 1200 },
                });
            }
        }
    }
    out
}

/// "timer 10m tea", "alarm 7:30 weekdays", "stopwatch": the island's clocks.
fn clock_items(q: &str) -> Vec<Item> {
    use crate::timers;
    let lower = q.trim().to_lowercase();
    let (word, rest) = q.trim().split_once(' ').map(|(w, r)| (w.to_lowercase(), r.trim())).unwrap_or((lower.clone(), ""));
    let item = |title: String, subtitle: &str, symbol: char, action: Action| Item {
        title,
        subtitle: subtitle.into(),
        symbol,
        kind: Kind::Command,
        action,
        score: 2100,
    };
    let mut out = Vec::new();
    if word == "timer" && !rest.is_empty() {
        // The duration first, then a label: "10m tea", "1h 30m", "5".
        let words: Vec<&str> = rest.split_whitespace().collect();
        let found =
            (1..=words.len()).rev().find_map(|n| timers::parse_duration(&words[..n].join(" ")).map(|secs| (secs, words[n..].join(" "))));
        if let Some((secs, label)) = found {
            let len = timers::clock(secs as i64 * 1000, false);
            let title = if label.is_empty() {
                tr_fmt("Start a {time} timer", &[("time", &len)])
            } else {
                tr_fmt("Start a {time} timer: {label}", &[("time", &len), ("label", &label)])
            };
            out.push(item(title, tr("Counts down in the island"), s::TIMER, Action::Timer(secs, label)));
        }
    }
    if word == "alarm" && !rest.is_empty() {
        if let Some((h, m, days, label)) = timers::parse_alarm(rest) {
            let a = timers::Alarm { id: 0, hour: h, minute: m, days, label: label.clone(), enabled: true, snoozed: None };
            out.push(item(
                tr_fmt("Set an alarm for {time}, {days}", &[("time", &a.time_text(false)), ("days", &a.days_text().to_lowercase())]),
                tr("Rings in the island"),
                s::ALARM,
                Action::Alarm(timers::alarm_text(h, m, days, &label)),
            ));
        }
    }
    if lower.len() >= 4 && "stopwatch".starts_with(&lower) {
        out.push(item(tr("Stopwatch").into(), tr("Start or stop it in the island"), s::AVG_PACE, Action::Stopwatch));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn workspaces_and_keep_awake_from_the_palette() {
        let ws = vec!["Writing".to_string(), "Coding".to_string()];
        let src = Sources { apps: &[], windows: &[], files: &[], workspaces: &ws, notes: &[] };
        let r = results("save workspace Mail", &src);
        assert_eq!(r[0].action, Action::SaveWorkspace("Mail".into()));
        let r = results("save workspace", &src);
        assert_eq!(r[0].action, Action::SaveWorkspace("Workspace 1".into()));
        let r = results("workspace writ", &src);
        assert_eq!(r[0].action, Action::Workspace("Writing".into()));
        let r = results("workspaces", &src);
        assert_eq!(r.iter().filter(|i| matches!(i.action, Action::Workspace(_))).count(), 2);
        let r = results("coding", &src);
        assert!(r.iter().any(|i| i.action == Action::Workspace("Coding".into())));
        assert_eq!(results("awake 2h", &src)[0].action, Action::Awake(120));
        let notes = vec![NoteRef { id: 7, text: "Call Sam about the plan".into(), on: "plan.docx".into() }];
        let src = Sources { apps: &[], windows: &[], files: &[], workspaces: &ws, notes: &notes };
        assert_eq!(results("note buy milk", &src)[0].action, Action::Note("buy milk".into()));
        assert!(results("sam", &src).iter().any(|i| i.action == Action::OpenNote(7)));
        assert!(results("notes", &src).iter().any(|i| i.action == Action::OpenNote(7)));
        assert!(results("shelf", &src).iter().any(|i| i.action == Action::Cmd(Cmd::Shelf)));
        assert_eq!(results("keep awake", &src)[0].action, Action::Awake(0));
        assert_eq!(results("keep awake until 5:30pm", &src)[0].action, Action::AwakeUntil(17 * 60 + 30));
        let r = results("download https://example.com/files/setup.exe?x=1", &src);
        assert_eq!(r[0].action, Action::Download("https://example.com/files/setup.exe?x=1".into()));
        assert_eq!(r[0].title, "Download setup.exe");
        assert!(results("https://example.com/a.zip", &src)
            .iter()
            .any(|i| i.action == Action::Download("https://example.com/a.zip".into())));
        assert!(results("download ftp://x/y", &src).iter().all(|i| !matches!(i.action, Action::Download(_))));
        assert!(results("downloads", &src).iter().any(|i| i.action == Action::Download(String::new())));
    }

    fn apps() -> Vec<AppRef> {
        ["Notepad", "Paint", "Visual Studio Code", "Calculator"]
            .iter()
            .map(|n| AppRef { name: n.to_string(), keywords: String::new(), boost: 0 })
            .collect()
    }

    #[test]
    fn modes_from_prefixes() {
        assert_eq!(Mode::parse("> ping 1.1.1.1"), (Mode::Run, "ping 1.1.1.1"));
        assert_eq!(Mode::parse("=2+2"), (Mode::Calc, "2+2"));
        assert_eq!(Mode::parse("? rust"), (Mode::Web, "rust"));
        assert_eq!(Mode::parse("@note"), (Mode::Windows, "note"));
        assert_eq!(Mode::parse("/report"), (Mode::Files, "report"));
        assert_eq!(Mode::parse("  paint "), (Mode::All, "paint"));
    }

    #[test]
    fn mixed_results_rank_and_end_with_the_web() {
        let apps = apps();
        let wins = [WindowRef { title: "notes.txt - Notepad".into(), app: "Notepad".into(), hwnd: 42 }];
        let src = Sources { apps: &apps, windows: &wins, files: &[], workspaces: &[], notes: &[] };
        let r = results("notepad", &src);
        assert_eq!(r[0].action, Action::App(0), "{r:#?}");
        assert!(r.iter().any(|i| i.action == Action::Window(42)));
        assert_eq!(r.last().map(|i| i.kind), Some(Kind::Web));
        let r = results("lock", &src);
        assert_eq!(r[0].action, Action::Cmd(Cmd::Lock));
        let r = results("dark", &src);
        assert!(r.iter().any(|i| i.action == Action::Cmd(Cmd::DarkMode)));
        assert!(r.iter().any(|i| i.kind == Kind::Setting), "{r:#?}");
    }

    #[test]
    fn sums_addresses_and_prefixes() {
        let src = Sources { apps: &[], windows: &[], files: &[], workspaces: &[], notes: &[] };
        let r = results("2*21", &src);
        assert_eq!(r[0].action, Action::Copy("42".into()));
        let r = results("timer 10m tea", &src);
        assert_eq!(r[0].action, Action::Timer(600, "tea".into()));
        let r = results("timer 1h 30m", &src);
        assert_eq!(r[0].action, Action::Timer(5400, String::new()));
        let r = results("alarm 6:45 weekdays Work", &src);
        assert_eq!(r[0].action, Action::Alarm("6:45 weekdays Work".into()));
        assert_eq!(results("stopw", &src)[0].action, Action::Stopwatch);
        let r = results("example.com/a", &src);
        assert_eq!(r[0].action, Action::Uri("https://example.com/a".into()));
        assert!(as_url("notes.txt").is_none() && as_url("two words.com").is_none());
        assert_eq!(results("> ipconfig /all", &src)[0].action, Action::Run("ipconfig /all".into()));
        assert_eq!(results("?a b&c", &src)[0].action, Action::Web("https://www.google.com/search?q=a+b%26c".into()));
        assert!(results("=2+", &src).is_empty());
    }

    #[test]
    fn empty_query_shows_windows_then_commands() {
        let wins: Vec<WindowRef> = (0..8).map(|i| WindowRef { title: format!("w{i}"), app: String::new(), hwnd: i as isize }).collect();
        let src = Sources { apps: &[], windows: &wins, files: &[], workspaces: &[], notes: &[] };
        let r = results("", &src);
        assert_eq!(r.iter().filter(|i| i.kind == Kind::Window).count(), 6);
        assert_eq!(r[0].action, Action::Window(0));
        assert_eq!(r.last().map(|i| i.kind), Some(Kind::Command));
    }

    #[test]
    fn caps_keep_kinds_mixed() {
        let many: Vec<AppRef> = (0..20).map(|i| AppRef { name: format!("Tool {i}"), keywords: String::new(), boost: 0 }).collect();
        let src = Sources { apps: &many, windows: &[], files: &[], workspaces: &[], notes: &[] };
        let r = results("tool", &src);
        assert_eq!(r.iter().filter(|i| i.kind == Kind::App).count(), 6);
    }
}
