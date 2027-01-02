//! User configuration, stored as TOML at `%APPDATA%\wexplorer\config.toml`.
//!
//! Every field has a default, so a partial (or empty) file is valid. The
//! shell watches the file and reloads it live.

use crate::color::Color;
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;

/// The documented default config, written out when the user first opens it.
pub const DEFAULT_CONFIG_TOML: &str = include_str!("../../../config/default.toml");

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct Config {
    pub theme: Theme,
    pub taskbar: TaskbarConfig,
    pub start: StartConfig,
    pub desktop: DesktopConfig,
    pub shell: ShellConfig,
    pub files: FilesConfig,
    pub switcher: SwitcherConfig,
    pub quick: QuickConfig,
    pub accessibility: AccessibilityConfig,
    pub surface: SurfaceConfig,
    pub taskmgr: TaskmgrConfig,
    pub media: MediaConfig,
    pub capture: CaptureConfig,
    pub tools: ToolsConfig,
    pub update: UpdateConfig,
    pub weather: crate::weather::WeatherConfig,
    pub widgets: WidgetsConfig,
    pub island: IslandConfig,
    pub downloads: DownloadsConfig,
    pub lock: crate::lock::LockConfig,
    pub tiling: crate::tiling::TilingConfig,
    pub gestures: crate::gestures::GesturesConfig,
    pub hardware: HardwareConfig,
    /// The theme colors the file sets itself; the others follow light or
    /// dark mode and the accent (see [`crate::design`]).
    #[serde(skip)]
    pub explicit: Explicit,
}

/// Keys (`"theme.accent"`) a config file sets to a value of its own.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Explicit(BTreeSet<String>);

impl Explicit {
    pub fn has(&self, key: &str) -> bool {
        self.0.contains(key)
    }

    pub fn insert(&mut self, key: &str) {
        self.0.insert(key.to_owned());
    }
}

/// Colors that follow the mode and the accent unless the file sets them,
/// with the fixed values they had before (written into every config file
/// made then): a file holding exactly that value has not chosen it.
pub const THEMED_COLORS: [(&str, &str); 15] = [
    ("theme.foreground", "#F3F3F3"),
    ("theme.foreground_dim", "#F3F3F3A0"),
    ("theme.accent", "#4CC2FF"),
    ("theme.menu_background", "#2C2C2CF8"),
    ("theme.menu_border", "#FFFFFF24"),
    ("theme.menu_hover", "#FFFFFF18"),
    ("theme.input_background", "#FFFFFF0F"),
    ("theme.input_border", "#FFFFFF30"),
    ("theme.selection", "#4CC2FF70"),
    ("theme.error", "#FF99A4"),
    ("taskbar.background", "#1C1C1CD0"),
    ("taskbar.item_hover", "#FFFFFF14"),
    ("taskbar.item_active", "#FFFFFF26"),
    ("taskbar.item_flash", "#E8A400A0"),
    ("taskbar.indicator", "#4CC2FF"),
];

/// Light or dark.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum ThemeMode {
    /// The shell follows Windows' mode, folder windows follow the apps' mode
    /// (Settings > Personalization > Colors).
    #[default]
    Auto,
    Light,
    Dark,
}

/// Follow the system setting, or force it on or off.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum Follow {
    #[default]
    Auto,
    On,
    Off,
}

impl Follow {
    pub fn resolve(self, system: bool) -> bool {
        match self {
            Follow::Auto => system,
            Follow::On => true,
            Follow::Off => false,
        }
    }
}

/// Reading and layout direction.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum Direction {
    /// From the language wexplorer shows.
    #[default]
    Auto,
    Ltr,
    Rtl,
}

impl Direction {
    pub fn is_rtl(self, system_rtl: bool) -> bool {
        match self {
            Direction::Auto => system_rtl,
            Direction::Ltr => false,
            Direction::Rtl => true,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct AccessibilityConfig {
    /// Draw with the system's high contrast colors.
    pub high_contrast: Follow,
    /// Open animations ("auto" follows Settings > Accessibility > Visual effects > Animation effects).
    pub animations: Follow,
    pub direction: Direction,
}

/// Where Start opens along the taskbar.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum StartAlign {
    /// At the start of the bar, above the launcher button.
    #[default]
    Left,
    Center,
}

/// How Start is laid out.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum StartStyle {
    /// Live tiles in named groups, in 1x1, 2x1 and 2x2, beside a row of
    /// suggestions; search opens a list beside a preview.
    #[default]
    Mosaic,
    /// A big search box first, then the files you were in, suggested apps,
    /// the pins in tabs and a strip of live cards.
    Spotlight,
    /// A Now pane (the time, what plays, what is next and quick toggles)
    /// beside the pins in tabs; search turns the Now pane into the preview.
    Deck,
    /// The earlier two-column Start: pins, today's card and recent files.
    Classic,
}

impl StartStyle {
    pub const ALL: [StartStyle; 4] = [StartStyle::Mosaic, StartStyle::Spotlight, StartStyle::Deck, StartStyle::Classic];

    pub fn slug(self) -> &'static str {
        match self {
            StartStyle::Mosaic => "mosaic",
            StartStyle::Spotlight => "spotlight",
            StartStyle::Deck => "deck",
            StartStyle::Classic => "classic",
        }
    }

    pub fn parse(s: &str) -> Option<StartStyle> {
        Self::ALL.into_iter().find(|e| e.slug().eq_ignore_ascii_case(s.trim()))
    }

    /// Its size in DIPs before it is fitted to the pins and the screen.
    pub fn size(self, classic: (f32, f32)) -> (f32, f32) {
        match self {
            StartStyle::Mosaic => (780.0, 720.0),
            StartStyle::Spotlight => (640.0, 760.0),
            StartStyle::Deck => (920.0, 620.0),
            StartStyle::Classic => classic,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct StartConfig {
    /// "mosaic", "spotlight", "deck" or "classic".
    pub style: StartStyle,
    /// Live tiles and cards: the weather, the calendar, what plays and the
    /// system meters (Mosaic's Today group, Spotlight's strip, Deck's Now
    /// pane). They redraw only when what they show changes.
    pub live_tiles: bool,
    /// Suggestions learned on this PC only: the apps you open at this time
    /// of day, new apps and the file you were just in.
    pub suggestions: bool,
    /// Size in DIPs of the Classic style (shrunk to fit the screen).
    pub width: f32,
    pub height: f32,
    /// Pinned apps per row.
    pub columns: u32,
    pub align: StartAlign,
    /// Show recently used apps under the pins.
    pub show_recent: bool,
    /// The Windows key alone opens Start (shell mode).
    pub win_key: bool,
    /// Search finds files by name too (from the file search index).
    pub search_files: bool,
}

impl Default for StartConfig {
    fn default() -> Self {
        Self {
            style: StartStyle::Mosaic,
            live_tiles: true,
            suggestions: true,
            width: 760.0,
            height: 620.0,
            columns: 5,
            align: StartAlign::Left,
            show_recent: true,
            win_key: true,
            search_files: true,
        }
    }
}

/// Colours for one mode, over what the scheme works out.
#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct ModeColors {
    /// The scheme's source colour in this mode (wins over `theme.accent`).
    pub accent: Option<Color>,
    /// The colour of the surfaces (taskbar, flyouts, windows) in this mode:
    /// its hue and colourfulness, kept dark enough (or light enough) that
    /// text stays readable.
    pub surface: Option<Color>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Theme {
    /// Light or dark: "auto" follows Windows.
    pub mode: ThemeMode,
    pub font_family: String,
    /// Base font size in DIPs.
    pub font_size: f32,
    pub foreground: Color,
    pub foreground_dim: Color,
    pub accent: Color,
    pub corner_radius: f32,
    /// How see-through surfaces are over their blurred backdrop: 0 solid,
    /// 1 the most glass that keeps text readable.
    pub glass: f32,
    /// See-through surfaces: "on" even with Windows' Transparency effects
    /// off, "auto" follows that setting, "off" makes every surface solid.
    pub transparency: Follow,
    /// What shows through glass: "wallpaper" draws a blurred copy of the
    /// wallpaper behind every surface (works whatever Windows' settings
    /// are), "system" leaves the blur to Windows (DWM).
    pub glass_source: GlassSource,
    /// Where the colour scheme comes from: "wallpaper" (its main colour) or
    /// "accent" (Windows' accent colour). An `accent` set here wins.
    pub color_source: ColorSource,
    /// How colourful the scheme is.
    pub scheme: crate::material::SchemeStyle,
    /// Every app with its own picture, or well-known apps as line symbols
    /// on quiet squares.
    pub app_icons: AppIcons,
    pub menu_background: Color,
    pub menu_border: Color,
    pub menu_hover: Color,
    pub input_background: Color,
    pub input_border: Color,
    pub selection: Color,
    pub error: Color,
    /// How round corners are: 1 as designed, 0 square, up to 1.5 rounder.
    pub roundness: f32,
    /// Every text this many times its size (0.9 to 1.2).
    pub text_scale: f32,
    /// A colour washed into the glass surfaces (none: the scheme's own).
    pub glass_tint: Option<Color>,
    /// How strongly `glass_tint` colours the glass (0 to 1).
    pub glass_tint_strength: f32,
    /// Colours for light mode only: an accent and a surface colour.
    pub light: ModeColors,
    /// Colours for dark mode only.
    pub dark: ModeColors,
    /// A folder of icons for folders, files and the shell's own symbols
    /// (see `iconpack`); empty: Windows' and our own.
    pub icon_pack: String,
    /// The name of the theme last applied (see `look`); empty: none.
    pub name: String,
    /// Right-to-left layout (worked out from [`AccessibilityConfig::direction`]).
    #[serde(skip)]
    pub rtl: bool,
    /// High contrast colors are in use (worked out, not configured).
    #[serde(skip)]
    pub high_contrast: bool,
    /// Every surface is solid (transparency off; worked out, not configured).
    #[serde(skip)]
    pub solid: bool,
    /// Surfaces draw the blurred wallpaper behind their glass (worked out).
    #[serde(skip)]
    pub wallpaper_glass: bool,
    /// The wallpaper is bright where the clock and desktop names sit, so
    /// text drawn straight on it is dark (worked out from the picture).
    #[serde(skip)]
    pub light_wallpaper: bool,
    /// The shell's colors by role (worked out from the mode and the accent).
    #[serde(skip)]
    pub tokens: crate::design::Tokens,
    /// Folder windows' colors (they follow the apps' mode).
    #[serde(skip)]
    pub files: crate::design::Tokens,
}

impl Default for Theme {
    fn default() -> Self {
        Self {
            mode: ThemeMode::Auto,
            font_family: "Segoe UI Variable".into(),
            font_size: crate::design::ty::BODY,
            foreground: Color::parse("#F3F3F3").unwrap(),
            foreground_dim: Color::parse("#F3F3F3A0").unwrap(),
            accent: Color::parse("#4CC2FF").unwrap(),
            corner_radius: 12.0,
            glass: 0.75,
            transparency: Follow::On,
            glass_source: GlassSource::Wallpaper,
            color_source: ColorSource::Wallpaper,
            app_icons: AppIcons::Pictures,
            scheme: Default::default(),
            menu_background: Color::parse("#2C2C2CF8").unwrap(),
            menu_border: Color::parse("#FFFFFF24").unwrap(),
            menu_hover: Color::parse("#FFFFFF18").unwrap(),
            input_background: Color::parse("#FFFFFF0F").unwrap(),
            input_border: Color::parse("#FFFFFF30").unwrap(),
            selection: Color::parse("#4CC2FF70").unwrap(),
            error: Color::parse("#FF99A4").unwrap(),
            roundness: 1.0,
            text_scale: 1.0,
            glass_tint: None,
            glass_tint_strength: 0.5,
            light: ModeColors::default(),
            dark: ModeColors::default(),
            icon_pack: String::new(),
            name: String::new(),
            rtl: false,
            high_contrast: false,
            solid: false,
            wallpaper_glass: false,
            light_wallpaper: false,
            tokens: Default::default(),
            files: Default::default(),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Edge {
    Bottom,
    Top,
    Left,
    Right,
}

impl Edge {
    pub const ALL: [Edge; 4] = [Edge::Bottom, Edge::Top, Edge::Left, Edge::Right];

    /// Down the left or right side.
    pub fn vertical(self) -> bool {
        matches!(self, Edge::Left | Edge::Right)
    }

    /// At the top or the left: the start of its axis.
    pub fn near(self) -> bool {
        matches!(self, Edge::Top | Edge::Left)
    }

    pub fn slug(self) -> &'static str {
        match self {
            Edge::Bottom => "bottom",
            Edge::Top => "top",
            Edge::Left => "left",
            Edge::Right => "right",
        }
    }

    pub fn parse(s: &str) -> Option<Edge> {
        Edge::ALL.into_iter().find(|e| e.slug().eq_ignore_ascii_case(s.trim()))
    }
}

/// The key a monitor's own taskbar edge is kept under: its device name
/// without the `\\.\` ("DISPLAY2").
pub fn display_key(device: &str) -> String {
    device.trim_start_matches(['\\', '.']).to_ascii_uppercase()
}

/// How apps are drawn on the taskbar, in Start and on the desktop.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum AppIcons {
    /// Line symbols on quiet squares (the app's own picture when there is
    /// no symbol for it).
    Symbols,
    /// Each app's own picture.
    #[default]
    Pictures,
}

/// Where the colour scheme comes from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum ColorSource {
    /// The wallpaper's main colour (Material You's dynamic colour).
    #[default]
    Wallpaper,
    /// Windows' accent colour.
    Accent,
}

/// What glass surfaces show through them.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum GlassSource {
    /// A blurred copy of the wallpaper, drawn by the shell (like Mica).
    #[default]
    Wallpaper,
    /// Whatever Windows' compositor blurs (needs Transparency effects).
    System,
}

/// How the window behind a surface shows through its transparent parts.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Backdrop {
    /// Plain alpha blending over whatever is behind.
    None,
    /// Gaussian blur of what is behind.
    Blur,
    /// Blur, noise and tint (Fluent acrylic).
    Acrylic,
    /// Windows 11 Mica (wallpaper-tinted). Ignored where unsupported.
    Mica,
    /// Mica with a stronger wallpaper tint (Windows 11 tabbed windows).
    MicaAlt,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum MiddleClick {
    /// Close the window (only when the button holds exactly one window).
    Close,
    /// Start a new instance of the app, like Windows 11.
    New,
    None,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum TaskbarStyle {
    /// Floating islands: weather, the dock in the middle, status and clock.
    Islands,
    Bar,
    Dock,
    /// One glass capsule in the middle for everything; the app in front
    /// sits on an accent glow that slides when another comes to the front.
    Lens,
    /// No bar: the icons stand on the desktop over a soft shade, the clock
    /// in the corner.
    Shelf,
    /// A hairline along the edge with a colour for each running app, which
    /// grows into a bar with icons and titles when the pointer comes to it.
    Rail,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum TaskbarAlign {
    Left,
    Center,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum IndicatorStyle {
    /// A dot under the icon; the active window's is a short accent pill.
    Dot,
    /// A line under the button (Windows 10 style).
    Line,
}

/// Built-in status icons next to the clock.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Indicator {
    /// Keyboard layout; shown only when more than one is installed.
    Language,
    Network,
    Volume,
    /// Shown only on machines with a battery.
    Battery,
    /// The drop shelf, while it holds something (added by the shell, not listed).
    Shelf,
    /// An app is using the microphone, camera or location (added by the
    /// shell while it is, not listed).
    Microphone,
    Camera,
    Location,
    /// Safely remove hardware, while a drive can be ejected (added by the shell).
    Eject,
}

/// `[hardware]`: what the notification area did for devices.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct HardwareConfig {
    /// An icon while an app uses the microphone, camera or location.
    pub privacy: bool,
    /// The safely-remove-hardware icon while a drive can be ejected.
    pub eject: bool,
    /// Ask what to do with a drive that is plugged in (Windows' own
    /// AutoPlay settings still decide whether, and a remembered choice).
    pub autoplay: bool,
}

impl Default for HardwareConfig {
    fn default() -> Self {
        HardwareConfig { privacy: true, eject: true, autoplay: true }
    }
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct PinnedApp {
    pub name: String,
    /// File, program name on PATH / App Paths, URL or shell: URI.
    pub command: String,
    #[serde(default)]
    pub args: String,
    /// Optional icon source (exe/dll/ico). Defaults to `command`.
    #[serde(default)]
    pub icon: Option<String>,
    /// AppUserModelID of the app's windows, for apps whose windows do not
    /// come from `command` itself (packaged apps, launchers).
    #[serde(default)]
    pub app_id: Option<String>,
    /// A folder stack: `command` is a folder, and the button shows its
    /// newest files instead of opening it.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub stack: bool,
    /// A taskbar group: one button named `name` that pops up these apps
    /// (and holds their windows). `command` is unused then.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub group: Vec<PinnedApp>,
}

/// What a pinned entry is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PinKind {
    App,
    Stack,
    Group,
}

impl PinnedApp {
    pub fn kind(&self) -> PinKind {
        if !self.group.is_empty() {
            PinKind::Group
        } else if self.stack {
            PinKind::Stack
        } else {
            PinKind::App
        }
    }

    /// A pinned app.
    pub fn app(name: &str, command: &str) -> PinnedApp {
        PinnedApp { name: name.into(), command: command.into(), ..Default::default() }
    }

    /// A folder stack for `folder`, named after its last part.
    pub fn stack_of(folder: &str) -> PinnedApp {
        let trimmed = folder.trim_end_matches(['\\', '/']);
        let name = trimmed.rsplit(['\\', '/']).next().filter(|n| !n.is_empty()).unwrap_or(trimmed);
        PinnedApp { name: name.into(), command: folder.into(), stack: true, ..Default::default() }
    }
}

/// The taskbar's live meters: a capsule beside the tray with a tiny graph
/// and the reading of each meter shown.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct TaskbarMeters {
    pub show: bool,
    pub cpu: bool,
    pub memory: bool,
    pub network: bool,
    pub gpu: bool,
    pub disk: bool,
}

impl Default for TaskbarMeters {
    fn default() -> Self {
        TaskbarMeters { show: false, cpu: true, memory: true, network: true, gpu: false, disk: false }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct TaskbarConfig {
    pub position: Edge,
    /// A full-width bar or a floating dock.
    pub style: TaskbarStyle,
    /// Start and the buttons in the middle or from the start edge.
    pub alignment: TaskbarAlign,
    /// Gap between a dock and the screen edge, in DIPs.
    pub dock_margin: f32,
    /// How running windows are marked under their buttons.
    pub indicator_style: IndicatorStyle,
    /// A search button next to Start (opens Start with its search box).
    pub search_button: bool,
    /// Out of sight until the pointer reaches the screen's edge, and
    /// windows get the whole screen (every taskbar; not while surface
    /// mode collapses the main one).
    pub auto_hide: bool,
    /// Height in DIPs.
    pub height: f32,
    pub background: Color,
    pub backdrop: Backdrop,
    pub show_labels: bool,
    /// One button per app ("always", like Windows 11) or per window ("never").
    pub combine: crate::taskbar::Combine,
    pub button_max_width: f32,
    pub button_min_width: f32,
    pub item_hover: Color,
    pub item_active: Color,
    pub item_flash: Color,
    pub indicator: Color,
    pub show_date: bool,
    pub middle_click: MiddleClick,
    /// Drop "always on top" while a fullscreen app is in the foreground.
    pub yield_to_fullscreen: bool,
    /// Host notification-area icons (shell mode only; next to explorer they stay in its tray).
    pub show_tray: bool,
    /// A taskbar on every monitor, not only the main one.
    pub all_monitors: bool,
    /// Which taskbars show a window's button (with more than one).
    pub buttons_on: crate::taskbar::ButtonsOn,
    /// The clock on the other monitors' taskbars too.
    pub clock_on_all: bool,
    pub indicators: Vec<Indicator>,
    pub pinned: Vec<PinnedApp>,
    /// Live meters beside the tray.
    pub meters: TaskbarMeters,
    /// Monitors whose taskbar sits on another edge than `position`, by
    /// [`display_key`]: `DISPLAY2 = "left"`.
    pub edges: std::collections::BTreeMap<String, String>,
    /// Another monitor's taskbar's own settings, by [`display_key`]:
    /// `[taskbar.monitors.DISPLAY2]` with `style = "dock"`, `clock = false`.
    pub monitors: std::collections::BTreeMap<String, MonitorBar>,
}

/// What one monitor's taskbar does differently from the main one. Unset
/// (or "same") follows the main taskbar's settings.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct MonitorBar {
    /// "bottom", "top", "left", "right" (wins over `[taskbar.edges]`).
    pub position: Option<String>,
    /// "islands", "bar", "dock", "lens", "shelf" or "rail".
    pub style: Option<String>,
    /// "left" or "center".
    pub alignment: Option<String>,
    /// The clock and date (default: `clock_on_all`).
    pub clock: Option<bool>,
    pub search_button: Option<bool>,
    /// False: no taskbar on this monitor at all.
    pub show: Option<bool>,
}

/// How one taskbar looks, with its monitor's own settings applied.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct BarLook {
    pub edge: Edge,
    pub style: TaskbarStyle,
    pub alignment: TaskbarAlign,
    pub clock: bool,
    pub search_button: bool,
    pub show: bool,
}

impl TaskbarStyle {
    pub const ALL: [TaskbarStyle; 6] =
        [TaskbarStyle::Islands, TaskbarStyle::Bar, TaskbarStyle::Dock, TaskbarStyle::Lens, TaskbarStyle::Shelf, TaskbarStyle::Rail];

    pub fn slug(self) -> &'static str {
        match self {
            TaskbarStyle::Islands => "islands",
            TaskbarStyle::Bar => "bar",
            TaskbarStyle::Dock => "dock",
            TaskbarStyle::Lens => "lens",
            TaskbarStyle::Shelf => "shelf",
            TaskbarStyle::Rail => "rail",
        }
    }

    /// Whether the window across the strip is see-through between the
    /// parts it draws (it then has no blur of its own, and no frame).
    pub fn see_through(self) -> bool {
        matches!(self, TaskbarStyle::Islands | TaskbarStyle::Lens | TaskbarStyle::Shelf)
    }

    pub fn parse(s: &str) -> Option<TaskbarStyle> {
        Self::ALL.into_iter().find(|e| e.slug().eq_ignore_ascii_case(s.trim()))
    }
}

impl TaskbarAlign {
    pub const ALL: [TaskbarAlign; 2] = [TaskbarAlign::Left, TaskbarAlign::Center];

    pub fn slug(self) -> &'static str {
        match self {
            TaskbarAlign::Left => "left",
            TaskbarAlign::Center => "center",
        }
    }

    pub fn parse(s: &str) -> Option<TaskbarAlign> {
        Self::ALL.into_iter().find(|e| e.slug().eq_ignore_ascii_case(s.trim()))
    }
}

impl TaskbarConfig {
    /// The edge of the taskbar on the monitor called `device` (the main
    /// position when it has none of its own, or for `None`).
    pub fn edge_for(&self, device: Option<&str>) -> Edge {
        self.look_for(device).edge
    }

    /// The settings of the monitor called `device` (none for unknown ones).
    pub fn monitor(&self, device: &str) -> Option<&MonitorBar> {
        self.monitors.get(&display_key(device))
    }

    /// How the taskbar on the monitor called `device` looks: the main
    /// taskbar's settings for `None`, else with that monitor's own applied.
    pub fn look_for(&self, device: Option<&str>) -> BarLook {
        let main = BarLook {
            edge: self.position,
            style: self.style,
            alignment: self.alignment,
            clock: true,
            search_button: self.search_button,
            show: true,
        };
        let Some(d) = device else { return main };
        let key = display_key(d);
        let own = self.monitors.get(&key).cloned().unwrap_or_default();
        let edge = own
            .position
            .as_deref()
            .and_then(Edge::parse)
            .or_else(|| self.edges.get(&key).and_then(|e| Edge::parse(e)))
            .unwrap_or(self.position);
        BarLook {
            edge,
            style: own.style.as_deref().and_then(TaskbarStyle::parse).unwrap_or(self.style),
            alignment: own.alignment.as_deref().and_then(TaskbarAlign::parse).unwrap_or(self.alignment),
            clock: own.clock.unwrap_or(self.clock_on_all),
            search_button: own.search_button.unwrap_or(self.search_button),
            show: own.show.unwrap_or(true),
        }
    }
}

impl Default for TaskbarConfig {
    fn default() -> Self {
        Self {
            position: Edge::Bottom,
            style: TaskbarStyle::Islands,
            alignment: TaskbarAlign::Center,
            dock_margin: 8.0,
            indicator_style: IndicatorStyle::Dot,
            search_button: true,
            auto_hide: false,
            height: 48.0,
            background: Color::parse("#1C1C1CD0").unwrap(),
            backdrop: Backdrop::Acrylic,
            show_labels: false,
            combine: crate::taskbar::Combine::Always,
            button_max_width: 220.0,
            button_min_width: 44.0,
            item_hover: Color::parse("#FFFFFF14").unwrap(),
            item_active: Color::parse("#FFFFFF26").unwrap(),
            item_flash: Color::parse("#E8A400A0").unwrap(),
            indicator: Color::parse("#4CC2FF").unwrap(),
            show_date: true,
            middle_click: MiddleClick::Close,
            yield_to_fullscreen: true,
            show_tray: true,
            all_monitors: true,
            buttons_on: crate::taskbar::ButtonsOn::All,
            clock_on_all: true,
            indicators: vec![Indicator::Language, Indicator::Network, Indicator::Volume, Indicator::Battery],
            pinned: vec![PinnedApp::app("Terminal", "cmd.exe"), PinnedApp::app("Notepad", "notepad.exe")],
            meters: TaskbarMeters::default(),
            edges: Default::default(),
            monitors: Default::default(),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum WallpaperMode {
    Fill,
    Fit,
    Stretch,
    Center,
    Tile,
    Span,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct DesktopConfig {
    /// Image path; "wexplorer" is our own picture (Liquid, light or dark with
    /// the shell); empty means "use the Windows wallpaper setting".
    pub wallpaper: String,
    pub mode: WallpaperMode,
    /// Shown behind the image, or alone when there is none.
    pub background: Color,
    /// A big clock, the date, chips and the widgets board.
    pub widgets: bool,
    /// A folder whose pictures take turns as the wallpaper; empty: none
    /// (unless the wallpaper follows Windows and Windows is set to a slideshow).
    pub slideshow: String,
    /// How long each picture stays.
    pub slideshow_minutes: u32,
    /// In a random order.
    pub shuffle: bool,
    /// The picture in dark mode (`wallpaper` is then light mode's); empty:
    /// `wallpaper` in both.
    pub wallpaper_dark: String,
    /// A folder of pictures named by the time they start ("07-00 dawn.jpg",
    /// "1930.png"): each shows from its time until the next one's.
    pub timed: String,
    /// Something moving behind the desktop.
    pub live: LiveWallpaper,
    /// The video `live = "video"` loops (no sound).
    pub video: String,
    /// The built-in shader `live = "shader"` draws (see `livewall::SHADERS`).
    pub shader: String,
    /// How fast the shader moves (0.25 to 3).
    pub shader_speed: f32,
    /// The shader follows the pointer.
    pub live_pointer: bool,
    /// The shader moves with what is playing.
    pub live_music: bool,
    /// Keep moving on battery (it always rests with battery saver on, under
    /// a full-screen app, and when windows cover the desktop).
    pub live_on_battery: bool,
}

/// What moves behind the desktop.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum LiveWallpaper {
    #[default]
    Off,
    Video,
    Shader,
}

/// The island: a pill that shows what is happening and grows to show more.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct IslandConfig {
    pub enabled: bool,
    /// "top" of the screen, "bottom" (above the taskbar) or "taskbar".
    pub placement: crate::island::Placement,
    /// "liquid" (black glass with a rim lit by what plays), "frost" (a
    /// light frosted pill) or "capsules" (a capsule for each activity).
    pub look: crate::island::Look,
    /// With nothing to show: "auto" (a sliver in the taskbar, else hidden),
    /// "hide", "sliver" (barely there until pointed at), "glance" (the
    /// time, the weather and what is next) or "live" (glance, and every
    /// activity side by side while several run).
    pub idle: crate::island::Idle,
    /// What plays, with its controls.
    pub media: bool,
    /// Volume and brightness show in the island instead of their pop-up.
    pub osd: bool,
    /// New notifications arrive in the island instead of the corner.
    pub notifications: bool,
    /// Focus, timers, the stopwatch and alarms.
    pub timers: bool,
    /// Copies, screen recording, microphone and camera in use, charging
    /// and Bluetooth devices.
    pub activities: bool,
    /// Hovering the island opens it wide.
    pub expand_on_hover: bool,
    /// Hide it while an app is full screen.
    pub hide_full_screen: bool,
    /// Alarms, separated by semicolons: "6:45 weekdays Work; 9:00 weekends".
    pub alarms: String,
    /// A click on the glance opens the hub's pages (off: a card).
    pub hub: bool,
    /// How the pages are arranged: "auto" (follows the look), "tabs",
    /// "deck" or "rail".
    pub hub_layout: crate::hub::Layout,
    /// The pages, each on or off (in this order).
    pub page_shelf: bool,
    pub page_clipboard: bool,
    pub page_day: bool,
    pub page_prayer: bool,
    pub page_playing: bool,
    pub page_focus: bool,
    pub page_devices: bool,
    pub page_note: bool,
    pub page_system: bool,
    /// Files dragged to the island split it into drop targets.
    pub drops: bool,
    /// How the targets are arranged: "auto" (follows the pages), "drops",
    /// "halves" or "fan".
    pub drop_layout: crate::hub::DropLayout,
    /// Prayer times: the calculation method, Asr's school, and the rule
    /// for high latitudes.
    pub prayer_method: crate::prayer::Method,
    pub prayer_asr: crate::prayer::Asr,
    pub prayer_high_lat: crate::prayer::HighLat,
    /// "latitude, longitude"; empty: the weather's place.
    pub prayer_place: String,
    /// Minutes added to each time: "fajr 2, isha -1" or six numbers.
    pub prayer_adjust: String,
    /// A banner in the island when each prayer's time comes.
    pub prayer_banner: bool,
    /// A heads-up this many minutes before (0: none).
    pub prayer_remind: u32,
    /// What plays with the banner: "off", "chime" or "file".
    pub prayer_sound: PrayerSound,
    /// The sound file for "file" (.wav or .mp3), such as a recorded call to prayer.
    pub prayer_sound_file: String,
}

/// What plays when a prayer's time comes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum PrayerSound {
    #[default]
    Off,
    Chime,
    File,
}

impl Default for IslandConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            placement: Default::default(),
            look: Default::default(),
            idle: Default::default(),
            media: true,
            osd: true,
            notifications: true,
            timers: true,
            activities: true,
            expand_on_hover: false,
            hide_full_screen: true,
            alarms: String::new(),
            hub: true,
            hub_layout: Default::default(),
            page_shelf: true,
            page_clipboard: true,
            page_day: true,
            page_prayer: true,
            page_playing: true,
            page_focus: true,
            page_devices: true,
            page_note: true,
            page_system: true,
            drops: true,
            drop_layout: Default::default(),
            prayer_method: Default::default(),
            prayer_asr: Default::default(),
            prayer_high_lat: Default::default(),
            prayer_place: String::new(),
            prayer_adjust: String::new(),
            prayer_banner: true,
            prayer_remind: 0,
            prayer_sound: Default::default(),
            prayer_sound_file: String::new(),
        }
    }
}

impl IslandConfig {
    /// The hub's pages that are on, in order.
    pub fn pages(&self) -> Vec<crate::hub::Page> {
        crate::hub::pages_from([
            self.page_shelf,
            self.page_clipboard,
            self.page_day,
            self.page_prayer,
            self.page_playing,
            self.page_focus,
            self.page_devices,
            self.page_note,
            self.page_system,
        ])
    }

    /// How prayer times are worked out.
    pub fn prayer_rules(&self) -> crate::prayer::Rules {
        crate::prayer::Rules {
            method: self.prayer_method,
            asr: self.prayer_asr,
            high_lat: self.prayer_high_lat,
            adjust: crate::prayer::parse_adjust(&self.prayer_adjust),
        }
    }

    /// Whether the island shows `kind` at all.
    pub fn shows(&self, kind: crate::island::Kind) -> bool {
        use crate::island::Kind as K;
        self.enabled
            && match kind {
                K::Media => self.media,
                K::Osd => self.osd,
                K::Notification => self.notifications,
                K::Prayer => self.prayer_banner && self.page_prayer,
                K::Alarm | K::Timer | K::Focus | K::Stopwatch => self.timers,
                K::Recording | K::Privacy | K::Transfer | K::Download | K::Power | K::Device | K::Awake => self.activities,
            }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct WidgetsConfig {
    /// Win+W opens the widgets panel.
    pub panel: bool,
    /// Columns of widgets on the desktop (2 to 4); the icons get the rest.
    pub desktop_columns: u32,
    /// World clocks: cities separated by semicolons; an entry may name its
    /// Windows time zone ("Home = Pacific Standard Time").
    pub clocks: String,
    /// Calendar links (.ics addresses, webcal:// too), separated by spaces
    /// or semicolons: Google's "secret address in iCal format", Outlook's
    /// published ICS link, iCloud's public calendar link.
    pub calendars: String,
    /// Read Windows' own calendars too (when Windows lets wexplorer).
    pub windows_calendar: bool,
    /// The photo frame's folder; empty: your Pictures folder.
    pub photos: String,
    /// Minutes between fetching calendar links.
    pub calendar_refresh_minutes: u32,
}

impl Default for WidgetsConfig {
    fn default() -> Self {
        Self {
            panel: true,
            desktop_columns: 2,
            clocks: crate::worldclock::DEFAULT.into(),
            calendars: String::new(),
            windows_calendar: true,
            photos: String::new(),
            calendar_refresh_minutes: 30,
        }
    }
}

impl WidgetsConfig {
    pub fn desktop_cols(&self) -> u16 {
        self.desktop_columns.clamp(2, 4) as u16
    }

    /// The calendar links, `webcal://` read as `https://`.
    pub fn calendar_links(&self) -> Vec<String> {
        self.calendars
            .split(|c: char| c.is_whitespace() || c == ';' || c == ',')
            .map(str::trim)
            .filter(|l| !l.is_empty())
            .map(|l| match l.strip_prefix("webcal://") {
                Some(rest) => format!("https://{rest}"),
                None => l.to_string(),
            })
            .filter(|l| l.starts_with("https://") || l.starts_with("http://"))
            .collect()
    }
}

impl Default for DesktopConfig {
    fn default() -> Self {
        Self {
            wallpaper: "wexplorer".into(),
            mode: WallpaperMode::Fill,
            background: Color::parse("#0B2A4A").unwrap(),
            widgets: true,
            slideshow: String::new(),
            slideshow_minutes: 30,
            shuffle: true,
            wallpaper_dark: String::new(),
            timed: String::new(),
            live: LiveWallpaper::Off,
            video: String::new(),
            shader: "aurora".into(),
            shader_speed: 1.0,
            live_pointer: true,
            live_music: true,
            live_on_battery: false,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ShellConfig {
    /// Register Win+R and friends (only possible when explorer is not running).
    pub hotkeys: bool,
    /// Crashes allowed within `watchdog_window_secs` before falling back to explorer.exe.
    pub watchdog_max_restarts: u32,
    pub watchdog_window_secs: u64,
    /// Seconds the shell may go without answering before the supervisor
    /// ends and restarts it, as after a crash (0: never).
    pub hang_secs: u64,
    /// Program started when the watchdog gives up.
    pub fallback_shell: String,
    /// Start the Run/RunOnce keys and Startup folders once per sign-in (shell mode only).
    pub run_startup_apps: bool,
    /// Run Active Setup's per-user steps at sign-in, as explorer does (shell mode only).
    pub active_setup: bool,
    /// Add other apps' entries (shell extensions) to right-click menus. They
    /// run in a separate process, so they can never hang or crash the shell.
    pub shell_extensions: bool,
    /// How long to wait for those entries before showing the menu without them.
    pub extension_timeout_ms: u64,
    /// Start Windows' Store-app host (`ShellAppRuntime.exe`, Windows 11 24H2
    /// and later) in shell mode, so Settings, the Store and Store apps open
    /// without explorer.exe.
    pub app_host: bool,
    /// The language to show: "auto" follows Windows' display language;
    /// else a code (en, ar, es, fr, de, zh-Hans, ja, pt).
    pub language: String,
}

impl Default for ShellConfig {
    fn default() -> Self {
        Self {
            hotkeys: true,
            watchdog_max_restarts: 3,
            watchdog_window_secs: 60,
            hang_secs: 10,
            fallback_shell: r"C:\Windows\explorer.exe".into(),
            run_startup_apps: true,
            active_setup: true,
            shell_extensions: true,
            extension_timeout_ms: 800,
            app_host: true,
            language: "auto".into(),
        }
    }
}

/// Window switching and snapping (shell mode: they take over Windows' own shortcuts).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct SwitcherConfig {
    /// Alt+Tab opens our switcher.
    pub alt_tab: bool,
    /// How long Alt must stay down after Tab before the switcher is drawn;
    /// a quicker Alt+Tab just switches to the previous window.
    pub show_delay_ms: u64,
    /// Win+Tab opens Task View.
    pub task_view: bool,
    /// Win+Ctrl+Left/Right/D/F4 and the desktops in Task View.
    pub virtual_desktops: bool,
    /// Win+arrows and Win+Z snap the active window.
    pub snap: bool,
    /// After a snap, offer the other windows for the rest of the layout;
    /// windows snapped side by side become a group (Alt-Tab, the taskbar).
    pub snap_assist: bool,
    /// The layouts come up under a window's maximize button when the
    /// pointer rests on it.
    pub snap_hover: bool,
    /// Dragging a window to the top of the screen brings up the layouts
    /// to drop it into.
    pub snap_bar: bool,
    /// Shaking a window by its title bar minimizes the others (again:
    /// they come back). Off, as in Windows 11.
    pub shake: bool,
}

impl Default for SwitcherConfig {
    fn default() -> Self {
        Self {
            alt_tab: true,
            show_delay_ms: 120,
            task_view: true,
            virtual_desktops: true,
            snap: true,
            snap_assist: true,
            snap_hover: true,
            snap_bar: true,
            shake: false,
        }
    }
}

/// Surface mode: everything larger and touch-first, for tablets and 2-in-1s.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct SurfaceConfig {
    /// "auto" turns it on when a touch PC is in tablet posture (folded
    /// back, or its keyboard taken off); "on" / "off" force it.
    pub mode: Follow,
    /// How much larger everything is drawn (1.0 to 1.6).
    pub scale: f32,
    /// The taskbar shrinks to a thin bar while apps are open; tap it (or
    /// swipe up from the bottom edge) for the whole taskbar.
    pub collapse_taskbar: bool,
    /// Apps open maximized (as on a tablet), when they can be.
    pub maximize_apps: bool,
    /// The touch keyboard comes up when a text box is tapped.
    pub touch_keyboard: bool,
    /// Surface mode is on now (worked out from `mode` and the posture).
    #[serde(skip)]
    pub active: bool,
}

impl Default for SurfaceConfig {
    fn default() -> Self {
        Self { mode: Follow::Auto, scale: 1.25, collapse_taskbar: true, maximize_apps: true, touch_keyboard: true, active: false }
    }
}

impl SurfaceConfig {
    pub const MIN_SCALE: f32 = 1.0;
    pub const MAX_SCALE: f32 = 1.6;

    /// The UI zoom to draw at: the scale while active, else 1.
    pub fn zoom(&self) -> f32 {
        if self.active {
            if self.scale.is_finite() {
                self.scale.clamp(Self::MIN_SCALE, Self::MAX_SCALE)
            } else {
                1.25
            }
        } else {
            1.0
        }
    }

    /// The taskbar is collapsible now.
    pub fn collapsible(&self) -> bool {
        self.active && self.collapse_taskbar
    }
}

/// Quick settings, the calendar and the volume/media keys.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct QuickConfig {
    /// Quick settings tiles, in order (see `quick::TileKind::key`).
    pub tiles: Vec<String>,
    /// The media card above quick settings while something plays.
    pub media: bool,
    /// Win+A quick settings, Win+N and Win+Alt+D the calendar (shell mode).
    pub hotkeys: bool,
    /// Volume and media keys (shell mode: nothing else handles them).
    pub media_keys: bool,
    /// The on-screen display for volume and brightness changes.
    pub osd: bool,
    /// Week numbers in the calendar.
    pub week_numbers: bool,
    /// Pop-ups for new notifications (shell mode; Explorer shows its own otherwise).
    pub notification_popups: bool,
    /// Shell mode: hide the pop-ups Windows' own shell hosts still show
    /// (their quick settings, action center, toasts, volume pop-up).
    pub hide_windows_popups: bool,
}

impl Default for QuickConfig {
    fn default() -> Self {
        Self {
            tiles: [
                "wifi",
                "bluetooth",
                "airplane",
                "night_light",
                "dark_mode",
                "focus",
                "energy_saver",
                "project",
                "accessibility",
                "surface",
                "keep_awake",
            ]
            .iter()
            .map(|s| s.to_string())
            .collect(),
            media: true,
            hotkeys: true,
            media_keys: true,
            osd: true,
            week_numbers: false,
            notification_popups: true,
            hide_windows_popups: true,
        }
    }
}

/// Clipboard history, emoji, screenshots and screen recording.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct CaptureConfig {
    /// Shell mode: Win+V clipboard history, Win+. and Win+; emoji.
    pub clipboard: bool,
    /// Shell mode: Win+Shift+S screenshots, Win+Shift+R screen recording.
    pub screenshot: bool,
    /// Shell mode: Print Screen takes a screenshot.
    pub print_screen: bool,
    /// Where Save puts screenshots and recordings; empty: Pictures\Screenshots
    /// and Videos\Captures.
    pub folder: String,
    /// Frames a second in screen recordings.
    pub record_fps: u32,
}

impl Default for CaptureConfig {
    fn default() -> Self {
        Self { clipboard: true, screenshot: true, print_screen: true, folder: String::new(), record_fps: 30 }
    }
}

/// The command palette and the window tools.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ToolsConfig {
    /// Shell mode: Alt+Space opens the command palette.
    pub palette: bool,
    /// The palette offers a Google search for what is typed.
    pub web_search: bool,
    /// Shell mode: Win+Ctrl+T keeps a window on top, Win+Shift+C picks a
    /// colour, Win+Shift+T copies text from the screen.
    pub hotkeys: bool,
    /// The OCR language (a BCP-47 tag such as "en-US"); empty: the
    /// first of the user's languages Windows can read.
    pub ocr_language: String,
    /// How a picked colour is copied: hex, rgb or hsl.
    pub color_format: String,
    /// Keep awake keeps the screen on too, not only the PC.
    pub awake_screen: bool,
    /// Shaking the pointer while dragging opens the drop shelf.
    pub shelf_shake: bool,
    /// Dragging into the screen's right edge opens the drop shelf.
    pub shelf_edge: bool,
}

impl Default for ToolsConfig {
    fn default() -> Self {
        Self {
            palette: true,
            web_search: true,
            hotkeys: true,
            ocr_language: String::new(),
            color_format: "hex".into(),
            awake_screen: false,
            shelf_shake: true,
            shelf_edge: true,
        }
    }
}

/// The download manager (M23).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct DownloadsConfig {
    /// Where files go; empty: the Downloads folder.
    pub folder: String,
    /// Connections per file, when the server takes byte ranges.
    pub connections: u32,
    /// Files downloading at once; the rest wait their turn.
    pub max_active: u32,
    /// The speed limit for all downloads together: "off", "512k", "1m",
    /// "2m", "5m", "10m" or "25m" (bytes a second).
    pub speed_limit: String,
    /// Download only between these times ("1:00-7:00"); empty: any time.
    pub schedule: String,
    /// The browser extension hands every download to wexplorer.
    pub browser: bool,
    /// Sites the browser keeps downloading itself (semicolons).
    pub exclude: String,
    /// A notification when a download finishes.
    pub notify: bool,
}

impl Default for DownloadsConfig {
    fn default() -> Self {
        Self {
            folder: String::new(),
            connections: 8,
            max_active: 3,
            speed_limit: "off".into(),
            schedule: String::new(),
            browser: true,
            exclude: String::new(),
            notify: true,
        }
    }
}

impl DownloadsConfig {
    /// The speed limit in bytes a second (0: none).
    pub fn limit_bytes(&self) -> u64 {
        crate::downloads::parse_limit(&self.speed_limit)
    }

    /// The schedule as minutes after midnight.
    pub fn window(&self) -> Option<(u32, u32)> {
        crate::downloads::parse_window(&self.schedule)
    }

    pub fn policy(&self) -> crate::downloads::Policy {
        crate::downloads::Policy { max_active: self.max_active.clamp(1, 16), window: self.window() }
    }
}

/// Updates from the project's GitHub releases.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct UpdateConfig {
    /// Look for a new release once a day (and when asked).
    pub check: bool,
    /// Where releases come from: "owner/repo" on GitHub.
    pub repo: String,
}

impl Default for UpdateConfig {
    fn default() -> Self {
        Self { check: true, repo: "sha3shaboon/wexplorer-rs".into() }
    }
}

/// Task Manager (`wex-taskmgr`): its own choices, saved as they change.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct TaskmgrConfig {
    /// How often the numbers are read: high, normal, low or paused.
    pub update_speed: String,
    /// The page it opens on: processes, performance, startup, users,
    /// details or services.
    pub start_page: String,
    /// Keep the window above others.
    pub always_on_top: bool,
    /// Processes in Apps, Background processes and Windows processes.
    pub group_by_type: bool,
    /// The processor graph: "overall" or "cores" (one per logical processor).
    pub cpu_graph: String,
}

impl Default for TaskmgrConfig {
    fn default() -> Self {
        Self {
            update_speed: "normal".into(),
            start_page: "processes".into(),
            always_on_top: false,
            group_by_type: true,
            cpu_graph: "overall".into(),
        }
    }
}

/// The media app (`wex-media`): its own choices, saved as they change.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct MediaConfig {
    /// 0.0 ..= 1.0.
    pub volume: f32,
    pub muted: bool,
    pub shuffle: bool,
    /// off, all or one.
    pub repeat: String,
    /// The folder the music library is read from (empty: the Music folder).
    pub music_folder: String,
    /// Show subtitles when a video has them.
    pub subtitles: bool,
    /// Seconds each photo shows in a slideshow.
    pub slideshow_secs: u32,
    /// The tallest picture YouTube plays in (pixels; lower saves data).
    pub online_quality: u32,
    /// The tallest picture YouTube downloads keep (0: the best there is).
    pub download_quality: u32,
}

impl Default for MediaConfig {
    fn default() -> Self {
        Self {
            volume: 0.8,
            muted: false,
            shuffle: false,
            repeat: "off".into(),
            music_folder: String::new(),
            subtitles: true,
            slideshow_secs: 4,
            online_quality: 1080,
            download_quality: 1080,
        }
    }
}

/// How folder windows open (the last window's view is remembered here).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct FilesConfig {
    /// cards, details, tiles, medium, large or extra-large.
    pub view: String,
    /// name, modified, type, size or created.
    pub sort: String,
    pub sort_descending: bool,
    /// Visible columns and their widths, e.g. "name:280,modified:170,type:150,size:100".
    /// Empty means the default set.
    pub columns: String,
    /// Show the preview pane.
    pub preview: bool,
    /// Open folders (Win+E, desktop icons, `explorer.exe PATH`) in wexplorer's
    /// own windows rather than starting explorer.exe.
    pub open_folders: bool,
    /// What shows through the navigation pane: acrylic (blur of what is
    /// behind), mica, mica_alt or none.
    pub backdrop: Backdrop,
    /// The search box finds names in every folder below this one (from the
    /// file search index); without the search service, the shell indexes
    /// the user's own folders itself.
    pub search_index: bool,
}

impl Default for FilesConfig {
    fn default() -> Self {
        Self {
            view: "cards".into(),
            sort: "name".into(),
            sort_descending: false,
            columns: String::new(),
            preview: false,
            open_folders: true,
            backdrop: Backdrop::Blur,
            search_index: true,
        }
    }
}

impl Config {
    /// Parse a config file. Missing fields take defaults; values are then
    /// clamped to sane ranges so a typo cannot make the shell unusable.
    pub fn from_toml(text: &str) -> Result<Config, String> {
        let mut cfg: Config = toml::from_str(text).map_err(|e| e.to_string())?;
        cfg.explicit = explicit_keys(text);
        Ok(cfg.sanitized())
    }

    pub fn to_toml(&self) -> String {
        toml::to_string_pretty(self).unwrap_or_default()
    }

    pub fn sanitized(mut self) -> Config {
        self.lock = self.lock.sanitized();
        let t = &mut self.theme;
        t.font_size = clamp_or(t.font_size, 6.0, 48.0, 12.0);
        t.corner_radius = clamp_or(t.corner_radius, 0.0, 24.0, 6.0);
        t.roundness = clamp_or(t.roundness, 0.0, 1.5, 1.0);
        t.text_scale = clamp_or(t.text_scale, 0.9, 1.2, 1.0);
        t.glass_tint_strength = clamp_or(t.glass_tint_strength, 0.0, 1.0, 0.5);
        let d = &mut self.desktop;
        d.shader_speed = clamp_or(d.shader_speed, 0.25, 3.0, 1.0);
        let t = &mut self.theme;
        if t.font_family.trim().is_empty() {
            t.font_family = Theme::default().font_family;
        }
        let tb = &mut self.taskbar;
        tb.height = clamp_or(tb.height, 24.0, 160.0, 48.0);
        tb.button_min_width = clamp_or(tb.button_min_width, 24.0, 400.0, 44.0);
        tb.button_max_width = clamp_or(tb.button_max_width, tb.button_min_width, 800.0, 220.0).max(tb.button_min_width);
        let st = &mut self.start;
        st.width = clamp_or(st.width, 360.0, 1600.0, 760.0);
        st.height = clamp_or(st.height, 320.0, 1400.0, 620.0);
        st.columns = st.columns.clamp(3, 10);
        let sh = &mut self.shell;
        sh.watchdog_max_restarts = sh.watchdog_max_restarts.min(100);
        // Shorter waits would end a shell that is only busy for a moment.
        if sh.hang_secs != 0 {
            sh.hang_secs = sh.hang_secs.clamp(5, 600);
        }
        sh.watchdog_window_secs = sh.watchdog_window_secs.clamp(1, 3600);
        sh.extension_timeout_ms = sh.extension_timeout_ms.clamp(100, 10_000);
        self
    }
}

/// The themed colors (and a taskbar backdrop other than the default) a file chooses itself.
fn explicit_keys(text: &str) -> Explicit {
    let mut out = Explicit::default();
    let Ok(table) = text.parse::<toml::Table>() else { return out };
    for (key, legacy) in THEMED_COLORS {
        let (section, name) = key.split_once('.').unwrap_or_default();
        let Some(v) = table.get(section).and_then(|s| s.get(name)).and_then(|v| v.as_str()) else { continue };
        if Color::parse(v) != Color::parse(legacy) {
            out.insert(key);
        }
    }
    if table.get("taskbar").and_then(|s| s.get("backdrop")).and_then(|v| v.as_str()).is_some_and(|v| v != "acrylic") {
        out.insert("taskbar.backdrop");
    }
    out
}

fn clamp_or(v: f32, lo: f32, hi: f32, fallback: f32) -> f32 {
    if v.is_finite() {
        v.clamp(lo, hi)
    } else {
        fallback
    }
}

/// `text` (a config file) with `key` in `[section]` set to `value` (TOML,
/// already quoted where needed): the line is replaced, keeping its comment,
/// or added at the end of the section (which is added when missing).
/// Whether line `l` opens table `[section]` (a trailing comment allowed).
fn is_section(l: &str, section: &str) -> bool {
    let t = l.trim();
    let t = t.split_once('#').map_or(t, |(a, _)| a).trim_end();
    t.strip_prefix('[').and_then(|r| r.strip_suffix(']')).is_some_and(|name| !name.starts_with('[') && name.trim() == section)
}

/// The config file `text` with the taskbar's pinned entries replaced by
/// `pins`, written where the old ones stood (or at the end). Everything
/// else, comments included, stays as it was.
pub fn set_pinned(text: &str, pins: &[PinnedApp]) -> String {
    let lines: Vec<&str> = text.lines().collect();
    let header = |l: &str| {
        let t = l.trim();
        let t = t.split_once('#').map_or(t, |(a, _)| a).trim_end();
        t.starts_with('[').then(|| t.trim_start_matches('[').trim_end_matches(']').trim().to_string())
    };
    let ours = |name: &str| name == "taskbar.pinned" || name == "taskbar.pinned.group";
    let mut out: Vec<String> = Vec::new();
    let mut at = None;
    let mut i = 0;
    while i < lines.len() {
        match header(lines[i]) {
            Some(name) if ours(&name) => {
                at.get_or_insert(out.len());
                // The block runs to the next header; comments and blank
                // lines just before that header belong to what follows.
                let mut end = i + 1;
                while end < lines.len() && header(lines[end]).is_none() {
                    end += 1;
                }
                let mut keep = end;
                while keep > i + 1 && {
                    let t = lines[keep - 1].trim();
                    t.is_empty() || t.starts_with('#')
                } {
                    keep -= 1;
                }
                // Between two of ours nothing is kept.
                if !(end < lines.len() && header(lines[end]).is_some_and(|n| ours(&n))) {
                    out.extend(lines[keep..end].iter().map(|l| l.to_string()));
                }
                i = end;
            }
            _ => {
                out.push(lines[i].to_string());
                i += 1;
            }
        }
    }
    let mut text = out.join("\n");
    text.push('\n');
    // An inline `pinned = [...]` under [taskbar] gives way too.
    let text = unset_value(&text, "taskbar", "pinned");
    if pins.is_empty() {
        return set_value(&text, "taskbar", "pinned", "[]");
    }
    #[derive(Serialize)]
    struct Pins<'a> {
        pinned: &'a [PinnedApp],
    }
    #[derive(Serialize)]
    struct Wrap<'a> {
        taskbar: Pins<'a>,
    }
    let body = toml::to_string(&Wrap { taskbar: Pins { pinned: pins } }).unwrap_or_default();
    // Drop the empty `[taskbar]` header toml writes first.
    let body = body.trim_start_matches("[taskbar]\n").trim_start_matches('\n').trim_end().to_string();
    let mut lines: Vec<String> = text.lines().map(str::to_owned).collect();
    match at {
        Some(k) => {
            let k = k.min(lines.len());
            lines.splice(k..k, body.lines().map(str::to_owned).chain(std::iter::once(String::new())));
            // No double blank line after the block.
            let end = k + body.lines().count();
            if lines.get(end + 1).is_some_and(|l| l.trim().is_empty()) {
                lines.remove(end + 1);
            }
        }
        None => {
            while lines.last().is_some_and(|l| l.trim().is_empty()) {
                lines.pop();
            }
            if !lines.is_empty() {
                lines.push(String::new());
            }
            lines.extend(body.lines().map(str::to_owned));
        }
    }
    let mut out = lines.join("\n");
    out.push('\n');
    out
}

pub fn set_value(text: &str, section: &str, key: &str, value: &str) -> String {
    let mut lines: Vec<String> = text.lines().map(str::to_owned).collect();
    let header = format!("[{section}]");
    let is_header = |l: &str| l.trim_start().starts_with('[');
    let Some(start) = lines.iter().position(|l| is_section(l, section)) else {
        let mut out = text.trim_end().to_owned();
        if !out.is_empty() {
            out.push_str("\n\n");
        }
        out.push_str(&format!("{header}\n{key} = {value}\n"));
        return out;
    };
    let end = lines[start + 1..].iter().position(|l| is_header(l)).map_or(lines.len(), |k| start + 1 + k);
    let found = lines[start + 1..end].iter().position(|l| {
        let t = l.trim_start();
        t.strip_prefix(key).is_some_and(|rest| rest.trim_start().starts_with('='))
    });
    match found {
        Some(k) => {
            let l = &lines[start + 1 + k];
            // Keep a trailing comment, lined up where it was.
            let comment = l.find(" #").map(|c| {
                let pad = c.saturating_sub(key.len() + 3 + value.len()).max(1);
                format!("{}{}", " ".repeat(pad), l[c..].trim_start())
            });
            lines[start + 1 + k] = format!("{key} = {value}{}", comment.unwrap_or_default());
        }
        None => {
            // After the section's last setting, before blank lines.
            let mut at = end;
            while at > start + 1 && lines[at - 1].trim().is_empty() {
                at -= 1;
            }
            lines.insert(at, format!("{key} = {value}"));
        }
    }
    let mut out = lines.join("\n");
    if text.ends_with('\n') {
        out.push('\n');
    }
    out
}

/// `text` with `key` in `[section]` commented out (so the default applies
/// again); unchanged when it is not set.
pub fn unset_value(text: &str, section: &str, key: &str) -> String {
    let mut inside = false;
    let mut out: Vec<String> = Vec::new();
    for l in text.lines() {
        let t = l.trim_start();
        if t.starts_with('[') {
            inside = is_section(t, section);
        }
        if inside && t.strip_prefix(key).is_some_and(|rest| rest.trim_start().starts_with('=')) {
            out.push(format!("# {t}"));
        } else {
            out.push(l.to_owned());
        }
    }
    let mut s = out.join("\n");
    if text.ends_with('\n') {
        s.push('\n');
    }
    s
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn empty_file_is_default() {
        assert_eq!(Config::from_toml("").unwrap(), Config::default().sanitized());
    }

    #[test]
    fn shipped_default_file_parses_and_matches_defaults() {
        let shipped = Config::from_toml(DEFAULT_CONFIG_TOML).expect("config/default.toml must parse");
        assert_eq!(shipped, Config::default().sanitized(), "config/default.toml drifted from Config::default()");
    }

    #[test]
    fn partial_override() {
        let c = Config::from_toml("[taskbar]\nposition = \"top\"\nheight = 40\n").unwrap();
        assert_eq!(c.taskbar.position, Edge::Top);
        assert_eq!(c.taskbar.height, 40.0);
        assert_eq!(c.taskbar.backdrop, Backdrop::Acrylic);
        assert_eq!(c.theme, Theme::default());
    }

    #[test]
    fn taskbar_edges_per_monitor() {
        let c =
            Config::from_toml("[taskbar]\nposition = \"left\"\n\n[taskbar.edges]\nDISPLAY2 = \"right\"\nDISPLAY3 = \"same\"\n").unwrap();
        assert_eq!(c.taskbar.position, Edge::Left);
        assert_eq!(c.taskbar.edge_for(Some("\\\\.\\DISPLAY2")), Edge::Right);
        assert_eq!(c.taskbar.edge_for(Some("\\\\.\\DISPLAY3")), Edge::Left, "\"same\" follows the main position");
        assert_eq!(c.taskbar.edge_for(Some("\\\\.\\DISPLAY9")), Edge::Left);
        assert_eq!(c.taskbar.edge_for(None), Edge::Left);
        assert!(Edge::Right.vertical() && !Edge::Top.vertical() && Edge::Left.near() && !Edge::Bottom.near());
        assert_eq!(super::display_key("\\\\.\\display1"), "DISPLAY1");
        let edited = super::set_value(super::DEFAULT_CONFIG_TOML, "taskbar.edges", "DISPLAY2", "\"top\"");
        let c = Config::from_toml(&edited).unwrap();
        assert_eq!(c.taskbar.edge_for(Some("\\\\.\\DISPLAY2")), Edge::Top);
    }

    #[test]
    fn taskbar_per_monitor_settings() {
        let text = "[taskbar]\nstyle = \"bar\"\nclock_on_all = true\n\n[taskbar.edges]\nDISPLAY2 = \"left\"\n\n\
                    [taskbar.monitors.DISPLAY2]\nposition = \"top\"\nstyle = \"dock\"\nclock = false\n\n\
                    [taskbar.monitors.DISPLAY3]\nshow = false\nalignment = \"left\"\nstyle = \"same\"\n";
        let c = Config::from_toml(text).unwrap();
        let main = c.taskbar.look_for(None);
        assert_eq!((main.edge, main.style, main.clock, main.show), (Edge::Bottom, TaskbarStyle::Bar, true, true));
        let two = c.taskbar.look_for(Some("\\\\.\\DISPLAY2"));
        assert_eq!(two.edge, Edge::Top, "the monitor's own position wins over [taskbar.edges]");
        assert_eq!((two.style, two.clock, two.show), (TaskbarStyle::Dock, false, true));
        let three = c.taskbar.look_for(Some("DISPLAY3"));
        assert_eq!((three.style, three.alignment, three.show, three.clock), (TaskbarStyle::Bar, TaskbarAlign::Left, false, true));
        assert_eq!(c.taskbar.look_for(Some("DISPLAY9")), BarLook { show: true, ..main });
        // Edited the way Settings does it.
        let edited = super::set_value(text, "taskbar.monitors.DISPLAY4", "style", "\"islands\"");
        let c = Config::from_toml(&edited).unwrap();
        assert_eq!(c.taskbar.look_for(Some("DISPLAY4")).style, TaskbarStyle::Islands);
        assert_eq!(TaskbarStyle::parse(" Dock"), Some(TaskbarStyle::Dock));
        assert_eq!(TaskbarAlign::parse("center"), Some(TaskbarAlign::Center));
    }

    #[test]
    fn values_are_clamped() {
        let c = Config::from_toml("[taskbar]\nheight = 5000\nbutton_min_width = 300\nbutton_max_width = 10\n").unwrap();
        assert_eq!(c.taskbar.height, 160.0);
        assert!(c.taskbar.button_max_width >= c.taskbar.button_min_width);
    }

    #[test]
    fn explicit_colors() {
        // The fixed values older files carry do not count as a choice.
        let old = Config::from_toml("[theme]\naccent = \"#4CC2FF\"\nforeground = \"#f3f3f3\"\n").unwrap();
        assert!(!old.explicit.has("theme.accent"));
        assert!(!old.explicit.has("theme.foreground"));
        let c = Config::from_toml("[theme]\naccent = \"#FF0000\"\n[taskbar]\nbackdrop = \"mica\"\n").unwrap();
        assert!(c.explicit.has("theme.accent"));
        assert!(c.explicit.has("taskbar.backdrop"));
        assert!(!c.explicit.has("taskbar.background"));
        assert_eq!(c.theme.mode, ThemeMode::Auto);
        assert_eq!(Config::from_toml("[theme]\nmode = \"light\"\n").unwrap().theme.mode, ThemeMode::Light);
    }

    #[test]
    fn bad_color_is_an_error() {
        let err = Config::from_toml("[theme]\naccent = \"blue\"\n").unwrap_err();
        assert!(err.contains("invalid color"), "{err}");
    }

    #[test]
    fn pinned_stacks_and_groups() {
        let toml = "[taskbar]\n[[taskbar.pinned]]\nname = \"Downloads\"\ncommand = \"C:\\\\Users\\\\me\\\\Downloads\"\nstack = true\n\
                    [[taskbar.pinned]]\nname = \"Dev\"\ncommand = \"\"\n\
                    [[taskbar.pinned.group]]\nname = \"Terminal\"\ncommand = \"cmd.exe\"\n\
                    [[taskbar.pinned.group]]\nname = \"Notepad\"\ncommand = \"notepad.exe\"\n\
                    [taskbar.meters]\nshow = true\ngpu = true\n";
        let c = Config::from_toml(toml).unwrap();
        let p = &c.taskbar.pinned;
        assert_eq!((p[0].kind(), p[1].kind()), (PinKind::Stack, PinKind::Group));
        assert_eq!(p[1].group.len(), 2);
        assert!(c.taskbar.meters.show && c.taskbar.meters.gpu && c.taskbar.meters.cpu && !c.taskbar.meters.disk);
        assert_eq!(PinnedApp::stack_of(r"C:\Users\me\Downloads\").name, "Downloads");
        assert_eq!(PinnedApp::stack_of("D:\\").name, "D:");
        assert_eq!(PinnedApp::app("X", "x.exe").kind(), PinKind::App);
        // A plain app saves without the new keys.
        let saved = toml::to_string(&PinnedApp::app("X", "x.exe")).unwrap();
        assert!(!saved.contains("stack") && !saved.contains("group"), "{saved}");
    }

    #[test]
    fn pinned_apps() {
        let c = Config::from_toml("[taskbar]\n[[taskbar.pinned]]\nname = \"X\"\ncommand = \"x.exe\"\n").unwrap();
        assert_eq!(c.taskbar.pinned.len(), 1);
        assert_eq!(c.taskbar.pinned[0].args, "");
    }

    #[test]
    fn roundtrip() {
        let c = Config::default();
        assert_eq!(Config::from_toml(&c.to_toml()).unwrap(), c.sanitized());
    }

    #[test]
    fn unset_value_comments_the_line_out() {
        let text = "[theme]\naccent = \"#FF0000\"\nmode = \"dark\"\n[taskbar]\naccent = 1\n";
        let out = super::unset_value(text, "theme", "accent");
        assert_eq!(out, "[theme]\n# accent = \"#FF0000\"\nmode = \"dark\"\n[taskbar]\naccent = 1\n");
        assert!(!Config::from_toml(&out).unwrap().explicit.has("theme.accent"));
        assert_eq!(super::unset_value(&out, "theme", "accent"), out);
        // Set again afterwards: a new line, the commented one stays.
        let again = super::set_value(&out, "theme", "accent", "\"#00FF00\"");
        assert!(Config::from_toml(&again).unwrap().explicit.has("theme.accent"), "{again}");
    }

    #[test]
    fn set_value_edits_one_line() {
        let text = "[theme]\nscheme = \"tonal_spot\"        # how colourful\nmode = \"dark\"\n\n[start]\nwidth = 1.0\n";
        let out = super::set_value(text, "theme", "scheme", "\"vibrant\"");
        assert!(out.contains("scheme = \"vibrant\"") && out.contains("# how colourful"), "{out}");
        assert!(out.contains("mode = \"dark\"") && out.ends_with("width = 1.0\n"));
        let cfg: Config = toml::from_str(&out).unwrap();
        assert_eq!(cfg.theme.scheme, crate::material::SchemeStyle::Vibrant);
        // A key the section lacks goes at its end; a missing section is added.
        let out = super::set_value(text, "start", "columns", "5");
        assert!(out.contains("width = 1.0\ncolumns = 5\n"), "{out}");
        let out = super::set_value(text, "weather", "city", "\"Lisbon\"");
        assert!(out.ends_with("[weather]\ncity = \"Lisbon\"\n"), "{out}");
        // A header with a comment after it is still the section.
        let out = super::set_value("[quick]   # the flyout\nmedia = true\n", "quick", "osd", "false");
        assert_eq!(out, "[quick]   # the flyout\nmedia = true\nosd = false\n");
        let out = super::set_value("[theme]\nmode = \"dark\"\n\n[start]\n", "theme", "scheme", "\"neutral\"");
        assert!(out.starts_with("[theme]\nmode = \"dark\"\nscheme = \"neutral\"\n\n[start]"), "{out}");
        assert_eq!(crate::material::SchemeStyle::Neutral.next(), crate::material::SchemeStyle::TonalSpot);
    }

    #[test]
    fn pinned_entries_are_rewritten_in_place() {
        let text = "[theme]\nmode = \"dark\"\n\n# Pinned apps.\n[[taskbar.pinned]]\nname = \"Terminal\"\ncommand = \"cmd.exe\"\n\n\
                    [[taskbar.pinned]]\nname = \"Old\"\ncommand = \"\"\n[[taskbar.pinned.group]]\nname = \"A\"\ncommand = \"a.exe\"\n\n\
                    # Start's settings.\n[start]\ncolumns = 6\n";
        let mut group = PinnedApp { name: "Dev".into(), ..Default::default() };
        group.group = vec![PinnedApp::app("Terminal", "cmd.exe"), PinnedApp::app("Notepad", "notepad.exe")];
        let pins = vec![PinnedApp::stack_of(r"C:\Users\me\Downloads"), group];
        let out = set_pinned(text, &pins);
        let cfg = Config::from_toml(&out).unwrap_or_else(|e| panic!("{e}\n{out}"));
        assert_eq!(cfg.taskbar.pinned, pins, "{out}");
        assert_eq!(cfg.start.columns, 6);
        assert!(out.contains("# Pinned apps.\n[[taskbar.pinned]]"), "written where they were:\n{out}");
        assert!(out.contains("# Start's settings.\n[start]"), "the next section keeps its comment:\n{out}");
        assert!(!out.contains("Old") && !out.contains("a.exe"), "{out}");
        assert!(!out.contains("\n\n\n"), "{out}");
        // Into the shipped file, and out again.
        let shipped = set_pinned(DEFAULT_CONFIG_TOML, &pins);
        assert_eq!(Config::from_toml(&shipped).unwrap().taskbar.pinned, pins);
        assert!(shipped.contains("[taskbar.meters]") && shipped.contains("[start]"));
        // None at all; and a file without any.
        assert!(Config::from_toml(&set_pinned(text, &[])).unwrap().taskbar.pinned.is_empty());
        let bare = set_pinned("[theme]\nmode = \"dark\"\n", &pins[..1]);
        assert_eq!(Config::from_toml(&bare).unwrap().taskbar.pinned, pins[..1].to_vec(), "{bare}");
    }
}
